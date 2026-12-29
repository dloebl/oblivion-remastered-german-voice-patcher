mod bitreader;
mod entropy;

use bitreader::{bsr, BitReader};
use entropy::decode_bytes_vec;

#[derive(Default)]
struct Header {
    decoder_type: i32,
    _restart_decoder: bool,
    uncompressed: bool,
    use_checksums: bool,
}

#[derive(Default)]
struct QuantumHeader {
    compressed_size: u32,
    checksum: u32,
    _flag1: u8,
    _flag2: u8,
    whole_match_distance: u32,
}

struct LzTable {
    cmd_stream: Vec<u8>,
    lit_stream: Vec<u8>,
    offs_stream: Vec<i32>,
    len_stream: Vec<i32>,
}

/// Decompresses an Oodle Kraken compressed block (`src`) into a newly allocated Vec of `dst_len` bytes.
pub fn decompress(src: &[u8], dst_len: usize) -> Result<Vec<u8>, String> {
    let mut dst = vec![0u8; dst_len];
    if dst_len == 0 {
        if !src.is_empty() {
            return Err("unexpected trailing input for empty output".to_string());
        }
        return Ok(dst);
    }

    let mut hdr = Header::default();
    let mut src_pos = 0usize;
    let mut offset = 0usize;
    let mut rem = dst_len;

    while rem > 0 {
        if (offset & 0x3FFFF) == 0 {
            src_pos = parse_header(&mut hdr, src, src_pos)
                .ok_or_else(|| format!("invalid Oodle header at offset {src_pos}"))?;
            if hdr.decoder_type != 6 {
                return Err(format!(
                    "unsupported Oodle decoder type {} (only Kraken=6 supported)",
                    hdr.decoder_type
                ));
            }
        }

        let dst_chunk = rem.min(0x40000);

        if hdr.uncompressed {
            if src.len() - src_pos < dst_chunk {
                return Err("truncated uncompressed Oodle block".to_string());
            }
            dst[offset..offset + dst_chunk].copy_from_slice(&src[src_pos..src_pos + dst_chunk]);
            src_pos += dst_chunk;
            offset += dst_chunk;
            rem -= dst_chunk;
            continue;
        }

        let mut qhdr = QuantumHeader::default();
        src_pos = parse_quantum_header(&mut qhdr, src, src_pos, hdr.use_checksums)
            .ok_or_else(|| format!("invalid Kraken quantum header at offset {src_pos}"))?;

        if ((src.len() - src_pos) as u32) < qhdr.compressed_size {
            return Err("truncated Kraken quantum payload".to_string());
        }
        if (qhdr.compressed_size as usize) > dst_chunk {
            return Err("Kraken quantum compressed size exceeds output size".to_string());
        }

        if qhdr.compressed_size == 0 {
            if qhdr.whole_match_distance != 0 {
                let dist = qhdr.whole_match_distance as usize;
                if dist > offset {
                    return Err("Kraken whole-match distance out of range".to_string());
                }
                let s = offset - dist;
                for i in 0..dst_chunk {
                    dst[offset + i] = dst[s + i];
                }
            } else {
                dst[offset..offset + dst_chunk].fill(qhdr.checksum as u8);
            }
            offset += dst_chunk;
            rem -= dst_chunk;
            continue;
        }

        let comp_sz = qhdr.compressed_size as usize;
        if comp_sz == dst_chunk {
            dst[offset..offset + dst_chunk].copy_from_slice(&src[src_pos..src_pos + dst_chunk]);
            src_pos += dst_chunk;
            offset += dst_chunk;
            rem -= dst_chunk;
            continue;
        }

        let used = decode_quantum(&mut dst, offset, dst_chunk, &src[src_pos..src_pos + comp_sz])?;
        if used != comp_sz {
            return Err(format!(
                "Kraken quantum consumed {used} bytes, expected {comp_sz}"
            ));
        }
        src_pos += used;
        offset += dst_chunk;
        rem -= dst_chunk;
    }

    if src_pos != src.len() {
        return Err(format!(
            "trailing bytes after Kraken stream: {}",
            src.len() - src_pos
        ));
    }
    Ok(dst)
}

fn parse_header(hdr: &mut Header, src: &[u8], pos: usize) -> Option<usize> {
    if pos + 2 > src.len() {
        return None;
    }
    let b = src[pos];
    if (b & 0xF) != 0xC || ((b >> 4) & 3) != 0 {
        return None;
    }
    hdr._restart_decoder = ((b >> 7) & 1) != 0;
    hdr.uncompressed = ((b >> 6) & 1) != 0;
    let b2 = src[pos + 1];
    hdr.decoder_type = i32::from(b2 & 0x7F);
    hdr.use_checksums = (b2 >> 7) != 0;
    Some(pos + 2)
}

fn parse_quantum_header(
    hdr: &mut QuantumHeader,
    src: &[u8],
    pos: usize,
    use_checksum: bool,
) -> Option<usize> {
    if pos + 3 > src.len() {
        return None;
    }
    let mut v = (u32::from(src[pos]) << 16) | (u32::from(src[pos + 1]) << 8) | u32::from(src[pos + 2]);
    let size = v & 0x3FFFF;
    if size != 0x3FFFF {
        hdr.compressed_size = size + 1;
        hdr._flag1 = ((v >> 18) & 1) as u8;
        hdr._flag2 = ((v >> 19) & 1) as u8;
        if use_checksum {
            if pos + 6 > src.len() {
                return None;
            }
            hdr.checksum = (u32::from(src[pos + 3]) << 16)
                | (u32::from(src[pos + 4]) << 8)
                | u32::from(src[pos + 5]);
            return Some(pos + 6);
        }
        return Some(pos + 3);
    }
    v >>= 18;
    if v == 1 {
        if pos + 4 > src.len() {
            return None;
        }
        hdr.checksum = u32::from(src[pos + 3]);
        hdr.compressed_size = 0;
        hdr.whole_match_distance = 0;
        return Some(pos + 4);
    }
    None
}

fn decode_quantum(
    dst_all: &mut [u8],
    offset: usize,
    dst_len: usize,
    src: &[u8],
) -> Result<usize, String> {
    let mut src_pos = 0usize;
    let mut dst_pos = offset;
    let dst_end = offset + dst_len;

    while dst_pos < dst_end {
        let dst_count = (dst_end - dst_pos).min(0x20000);
        if src.len() - src_pos < 4 {
            return Err("truncated Kraken sub-chunk header".to_string());
        }
        let chunk_hdr = usize::from(src[src_pos + 2])
            | (usize::from(src[src_pos + 1]) << 8)
            | (usize::from(src[src_pos]) << 16);
        let src_used = if (chunk_hdr & 0x80_0000) == 0 {
            let (out, used) = decode_bytes_vec(&src[src_pos..], dst_count)
                .ok_or_else(|| "failed to decode entropy-only Kraken chunk".to_string())?;
            if out.len() != dst_count {
                return Err("failed to decode entropy-only Kraken chunk".to_string());
            }
            dst_all[dst_pos..dst_pos + dst_count].copy_from_slice(&out);
            used
        } else {
            src_pos += 3;
            let su = chunk_hdr & 0x7FFFF;
            let mode = (chunk_hdr >> 19) & 0xF;
            if src.len() - src_pos < su {
                return Err("truncated Kraken LZ sub-chunk".to_string());
            }
            if su < dst_count {
                let lzt = read_lz_table(mode, &src[src_pos..src_pos + su], dst_all, dst_pos, dst_count)
                    .ok_or_else(|| format!("failed to read Kraken LZ table (mode={mode})"))?;
                if !process_lz_runs(mode, dst_all, dst_pos, dst_count, &lzt) {
                    return Err(format!("failed to process Kraken LZ runs (mode={mode})"));
                }
            } else if su > dst_count || mode != 0 {
                return Err("invalid uncompressed Kraken LZ sub-chunk".to_string());
            } else {
                dst_all[dst_pos..dst_pos + dst_count].copy_from_slice(&src[src_pos..src_pos + dst_count]);
            }
            su
        };
        src_pos += src_used;
        dst_pos += dst_count;
    }
    Ok(src_pos)
}

fn unpack_offsets(
    src: &[u8],
    packed_offs: &[u8],
    packed_offs_extra: &[u8],
    multi_dist_scale: i32,
    packed_len: &[u8],
) -> Option<(Vec<i32>, Vec<i32>)> {
    let mut br_a = BitReader::new(src, 0, src.len());
    let mut br_b = BitReader::new_backward(src, 0, src.len());

    if br_b.bits < 0x2000 {
        return None;
    }
    let mut n = 31 - bsr(br_b.bits);
    br_b.bitpos += n;
    br_b.bits = br_b.bits.wrapping_shl(n as u32);
    br_b.refill_backward();
    n += 1;
    let u32_len_size = ((br_b.bits >> ((32 - n) as u32)).wrapping_sub(1)) as i32;
    br_b.bitpos += n;
    br_b.bits = br_b.bits.wrapping_shl(n as u32);
    br_b.refill_backward();

    let mut offs_out = vec![0i32; packed_offs.len()];
    if multi_dist_scale == 0 {
        let mut i = 0usize;
        while i < packed_offs.len() {
            offs_out[i] = -(br_a.read_distance(u32::from(packed_offs[i])) as i32);
            i += 1;
            if i == packed_offs.len() {
                break;
            }
            offs_out[i] = -(br_b.read_distance_b(u32::from(packed_offs[i])) as i32);
            i += 1;
        }
    } else {
        let mut i = 0usize;
        while i < packed_offs.len() {
            let cmd = u32::from(packed_offs[i]);
            let shift = (cmd >> 3) as i32;
            if shift > 26 {
                return None;
            }
            let offs = ((8 + (cmd & 7)) << (shift as u32)) | br_a.read_more_than_24_bits(shift);
            offs_out[i] = 8i32.wrapping_sub(offs as i32);
            i += 1;
            if i == packed_offs.len() {
                break;
            }
            let cmd = u32::from(packed_offs[i]);
            let shift = (cmd >> 3) as i32;
            if shift > 26 {
                return None;
            }
            let offs = ((8 + (cmd & 7)) << (shift as u32)) | br_b.read_more_than_24_bits_b(shift);
            offs_out[i] = 8i32.wrapping_sub(offs as i32);
            i += 1;
        }
        if multi_dist_scale != 1 {
            for (j, o) in offs_out.iter_mut().enumerate() {
                *o = multi_dist_scale
                    .wrapping_mul(*o)
                    .wrapping_sub(i32::from(packed_offs_extra[j]));
            }
        }
    }

    if !(0..=512).contains(&u32_len_size) {
        return None;
    }
    let u32_len_size = u32_len_size as usize;
    let mut u32_lens = [0u32; 512];
    let mut i = 0usize;
    while i + 1 < u32_len_size {
        u32_lens[i] = br_a.read_length()?;
        u32_lens[i + 1] = br_b.read_length_b()?;
        i += 2;
    }
    if i < u32_len_size {
        u32_lens[i] = br_a.read_length()?;
    }

    let p_a = br_a.pos - ((24 - br_a.bitpos) >> 3) as isize;
    let p_b = br_b.pos + ((24 - br_b.bitpos) >> 3) as isize;
    if p_a != p_b {
        return None;
    }

    let mut len_out = vec![0i32; packed_len.len()];
    let mut li = 0usize;
    for (j, &b) in packed_len.iter().enumerate() {
        let mut v = u32::from(b);
        if v == 255 {
            if li >= u32_len_size {
                return None;
            }
            v = u32_lens[li].wrapping_add(255);
            li += 1;
        }
        len_out[j] = v.wrapping_add(3) as i32;
    }
    if li != u32_len_size {
        return None;
    }
    Some((offs_out, len_out))
}

fn read_lz_table(
    mode: usize,
    src: &[u8],
    dst_all: &mut [u8],
    dst_offset: usize,
    dst_count: usize,
) -> Option<LzTable> {
    if mode > 1 || src.len() < 13 {
        return None;
    }
    let mut pos = 0usize;
    if dst_offset == 0 {
        dst_all[0..8].copy_from_slice(&src[0..8]);
        pos = 8;
    }
    if (src[pos] & 0x80) != 0 {
        return None;
    }

    let (lit_stream, n) = decode_bytes_vec(&src[pos..], dst_count)?;
    pos += n;

    let (cmd_stream, n) = decode_bytes_vec(&src[pos..], dst_count)?;
    pos += n;

    if src.len() - pos < 3 {
        return None;
    }

    let mut offs_scaling = 0i32;
    let packed_offs: Vec<u8>;
    let mut packed_offs_extra = Vec::new();
    if (src[pos] & 0x80) != 0 {
        offs_scaling = i32::from(src[pos]) - 127;
        pos += 1;
        let (po, n) = decode_bytes_vec(&src[pos..], cmd_stream.len())?;
        packed_offs = po;
        pos += n;
        if offs_scaling != 1 {
            let (pe, n) = decode_bytes_vec(&src[pos..], packed_offs.len())?;
            if pe.len() != packed_offs.len() {
                return None;
            }
            packed_offs_extra = pe;
            pos += n;
        }
    } else {
        let (po, n) = decode_bytes_vec(&src[pos..], cmd_stream.len())?;
        packed_offs = po;
        pos += n;
    }

    let (packed_len, n) = decode_bytes_vec(&src[pos..], dst_count >> 2)?;
    pos += n;

    let (offs_stream, len_stream) = unpack_offsets(
        &src[pos..],
        &packed_offs,
        &packed_offs_extra,
        offs_scaling,
        &packed_len,
    )?;
    Some(LzTable {
        cmd_stream,
        lit_stream,
        offs_stream,
        len_stream,
    })
}

fn process_lz_runs(
    mode: usize,
    dst: &mut [u8],
    dst_offset: usize,
    dst_count: usize,
    lzt: &LzTable,
) -> bool {
    let mut d = dst_offset + if dst_offset == 0 { 8 } else { 0 };
    let dst_end = dst_offset + dst_count;
    if mode != 0 && mode != 1 {
        return false;
    }

    let cmd = &lzt.cmd_stream;
    let lit = &lzt.lit_stream;
    let offs = &lzt.offs_stream;
    let lens = &lzt.len_stream;
    let (mut li, mut oi, mut ni) = (0usize, 0usize, 0usize);

    let mut recent_offs = [0i32; 7];
    recent_offs[3] = -8;
    recent_offs[4] = -8;
    recent_offs[5] = -8;
    let mut last_offset = -8i32;

    for &f_byte in cmd {
        let f = usize::from(f_byte);
        let mut lit_len = f & 3;
        let offs_index = f >> 6;
        let match_len = (f >> 2) & 0xF;

        if lit_len == 3 {
            if ni >= lens.len() {
                return false;
            }
            lit_len = lens[ni] as usize;
            ni += 1;
        }
        if d + lit_len > dst_end || li + lit_len > lit.len() {
            return false;
        }
        if mode == 0 {
            for k in 0..lit_len {
                let src_idx = (d + k) as isize + (last_offset as isize);
                if src_idx < 0 {
                    return false;
                }
                dst[d + k] = lit[li + k].wrapping_add(dst[src_idx as usize]);
            }
        } else {
            dst[d..d + lit_len].copy_from_slice(&lit[li..li + lit_len]);
        }
        d += lit_len;
        li += lit_len;

        if offs_index == 3 {
            if oi >= offs.len() {
                return false;
            }
            recent_offs[6] = offs[oi];
            oi += 1;
        }
        let offset = recent_offs[offs_index + 3];
        for k in (4..=offs_index + 3).rev() {
            recent_offs[k] = recent_offs[k - 1];
        }
        recent_offs[3] = offset;
        last_offset = offset;

        let copy_from_i = (d as isize) + (offset as isize);
        if copy_from_i < 0 {
            return false;
        }
        let copy_from = copy_from_i as usize;

        let ml = if match_len != 15 {
            match_len + 2
        } else {
            if ni >= lens.len() {
                return false;
            }
            let v = 14 + (lens[ni] as usize);
            ni += 1;
            v
        };
        if d + ml > dst_end {
            return false;
        }
        for k in 0..ml {
            dst[d + k] = dst[copy_from + k];
        }
        d += ml;
    }

    if oi != offs.len() || ni != lens.len() {
        return false;
    }
    let final_len = dst_end - d;
    if final_len != lit.len() - li {
        return false;
    }
    if mode == 0 {
        for k in 0..final_len {
            let src_idx = (d + k) as isize + (last_offset as isize);
            if src_idx < 0 {
                return false;
            }
            dst[d + k] = lit[li + k].wrapping_add(dst[src_idx as usize]);
        }
    } else {
        dst[d..dst_end].copy_from_slice(&lit[li..]);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_kraken_empty_and_uncompressed() {
        assert_eq!(decompress(&[], 0).unwrap(), Vec::<u8>::new());
        assert!(decompress(&[0x00], 0).is_err());

        // Header: 0xCC (restart=1, uncompressed=1, magic=0xC), 0x06 (Kraken=6, no checksum)
        let mut block = vec![0xCC, 0x06];
        let payload = b"Hello Kraken Uncompressed Block!";
        block.extend_from_slice(payload);
        assert_eq!(decompress(&block, payload.len()).unwrap(), payload);
    }

    #[test]
    fn test_kraken_memset_quantum() {
        // Header: 0x8C (restart=1, uncompressed=0, magic=0xC), 0x06 (Kraken=6)
        // Quantum header: v = (1 << 18) | 0x3FFFF = 0x7FFFF -> bytes 0x07, 0xFF, 0xFF, fill byte 0xAB
        let block = [0x8C, 0x06, 0x07, 0xFF, 0xFF, 0xAB];
        let out = decompress(&block, 64).unwrap();
        assert_eq!(out, vec![0xAB; 64]);
    }

    #[test]
    fn test_kraken_rejects_bad_header() {
        assert!(decompress(&[0x00, 0x06], 16).is_err());
        assert!(decompress(&[0x8C, 0x09], 16).is_err());
    }
}
