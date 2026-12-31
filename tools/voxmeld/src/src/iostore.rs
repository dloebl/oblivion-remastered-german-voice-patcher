//! Pure-Rust Unreal Engine 5.3 IoStore (`.utoc` v5 + `.ucas`) reader and writer.
//!
//! - **Reader**: parses `OblivionRemastered-Windows.utoc` directory index to list all
//!   vanilla facial animation `.uasset` paths and extracts one reference `.uasset`
//!   (via the in-tree Oodle Kraken decoder) as a live Zen package template.
//! - **Writer**: streams Zlib-compressed (or uncompressed) 64 KB blocks into a `.ucas`
//!   container, builds a UE 5.3 `FIoContainerHeader` v3 (`NoExportInfo`), generates
//!   a UE 5.3 FNV-1a Perfect Hash table, writes the `.utoc` v5 index, and emits the
//!   matching 339-byte empty `.pak` stub required by UE5 to mount the container.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::cityhash::ue_package_id;
use crate::crypto::blake3_digest;
use crate::kraken;
use crate::pak;
use crate::zlib::compress_zlib;

pub const UTOC_MAGIC: &[u8; 16] = b"-==--==--==--==-";
pub const UTOC_VERSION_UE53: u8 = 5;
pub const UTOC_HEADER_SIZE: u32 = 144;
pub const COMP_BLOCK_SIZE: u32 = 131072;
pub const COMP_METHOD_NAME_LEN: u32 = 32;

pub const CHUNK_TYPE_EXPORT_BUNDLE_DATA: u8 = 1;
pub const CHUNK_TYPE_CONTAINER_HEADER: u8 = 6;

pub const CONTAINER_FLAG_COMPRESSED: u8 = 1 << 0;
pub const CONTAINER_FLAG_INDEXED: u8 = 1 << 3;

pub const FACIAL_MOUNT_POINT: &str =
    "../../../OblivionRemastered/Content/Art/Animation/Humanoid/Facial/";
const VANILLA_FACIAL_MARKER: &str = "Art/Animation/Humanoid/Facial/";

/// One facial animation target discovered in `OblivionRemastered-Windows.utoc`.
#[derive(Debug, Clone)]
pub struct VanillaFacialEntry {
    /// Relative path under `Art/Animation/Humanoid/Facial/`, e.g.
    /// `Generic/Nord/F/A_generic_hello_0003aaa9_1.uasset`.
    pub rel_path: String,
    /// Full UE5 package path without extension, e.g.
    /// `/Game/Art/Animation/Humanoid/Facial/Generic/Nord/F/A_generic_hello_0003aaa9_1`.
    pub package_path: String,
    /// Asset name without extension, e.g. `A_generic_hello_0003aaa9_1`.
    pub asset_name: String,
    /// `FPackageId` (= `CityHash64(utf16le(lowercase(package_path)))`).
    pub package_id: u64,
    /// Uncompressed chunk offset in the vanilla `.ucas` container.
    pub chunk_off: u64,
    /// Uncompressed chunk length in bytes.
    pub chunk_len: u64,
}

/// One compression block descriptor from `OblivionRemastered-Windows.utoc`.
#[derive(Debug, Clone, Copy)]
pub struct UcasBlockDesc {
    pub offset: u64,
    pub comp_size: u32,
    pub uncomp_size: u32,
    pub method: u8,
}

/// Thread-safe descriptor table for decompressing chunks from `OblivionRemastered-Windows.ucas`.
pub struct VanillaUcasIndex {
    pub comp_block_size: u64,
    pub blocks: Vec<UcasBlockDesc>,
}

impl VanillaUcasIndex {
    /// Reads and decompresses a single chunk from an open `.ucas` file handle.
    pub fn read_chunk(
        &self,
        ucas: &mut File,
        chunk_off: u64,
        chunk_len: u64,
    ) -> Result<Vec<u8>, String> {
        if chunk_len == 0 {
            return Ok(Vec::new());
        }
        let first_blk = (chunk_off / self.comp_block_size) as usize;
        let last_blk = ((chunk_off + chunk_len - 1) / self.comp_block_size) as usize;
        let off_in_first = (chunk_off % self.comp_block_size) as usize;
        if last_blk >= self.blocks.len() {
            return Err("ucas block index out of range".to_string());
        }

        let mut full_buf =
            Vec::with_capacity(((last_blk - first_blk + 1) as u64 * self.comp_block_size) as usize);
        let mut cbuf = Vec::new();
        for b in first_blk..=last_blk {
            let blk = self.blocks[b];
            cbuf.resize(blk.comp_size as usize, 0);
            ucas.seek(SeekFrom::Start(blk.offset))
                .map_err(|e| format!("seek ucas: {e}"))?;
            ucas.read_exact(&mut cbuf)
                .map_err(|e| format!("read ucas block: {e}"))?;

            if blk.method == 0 {
                full_buf.extend_from_slice(&cbuf[..blk.uncomp_size as usize]);
            } else {
                let dec = kraken::decompress(&cbuf, blk.uncomp_size as usize)
                    .map_err(|e| format!("kraken decompress ucas block: {e}"))?;
                full_buf.extend_from_slice(&dec);
            }
        }
        let end = off_in_first + chunk_len as usize;
        if end > full_buf.len() {
            return Err("decompressed ucas chunk shorter than expected".to_string());
        }
        Ok(full_buf[off_in_first..end].to_vec())
    }
}

/// Manifest extracted from `OblivionRemastered-Windows.utoc` + one reference `.uasset`.
pub struct VanillaFacialManifest {
    pub entries: Vec<VanillaFacialEntry>,
    pub sample_uasset: Vec<u8>,
    pub ucas_index: VanillaUcasIndex,
}

fn read_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

fn read_i32(b: &[u8], off: usize) -> i32 {
    i32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

fn read_fstring(b: &[u8], pos: &mut usize) -> Result<String, String> {
    if *pos + 4 > b.len() {
        return Err("truncated FString length in utoc".to_string());
    }
    let len = read_i32(b, *pos);
    *pos += 4;
    if len == 0 {
        return Ok(String::new());
    }
    if len > 0 {
        let n = len as usize;
        if *pos + n > b.len() {
            return Err("truncated UTF-8 FString in utoc".to_string());
        }
        let s = String::from_utf8_lossy(&b[*pos..*pos + n - 1]).to_string();
        *pos += n;
        Ok(s)
    } else {
        let chars = (-len) as usize;
        let bytes = chars * 2;
        if *pos + bytes > b.len() {
            return Err("truncated UTF-16 FString in utoc".to_string());
        }
        let mut u16s = Vec::with_capacity(chars.saturating_sub(1));
        for i in 0..chars.saturating_sub(1) {
            u16s.push(u16::from_le_bytes([
                b[*pos + i * 2],
                b[*pos + i * 2 + 1],
            ]));
        }
        *pos += bytes;
        Ok(String::from_utf16_lossy(&u16s))
    }
}

fn write_fstring(out: &mut Vec<u8>, s: &str) {
    if s.is_empty() {
        out.extend_from_slice(&0i32.to_le_bytes());
        return;
    }
    let len = (s.len() + 1) as i32;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(s.as_bytes());
    out.push(0);
}

/// Reads `OblivionRemastered-Windows.utoc` and `.ucas` to enumerate all vanilla facial
/// animation `.uasset` targets and extract one reference `.uasset` for template cloning.
pub fn read_vanilla_facial_manifest(
    utoc_path: &Path,
    ucas_path: &Path,
) -> Result<VanillaFacialManifest, String> {
    let data = fs::read(utoc_path)
        .map_err(|e| format!("read vanilla utoc {}: {e}", utoc_path.display()))?;
    if data.len() < 144 || &data[0..16] != UTOC_MAGIC {
        return Err(format!("invalid utoc magic in {}", utoc_path.display()));
    }

    let header_size = read_u32(&data, 20) as usize;
    let entry_count = read_u32(&data, 24) as usize;
    let block_count = read_u32(&data, 28) as usize;
    let block_entry_size = read_u32(&data, 32) as usize;
    let comp_method_count = read_u32(&data, 36) as usize;
    let comp_method_len = read_u32(&data, 40) as usize;
    let comp_block_size = read_u32(&data, 44) as u64;
    let flags = data[80];
    let ph_seeds_count = read_u32(&data, 84) as usize;
    let without_ph_count = read_u32(&data, 96) as usize;

    let offsets_pos = header_size + entry_count * 12;
    let blocks_pos = offsets_pos + entry_count * 10 + ph_seeds_count * 4 + without_ph_count * 4;
    let comp_methods_pos = blocks_pos + block_count * block_entry_size;

    let mut pos = comp_methods_pos + comp_method_count * comp_method_len;
    // Skip signature block if signed (flag 0x04).
    if (flags & 4) != 0 {
        if pos + 4 > data.len() {
            return Err("truncated signature block in utoc".to_string());
        }
        let hash_size = read_i32(&data, pos) as usize;
        pos += 4 + hash_size * 2 + block_count * 20;
    }

    let _mount_point = read_fstring(&data, &mut pos)?;

    let dir_count = read_i32(&data, pos) as usize;
    pos += 4;
    let mut d_name = Vec::with_capacity(dir_count);
    let mut d_child = Vec::with_capacity(dir_count);
    let mut d_sib = Vec::with_capacity(dir_count);
    let mut d_file = Vec::with_capacity(dir_count);
    for _ in 0..dir_count {
        d_name.push(read_u32(&data, pos));
        d_child.push(read_u32(&data, pos + 4));
        d_sib.push(read_u32(&data, pos + 8));
        d_file.push(read_u32(&data, pos + 12));
        pos += 16;
    }

    let file_count = read_i32(&data, pos) as usize;
    pos += 4;
    let mut f_name = Vec::with_capacity(file_count);
    let mut f_next = Vec::with_capacity(file_count);
    let mut f_user = Vec::with_capacity(file_count);
    for _ in 0..file_count {
        f_name.push(read_u32(&data, pos));
        f_next.push(read_u32(&data, pos + 4));
        f_user.push(read_u32(&data, pos + 8));
        pos += 12;
    }

    let str_count = read_i32(&data, pos) as usize;
    pos += 4;
    let mut strs = Vec::with_capacity(str_count);
    for _ in 0..str_count {
        strs.push(read_fstring(&data, &mut pos)?);
    }

    let mut entries = Vec::with_capacity(110_000);
    let mut sample_chunk_idx: Option<usize> = None;

    let mut stack: Vec<(usize, String)> = vec![(0, String::new())];
    while let Some((di, mut path)) = stack.pop() {
        if d_name[di] != u32::MAX {
            let seg = &strs[d_name[di] as usize];
            if path.is_empty() {
                path = seg.clone();
            } else {
                path.push('/');
                path.push_str(seg);
            }
        }
        let mut fi = d_file[di];
        while fi != u32::MAX {
            let fn_str = &strs[f_name[fi as usize] as usize];
            let full = if path.is_empty() {
                fn_str.clone()
            } else {
                format!("{path}/{fn_str}")
            };
            if let Some(idx) = full.find(VANILLA_FACIAL_MARKER) {
                let rel = &full[idx + VANILLA_FACIAL_MARKER.len()..];
                if let Some(stem) = rel.strip_suffix(".uasset") {
                    let package_path = format!("/Game/Art/Animation/Humanoid/Facial/{stem}");
                    let asset_name = stem
                        .rsplit('/')
                        .next()
                        .unwrap_or(stem)
                        .to_string();
                    let package_id = ue_package_id(&package_path);
                    let chunk_idx = f_user[fi as usize] as usize;
                    if sample_chunk_idx.is_none() && rel.starts_with("Generic/Nord/F/") {
                        sample_chunk_idx = Some(chunk_idx);
                    }
                    let ol_pos = offsets_pos + chunk_idx * 10;
                    let ol = &data[ol_pos..ol_pos + 10];
                    let chunk_off = ((ol[0] as u64) << 32)
                        | ((ol[1] as u64) << 24)
                        | ((ol[2] as u64) << 16)
                        | ((ol[3] as u64) << 8)
                        | (ol[4] as u64);
                    let chunk_len = ((ol[5] as u64) << 32)
                        | ((ol[6] as u64) << 24)
                        | ((ol[7] as u64) << 16)
                        | ((ol[8] as u64) << 8)
                        | (ol[9] as u64);
                    entries.push(VanillaFacialEntry {
                        rel_path: rel.to_string(),
                        package_path,
                        asset_name,
                        package_id,
                        chunk_off,
                        chunk_len,
                    });
                }
            }
            fi = f_next[fi as usize];
        }
        let mut ci = d_child[di];
        while ci != u32::MAX {
            stack.push((ci as usize, path.clone()));
            ci = d_sib[ci as usize];
        }
    }

    let sample_idx = sample_chunk_idx
        .or_else(|| if entries.is_empty() { None } else { Some(0) })
        .ok_or_else(|| "no vanilla facial animation entries found in utoc".to_string())?;

    let mut blocks = Vec::with_capacity(block_count);
    for b in 0..block_count {
        let blk = &data[blocks_pos + b * 12..blocks_pos + b * 12 + 12];
        let offset = (blk[0] as u64)
            | ((blk[1] as u64) << 8)
            | ((blk[2] as u64) << 16)
            | ((blk[3] as u64) << 24)
            | ((blk[4] as u64) << 32);
        let comp_size = (blk[5] as u32) | ((blk[6] as u32) << 8) | ((blk[7] as u32) << 16);
        let uncomp_size = (blk[8] as u32) | ((blk[9] as u32) << 8) | ((blk[10] as u32) << 16);
        let method = blk[11];
        blocks.push(UcasBlockDesc {
            offset,
            comp_size,
            uncomp_size,
            method,
        });
    }
    let ucas_index = VanillaUcasIndex {
        comp_block_size,
        blocks,
    };

    // Extract and decompress the single reference vanilla .uasset from .ucas.
    let ol = &data[offsets_pos + sample_idx * 10..offsets_pos + sample_idx * 10 + 10];
    let chunk_off = ((ol[0] as u64) << 32)
        | ((ol[1] as u64) << 24)
        | ((ol[2] as u64) << 16)
        | ((ol[3] as u64) << 8)
        | (ol[4] as u64);
    let chunk_len = ((ol[5] as u64) << 32)
        | ((ol[6] as u64) << 24)
        | ((ol[7] as u64) << 16)
        | ((ol[8] as u64) << 8)
        | (ol[9] as u64);

    let mut ucas = File::open(ucas_path)
        .map_err(|e| format!("open vanilla ucas {}: {e}", ucas_path.display()))?;
    let sample_uasset = ucas_index.read_chunk(&mut ucas, chunk_off, chunk_len)?;
    Ok(VanillaFacialManifest {
        entries,
        sample_uasset,
        ucas_index,
    })
}

/// UE 5.3 FNV-1a 64-bit hash over a 12-byte `FIoChunkId` (matches `FIoStoreTocResource::HashChunkIdWithSeed`).
pub fn hash_chunk_id_with_seed(seed: i32, chunk_id: &[u8; 12]) -> u64 {
    let mut hash: u64 = if seed != 0 {
        seed as u32 as u64
    } else {
        0xcbf2_9ce4_8422_2325
    };
    for &b in chunk_id {
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3) ^ (b as u64);
    }
    hash
}

/// Makes a 12-byte `FIoChunkId` from a 64-bit ID, chunk index (0), and chunk type.
pub fn make_chunk_id(id: u64, chunk_type: u8) -> [u8; 12] {
    let mut out = [0u8; 12];
    out[0..8].copy_from_slice(&id.to_le_bytes());
    out[11] = chunk_type;
    out
}

#[derive(Clone)]
struct PendingChunk {
    chunk_id: [u8; 12],
    uncomp_offset: u64,
    uncomp_len: u64,
    chunk_hash: [u8; 20],
    is_compressed: bool,
    rel_path: Option<String>,
    package_id: Option<u64>,
}

struct CompBlock {
    offset: u64,
    comp_size: u32,
    uncomp_size: u32,
    method: u8, // 0 = None, 1 = Zlib
}

/// Descriptor for one `.uasset` packed inside a shared multi-chunk compression batch.
pub struct PackedPackageMeta {
    pub rel_path: String,
    pub package_id: u64,
    pub local_offset: u64,
    pub uncomp_len: u64,
    pub chunk_hash: [u8; 20],
}

/// Streams Zen `.uasset` chunks into a UE 5.3 IoStore container (`.utoc` + `.ucas` + `.pak` stub).
pub struct IoStoreWriter {
    base_path: std::path::PathBuf,
    container_name: String,
    container_id: u64,
    mount_point: String,
    imported_package_ids: Vec<u64>,
    ucas: BufWriter<File>,
    ucas_pos: u64,
    uncomp_cursor: u64,
    chunks: Vec<PendingChunk>,
    blocks: Vec<CompBlock>,
    closed: bool,
}

fn with_suffix(base: &Path, suffix: &str) -> std::path::PathBuf {
    let mut os = base.as_os_str().to_os_string();
    os.push(suffix);
    std::path::PathBuf::from(os)
}

impl IoStoreWriter {
    /// Creates `<base_path>.ucas` (and on `close()` writes `<base_path>.utoc` and `<base_path>.pak`).
    pub fn create(
        base_path: &Path,
        container_name: &str,
        mount_point: &str,
        imported_package_ids: Vec<u64>,
    ) -> Result<Self, String> {
        if let Some(parent) = base_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
        }
        let ucas_path = with_suffix(base_path, ".ucas");
        let f = File::create(&ucas_path)
            .map_err(|e| format!("create ucas {}: {e}", ucas_path.display()))?;
        Ok(Self {
            base_path: base_path.to_path_buf(),
            container_name: container_name.to_string(),
            container_id: ue_package_id(container_name),
            mount_point: mount_point.to_string(),
            imported_package_ids,
            ucas: BufWriter::with_capacity(1024 * 1024, f),
            ucas_pos: 0,
            uncomp_cursor: 0,
            chunks: Vec::new(),
            blocks: Vec::new(),
            closed: false,
        })
    }

    /// Packs a chunk into 64 KB blocks. When `compress` is false, stores uncompressed
    /// (`method = 0`) for guaranteed UE 5.3 IoStore compatibility across shipping builds.
    pub fn compress_chunk_blocks(data: &[u8], compress: bool) -> Vec<(Vec<u8>, u32, u8)> {
        let bs = COMP_BLOCK_SIZE as usize;
        let mut out = Vec::with_capacity(data.len().div_ceil(bs));
        for slice in data.chunks(bs) {
            if compress {
                let comp = compress_zlib(slice);
                if comp.len() < slice.len() {
                    out.push((comp, slice.len() as u32, 1u8));
                    continue;
                }
            }
            out.push((slice.to_vec(), slice.len() as u32, 0u8));
        }
        out
    }

    /// Writes a pre-compressed `.uasset` package chunk into `.ucas`.
    pub fn write_package_precompressed(
        &mut self,
        rel_path: String,
        package_id: u64,
        uncomp_len: u64,
        chunk_hash: [u8; 20],
        precomp_blocks: &[(Vec<u8>, u32, u8)],
    ) -> Result<(), String> {
        let uncomp_offset = self.uncomp_cursor;
        let mut is_compressed = false;
        for (bytes, uncomp_size, method) in precomp_blocks {
            if *method != 0 {
                is_compressed = true;
            }
            self.write_block(bytes, *uncomp_size, *method)?;
        }
        // Align virtual uncompressed cursor to next 64 KB block boundary (matches UE5 IoStore).
        let aligned = (uncomp_len.div_ceil(u64::from(COMP_BLOCK_SIZE))) * u64::from(COMP_BLOCK_SIZE);
        self.uncomp_cursor += aligned;

        self.chunks.push(PendingChunk {
            chunk_id: make_chunk_id(package_id, CHUNK_TYPE_EXPORT_BUNDLE_DATA),
            uncomp_offset,
            uncomp_len,
            chunk_hash,
            is_compressed,
            rel_path: Some(rel_path),
            package_id: Some(package_id),
        });
        Ok(())
    }

    /// Writes multiple `.uasset` packages packed contiguously into shared 64 KB Zlib blocks.
    /// UE 5.3's `IoDispatcherFileBackend` resolves each chunk via `Offset / BlockSize` and
    /// `Offset % BlockSize`, so sibling targets sharing identical curve streams deduplicate
    /// naturally inside Zlib's 32 KB LZ77 window.
    pub fn write_package_batch_precompressed(
        &mut self,
        packages: Vec<PackedPackageMeta>,
        total_uncomp_len: u64,
        precomp_blocks: &[(Vec<u8>, u32, u8)],
    ) -> Result<(), String> {
        if packages.is_empty() {
            return Ok(());
        }
        let batch_base = self.uncomp_cursor;
        let mut is_compressed = false;
        for (bytes, uncomp_size, method) in precomp_blocks {
            if *method != 0 {
                is_compressed = true;
            }
            self.write_block(bytes, *uncomp_size, *method)?;
        }
        let aligned =
            (total_uncomp_len.div_ceil(u64::from(COMP_BLOCK_SIZE))) * u64::from(COMP_BLOCK_SIZE);
        self.uncomp_cursor += aligned;

        for pkg in packages {
            self.chunks.push(PendingChunk {
                chunk_id: make_chunk_id(pkg.package_id, CHUNK_TYPE_EXPORT_BUNDLE_DATA),
                uncomp_offset: batch_base + pkg.local_offset,
                uncomp_len: pkg.uncomp_len,
                chunk_hash: pkg.chunk_hash,
                is_compressed,
                rel_path: Some(pkg.rel_path),
                package_id: Some(pkg.package_id),
            });
        }
        Ok(())
    }

    /// Computes UE 5.3's 20-byte `FIoChunkHash` (BLAKE3 truncated to 20 bytes).
    pub fn chunk_hash_20(data: &[u8]) -> [u8; 20] {
        let full = blake3_digest(data);
        let mut out = [0u8; 20];
        out.copy_from_slice(&full[..20]);
        out
    }

    /// Convenience method: packs and writes a `.uasset` package chunk synchronously.
    pub fn write_package(
        &mut self,
        rel_path: String,
        package_id: u64,
        data: &[u8],
    ) -> Result<(), String> {
        let hash = Self::chunk_hash_20(data);
        let blocks = Self::compress_chunk_blocks(data, false);
        self.write_package_precompressed(rel_path, package_id, data.len() as u64, hash, &blocks)
    }

    fn write_block(&mut self, bytes: &[u8], uncomp_size: u32, method: u8) -> Result<(), String> {
        let off = self.ucas_pos;
        self.ucas
            .write_all(bytes)
            .map_err(|e| format!("write ucas block: {e}"))?;
        let comp_size = bytes.len() as u32;
        self.ucas_pos += u64::from(comp_size);
        // UE5 aligns each compressed block in .ucas to 16 bytes (optional when unencrypted, safe).
        let pad = ((16 - (self.ucas_pos & 15)) & 15) as usize;
        if pad > 0 {
            self.ucas
                .write_all(&[0u8; 16][..pad])
                .map_err(|e| format!("write ucas pad: {e}"))?;
            self.ucas_pos += pad as u64;
        }
        self.blocks.push(CompBlock {
            offset: off,
            comp_size,
            uncomp_size,
            method,
        });
        Ok(())
    }

    pub fn package_count(&self) -> usize {
        self.chunks.iter().filter(|c| c.package_id.is_some()).count()
    }

    pub fn ucas_bytes_written(&self) -> u64 {
        self.ucas_pos
    }

    /// Finalizes `.ucas` (appending `FIoContainerHeader` v3), writes `.utoc` v5, and writes the
    /// 339-byte `.pak` stub.
    pub fn close(&mut self) -> Result<(), String> {
        if self.closed {
            return Ok(());
        }
        self.closed = true;

        // 1. Build and write FIoContainerHeader v3 (ChunkType 6) into .ucas.
        // UE 5.3 IoStore expects ChunkType 6 (ContainerHeader) to be uncompressed (method=0, ChunkMeta flag=0).
        let header_bytes = self.build_container_header();
        let header_hash = Self::chunk_hash_20(&header_bytes);
        let header_blocks = Self::compress_chunk_blocks(&header_bytes, false);
        let hdr_uncomp_off = self.uncomp_cursor;
        let mut hdr_compressed = false;
        for (bytes, uncomp_size, method) in &header_blocks {
            if *method != 0 {
                hdr_compressed = true;
            }
            self.write_block(bytes, *uncomp_size, *method)?;
        }
        let aligned = (header_bytes.len() as u64)
            .div_ceil(u64::from(COMP_BLOCK_SIZE))
            * u64::from(COMP_BLOCK_SIZE);
        self.uncomp_cursor += aligned;

        self.chunks.push(PendingChunk {
            chunk_id: make_chunk_id(self.container_id, CHUNK_TYPE_CONTAINER_HEADER),
            uncomp_offset: hdr_uncomp_off,
            uncomp_len: header_bytes.len() as u64,
            chunk_hash: header_hash,
            is_compressed: hdr_compressed,
            rel_path: None,
            package_id: None,
        });

        self.ucas.flush().map_err(|e| format!("flush ucas: {e}"))?;

        // 2. Build UE 5.3 Perfect Hash table (reorders chunks into their hashed slots).
        let (ordered_chunks, seeds, without_ph) = build_perfect_hash(&self.chunks);

        // 3. Build DirectoryIndex referencing the final chunk indices.
        let dir_index = build_directory_index(&self.mount_point, &ordered_chunks);

        // 4. Write .utoc v5.
        let utoc_path = with_suffix(&self.base_path, ".utoc");
        let mut utoc = Vec::with_capacity(
            144 + ordered_chunks.len() * 22
                + seeds.len() * 4
                + without_ph.len() * 4
                + self.blocks.len() * 12
                + 32
                + dir_index.len(),
        );

        let any_compressed = self.blocks.iter().any(|b| b.method != 0);
        let comp_method_count: u32 = if any_compressed { 1 } else { 0 };
        let container_flags: u8 = if any_compressed {
            CONTAINER_FLAG_COMPRESSED | CONTAINER_FLAG_INDEXED
        } else {
            CONTAINER_FLAG_INDEXED
        };

        // FIoStoreTocHeader (144 bytes)
        utoc.extend_from_slice(UTOC_MAGIC);
        utoc.push(UTOC_VERSION_UE53);
        utoc.extend_from_slice(&[0u8; 3]); // reserved0, reserved1
        utoc.extend_from_slice(&UTOC_HEADER_SIZE.to_le_bytes());
        utoc.extend_from_slice(&(ordered_chunks.len() as u32).to_le_bytes());
        utoc.extend_from_slice(&(self.blocks.len() as u32).to_le_bytes());
        utoc.extend_from_slice(&12u32.to_le_bytes()); // TocCompressedBlockEntrySize
        utoc.extend_from_slice(&comp_method_count.to_le_bytes());
        utoc.extend_from_slice(&COMP_METHOD_NAME_LEN.to_le_bytes());
        utoc.extend_from_slice(&COMP_BLOCK_SIZE.to_le_bytes());
        utoc.extend_from_slice(&(dir_index.len() as u32).to_le_bytes());
        utoc.extend_from_slice(&1u32.to_le_bytes()); // PartitionCount
        utoc.extend_from_slice(&self.container_id.to_le_bytes());
        utoc.extend_from_slice(&[0u8; 16]); // EncryptionKeyGuid (unencrypted)
        utoc.push(container_flags);
        utoc.extend_from_slice(&[0u8; 3]);
        utoc.extend_from_slice(&(seeds.len() as u32).to_le_bytes());
        utoc.extend_from_slice(&u64::MAX.to_le_bytes()); // PartitionSize
        utoc.extend_from_slice(&(without_ph.len() as u32).to_le_bytes());
        utoc.resize(UTOC_HEADER_SIZE as usize, 0);

        // ChunkIds (12 bytes each)
        for c in &ordered_chunks {
            utoc.extend_from_slice(&c.chunk_id);
        }
        // ChunkOffsetLengths (10 bytes each: 5B BE offset + 5B BE length)
        for c in &ordered_chunks {
            let off = c.uncomp_offset;
            let len = c.uncomp_len;
            utoc.push(((off >> 32) & 0xFF) as u8);
            utoc.push(((off >> 24) & 0xFF) as u8);
            utoc.push(((off >> 16) & 0xFF) as u8);
            utoc.push(((off >> 8) & 0xFF) as u8);
            utoc.push((off & 0xFF) as u8);
            utoc.push(((len >> 32) & 0xFF) as u8);
            utoc.push(((len >> 24) & 0xFF) as u8);
            utoc.push(((len >> 16) & 0xFF) as u8);
            utoc.push(((len >> 8) & 0xFF) as u8);
            utoc.push((len & 0xFF) as u8);
        }
        // ChunkPerfectHashSeeds
        for s in &seeds {
            utoc.extend_from_slice(&s.to_le_bytes());
        }
        // ChunkIndicesWithoutPerfectHash
        for idx in &without_ph {
            utoc.extend_from_slice(&idx.to_le_bytes());
        }
        // CompressionBlocks (12 bytes each)
        for b in &self.blocks {
            utoc.push((b.offset & 0xFF) as u8);
            utoc.push(((b.offset >> 8) & 0xFF) as u8);
            utoc.push(((b.offset >> 16) & 0xFF) as u8);
            utoc.push(((b.offset >> 24) & 0xFF) as u8);
            utoc.push(((b.offset >> 32) & 0xFF) as u8);
            utoc.push((b.comp_size & 0xFF) as u8);
            utoc.push(((b.comp_size >> 8) & 0xFF) as u8);
            utoc.push(((b.comp_size >> 16) & 0xFF) as u8);
            utoc.push((b.uncomp_size & 0xFF) as u8);
            utoc.push(((b.uncomp_size >> 8) & 0xFF) as u8);
            utoc.push(((b.uncomp_size >> 16) & 0xFF) as u8);
            utoc.push(b.method);
        }
        // CompressionMethods (if compressed: 1 x 32 bytes "Zlib\0...")
        if any_compressed {
            let mut method_name = [0u8; 32];
            method_name[..4].copy_from_slice(b"Zlib");
            utoc.extend_from_slice(&method_name);
        }

        // DirectoryIndex
        utoc.extend_from_slice(&dir_index);

        // ChunkMetas (33 bytes per chunk: 20B hash + 12B zero pad + 1B FIoStoreTocEntryMetaFlags)
        for c in &ordered_chunks {
            utoc.extend_from_slice(&c.chunk_hash);
            utoc.extend_from_slice(&[0u8; 12]);
            utoc.push(if c.is_compressed { 1 } else { 0 });
        }

        fs::write(&utoc_path, &utoc)
            .map_err(|e| format!("write utoc {}: {e}", utoc_path.display()))?;

        // 5. Write matching empty 339-byte UE5 .pak stub (MountPoint "/") so UE5 mounts the IoStore container.
        let pak_path = with_suffix(&self.base_path, ".pak");
        let mut pw = pak::Writer::create(&pak_path, "/")?;
        pw.close()?;

        let _ = &self.container_name;
        Ok(())
    }

    fn build_container_header(&self) -> Vec<u8> {
        let mut pkg_ids: Vec<u64> = self.chunks.iter().filter_map(|c| c.package_id).collect();
        // UE5's FFilePackageStoreBackend uses Algo::BinarySearch on ContainerHeader.PackageIds!
        pkg_ids.sort_unstable();
        let n = pkg_ids.len();
        let mut imp_ids = self.imported_package_ids.clone();
        imp_ids.sort_unstable();
        let n_imp = imp_ids.len();

        let mut out = Vec::with_capacity(64 + n * 24 + n_imp * 8);
        // Signature "nCoI" (0x496F436E), Version 3 (NoExportInfo)
        out.extend_from_slice(&0x496F_436Eu32.to_le_bytes());
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&self.container_id.to_le_bytes());

        // TArray<FPackageId> PackageIds
        out.extend_from_slice(&(n as u32).to_le_bytes());
        for &pid in &pkg_ids {
            out.extend_from_slice(&pid.to_le_bytes());
        }

        // TArray<uint8> StoreEntries:
        // n x FFilePackageStoreEntry (16 bytes each) followed by per-entry ImportedPackages
        // arrays (n x n_imp x 8 bytes), matching UE 5.3's exact serialized layout.
        let entries_bytes = n * 16;
        let per_entry_imp_bytes = n_imp * 8;
        let total_store_bytes = entries_bytes + n * per_entry_imp_bytes;
        out.extend_from_slice(&(total_store_bytes as u32).to_le_bytes());
        for i in 0..n {
            let target_off = entries_bytes + i * per_entry_imp_bytes;
            let rel_off = (target_off - i * 16) as i32;
            out.extend_from_slice(&(n_imp as i32).to_le_bytes()); // ImportedPackages.ArrayNum
            out.extend_from_slice(&rel_off.to_le_bytes()); // ImportedPackages.OffsetToDataFromThis
            out.extend_from_slice(&0i32.to_le_bytes()); // ShaderMapHashes.ArrayNum
            out.extend_from_slice(&0i32.to_le_bytes()); // ShaderMapHashes.OffsetToDataFromThis
        }
        for _ in 0..n {
            for &imp_id in &imp_ids {
                out.extend_from_slice(&imp_id.to_le_bytes());
            }
        }

        // OptionalSegmentPackageIds (0), OptionalSegmentStoreEntries (0),
        // RedirectsNameMap (0), LocalizedPackages (0), PackageRedirects (0)
        for _ in 0..5 {
            out.extend_from_slice(&0u32.to_le_bytes());
        }
        out
    }
}

/// Builds UE 5.3's CHD-style Perfect Hash table over `chunks`, returning
/// `(reordered_chunks, seeds, chunks_without_perfect_hash)`.
fn build_perfect_hash(chunks: &[PendingChunk]) -> (Vec<PendingChunk>, Vec<i32>, Vec<u32>) {
    let n = chunks.len();
    if n == 0 {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let seed_count = (n / 2).max(1);
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); seed_count];
    for (i, c) in chunks.iter().enumerate() {
        let b = (hash_chunk_id_with_seed(0, &c.chunk_id) % (seed_count as u64)) as usize;
        buckets[b].push(i);
    }

    // Sort bucket indices by descending size so large buckets are placed first.
    let mut order: Vec<usize> = (0..seed_count).collect();
    order.sort_by(|&a, &b| buckets[b].len().cmp(&buckets[a].len()));

    let mut seeds = vec![0i32; seed_count];
    let mut slots: Vec<Option<usize>> = vec![None; n];
    let mut overflow: Vec<usize> = Vec::new();
    let mut free_cursor = 0usize;

    for b_idx in order {
        let bucket = &buckets[b_idx];
        if bucket.is_empty() {
            continue;
        }
        if bucket.len() == 1 {
            while free_cursor < n && slots[free_cursor].is_some() {
                free_cursor += 1;
            }
            slots[free_cursor] = Some(bucket[0]);
            seeds[b_idx] = -((free_cursor as i32) + 1);
            free_cursor += 1;
            continue;
        }

        let mut placed = false;
        let mut temp_slots = Vec::with_capacity(bucket.len());
        for seed in 1i32..=100_000 {
            temp_slots.clear();
            let mut ok = true;
            for &ci in bucket {
                let s = (hash_chunk_id_with_seed(seed, &chunks[ci].chunk_id) % (n as u64)) as usize;
                if slots[s].is_some() || temp_slots.contains(&s) {
                    ok = false;
                    break;
                }
                temp_slots.push(s);
            }
            if ok {
                for (&ci, &s) in bucket.iter().zip(temp_slots.iter()) {
                    slots[s] = Some(ci);
                }
                seeds[b_idx] = seed;
                placed = true;
                break;
            }
        }
        if !placed {
            overflow.extend_from_slice(bucket);
        }
    }

    // Place any overflow entries in remaining free slots and record their final slot indices.
    let mut without_ph = Vec::with_capacity(overflow.len());
    for ci in overflow {
        while free_cursor < n && slots[free_cursor].is_some() {
            free_cursor += 1;
        }
        slots[free_cursor] = Some(ci);
        without_ph.push(free_cursor as u32);
        free_cursor += 1;
    }

    let ordered: Vec<PendingChunk> = slots
        .into_iter()
        .map(|s| chunks[s.expect("all slots filled")].clone())
        .collect();

    (ordered, seeds, without_ph)
}

/// Builds a UE 5.3 `FIoDirectoryIndexResource` from the ordered chunk list.
fn build_directory_index(mount_point: &str, chunks: &[PendingChunk]) -> Vec<u8> {
    struct DirNode {
        name_idx: u32,
        first_child: u32,
        next_sibling: u32,
        first_file: u32,
        children: HashMap<String, usize>,
    }
    struct FileNode {
        name_idx: u32,
        next_file: u32,
        user_data: u32,
    }

    let mut strings: Vec<String> = Vec::new();
    let mut str_map: HashMap<String, u32> = HashMap::new();
    let mut intern = |s: &str| -> u32 {
        if let Some(&id) = str_map.get(s) {
            return id;
        }
        let id = strings.len() as u32;
        strings.push(s.to_string());
        str_map.insert(s.to_string(), id);
        id
    };

    let mut dirs = vec![DirNode {
        name_idx: u32::MAX,
        first_child: u32::MAX,
        next_sibling: u32::MAX,
        first_file: u32::MAX,
        children: HashMap::new(),
    }];
    let mut files: Vec<FileNode> = Vec::new();

    for (chunk_idx, chunk) in chunks.iter().enumerate() {
        let Some(ref rel) = chunk.rel_path else {
            continue;
        };
        let parts: Vec<&str> = rel.split('/').collect();
        if parts.is_empty() {
            continue;
        }
        let mut cur_dir = 0usize;
        for &seg in &parts[..parts.len() - 1] {
            if let Some(&child_idx) = dirs[cur_dir].children.get(seg) {
                cur_dir = child_idx;
            } else {
                let name_idx = intern(seg);
                let new_idx = dirs.len();
                let prev_first = dirs[cur_dir].first_child;
                dirs[cur_dir].first_child = new_idx as u32;
                dirs[cur_dir].children.insert(seg.to_string(), new_idx);
                dirs.push(DirNode {
                    name_idx,
                    first_child: u32::MAX,
                    next_sibling: prev_first,
                    first_file: u32::MAX,
                    children: HashMap::new(),
                });
                cur_dir = new_idx;
            }
        }
        let file_name = parts[parts.len() - 1];
        let name_idx = intern(file_name);
        let new_file_idx = files.len() as u32;
        let prev_file = dirs[cur_dir].first_file;
        dirs[cur_dir].first_file = new_file_idx;
        files.push(FileNode {
            name_idx,
            next_file: prev_file,
            user_data: chunk_idx as u32,
        });
    }

    let mut out = Vec::new();
    write_fstring(&mut out, mount_point);
    out.extend_from_slice(&(dirs.len() as i32).to_le_bytes());
    for d in &dirs {
        out.extend_from_slice(&d.name_idx.to_le_bytes());
        out.extend_from_slice(&d.first_child.to_le_bytes());
        out.extend_from_slice(&d.next_sibling.to_le_bytes());
        out.extend_from_slice(&d.first_file.to_le_bytes());
    }
    out.extend_from_slice(&(files.len() as i32).to_le_bytes());
    for f in &files {
        out.extend_from_slice(&f.name_idx.to_le_bytes());
        out.extend_from_slice(&f.next_file.to_le_bytes());
        out.extend_from_slice(&f.user_data.to_le_bytes());
    }
    out.extend_from_slice(&(strings.len() as i32).to_le_bytes());
    for s in &strings {
        write_fstring(&mut out, s);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_perfect_hash_roundtrip() {
        let mut chunks = Vec::new();
        for i in 0..500u64 {
            chunks.push(PendingChunk {
                chunk_id: make_chunk_id(ue_package_id(&format!("/Game/Test/A_{i}")), 1),
                uncomp_offset: i * 65536,
                uncomp_len: 1000,
                chunk_hash: [0u8; 20],
                is_compressed: true,
                rel_path: Some(format!("Dir/A_{i}.uasset")),
                package_id: Some(i),
            });
        }
        let (ordered, seeds, without_ph) = build_perfect_hash(&chunks);
        assert_eq!(ordered.len(), 500);
        let n = ordered.len() as u64;
        let sc = seeds.len() as u64;
        for (idx, c) in ordered.iter().enumerate() {
            let si = (hash_chunk_id_with_seed(0, &c.chunk_id) % sc) as usize;
            let seed = seeds[si];
            if seed == 0 {
                assert!(without_ph.contains(&(idx as u32)));
            } else if seed < 0 {
                assert_eq!((-seed - 1) as usize, idx);
            } else {
                let slot = (hash_chunk_id_with_seed(seed, &c.chunk_id) % n) as usize;
                assert_eq!(slot, idx);
            }
        }
    }

    #[test]
    fn test_iostore_writer_creates_valid_trio() {
        let tmp = std::env::temp_dir().join("voxmeld_iostore_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let base = tmp.join("TestFacial_v0.5.0_P");
        let mut w = IoStoreWriter::create(
            &base,
            "TestFacial_v0.5.0_P",
            FACIAL_MOUNT_POINT,
            vec![0x1111, 0x2222, 0x3333, 0x4444],
        )
        .unwrap();
        let payload = vec![0x42u8; 70_000];
        w.write_package(
            "Generic/Nord/F/A_test_1.uasset".to_string(),
            ue_package_id("/Game/Art/Animation/Humanoid/Facial/Generic/Nord/F/A_test_1"),
            &payload,
        )
        .unwrap();
        w.close().unwrap();

        assert!(with_suffix(&base, ".utoc").is_file());
        assert!(with_suffix(&base, ".ucas").is_file());
        assert!(with_suffix(&base, ".pak").is_file());
        assert_eq!(fs::read(with_suffix(&base, ".utoc")).unwrap()[0..16], *UTOC_MAGIC);
        let _ = fs::remove_dir_all(&tmp);
    }
}
