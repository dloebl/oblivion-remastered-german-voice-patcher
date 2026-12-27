pub mod hash;

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::crypto::{blake3_digest, hex_lower, sha256_digest};
use crate::zlib::{compress_zlib, decompress_zlib};

pub use hash::{hash_file, hash_folder};

pub const MAGIC: &[u8; 4] = b"BSA\x00";
pub const VERSION_TES4: u32 = 103;
pub const VERSION_FO3: u32 = 104;
pub const HEADER_SIZE: u32 = 36;

pub const FLAG_INCLUDE_DIR_NAMES: u32 = 0x0001;
pub const FLAG_INCLUDE_FILE_NAMES: u32 = 0x0002;
pub const FLAG_COMPRESSED: u32 = 0x0004;
pub const FLAG_RETAIN_STRINGS_STARTUP: u32 = 0x0080;
pub const FLAG_EMBED_FILE_NAMES: u32 = 0x0100;

pub const SIZE_TOGGLE_COMPRESS: u32 = 0x4000_0000;
pub const SIZE_MASK: u32 = 0x3FFF_FFFF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub version: u32,
    pub offset: u32,
    pub archive_flags: u32,
    pub folder_count: u32,
    pub file_count: u32,
    pub total_folder_name_length: u32,
    pub total_file_name_length: u32,
    pub file_flags: u32,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub folder: String,
    pub name: String,
    pub raw_name: Vec<u8>,
    pub path: String,
    pub folder_hash: u64,
    pub file_hash: u64,
    pub offset: u32,
    pub raw_size: u32,
}

impl Entry {
    pub fn data_size(&self) -> u32 {
        self.raw_size & SIZE_MASK
    }

    pub fn is_compressed(&self, archive_flags: u32) -> bool {
        let arch_comp = (archive_flags & FLAG_COMPRESSED) != 0;
        let toggled = (self.raw_size & SIZE_TOGGLE_COMPRESS) != 0;
        arch_comp != toggled
    }
}

#[derive(Debug, Clone)]
pub struct Folder {
    pub name: String,
    pub raw_name: Vec<u8>,
    pub hash: u64,
    pub entries: Vec<Entry>,
}

pub struct Reader {
    pub path: PathBuf,
    pub header: Header,
    pub folders: Vec<Folder>,
    pub by_path: HashMap<String, Entry>,
    file: File,
}

#[derive(Debug, Clone, Default)]
pub struct PatchStats {
    pub total_files: usize,
    pub replaced_files: usize,
    pub copied_raw_files: usize,
    pub dedup_files: usize,
    pub bytes_saved: u64,
    pub bytes_written: u64,
}

pub fn read_exact_at(file: &File, mut buf: &mut [u8], mut offset: u64) -> io::Result<()> {
    while !buf.is_empty() {
        let n = platform_read_at(file, buf, offset)?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "unexpected EOF in read_exact_at",
            ));
        }
        buf = &mut buf[n..];
        offset += n as u64;
    }
    Ok(())
}

#[cfg(windows)]
fn platform_read_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
    use std::os::windows::fs::FileExt;
    file.seek_read(buf, offset)
}

#[cfg(unix)]
fn platform_read_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
    use std::os::unix::fs::FileExt;
    file.read_at(buf, offset)
}

impl Reader {
    pub fn open(path: &Path) -> Result<Self, String> {
        let f = File::open(path).map_err(|e| format!("open BSA {}: {e}", path.display()))?;
        parse_index_into_reader(f, path)
    }

    pub fn read_raw_entry(&self, e: &Entry) -> Result<Vec<u8>, String> {
        let mut buf = vec![0u8; e.data_size() as usize];
        read_exact_at(&self.file, &mut buf, u64::from(e.offset))
            .map_err(|err| format!("read raw entry {}: {err}", e.path))?;
        Ok(buf)
    }

    pub fn read_entry(&self, e: &Entry) -> Result<Vec<u8>, String> {
        let raw = self.read_raw_entry(e)?;
        decode_entry_data_versioned(&raw, self.header.version, self.header.archive_flags, e.raw_size)
    }

    pub fn paths(&self) -> Vec<String> {
        let mut out = Vec::with_capacity(self.by_path.len());
        for fld in &self.folders {
            for e in &fld.entries {
                out.push(e.path.clone());
            }
        }
        out
    }

    pub fn hash_manifest(&self) -> Result<HashMap<String, String>, String> {
        let mut manifest = HashMap::with_capacity(self.by_path.len());
        for fld in &self.folders {
            for e in &fld.entries {
                let data = self
                    .read_entry(e)
                    .map_err(|err| format!("hash {}: {err}", e.path))?;
                let sum = sha256_digest(&data);
                manifest.insert(e.path.clone(), hex_lower(&sum));
            }
        }
        Ok(manifest)
    }
}

fn parse_index_into_reader(mut f: File, path: &Path) -> Result<Reader, String> {
    let mut hdr_buf = [0u8; HEADER_SIZE as usize];
    f.read_exact(&mut hdr_buf)
        .map_err(|e| format!("read BSA header {}: {e}", path.display()))?;
    if &hdr_buf[0..4] != MAGIC {
        return Err(format!("invalid BSA magic in {}", path.display()));
    }
    let hdr = Header {
        version: u32::from_le_bytes(hdr_buf[4..8].try_into().unwrap()),
        offset: u32::from_le_bytes(hdr_buf[8..12].try_into().unwrap()),
        archive_flags: u32::from_le_bytes(hdr_buf[12..16].try_into().unwrap()),
        folder_count: u32::from_le_bytes(hdr_buf[16..20].try_into().unwrap()),
        file_count: u32::from_le_bytes(hdr_buf[20..24].try_into().unwrap()),
        total_folder_name_length: u32::from_le_bytes(hdr_buf[24..28].try_into().unwrap()),
        total_file_name_length: u32::from_le_bytes(hdr_buf[28..32].try_into().unwrap()),
        file_flags: u32::from_le_bytes(hdr_buf[32..36].try_into().unwrap()),
    };
    if hdr.version != VERSION_TES4 && hdr.version != VERSION_FO3 {
        return Err(format!(
            "unsupported BSA version {} in {} (expected TES4={VERSION_TES4} or FO3/FNV={VERSION_FO3})",
            hdr.version,
            path.display()
        ));
    }

    struct RawFolderRec {
        hash: u64,
        count: u32,
        offset: u32,
    }
    struct RawFileRec {
        hash: u64,
        raw_size: u32,
        offset: u32,
    }

    f.seek(SeekFrom::Start(u64::from(hdr.offset)))
        .map_err(|e| format!("seek folder records: {e}"))?;
    let mut folder_recs = Vec::with_capacity(hdr.folder_count as usize);
    let mut rec_buf = [0u8; 16];
    for i in 0..hdr.folder_count {
        f.read_exact(&mut rec_buf)
            .map_err(|e| format!("read folder record {i}: {e}"))?;
        folder_recs.push(RawFolderRec {
            hash: u64::from_le_bytes(rec_buf[0..8].try_into().unwrap()),
            count: u32::from_le_bytes(rec_buf[8..12].try_into().unwrap()),
            offset: u32::from_le_bytes(rec_buf[12..16].try_into().unwrap()),
        });
    }

    let include_dir_names = (hdr.archive_flags & FLAG_INCLUDE_DIR_NAMES) != 0;
    let mut folders = Vec::with_capacity(hdr.folder_count as usize);
    let mut raw_files = Vec::with_capacity(hdr.folder_count as usize);

    for (i, frec) in folder_recs.iter().enumerate() {
        let target_off = i64::from(frec.offset) - i64::from(hdr.total_file_name_length);
        if target_off < 0 {
            return Err(format!(
                "invalid folder record offset {} in {}",
                frec.offset,
                path.display()
            ));
        }
        f.seek(SeekFrom::Start(target_off as u64))
            .map_err(|e| format!("seek folder {i} block: {e}"))?;

        let (folder_name, raw_folder_name) = if include_dir_names {
            let mut len_byte = [0u8; 1];
            f.read_exact(&mut len_byte)
                .map_err(|e| format!("read folder {i} name length: {e}"))?;
            let mut name_buf = vec![0u8; usize::from(len_byte[0])];
            f.read_exact(&mut name_buf)
                .map_err(|e| format!("read folder {i} name: {e}"))?;
            let trimmed = trim_trailing_nulls(&name_buf).to_vec();
            let decoded = decode_bsa_name(&name_buf);
            (decoded, trimmed)
        } else {
            (String::new(), Vec::new())
        };

        folders.push(Folder {
            name: folder_name,
            raw_name: raw_folder_name,
            hash: frec.hash,
            entries: Vec::with_capacity(frec.count as usize),
        });

        let mut files = Vec::with_capacity(frec.count as usize);
        for j in 0..frec.count {
            f.read_exact(&mut rec_buf)
                .map_err(|e| format!("read file record {i}/{j}: {e}"))?;
            files.push(RawFileRec {
                hash: u64::from_le_bytes(rec_buf[0..8].try_into().unwrap()),
                raw_size: u32::from_le_bytes(rec_buf[8..12].try_into().unwrap()),
                offset: u32::from_le_bytes(rec_buf[12..16].try_into().unwrap()),
            });
        }
        raw_files.push(files);
    }

    let mut file_names: Vec<(String, Vec<u8>)> = Vec::new();
    if (hdr.archive_flags & FLAG_INCLUDE_FILE_NAMES) != 0 {
        let mut name_block = vec![0u8; hdr.total_file_name_length as usize];
        f.read_exact(&mut name_block)
            .map_err(|e| format!("read filename block: {e}"))?;
        file_names = split_null_strings(&name_block, hdr.file_count as usize);
    }

    let mut by_path = HashMap::with_capacity(hdr.file_count as usize);
    let mut name_idx = 0usize;
    for (i, fld) in folders.iter_mut().enumerate() {
        let f_folder = fld.name.clone();
        let norm_folder = f_folder.replace('\\', "/").to_lowercase();
        for rf in &raw_files[i] {
            let (fname, raw_fname) = if name_idx < file_names.len() {
                let pair = file_names[name_idx].clone();
                name_idx += 1;
                pair
            } else {
                (String::new(), Vec::new())
            };
            let full_path = if norm_folder.is_empty() {
                fname.to_lowercase()
            } else {
                format!("{norm_folder}/{}", fname.to_lowercase())
            };
            let entry = Entry {
                folder: f_folder.clone(),
                name: fname,
                raw_name: raw_fname,
                path: full_path.clone(),
                folder_hash: fld.hash,
                file_hash: rf.hash,
                offset: rf.offset,
                raw_size: rf.raw_size,
            };
            by_path.insert(full_path, entry.clone());
            fld.entries.push(entry);
        }
    }

    Ok(Reader {
        path: path.to_path_buf(),
        header: hdr,
        folders,
        by_path,
        file: f,
    })
}

fn trim_trailing_nulls(mut raw: &[u8]) -> &[u8] {
    while raw.last() == Some(&0) {
        raw = &raw[..raw.len() - 1];
    }
    raw
}

/// Decodes a null-terminated TES4 BSA name (UTF-8 or Windows-1252/ISO-8859-1 fallback).
pub fn decode_bsa_name(raw: &[u8]) -> String {
    let trimmed = trim_trailing_nulls(raw);
    if let Ok(s) = std::str::from_utf8(trimmed) {
        return s.to_string();
    }
    let mut out = String::with_capacity(trimmed.len() + 8);
    for &b in trimmed {
        out.push(char::from(b));
    }
    out
}

fn split_null_strings(block: &[u8], expected: usize) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::with_capacity(expected);
    let mut start = 0usize;
    for (i, &b) in block.iter().enumerate() {
        if b == 0 {
            let slice = &block[start..i];
            out.push((decode_bsa_name(slice), slice.to_vec()));
            start = i + 1;
            if expected > 0 && out.len() == expected {
                break;
            }
        }
    }
    out
}

/// Splits a BSA v104 embedded filename BString (`[u8 len][len bytes]`) from the payload
/// when `version >= VERSION_FO3` and `FLAG_EMBED_FILE_NAMES` is set.
pub fn split_embedded_name(
    raw: &[u8],
    version: u32,
    archive_flags: u32,
) -> Result<(&[u8], &[u8]), String> {
    if version < VERSION_FO3 || (archive_flags & FLAG_EMBED_FILE_NAMES) == 0 {
        return Ok((&[], raw));
    }
    if raw.is_empty() {
        return Err("embedded filename entry is empty".to_string());
    }
    let name_len = usize::from(raw[0]);
    let split = 1 + name_len;
    if split > raw.len() {
        return Err(format!(
            "embedded filename length {name_len} exceeds entry size {}",
            raw.len()
        ));
    }
    Ok((&raw[..split], &raw[split..]))
}

pub fn decode_entry_data(raw: &[u8], archive_flags: u32, raw_size: u32) -> Result<Vec<u8>, String> {
    decode_entry_data_versioned(raw, VERSION_TES4, archive_flags, raw_size)
}

pub fn decode_entry_data_versioned(
    raw: &[u8],
    version: u32,
    archive_flags: u32,
    raw_size: u32,
) -> Result<Vec<u8>, String> {
    let (_embedded_name, body) = split_embedded_name(raw, version, archive_flags)?;
    let arch_comp = (archive_flags & FLAG_COMPRESSED) != 0;
    let toggled = (raw_size & SIZE_TOGGLE_COMPRESS) != 0;
    if arch_comp == toggled {
        return Ok(body.to_vec());
    }

    if body.len() < 4 {
        return Err("compressed entry missing 4-byte uncompressed size".to_string());
    }
    let uncompressed_size = u32::from_le_bytes(body[0..4].try_into().unwrap()) as usize;
    let out = decompress_zlib(&body[4..]).map_err(|e| format!("zlib read: {e}"))?;
    if out.len() != uncompressed_size {
        return Err(format!(
            "zlib uncompressed size mismatch: got {}, want {uncompressed_size}",
            out.len()
        ));
    }
    Ok(out)
}

pub fn encode_entry_data(
    payload: &[u8],
    archive_flags: u32,
    compressed: bool,
) -> Result<(Vec<u8>, u32), String> {
    let encoded = if compressed {
        let comp = compress_zlib(payload);
        let mut zbuf = Vec::with_capacity(4 + comp.len());
        zbuf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        zbuf.extend_from_slice(&comp);
        zbuf
    } else {
        payload.to_vec()
    };

    if (encoded.len() as u64) > u64::from(SIZE_MASK) {
        return Err(format!("entry too large: {} bytes", encoded.len()));
    }
    let mut raw_size = encoded.len() as u32;
    let arch_comp = (archive_flags & FLAG_COMPRESSED) != 0;
    if compressed != arch_comp {
        raw_size |= SIZE_TOGGLE_COMPRESS;
    }
    Ok((encoded, raw_size))
}

pub fn write_header<W: Write>(w: &mut W, hdr: Header) -> io::Result<()> {
    let mut buf = [0u8; HEADER_SIZE as usize];
    buf[0..4].copy_from_slice(MAGIC);
    buf[4..8].copy_from_slice(&hdr.version.to_le_bytes());
    buf[8..12].copy_from_slice(&hdr.offset.to_le_bytes());
    buf[12..16].copy_from_slice(&hdr.archive_flags.to_le_bytes());
    buf[16..20].copy_from_slice(&hdr.folder_count.to_le_bytes());
    buf[20..24].copy_from_slice(&hdr.file_count.to_le_bytes());
    buf[24..28].copy_from_slice(&hdr.total_folder_name_length.to_le_bytes());
    buf[28..32].copy_from_slice(&hdr.total_file_name_length.to_le_bytes());
    buf[32..36].copy_from_slice(&hdr.file_flags.to_le_bytes());
    w.write_all(&buf)
}

/// Streams `src` into a new TES4 BSA at `dst_path` without unpacking to disk.
pub fn patch_copy<F>(
    src: &Reader,
    dst_path: &Path,
    replace_fn: Option<F>,
) -> Result<PatchStats, String>
where
    F: FnMut(&Entry) -> Result<Option<Vec<u8>>, String>,
{
    patch_copy_with_zlib(src, dst_path, replace_fn, false)
}

/// Streams `src` into a new TES4 BSA at `dst_path`, optionally Zlib-compressing
/// replaced entries (per-entry `SIZE_TOGGLE_COMPRESS` when smaller than raw).
pub fn patch_copy_with_zlib<F>(
    src: &Reader,
    dst_path: &Path,
    mut replace_fn: Option<F>,
    compress_replaced: bool,
) -> Result<PatchStats, String>
where
    F: FnMut(&Entry) -> Result<Option<Vec<u8>>, String>,
{
    let mut stats = PatchStats::default();
    if let Some(parent) = dst_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let mut dst = File::create(dst_path).map_err(|e| format!("create {}: {e}", dst_path.display()))?;

    let hdr = src.header;
    let folder_count = src.folders.len();
    let include_dir_names = (hdr.archive_flags & FLAG_INCLUDE_DIR_NAMES) != 0;
    let include_file_names = (hdr.archive_flags & FLAG_INCLUDE_FILE_NAMES) != 0;

    let mut folder_record_offsets = vec![0u32; folder_count];
    let mut file_record_table_offsets = vec![0u64; folder_count];
    let mut cur = u64::from(HEADER_SIZE) + (folder_count as u64) * 16;

    for (i, fld) in src.folders.iter().enumerate() {
        folder_record_offsets[i] = (cur as u32).wrapping_add(hdr.total_file_name_length);
        if include_dir_names {
            cur += 1 + (fld.raw_name.len() as u64 + 1);
        }
        file_record_table_offsets[i] = cur;
        cur += (fld.entries.len() as u64) * 16;
    }
    let name_block_offset = cur;
    let data_start_offset = name_block_offset + u64::from(hdr.total_file_name_length);

    {
        let mut bw = BufWriter::with_capacity(256 * 1024, &mut dst);

        write_header(&mut bw, hdr).map_err(|e| format!("write header: {e}"))?;

        let mut rec_buf = [0u8; 16];
        for (i, fld) in src.folders.iter().enumerate() {
            rec_buf[0..8].copy_from_slice(&fld.hash.to_le_bytes());
            rec_buf[8..12].copy_from_slice(&(fld.entries.len() as u32).to_le_bytes());
            rec_buf[12..16].copy_from_slice(&folder_record_offsets[i].to_le_bytes());
            bw.write_all(&rec_buf).map_err(|e| format!("write folder rec: {e}"))?;
        }

        let zero_rec = [0u8; 16];
        for fld in &src.folders {
            if include_dir_names {
                let len_with_null = (fld.raw_name.len() + 1) as u8;
                bw.write_all(&[len_with_null])
                    .map_err(|e| format!("write folder name len: {e}"))?;
                bw.write_all(&fld.raw_name)
                    .map_err(|e| format!("write folder name: {e}"))?;
                bw.write_all(&[0u8])
                    .map_err(|e| format!("write folder name null: {e}"))?;
            }
            for _ in &fld.entries {
                bw.write_all(&zero_rec)
                    .map_err(|e| format!("write placeholder file rec: {e}"))?;
            }
        }

        if include_file_names {
            for fld in &src.folders {
                for e in &fld.entries {
                    bw.write_all(&e.raw_name)
                        .map_err(|err| format!("write file name: {err}"))?;
                    bw.write_all(&[0u8])
                        .map_err(|err| format!("write file name null: {err}"))?;
                }
            }
        }

        #[derive(Clone, Copy)]
        struct SharedLoc {
            offset: u32,
            raw_size: u32,
        }
        const MAX_DEDUP_SIZE: usize = 8 * 1024 * 1024;
        let mut seen: HashMap<[u8; 32], SharedLoc> =
            HashMap::with_capacity(src.header.file_count as usize);
        let mut seen_uncomp: HashMap<([u8; 32], bool), SharedLoc> =
            HashMap::with_capacity(if compress_replaced { 4096 } else { 0 });

        let mut data_cursor = data_start_offset;
        let mut updated_entries: Vec<Vec<(u64, u32, u32)>> = Vec::with_capacity(folder_count);
        let mut copy_buf = vec![0u8; 64 * 1024];

        for fld in &src.folders {
            let mut fld_updates = Vec::with_capacity(fld.entries.len());
            for e in &fld.entries {
                stats.total_files += 1;

                let replacement = match replace_fn.as_mut() {
                    Some(f) => f(e).map_err(|err| format!("replace_fn {}: {err}", e.path))?,
                    None => None,
                };

                let (out_offset, out_raw_size) = if let Some(new_data) = replacement {
                    let embed_prefix = if hdr.version >= VERSION_FO3
                        && (hdr.archive_flags & FLAG_EMBED_FILE_NAMES) != 0
                    {
                        let orig_raw = src.read_raw_entry(e)?;
                        let (prefix, _) = split_embedded_name(&orig_raw, hdr.version, hdr.archive_flags)?;
                        prefix.to_vec()
                    } else {
                        Vec::new()
                    };
                    let want_comp = compress_replaced || e.is_compressed(hdr.archive_flags);
                    // Fast dedup check before running Zlib when compress_replaced is enabled.
                    let uncomp_key = if compress_replaced
                        && embed_prefix.is_empty()
                        && new_data.len() <= MAX_DEDUP_SIZE
                    {
                        Some((blake3_digest(&new_data), want_comp))
                    } else {
                        None
                    };
                    if let Some(k) = uncomp_key {
                        if let Some(&loc) = seen_uncomp.get(&k) {
                            stats.dedup_files += 1;
                            stats.bytes_saved += (loc.raw_size & SIZE_MASK) as u64;
                            stats.replaced_files += 1;
                            fld_updates.push((e.file_hash, loc.raw_size, loc.offset));
                            continue;
                        }
                    }

                    let (mut encoded, mut raw_size) = if compress_replaced && !e.is_compressed(hdr.archive_flags) {
                        let (z_enc, z_rsz) = encode_entry_data(&new_data, hdr.archive_flags, true)
                            .map_err(|err| format!("encode {}: {err}", e.path))?;
                        if z_enc.len() < new_data.len() {
                            (z_enc, z_rsz)
                        } else {
                            encode_entry_data(&new_data, hdr.archive_flags, false)
                                .map_err(|err| format!("encode {}: {err}", e.path))?
                        }
                    } else {
                        encode_entry_data(
                            &new_data,
                            hdr.archive_flags,
                            e.is_compressed(hdr.archive_flags),
                        )
                        .map_err(|err| format!("encode {}: {err}", e.path))?
                    };
                    if !embed_prefix.is_empty() {
                        let mut combined = Vec::with_capacity(embed_prefix.len() + encoded.len());
                        combined.extend_from_slice(&embed_prefix);
                        combined.extend_from_slice(&encoded);
                        if (combined.len() as u64) > u64::from(SIZE_MASK) {
                            return Err(format!("entry too large: {} bytes", combined.len()));
                        }
                        let toggle = raw_size & SIZE_TOGGLE_COMPRESS;
                        raw_size = (combined.len() as u32) | toggle;
                        encoded = combined;
                    }

                    let (off, rsz) = if encoded.len() <= MAX_DEDUP_SIZE {
                        let sum = blake3_digest(&encoded);
                        if let Some(loc) = seen.get(&sum).filter(|l| l.raw_size == raw_size) {
                            stats.dedup_files += 1;
                            stats.bytes_saved += encoded.len() as u64;
                            (loc.offset, loc.raw_size)
                        } else {
                            let off = data_cursor as u32;
                            bw.write_all(&encoded)
                                .map_err(|err| format!("write replaced {}: {err}", e.path))?;
                            data_cursor += encoded.len() as u64;
                            let loc = SharedLoc { offset: off, raw_size };
                            seen.insert(sum, loc);
                            if let Some(k) = uncomp_key {
                                seen_uncomp.insert(k, loc);
                            }
                            (off, raw_size)
                        }
                    } else {
                        let off = data_cursor as u32;
                        bw.write_all(&encoded)
                            .map_err(|err| format!("write replaced {}: {err}", e.path))?;
                        data_cursor += encoded.len() as u64;
                        (off, raw_size)
                    };
                    stats.replaced_files += 1;
                    (off, rsz)
                } else {
                    let n = e.data_size() as usize;
                    let (off, rsz) = if n <= MAX_DEDUP_SIZE {
                        let mut raw = vec![0u8; n];
                        read_exact_at(&src.file, &mut raw, u64::from(e.offset))
                            .map_err(|err| format!("read raw {}: {err}", e.path))?;
                        let sum = blake3_digest(&raw);
                        if let Some(loc) = seen.get(&sum).filter(|l| l.raw_size == e.raw_size) {
                            stats.dedup_files += 1;
                            stats.bytes_saved += n as u64;
                            (loc.offset, loc.raw_size)
                        } else {
                            let off = data_cursor as u32;
                            bw.write_all(&raw)
                                .map_err(|err| format!("write raw {}: {err}", e.path))?;
                            data_cursor += n as u64;
                            seen.insert(
                                sum,
                                SharedLoc {
                                    offset: off,
                                    raw_size: e.raw_size,
                                },
                            );
                            (off, e.raw_size)
                        }
                    } else {
                        let off = data_cursor as u32;
                        let mut rem = n;
                        let mut src_off = u64::from(e.offset);
                        while rem > 0 {
                            let chunk = rem.min(copy_buf.len());
                            read_exact_at(&src.file, &mut copy_buf[..chunk], src_off)
                                .map_err(|err| format!("copy raw {}: {err}", e.path))?;
                            bw.write_all(&copy_buf[..chunk])
                                .map_err(|err| format!("copy raw {}: {err}", e.path))?;
                            src_off += chunk as u64;
                            rem -= chunk;
                        }
                        data_cursor += n as u64;
                        (off, e.raw_size)
                    };
                    stats.copied_raw_files += 1;
                    (off, rsz)
                };

                fld_updates.push((e.file_hash, out_raw_size, out_offset));
            }
            updated_entries.push(fld_updates);
        }

        bw.flush().map_err(|e| format!("flush BSA data: {e}"))?;
        stats.bytes_written = data_cursor;

        // Seek back and write updated file records with final offsets and sizes.
        drop(bw);
        let mut rec_buf = [0u8; 16];
        for (i, fld_updates) in updated_entries.iter().enumerate() {
            dst.seek(SeekFrom::Start(file_record_table_offsets[i]))
                .map_err(|e| format!("seek file record table: {e}"))?;
            for &(file_hash, raw_size, offset) in fld_updates {
                rec_buf[0..8].copy_from_slice(&file_hash.to_le_bytes());
                rec_buf[8..12].copy_from_slice(&raw_size.to_le_bytes());
                rec_buf[12..16].copy_from_slice(&offset.to_le_bytes());
                dst.write_all(&rec_buf)
                    .map_err(|e| format!("write updated file rec: {e}"))?;
            }
        }
    }

    Ok(stats)
}

pub struct ArchiveSet {
    pub readers: Vec<Reader>,
    index: HashMap<String, usize>,
}

impl ArchiveSet {
    pub fn open_set(paths: &[PathBuf]) -> Result<Self, String> {
        let mut readers = Vec::with_capacity(paths.len());
        let mut index = HashMap::new();
        for p in paths {
            let r = Reader::open(p)?;
            let idx = readers.len();
            for k in r.by_path.keys() {
                index.insert(k.clone(), idx);
            }
            readers.push(r);
        }
        Ok(Self { readers, index })
    }

    pub fn all_paths(&self) -> Vec<String> {
        let mut out = Vec::with_capacity(self.index.len());
        for r in &self.readers {
            for fld in &r.folders {
                for e in &fld.entries {
                    out.push(e.path.clone());
                }
            }
        }
        out
    }

    pub fn file_size(&self, norm_path: &str) -> u32 {
        let key = norm_path.replace('\\', "/").to_lowercase();
        let Some(&idx) = self.index.get(&key) else {
            return 0;
        };
        let r = &self.readers[idx];
        r.by_path.get(&key).map(|e| e.data_size()).unwrap_or(0)
    }

    pub fn read_file(&self, norm_path: &str) -> Result<Option<Vec<u8>>, String> {
        let key = norm_path.replace('\\', "/").to_lowercase();
        let Some(&idx) = self.index.get(&key) else {
            return Ok(None);
        };
        let r = &self.readers[idx];
        let e = &r.by_path[&key];
        let data = r.read_entry(e)?;
        Ok(Some(data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    struct TestFile<'a> {
        name: &'a str,
        data: &'a [u8],
        compressed: bool,
    }
    struct TestFolder<'a> {
        name: &'a str,
        files: Vec<TestFile<'a>>,
    }

    fn build_test_bsa(dst_path: &Path, archive_flags: u32, folders: &[TestFolder<'_>]) {
        struct BuiltFile {
            name: String,
            hash: u64,
            encoded: Vec<u8>,
            raw_size: u32,
        }
        struct BuiltFolder {
            name: String,
            hash: u64,
            files: Vec<BuiltFile>,
        }

        let mut bfs = Vec::new();
        let mut total_files = 0u32;
        let mut total_folder_name = 0u32;
        let mut total_file_name = 0u32;

        for f in folders {
            total_folder_name += (f.name.len() + 1) as u32;
            let mut bf = BuiltFolder {
                name: f.name.to_string(),
                hash: hash_folder(f.name),
                files: Vec::new(),
            };
            for fl in &f.files {
                total_files += 1;
                total_file_name += (fl.name.len() + 1) as u32;
                let (enc, raw_size) =
                    encode_entry_data(fl.data, archive_flags, fl.compressed).unwrap();
                bf.files.push(BuiltFile {
                    name: fl.name.to_string(),
                    hash: hash_file(fl.name),
                    encoded: enc,
                    raw_size,
                });
            }
            bfs.push(bf);
        }

        bfs.sort_by_key(|b| b.hash);
        for bf in &mut bfs {
            bf.files.sort_by_key(|f| f.hash);
        }

        let hdr = Header {
            version: VERSION_TES4,
            offset: HEADER_SIZE,
            archive_flags,
            folder_count: bfs.len() as u32,
            file_count: total_files,
            total_folder_name_length: total_folder_name,
            total_file_name_length: total_file_name,
            file_flags: 0x0110,
        };

        let mut buf = Vec::new();
        write_header(&mut buf, hdr).unwrap();

        let mut cur = HEADER_SIZE + (bfs.len() as u32) * 16;
        for bf in &bfs {
            buf.extend_from_slice(&bf.hash.to_le_bytes());
            buf.extend_from_slice(&(bf.files.len() as u32).to_le_bytes());
            buf.extend_from_slice(&(cur + total_file_name).to_le_bytes());
            cur += 1 + (bf.name.len() + 1) as u32 + (bf.files.len() as u32) * 16;
        }

        let mut data_offset = cur + total_file_name;
        for bf in &bfs {
            buf.push((bf.name.len() + 1) as u8);
            buf.extend_from_slice(bf.name.as_bytes());
            buf.push(0);
            for fl in &bf.files {
                buf.extend_from_slice(&fl.hash.to_le_bytes());
                buf.extend_from_slice(&fl.raw_size.to_le_bytes());
                buf.extend_from_slice(&data_offset.to_le_bytes());
                data_offset += fl.raw_size & SIZE_MASK;
            }
        }

        for bf in &bfs {
            for fl in &bf.files {
                buf.extend_from_slice(fl.name.as_bytes());
                buf.push(0);
            }
        }

        for bf in &bfs {
            for fl in &bf.files {
                buf.extend_from_slice(&fl.encoded);
            }
        }

        fs::write(dst_path, buf).unwrap();
    }

    fn sha_hex(b: &[u8]) -> String {
        hex_lower(&sha256_digest(b))
    }

    #[test]
    fn test_round_trip_and_patch_copy() {
        let tmp = crate::testutil::TempDir::new();
        let orig_mp3 = b"ORIGINAL-MP3-DATA-0123456789";
        let lip_data = b"LIP-SYNC-BYTES-ABCDEF";
        let german_mp3 = b"GERMAN-MP3-REPLACEMENT-PAYLOAD-9876543210-LONGER";

        let cases = [
            ("uncompressed", FLAG_INCLUDE_DIR_NAMES | FLAG_INCLUDE_FILE_NAMES, false),
            (
                "compressed_embedded",
                FLAG_INCLUDE_DIR_NAMES | FLAG_INCLUDE_FILE_NAMES | FLAG_COMPRESSED | FLAG_EMBED_FILE_NAMES,
                true,
            ),
        ];

        for (name, flags, comp) in cases {
            let src_path = tmp.path().join(format!("{name}_src.bsa"));
            let dst_path = tmp.path().join(format!("{name}_dst.bsa"));

            build_test_bsa(
                &src_path,
                flags,
                &[TestFolder {
                    name: r"sound\voice\oblivion.esm\high_elf\m",
                    files: vec![
                        TestFile {
                            name: "line_0001_1.mp3",
                            data: orig_mp3,
                            compressed: false,
                        },
                        TestFile {
                            name: "line_0001_1.lip",
                            data: lip_data,
                            compressed: comp,
                        },
                    ],
                }],
            );

            let r = Reader::open(&src_path).unwrap();
            let manifest = r.hash_manifest().unwrap();
            let mp3_key = "sound/voice/oblivion.esm/high_elf/m/line_0001_1.mp3";
            let lip_key = "sound/voice/oblivion.esm/high_elf/m/line_0001_1.lip";
            assert_eq!(manifest[mp3_key], sha_hex(orig_mp3));
            assert_eq!(manifest[lip_key], sha_hex(lip_data));

            let stats = patch_copy(
                &r,
                &dst_path,
                Some(|e: &Entry| {
                    if e.path == mp3_key {
                        Ok(Some(german_mp3.to_vec()))
                    } else {
                        Ok(None)
                    }
                }),
            )
            .unwrap();
            assert_eq!(stats.total_files, 2);
            assert_eq!(stats.replaced_files, 1);
            assert_eq!(stats.copied_raw_files, 1);

            let r2 = Reader::open(&dst_path).unwrap();
            let manifest2 = r2.hash_manifest().unwrap();
            assert_eq!(manifest2[mp3_key], sha_hex(german_mp3));
            assert_eq!(manifest2[lip_key], sha_hex(lip_data));
        }
    }

    #[test]
    fn test_decode_bsa_name_latin1() {
        let mut raw = b"sound\\voice\\oblivion.esm\\dunkler verf".to_vec();
        raw.push(0xFC);
        raw.extend_from_slice(b"hrer\\f\x00");
        assert_eq!(
            decode_bsa_name(&raw),
            r"sound\voice\oblivion.esm\dunkler verführer\f"
        );
        assert_eq!(decode_bsa_name(b"plain/ascii\x00"), "plain/ascii");
    }

    #[test]
    fn test_bsarch_readback() {
        if !cfg!(windows) {
            return;
        }
        let bsarch_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("BSArch")
            .join("BSArch.exe");
        if !bsarch_path.exists() {
            return;
        }

        let tmp = crate::testutil::TempDir::new();
        let src_path = tmp.path().join("src.bsa");
        let dst_path = tmp.path().join("patched.bsa");
        let unpack_dir = tmp.path().join("unpacked");

        let orig_mp3 = b"ORIGINAL-VOICE-LINE-FOR-BSARCH-TEST";
        let new_mp3 = b"PATCHED-GERMAN-VOICE-LINE-FOR-BSARCH-TEST";

        build_test_bsa(
            &src_path,
            FLAG_INCLUDE_DIR_NAMES | FLAG_INCLUDE_FILE_NAMES,
            &[TestFolder {
                name: r"sound\voice\oblivion.esm\argonian\m",
                files: vec![TestFile {
                    name: "hello_0001_1.mp3",
                    data: orig_mp3,
                    compressed: false,
                }],
            }],
        );

        let r = Reader::open(&src_path).unwrap();
        patch_copy(&r, &dst_path, Some(|_: &Entry| Ok(Some(new_mp3.to_vec())))).unwrap();

        let list_out = Command::new(&bsarch_path)
            .arg(&dst_path)
            .arg("-list")
            .output()
            .unwrap();
        assert!(list_out.status.success());
        let list_str = String::from_utf8_lossy(&list_out.stdout).to_lowercase();
        assert!(list_str.contains("hello_0001_1.mp3"));

        fs::create_dir_all(&unpack_dir).unwrap();
        let unpack_out = Command::new(&bsarch_path)
            .arg("unpack")
            .arg(&dst_path)
            .arg(&unpack_dir)
            .output()
            .unwrap();
        assert!(unpack_out.status.success());

        let got = fs::read(
            unpack_dir
                .join("sound")
                .join("voice")
                .join("oblivion.esm")
                .join("argonian")
                .join("m")
                .join("hello_0001_1.mp3"),
        )
        .unwrap();
        assert_eq!(got, new_mp3);
    }

    #[test]
    fn test_bsa_v104_embedded_filename_and_patch_copy() {
        let tmp = crate::testutil::TempDir::new();
        let src_path = tmp.path().join("fo3_src.bsa");
        let dst_path = tmp.path().join("fo3_dst.bsa");

        let flags = FLAG_INCLUDE_DIR_NAMES
            | FLAG_INCLUDE_FILE_NAMES
            | FLAG_COMPRESSED
            | FLAG_RETAIN_STRINGS_STARTUP
            | FLAG_EMBED_FILE_NAMES;

        let folder_name = r"sound\voice\fallout3.esm\maleadult01default";
        let file_name = "test_00001000_1.ogg";
        let embed_path = format!(r"{folder_name}\{file_name}");
        let orig_ogg = b"OggS-ORIGINAL-FALLOUT3-VOICE-PAYLOAD-0123456789";
        let new_ogg = b"OggS-REPLACED-FALLOUT3-VOICE-PAYLOAD-9876543210-LONGER";

        let (comp_body, comp_raw_size) = encode_entry_data(orig_ogg, flags, true).unwrap();
        let mut embedded = Vec::with_capacity(1 + embed_path.len() + comp_body.len());
        embedded.push(embed_path.len() as u8);
        embedded.extend_from_slice(embed_path.as_bytes());
        embedded.extend_from_slice(&comp_body);
        let raw_size = (embedded.len() as u32) | (comp_raw_size & SIZE_TOGGLE_COMPRESS);

        let hdr = Header {
            version: VERSION_FO3,
            offset: HEADER_SIZE,
            archive_flags: flags,
            folder_count: 1,
            file_count: 1,
            total_folder_name_length: (folder_name.len() + 1) as u32,
            total_file_name_length: (file_name.len() + 1) as u32,
            file_flags: 0x0018,
        };

        let mut buf = Vec::new();
        write_header(&mut buf, hdr).unwrap();
        let folder_hash = hash_folder(folder_name);
        let file_hash = hash_file(file_name);
        let folder_rec_off = HEADER_SIZE + 16 + hdr.total_file_name_length;
        buf.extend_from_slice(&folder_hash.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&folder_rec_off.to_le_bytes());

        let data_offset = HEADER_SIZE
            + 16
            + 1
            + (folder_name.len() as u32 + 1)
            + 16
            + hdr.total_file_name_length;
        buf.push((folder_name.len() + 1) as u8);
        buf.extend_from_slice(folder_name.as_bytes());
        buf.push(0);
        buf.extend_from_slice(&file_hash.to_le_bytes());
        buf.extend_from_slice(&raw_size.to_le_bytes());
        buf.extend_from_slice(&data_offset.to_le_bytes());

        buf.extend_from_slice(file_name.as_bytes());
        buf.push(0);
        buf.extend_from_slice(&embedded);
        fs::write(&src_path, buf).unwrap();

        let r = Reader::open(&src_path).unwrap();
        assert_eq!(r.header.version, VERSION_FO3);
        let key = "sound/voice/fallout3.esm/maleadult01default/test_00001000_1.ogg";
        let got = r.read_entry(&r.by_path[key]).unwrap();
        assert_eq!(got, orig_ogg);

        let stats = patch_copy(
            &r,
            &dst_path,
            Some(|e: &Entry| {
                if e.path == key {
                    Ok(Some(new_ogg.to_vec()))
                } else {
                    Ok(None)
                }
            }),
        )
        .unwrap();
        assert_eq!(stats.replaced_files, 1);

        let r2 = Reader::open(&dst_path).unwrap();
        let entry2 = &r2.by_path[key];
        let raw2 = r2.read_raw_entry(entry2).unwrap();
        let (prefix2, _) = split_embedded_name(&raw2, r2.header.version, r2.header.archive_flags).unwrap();
        assert_eq!(&prefix2[1..], embed_path.as_bytes());
        assert_eq!(r2.read_entry(entry2).unwrap(), new_ogg);
    }
}
