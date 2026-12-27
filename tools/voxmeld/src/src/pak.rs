use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufWriter, Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::bsa::read_exact_at;
use crate::crypto::sha1_digest;
use crate::kraken;
use crate::zlib::{compress_zlib, decompress_zlib};

pub const MAGIC: u32 = 0x5A6F_12E1;
pub const VERSION_V11: u32 = 11;
pub const FOOTER_SIZE_V11: usize = 16 + 1 + 4 + 4 + 8 + 8 + 20 + 5 * 32; // 221 bytes
pub const ENTRY_HEADER_SIZE: usize = 8 + 8 + 8 + 4 + 20 + 1 + 4; // 53 bytes
const COMPRESSED_ENTRY_HEADER_SIZE_1BLK: usize = 8 + 8 + 8 + 4 + 20 + 4 + 16 + 1 + 4; // 73 bytes
const MAX_SINGLE_BLOCK_SIZE: usize = 65536;

struct WrittenEntry {
    path: String,
    offset: u64,
    uncompressed_size: u64,
    compressed_size: u64,
    compression_method: u32,
}

/// Streams files sequentially into an unencrypted UE PAK V11 archive
/// with automatic content-addressed `(SHA-1, size, method)` offset deduplication
/// and optional per-file single-block Zlib compression.
pub struct Writer {
    bw: BufWriter<File>,
    mount_point: String,
    offset: u64,
    entries: Vec<WrittenEntry>,
    dedup_map: HashMap<([u8; 20], u64, u32), u64>,
    dedup_count: usize,
    dedup_bytes_saved: u64,
    used_zlib: bool,
    zlib_count: usize,
    zlib_bytes_saved: u64,
    closed: bool,
}

impl Writer {
    pub fn create(dst_path: &Path, mount_point: &str) -> Result<Self, String> {
        if let Some(parent) = dst_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
        }
        let f = File::create(dst_path)
            .map_err(|e| format!("create pak {}: {e}", dst_path.display()))?;
        Ok(Self {
            bw: BufWriter::with_capacity(256 * 1024, f),
            mount_point: mount_point.to_string(),
            offset: 0,
            entries: Vec::new(),
            dedup_map: HashMap::new(),
            dedup_count: 0,
            dedup_bytes_saved: 0,
            used_zlib: false,
            zlib_count: 0,
            zlib_bytes_saved: 0,
            closed: false,
        })
    }

    pub fn write_file(&mut self, rel_path: &str, data: &[u8]) -> Result<(), String> {
        let sum = sha1_digest(data);
        self.write_file_prehashed(rel_path, data, sum)
    }

    pub fn write_file_prehashed(
        &mut self,
        rel_path: &str,
        data: &[u8],
        sum: [u8; 20],
    ) -> Result<(), String> {
        if self.closed {
            return Err("pak writer is closed".to_string());
        }
        let norm = rel_path.replace('\\', "/");
        let norm = norm.strip_prefix('/').unwrap_or(&norm).to_string();
        let size = data.len() as u64;

        if let Some(&existing_offset) = self.dedup_map.get(&(sum, size, 0)) {
            self.dedup_count += 1;
            self.dedup_bytes_saved += (ENTRY_HEADER_SIZE as u64) + size;
            self.entries.push(WrittenEntry {
                path: norm,
                offset: existing_offset,
                uncompressed_size: size,
                compressed_size: size,
                compression_method: 0,
            });
            return Ok(());
        }

        let mut hdr = [0u8; ENTRY_HEADER_SIZE];
        hdr[8..16].copy_from_slice(&size.to_le_bytes());
        hdr[16..24].copy_from_slice(&size.to_le_bytes());
        hdr[28..48].copy_from_slice(&sum);

        let entry_start = self.offset;
        self.bw
            .write_all(&hdr)
            .map_err(|e| format!("write entry hdr: {e}"))?;
        self.bw
            .write_all(data)
            .map_err(|e| format!("write entry data: {e}"))?;
        self.offset += (ENTRY_HEADER_SIZE as u64) + size;

        self.dedup_map.insert((sum, size, 0), entry_start);
        self.entries.push(WrittenEntry {
            path: norm,
            offset: entry_start,
            uncompressed_size: size,
            compressed_size: size,
            compression_method: 0,
        });
        Ok(())
    }

    /// Writes a file using single-block Zlib compression if it is `<= 64 KiB`
    /// and strictly smaller than storing it uncompressed (accounting for header
    /// and index overhead); otherwise falls back to uncompressed storage.
    pub fn write_file_zlib(&mut self, rel_path: &str, raw_data: &[u8]) -> Result<(), String> {
        let raw_sha1 = sha1_digest(raw_data);
        if raw_data.len() > MAX_SINGLE_BLOCK_SIZE {
            return self.write_file_prehashed(rel_path, raw_data, raw_sha1);
        }
        let comp = compress_zlib(raw_data);
        let comp_sha1 = sha1_digest(&comp);
        self.write_file_zlib_precompressed(rel_path, raw_data, raw_sha1, &comp, comp_sha1)
    }

    /// Same as `write_file_zlib`, using caller-precomputed Zlib payload and SHA-1 digests
    /// (allowing parallel compression in worker threads).
    pub fn write_file_zlib_precompressed(
        &mut self,
        rel_path: &str,
        raw_data: &[u8],
        raw_sha1: [u8; 20],
        comp_data: &[u8],
        comp_sha1: [u8; 20],
    ) -> Result<(), String> {
        if self.closed {
            return Err("pak writer is closed".to_string());
        }
        // Compressed single-block entry adds +20B inline header +4B encoded entry = +24B overhead.
        if raw_data.len() > MAX_SINGLE_BLOCK_SIZE
            || comp_data.len() + COMPRESSED_ENTRY_HEADER_SIZE_1BLK + 4
                >= raw_data.len() + ENTRY_HEADER_SIZE
        {
            return self.write_file_prehashed(rel_path, raw_data, raw_sha1);
        }

        let norm = rel_path.replace('\\', "/");
        let norm = norm.strip_prefix('/').unwrap_or(&norm).to_string();
        let uncomp_size = raw_data.len() as u64;
        let comp_size = comp_data.len() as u64;

        if let Some(&existing_offset) = self.dedup_map.get(&(comp_sha1, uncomp_size, 1)) {
            self.dedup_count += 1;
            self.dedup_bytes_saved += (COMPRESSED_ENTRY_HEADER_SIZE_1BLK as u64) + comp_size;
            self.entries.push(WrittenEntry {
                path: norm,
                offset: existing_offset,
                uncompressed_size: uncomp_size,
                compressed_size: comp_size,
                compression_method: 1,
            });
            return Ok(());
        }

        let block_start = COMPRESSED_ENTRY_HEADER_SIZE_1BLK as u64;
        let block_end = block_start + comp_size;
        let mut hdr = [0u8; COMPRESSED_ENTRY_HEADER_SIZE_1BLK];
        hdr[8..16].copy_from_slice(&comp_size.to_le_bytes());
        hdr[16..24].copy_from_slice(&uncomp_size.to_le_bytes());
        hdr[24..28].copy_from_slice(&1u32.to_le_bytes()); // method 1 = Zlib
        hdr[28..48].copy_from_slice(&comp_sha1);
        hdr[48..52].copy_from_slice(&1u32.to_le_bytes()); // block_count = 1
        hdr[52..60].copy_from_slice(&block_start.to_le_bytes());
        hdr[60..68].copy_from_slice(&block_end.to_le_bytes());
        hdr[68] = 0; // flags = 0 (unencrypted)
        hdr[69..73].copy_from_slice(&(uncomp_size as u32).to_le_bytes());

        let entry_start = self.offset;
        self.bw
            .write_all(&hdr)
            .map_err(|e| format!("write compressed entry hdr: {e}"))?;
        self.bw
            .write_all(comp_data)
            .map_err(|e| format!("write compressed entry data: {e}"))?;
        self.offset += (COMPRESSED_ENTRY_HEADER_SIZE_1BLK as u64) + comp_size;

        self.used_zlib = true;
        self.zlib_count += 1;
        let raw_total = (ENTRY_HEADER_SIZE as u64) + uncomp_size;
        let comp_total = (COMPRESSED_ENTRY_HEADER_SIZE_1BLK as u64) + comp_size + 4;
        self.zlib_bytes_saved += raw_total.saturating_sub(comp_total);

        self.dedup_map.insert((comp_sha1, uncomp_size, 1), entry_start);
        self.entries.push(WrittenEntry {
            path: norm,
            offset: entry_start,
            uncompressed_size: uncomp_size,
            compressed_size: comp_size,
            compression_method: 1,
        });
        Ok(())
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn dedup_count(&self) -> usize {
        self.dedup_count
    }

    pub fn dedup_bytes_saved(&self) -> u64 {
        self.dedup_bytes_saved
    }

    pub fn zlib_count(&self) -> usize {
        self.zlib_count
    }

    pub fn zlib_bytes_saved(&self) -> u64 {
        self.zlib_bytes_saved
    }

    pub fn close(&mut self) -> Result<(), String> {
        if self.closed {
            return Ok(());
        }
        self.closed = true;

        // Build EncodedEntries buffer.
        let mut encoded_buf = Vec::with_capacity(self.entries.len() * 16);
        let mut encoded_offsets = Vec::with_capacity(self.entries.len());
        for e in &self.entries {
            encoded_offsets.push(encoded_buf.len() as i32);
            let mut flags = 0u32;
            let offset32 = e.offset <= 0xFFFF_FFFF;
            let uncomp32 = e.uncompressed_size <= 0xFFFF_FFFF;
            let comp32 = e.compressed_size <= 0xFFFF_FFFF;
            if offset32 {
                flags |= 1 << 31;
            }
            if uncomp32 {
                flags |= 1 << 30;
            }
            if comp32 {
                flags |= 1 << 29;
            }
            if e.compression_method != 0 {
                flags |= (e.compression_method & 0x3F) << 23;
                flags |= 1 << 6; // block_count = 1; bits 0..5 = 0 => CompressionBlockSize == UncompressedSize
            }
            encoded_buf.extend_from_slice(&flags.to_le_bytes());
            if offset32 {
                encoded_buf.extend_from_slice(&(e.offset as u32).to_le_bytes());
            } else {
                encoded_buf.extend_from_slice(&e.offset.to_le_bytes());
            }
            if uncomp32 {
                encoded_buf.extend_from_slice(&(e.uncompressed_size as u32).to_le_bytes());
            } else {
                encoded_buf.extend_from_slice(&e.uncompressed_size.to_le_bytes());
            }
            if e.compression_method != 0 {
                if comp32 {
                    encoded_buf.extend_from_slice(&(e.compressed_size as u32).to_le_bytes());
                } else {
                    encoded_buf.extend_from_slice(&e.compressed_size.to_le_bytes());
                }
            }
        }

        // Build PathHashIndex.
        let mut phi_bytes = Vec::with_capacity(8 + self.entries.len() * 12);
        phi_bytes.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());
        for (i, e) in self.entries.iter().enumerate() {
            phi_bytes.extend_from_slice(&path_hash_v11(&e.path, 0).to_le_bytes());
            phi_bytes.extend_from_slice(&encoded_offsets[i].to_le_bytes());
        }
        phi_bytes.extend_from_slice(&0u32.to_le_bytes());
        let phi_hash = sha1_digest(&phi_bytes);

        // Build FullDirectoryIndex.
        let mut dirs: HashMap<String, Vec<(&str, i32)>> = HashMap::new();
        dirs.insert("/".to_string(), Vec::new());
        for (i, e) in self.entries.iter().enumerate() {
            let (dir_key, name) = match e.path.rfind('/') {
                Some(slash) => {
                    let d = &e.path[..slash];
                    let name = &e.path[slash + 1..];
                    let mut acc = String::new();
                    for part in d.split('/') {
                        acc.push_str(part);
                        acc.push('/');
                        dirs.entry(acc.clone()).or_default();
                    }
                    (format!("{d}/"), name)
                }
                None => ("/".to_string(), e.path.as_str()),
            };
            dirs.entry(dir_key).or_default().push((name, encoded_offsets[i]));
        }

        let mut dir_keys: Vec<String> = dirs.keys().cloned().collect();
        dir_keys.sort();

        let mut fdi_bytes = Vec::new();
        fdi_bytes.extend_from_slice(&(dir_keys.len() as u32).to_le_bytes());
        for k in &dir_keys {
            write_fstring(&mut fdi_bytes, k);
            let mut files = dirs.remove(k).unwrap_or_default();
            files.sort_by(|a, b| a.0.cmp(b.0));
            fdi_bytes.extend_from_slice(&(files.len() as u32).to_le_bytes());
            for (name, enc_off) in files {
                write_fstring(&mut fdi_bytes, name);
                fdi_bytes.extend_from_slice(&enc_off.to_le_bytes());
            }
        }
        let fdi_hash = sha1_digest(&fdi_bytes);

        // Build Primary Index.
        let index_offset = self.offset;
        let build_primary_index = |phi_off: u64, fdi_off: u64| -> Vec<u8> {
            let mut buf = Vec::new();
            write_fstring(&mut buf, &self.mount_point);
            buf.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());
            buf.extend_from_slice(&0u64.to_le_bytes()); // PathHashSeed

            buf.extend_from_slice(&1u32.to_le_bytes()); // HasPathHashIndex
            buf.extend_from_slice(&phi_off.to_le_bytes());
            buf.extend_from_slice(&(phi_bytes.len() as u64).to_le_bytes());
            buf.extend_from_slice(&phi_hash);

            buf.extend_from_slice(&1u32.to_le_bytes()); // HasFullDirectoryIndex
            buf.extend_from_slice(&fdi_off.to_le_bytes());
            buf.extend_from_slice(&(fdi_bytes.len() as u64).to_le_bytes());
            buf.extend_from_slice(&fdi_hash);

            buf.extend_from_slice(&(encoded_buf.len() as u32).to_le_bytes());
            buf.extend_from_slice(&encoded_buf);
            buf.extend_from_slice(&0u32.to_le_bytes()); // unused legacy count
            buf
        };

        let probe = build_primary_index(0, 0);
        let phi_offset = index_offset + (probe.len() as u64);
        let fdi_offset = phi_offset + (phi_bytes.len() as u64);
        let primary_index = build_primary_index(phi_offset, fdi_offset);
        let index_hash = sha1_digest(&primary_index);

        self.bw
            .write_all(&primary_index)
            .map_err(|e| format!("write primary index: {e}"))?;
        self.bw
            .write_all(&phi_bytes)
            .map_err(|e| format!("write phi: {e}"))?;
        self.bw
            .write_all(&fdi_bytes)
            .map_err(|e| format!("write fdi: {e}"))?;

        let mut footer = [0u8; FOOTER_SIZE_V11];
        footer[17..21].copy_from_slice(&MAGIC.to_le_bytes());
        footer[21..25].copy_from_slice(&VERSION_V11.to_le_bytes());
        footer[25..33].copy_from_slice(&index_offset.to_le_bytes());
        footer[33..41].copy_from_slice(&(primary_index.len() as u64).to_le_bytes());
        footer[41..61].copy_from_slice(&index_hash);
        if self.used_zlib {
            footer[61..65].copy_from_slice(b"Zlib");
        }

        self.bw
            .write_all(&footer)
            .map_err(|e| format!("write footer: {e}"))?;
        self.bw.flush().map_err(|e| format!("flush pak: {e}"))?;
        Ok(())
    }
}

fn write_fstring(buf: &mut Vec<u8>, s: &str) {
    if s.is_empty() {
        buf.extend_from_slice(&0u32.to_le_bytes());
        return;
    }
    buf.extend_from_slice(&((s.len() + 1) as u32).to_le_bytes());
    buf.extend_from_slice(s.as_bytes());
    buf.push(0);
}

fn read_fstring(r: &mut Cursor<&[u8]>) -> io::Result<String> {
    let mut len_buf = [0u8; 4];
    r.read_exact(&mut len_buf)?;
    let raw_len = i32::from_le_bytes(len_buf);
    if raw_len == 0 {
        return Ok(String::new());
    }
    if raw_len < 0 {
        let n = (-raw_len) as usize;
        let mut buf = vec![0u8; n * 2];
        r.read_exact(&mut buf)?;
        let mut out = String::with_capacity(n);
        for i in 0..n.saturating_sub(1) {
            out.push(buf[i * 2] as char);
        }
        return Ok(out);
    }
    let mut buf = vec![0u8; raw_len as usize];
    r.read_exact(&mut buf)?;
    while buf.last() == Some(&0) {
        buf.pop();
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Computes the UE4.26+ FNV-1 64-bit hash over UTF-16LE lowercased path bytes.
pub fn path_hash_v11(p: &str, seed: u64) -> u64 {
    let lower = p.replace('\\', "/").to_lowercase();
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0100_0000_01b3;
    let mut h = FNV_OFFSET.wrapping_add(seed);
    for b in lower.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(FNV_PRIME);
        h ^= 0;
        h = h.wrapping_mul(FNV_PRIME);
    }
    h
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub path: String,
    pub offset: u64,
    pub uncompressed_size: u64,
    pub compressed_size: u64,
    pub compression_method: u32,
    pub encrypted: bool,
    pub block_count: u32,
    pub compression_blk_size: u32,
}

pub struct Reader {
    pub path: PathBuf,
    pub mount_point: String,
    pub compression_methods: Vec<String>,
    pub entries: HashMap<String, Entry>,
    file: File,
}

impl Reader {
    pub fn open(pak_path: &Path) -> Result<Self, String> {
        let f = File::open(pak_path).map_err(|e| format!("open pak {}: {e}", pak_path.display()))?;
        let file_len = f
            .metadata()
            .map_err(|e| format!("stat pak: {e}"))?
            .len();
        if (file_len as usize) < FOOTER_SIZE_V11 {
            return Err(format!("pak {} too small ({file_len} bytes)", pak_path.display()));
        }

        let mut footer = [0u8; FOOTER_SIZE_V11];
        read_exact_at(&f, &mut footer, file_len - (FOOTER_SIZE_V11 as u64))
            .map_err(|e| format!("read footer: {e}"))?;
        if footer[16] != 0 {
            return Err("encrypted PAK index is not supported".to_string());
        }
        let magic = u32::from_le_bytes(footer[17..21].try_into().unwrap());
        let version = u32::from_le_bytes(footer[21..25].try_into().unwrap());
        if magic != MAGIC {
            return Err(format!("invalid PAK magic 0x{magic:08X}"));
        }
        if version != VERSION_V11 {
            return Err(format!("unsupported PAK version {version} (expected {VERSION_V11})"));
        }

        let index_off = u64::from_le_bytes(footer[25..33].try_into().unwrap());
        let index_size = u64::from_le_bytes(footer[33..41].try_into().unwrap());

        let mut methods = Vec::with_capacity(5);
        for i in 0..5 {
            let raw = &footer[61 + i * 32..61 + (i + 1) * 32];
            let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
            if end > 0 {
                methods.push(String::from_utf8_lossy(&raw[..end]).into_owned());
            }
        }

        let mut primary_buf = vec![0u8; index_size as usize];
        read_exact_at(&f, &mut primary_buf, index_off)
            .map_err(|e| format!("read primary index: {e}"))?;
        let mut pr = Cursor::new(primary_buf.as_slice());

        let mount_point = read_fstring(&mut pr).map_err(|e| format!("read mount point: {e}"))?;
        let num_entries = read_u32_cursor(&mut pr)?;
        let _path_hash_seed = read_u64_cursor(&mut pr)?;

        let has_phi = read_u32_cursor(&mut pr)?;
        if has_phi != 0 {
            pr.seek(SeekFrom::Current(8 + 8 + 20))
                .map_err(|e| format!("skip phi: {e}"))?;
        }

        let has_fdi = read_u32_cursor(&mut pr)?;
        if has_fdi == 0 {
            return Err("PAK V11 missing FullDirectoryIndex".to_string());
        }
        let fdi_off = read_u64_cursor(&mut pr)?;
        let fdi_size = read_u64_cursor(&mut pr)?;
        pr.seek(SeekFrom::Current(20))
            .map_err(|e| format!("skip fdi hash: {e}"))?;

        let encoded_size = read_u32_cursor(&mut pr)?;
        let mut encoded_bytes = vec![0u8; encoded_size as usize];
        pr.read_exact(&mut encoded_bytes)
            .map_err(|e| format!("read encoded entries: {e}"))?;

        let mut fdi_buf = vec![0u8; fdi_size as usize];
        read_exact_at(&f, &mut fdi_buf, fdi_off)
            .map_err(|e| format!("read full directory index: {e}"))?;
        let mut fr = Cursor::new(fdi_buf.as_slice());

        let dir_count = read_u32_cursor(&mut fr)?;
        let mut entries = HashMap::with_capacity(num_entries as usize);
        for _ in 0..dir_count {
            let dir_name = read_fstring(&mut fr).map_err(|e| format!("read dir name: {e}"))?;
            let file_count = read_u32_cursor(&mut fr)?;
            let dir_prefix = dir_name.replace('\\', "/");
            let dir_prefix = dir_prefix.strip_prefix('/').unwrap_or(&dir_prefix);

            for _ in 0..file_count {
                let file_name =
                    read_fstring(&mut fr).map_err(|e| format!("read file name: {e}"))?;
                let enc_off = read_i32_cursor(&mut fr)?;
                if enc_off < 0 || (enc_off as usize) >= encoded_bytes.len() {
                    return Err(format!(
                        "invalid encoded offset {enc_off} for {dir_prefix}{file_name}"
                    ));
                }
                let mut entry = decode_entry(&encoded_bytes[enc_off as usize..])
                    .map_err(|e| format!("decode entry {dir_prefix}{file_name}: {e}"))?;
                let full = format!("{dir_prefix}{file_name}");
                let key = full.to_lowercase();
                entry.path = full;
                entries.insert(key, entry);
            }
        }

        Ok(Self {
            path: pak_path.to_path_buf(),
            mount_point,
            compression_methods: methods,
            entries,
            file: f,
        })
    }

    pub fn read_entry(&self, e: &Entry) -> Result<Vec<u8>, String> {
        if e.encrypted {
            return Err(format!("entry {} is encrypted", e.path));
        }
        let mut base_hdr = [0u8; 53];
        read_exact_at(&self.file, &mut base_hdr, e.offset)
            .map_err(|err| format!("read entry header {}: {err}", e.path))?;
        let method = u32::from_le_bytes(base_hdr[24..28].try_into().unwrap());
        if method == 0 {
            let mut out = vec![0u8; e.uncompressed_size as usize];
            read_exact_at(&self.file, &mut out, e.offset + 53)
                .map_err(|err| format!("read uncompressed entry {}: {err}", e.path))?;
            return Ok(out);
        }

        let idx = (method as usize).wrapping_sub(1);
        let method_name = self
            .compression_methods
            .get(idx)
            .map(String::as_str)
            .unwrap_or("");
        let is_zlib = method_name.eq_ignore_ascii_case("Zlib");
        let is_oodle = method_name.eq_ignore_ascii_case("Oodle");
        if !is_zlib && !is_oodle {
            return Err(format!(
                "unsupported compression method {method} ({method_name:?}) for {}",
                e.path
            ));
        }

        let block_count = u32::from_le_bytes(base_hdr[48..52].try_into().unwrap());
        let mut blocks_buf = vec![0u8; (block_count as usize) * 16];
        read_exact_at(&self.file, &mut blocks_buf, e.offset + 52)
            .map_err(|err| format!("read block table {}: {err}", e.path))?;

        let mut bs_buf = [0u8; 4];
        let block_size = if read_exact_at(
            &self.file,
            &mut bs_buf,
            e.offset + 52 + u64::from(block_count) * 16 + 1,
        )
        .is_ok()
        {
            u32::from_le_bytes(bs_buf)
        } else {
            0
        };

        let mut out = Vec::with_capacity(e.uncompressed_size as usize);
        let mut remaining = e.uncompressed_size;
        for i in 0..block_count as usize {
            let start = u64::from_le_bytes(blocks_buf[i * 16..i * 16 + 8].try_into().unwrap());
            let end = u64::from_le_bytes(blocks_buf[i * 16 + 8..i * 16 + 16].try_into().unwrap());
            let mut comp = vec![0u8; (end - start) as usize];
            read_exact_at(&self.file, &mut comp, e.offset + start)
                .map_err(|err| format!("read compressed block {i} of {}: {err}", e.path))?;

            if is_oodle {
                let want = if block_size > 0 && u64::from(block_size) < remaining {
                    u64::from(block_size)
                } else {
                    remaining
                };
                let chunk = kraken::decompress(&comp, want as usize)
                    .map_err(|err| format!("kraken decompress {} block {i}: {err}", e.path))?;
                remaining -= chunk.len() as u64;
                out.extend_from_slice(&chunk);
            } else {
                let chunk = decompress_zlib(&comp)
                    .map_err(|err| format!("zlib decompress {} block {i}: {err}", e.path))?;
                remaining -= chunk.len() as u64;
                out.extend_from_slice(&chunk);
            }
        }
        Ok(out)
    }
}

fn decode_entry(b: &[u8]) -> Result<Entry, String> {
    let mut r = Cursor::new(b);
    let flags = read_u32_cursor(&mut r)?;
    let compression_method = (flags >> 23) & 0x3F;
    let encrypted = ((flags >> 22) & 1) != 0;
    let block_count = (flags >> 6) & 0xFFFF;

    let offset = if (flags & (1 << 31)) != 0 {
        u64::from(read_u32_cursor(&mut r)?)
    } else {
        read_u64_cursor(&mut r)?
    };
    let uncompressed_size = if (flags & (1 << 30)) != 0 {
        u64::from(read_u32_cursor(&mut r)?)
    } else {
        read_u64_cursor(&mut r)?
    };
    let compressed_size = if compression_method != 0 {
        if (flags & (1 << 29)) != 0 {
            u64::from(read_u32_cursor(&mut r)?)
        } else {
            read_u64_cursor(&mut r)?
        }
    } else {
        uncompressed_size
    };

    Ok(Entry {
        path: String::new(),
        offset,
        uncompressed_size,
        compressed_size,
        compression_method,
        encrypted,
        block_count,
        compression_blk_size: 0,
    })
}

fn read_u32_cursor(r: &mut Cursor<&[u8]>) -> Result<u32, String> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b).map_err(|e| e.to_string())?;
    Ok(u32::from_le_bytes(b))
}

fn read_i32_cursor(r: &mut Cursor<&[u8]>) -> Result<i32, String> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b).map_err(|e| e.to_string())?;
    Ok(i32::from_le_bytes(b))
}

fn read_u64_cursor(r: &mut Cursor<&[u8]>) -> Result<u64, String> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b).map_err(|e| e.to_string())?;
    Ok(u64::from_le_bytes(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_path_hash_v11_matches_repak() {
        const WANT: u64 = 0x6768_D371_BC79_657E;
        assert_eq!(path_hash_v11("Content/WwiseAudio/Event/a.bnk", 0), WANT);
    }

    #[test]
    fn test_stream_write_and_read_round_trip() {
        let tmp = crate::testutil::TempDir::new();
        let pak_path = tmp.path().join("test.pak");

        let files: [(&str, &[u8]); 3] = [
            (
                "Content/WwiseAudio/Event/English(US)/Play_argonian_m_hello_0001_1.bnk",
                b"BNK-DATA-12345",
            ),
            (
                "Content/WwiseAudio/Media/English(US)/998877.wem",
                b"RIFF-WEM-DATA-67890",
            ),
            (
                "Content/WwiseAudio/Event/scripted_intro_play.bnk",
                b"VIDEO-BNK",
            ),
        ];

        let mut w = Writer::create(&pak_path, "../../../OblivionRemastered").unwrap();
        for (k, v) in files {
            w.write_file(k, v).unwrap();
        }
        w.close().unwrap();

        let r = Reader::open(&pak_path).unwrap();
        assert_eq!(r.mount_point, "../../../OblivionRemastered");
        assert_eq!(r.entries.len(), files.len());
        for (k, want) in files {
            let e = r.entries.get(&k.to_lowercase()).unwrap();
            let got = r.read_entry(e).unwrap();
            assert_eq!(got, want);
        }
    }

    #[test]
    fn test_content_deduplication_shares_offset() {
        let tmp = crate::testutil::TempDir::new();
        let pak_path = tmp.path().join("dedup.pak");

        let shared = b"RIFF-SHARED-WEM-PAYLOAD-0123456789ABCDEF";
        let unique = b"RIFF-UNIQUE-WEM-PAYLOAD";

        let mut w = Writer::create(&pak_path, "../../../OblivionRemastered").unwrap();
        w.write_file("Content/WwiseAudio/Media/English(US)/1001.wem", shared)
            .unwrap();
        w.write_file("Content/WwiseAudio/Media/English(US)/1002.wem", unique)
            .unwrap();
        w.write_file("Content/WwiseAudio/Media/English(US)/1003.wem", shared)
            .unwrap();
        assert_eq!(w.entry_count(), 3);
        assert_eq!(w.dedup_count(), 1);
        assert_eq!(
            w.dedup_bytes_saved(),
            (ENTRY_HEADER_SIZE + shared.len()) as u64
        );
        w.close().unwrap();

        let r = Reader::open(&pak_path).unwrap();
        assert_eq!(r.entries.len(), 3);
        let e1 = r
            .entries
            .get("content/wwiseaudio/media/english(us)/1001.wem")
            .unwrap();
        let e2 = r
            .entries
            .get("content/wwiseaudio/media/english(us)/1002.wem")
            .unwrap();
        let e3 = r
            .entries
            .get("content/wwiseaudio/media/english(us)/1003.wem")
            .unwrap();
        assert_eq!(e1.offset, e3.offset);
        assert_ne!(e1.offset, e2.offset);
        assert_eq!(r.read_entry(e1).unwrap(), shared);
        assert_eq!(r.read_entry(e2).unwrap(), unique);
        assert_eq!(r.read_entry(e3).unwrap(), shared);
    }

    #[test]
    fn test_zlib_compressed_entry_round_trip() {
        let tmp = crate::testutil::TempDir::new();
        let pak_path = tmp.path().join("zlib.pak");

        let compressible = b"BKHD\x1c\x00\x00\x00".repeat(80);
        let tiny = b"SHORT";

        let mut w = Writer::create(&pak_path, "../../../OblivionRemastered").unwrap();
        w.write_file_zlib("Content/WwiseAudio/Event/English(US)/a.bnk", &compressible)
            .unwrap();
        w.write_file_zlib("Content/WwiseAudio/Event/English(US)/b.bnk", &compressible)
            .unwrap();
        w.write_file_zlib("Content/WwiseAudio/Event/English(US)/tiny.bnk", tiny)
            .unwrap();
        assert_eq!(w.zlib_count(), 1);
        assert_eq!(w.dedup_count(), 1);
        assert!(w.zlib_bytes_saved() > 0);
        w.close().unwrap();

        let r = Reader::open(&pak_path).unwrap();
        assert_eq!(r.compression_methods, vec!["Zlib".to_string()]);
        let ea = r
            .entries
            .get("content/wwiseaudio/event/english(us)/a.bnk")
            .unwrap();
        let eb = r
            .entries
            .get("content/wwiseaudio/event/english(us)/b.bnk")
            .unwrap();
        let et = r
            .entries
            .get("content/wwiseaudio/event/english(us)/tiny.bnk")
            .unwrap();
        assert_eq!(ea.compression_method, 1);
        assert_eq!(eb.compression_method, 1);
        assert_eq!(ea.offset, eb.offset);
        assert_eq!(et.compression_method, 0);
        assert_eq!(r.read_entry(ea).unwrap(), compressible);
        assert_eq!(r.read_entry(eb).unwrap(), compressible);
        assert_eq!(r.read_entry(et).unwrap(), tiny);
    }
}
