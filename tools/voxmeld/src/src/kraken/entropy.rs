use super::bitreader::*;

const K_RICE_CODE_BITS_2_VALUE: [u32; 256] = [
    0x80000000, 0x00000007, 0x10000006, 0x00000006, 0x20000005, 0x00000105, 0x10000005, 0x00000005,
    0x30000004, 0x00000204, 0x10000104, 0x00000104, 0x20000004, 0x00010004, 0x10000004, 0x00000004,
    0x40000003, 0x00000303, 0x10000203, 0x00000203, 0x20000103, 0x00010103, 0x10000103, 0x00000103,
    0x30000003, 0x00020003, 0x10010003, 0x00010003, 0x20000003, 0x01000003, 0x10000003, 0x00000003,
    0x50000002, 0x00000402, 0x10000302, 0x00000302, 0x20000202, 0x00010202, 0x10000202, 0x00000202,
    0x30000102, 0x00020102, 0x10010102, 0x00010102, 0x20000102, 0x01000102, 0x10000102, 0x00000102,
    0x40000002, 0x00030002, 0x10020002, 0x00020002, 0x20010002, 0x01010002, 0x10010002, 0x00010002,
    0x30000002, 0x02000002, 0x11000002, 0x01000002, 0x20000002, 0x00000012, 0x10000002, 0x00000002,
    0x60000001, 0x00000501, 0x10000401, 0x00000401, 0x20000301, 0x00010301, 0x10000301, 0x00000301,
    0x30000201, 0x00020201, 0x10010201, 0x00010201, 0x20000201, 0x01000201, 0x10000201, 0x00000201,
    0x40000101, 0x00030101, 0x10020101, 0x00020101, 0x20010101, 0x01010101, 0x10010101, 0x00010101,
    0x30000101, 0x02000101, 0x11000101, 0x01000101, 0x20000101, 0x00000111, 0x10000101, 0x00000101,
    0x50000001, 0x00040001, 0x10030001, 0x00030001, 0x20020001, 0x01020001, 0x10020001, 0x00020001,
    0x30010001, 0x02010001, 0x11010001, 0x01010001, 0x20010001, 0x00010011, 0x10010001, 0x00010001,
    0x40000001, 0x03000001, 0x12000001, 0x02000001, 0x21000001, 0x01000011, 0x11000001, 0x01000001,
    0x30000001, 0x00000021, 0x10000011, 0x00000011, 0x20000001, 0x00001001, 0x10000001, 0x00000001,
    0x70000000, 0x00000600, 0x10000500, 0x00000500, 0x20000400, 0x00010400, 0x10000400, 0x00000400,
    0x30000300, 0x00020300, 0x10010300, 0x00010300, 0x20000300, 0x01000300, 0x10000300, 0x00000300,
    0x40000200, 0x00030200, 0x10020200, 0x00020200, 0x20010200, 0x01010200, 0x10010200, 0x00010200,
    0x30000200, 0x02000200, 0x11000200, 0x01000200, 0x20000200, 0x00000210, 0x10000200, 0x00000200,
    0x50000100, 0x00040100, 0x10030100, 0x00030100, 0x20020100, 0x01020100, 0x10020100, 0x00020100,
    0x30010100, 0x02010100, 0x11010100, 0x01010100, 0x20010100, 0x00010110, 0x10010100, 0x00010100,
    0x40000100, 0x03000100, 0x12000100, 0x02000100, 0x21000100, 0x01000110, 0x11000100, 0x01000100,
    0x30000100, 0x00000120, 0x10000110, 0x00000110, 0x20000100, 0x00001100, 0x10000100, 0x00000100,
    0x60000000, 0x00050000, 0x10040000, 0x00040000, 0x20030000, 0x01030000, 0x10030000, 0x00030000,
    0x30020000, 0x02020000, 0x11020000, 0x01020000, 0x20020000, 0x00020010, 0x10020000, 0x00020000,
    0x40010000, 0x03010000, 0x12010000, 0x02010000, 0x21010000, 0x01010010, 0x11010000, 0x01010000,
    0x30010000, 0x00010020, 0x10010010, 0x00010010, 0x20010000, 0x00011000, 0x10010000, 0x00010000,
    0x50000000, 0x04000000, 0x13000000, 0x03000000, 0x22000000, 0x02000010, 0x12000000, 0x02000000,
    0x31000000, 0x01000020, 0x11000010, 0x01000010, 0x21000000, 0x01001000, 0x11000000, 0x01000000,
    0x40000000, 0x00000030, 0x10000020, 0x00000020, 0x20000010, 0x00001010, 0x10000010, 0x00000010,
    0x30000000, 0x00002000, 0x10001000, 0x00001000, 0x20000000, 0x00100000, 0x10000000, 0x00000000,
];

const K_RICE_CODE_BITS_2_LEN: [u8; 256] = [
    0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3, 3, 4, 1, 2, 2, 3, 2, 3, 3, 4, 2, 3, 3, 4, 3, 4, 4, 5,
    1, 2, 2, 3, 2, 3, 3, 4, 2, 3, 3, 4, 3, 4, 4, 5, 2, 3, 3, 4, 3, 4, 4, 5, 3, 4, 4, 5, 4, 5, 5, 6,
    1, 2, 2, 3, 2, 3, 3, 4, 2, 3, 3, 4, 3, 4, 4, 5, 2, 3, 3, 4, 3, 4, 4, 5, 3, 4, 4, 5, 4, 5, 5, 6,
    2, 3, 3, 4, 3, 4, 4, 5, 3, 4, 4, 5, 4, 5, 5, 6, 3, 4, 4, 5, 4, 5, 5, 6, 4, 5, 5, 6, 5, 6, 6, 7,
    1, 2, 2, 3, 2, 3, 3, 4, 2, 3, 3, 4, 3, 4, 4, 5, 2, 3, 3, 4, 3, 4, 4, 5, 3, 4, 4, 5, 4, 5, 5, 6,
    2, 3, 3, 4, 3, 4, 4, 5, 3, 4, 4, 5, 4, 5, 5, 6, 3, 4, 4, 5, 4, 5, 5, 6, 4, 5, 5, 6, 5, 6, 6, 7,
    2, 3, 3, 4, 3, 4, 4, 5, 3, 4, 4, 5, 4, 5, 5, 6, 3, 4, 4, 5, 4, 5, 5, 6, 4, 5, 5, 6, 5, 6, 6, 7,
    3, 4, 4, 5, 4, 5, 5, 6, 4, 5, 5, 6, 5, 6, 6, 7, 4, 5, 5, 6, 5, 6, 6, 7, 5, 6, 6, 7, 6, 7, 7, 8,
];

const BITMASKS: [u32; 32] = [
    0x1, 0x3, 0x7, 0xf, 0x1f, 0x3f, 0x7f, 0xff, 0x1ff, 0x3ff, 0x7ff, 0xfff, 0x1fff, 0x3fff, 0x7fff,
    0xffff, 0x1ffff, 0x3ffff, 0x7ffff, 0xfffff, 0x1fffff, 0x3fffff, 0x7fffff, 0xffffff, 0x1ffffff,
    0x3ffffff, 0x7ffffff, 0xfffffff, 0x1fffffff, 0x3fffffff, 0x7fffffff, 0xffffffff,
];

const CODE_PREFIX_INIT: [u32; 12] = [
    0x0, 0x0, 0x2, 0x6, 0xE, 0x1E, 0x3E, 0x7E, 0xFE, 0x1FE, 0x2FE, 0x3FE,
];

fn decode_golomb_rice_lengths(dst: &mut [u8], size: usize, br: &mut BitReader2<'_>) -> bool {
    if br.pos >= br.buf.len() {
        return false;
    }
    let mut count = -br.bitpos;
    let mut v = u32::from(br.buf[br.pos]) & (255u32 >> (br.bitpos as u32));
    br.pos += 1;
    let mut d = 0usize;
    loop {
        if v == 0 {
            count += 8;
        } else {
            let x = K_RICE_CODE_BITS_2_VALUE[v as usize];
            let lo = (count as u32).wrapping_add(x & 0x0f0f0f0f);
            let hi = (x >> 4) & 0x0f0f0f0f;
            dst[d..d + 4].copy_from_slice(&lo.to_le_bytes());
            dst[d + 4..d + 8].copy_from_slice(&hi.to_le_bytes());
            d += usize::from(K_RICE_CODE_BITS_2_LEN[v as usize]);
            if d >= size {
                break;
            }
            count = (x >> 28) as i32;
        }
        if br.pos >= br.buf.len() {
            return false;
        }
        v = u32::from(br.buf[br.pos]);
        br.pos += 1;
    }
    if d > size {
        let mut n = d - size;
        while n > 0 {
            v &= v - 1;
            n -= 1;
        }
    }
    let mut bitpos = 0i32;
    if (v & 1) == 0 {
        br.pos -= 1;
        bitpos = 8 - bsf(v);
    }
    br.bitpos = bitpos;
    true
}

fn decode_golomb_rice_bits(
    dst: &mut [u8],
    size: usize,
    bitcount: u32,
    br: &mut BitReader2<'_>,
) -> bool {
    if bitcount == 0 {
        return true;
    }
    let bits_req = (br.bitpos as usize) + (bitcount as usize) * size;
    let bytes_req = (bits_req + 7) >> 3;
    if bytes_req > br.buf.len().saturating_sub(br.pos) {
        return false;
    }
    let p = br.pos;
    let mut bitpos = br.bitpos as usize;
    br.pos = p + (bits_req >> 3);
    br.bitpos = (bits_req & 7) as i32;

    for item in dst.iter_mut().take(size) {
        let mut val = 0u32;
        let mut cur_p = p + (bitpos >> 3);
        let mut cur_b = bitpos & 7;
        let mut rem = bitcount as usize;
        while rem > 0 {
            let avail = (8 - cur_b).min(rem);
            let chunk = (u32::from(br.buf[cur_p]) >> (8 - cur_b - avail)) & ((1u32 << avail) - 1);
            val = (val << avail) | chunk;
            cur_b += avail;
            if cur_b == 8 {
                cur_b = 0;
                cur_p += 1;
            }
            rem -= avail;
        }
        *item = ((u32::from(*item) << bitcount) | val) as u8;
        bitpos += bitcount as usize;
    }
    true
}

#[derive(Clone, Copy, Default)]
struct HuffRange {
    symbol: u16,
    num: u16,
}

fn huff_convert_to_ranges(
    rng: &mut [HuffRange],
    num_symbols: i32,
    p: i32,
    symlen: &[u8],
    br: &mut BitReader<'_>,
) -> i32 {
    let num_ranges = (p >> 1) as usize;
    let mut sym_idx = 0i32;
    let mut sl_pos = 0usize;

    if (p & 1) != 0 {
        br.refill();
        let v = i32::from(symlen[sl_pos]);
        sl_pos += 1;
        if v >= 8 {
            return -1;
        }
        sym_idx = br.read_bits_no_refill(v + 1) + (1 << (v + 1)) - 1;
    }

    let mut syms_used = 0i32;
    for r in rng.iter_mut().take(num_ranges) {
        br.refill();
        let v = i32::from(symlen[sl_pos]);
        if v >= 9 {
            return -1;
        }
        let num = br.read_bits_no_refill_zero(v) + (1 << v);
        let v2 = i32::from(symlen[sl_pos + 1]);
        if v2 >= 8 {
            return -1;
        }
        let space = br.read_bits_no_refill(v2 + 1) + (1 << (v2 + 1)) - 1;
        *r = HuffRange {
            symbol: sym_idx as u16,
            num: num as u16,
        };
        syms_used += num;
        sym_idx += num + space;
        sl_pos += 2;
    }

    if sym_idx >= 256 || syms_used >= num_symbols || sym_idx + num_symbols - syms_used > 256 {
        return -1;
    }
    rng[num_ranges] = HuffRange {
        symbol: sym_idx as u16,
        num: (num_symbols - syms_used) as u16,
    };
    (num_ranges + 1) as i32
}

fn huff_read_code_lengths_old(
    br: &mut BitReader<'_>,
    syms: &mut [u8],
    code_prefix: &mut [u32; 12],
) -> i32 {
    if br.read_bit_no_refill() != 0 {
        let mut avg_bits_x4 = 32i32;
        let forced_bits = br.read_bits_no_refill(2);
        let thres = 1u32 << (31 - (20 >> forced_bits));
        let mut sym = 0i32;
        let mut num_symbols = 0i32;
        let mut skip = br.read_bit() != 0;
        loop {
            if !skip {
                if (br.bits & 0xff00_0000) == 0 {
                    return -1;
                }
                let lz = br.bits.leading_zeros() as i32;
                sym += br.read_bits_no_refill(2 * (lz + 1)) - 2 + 1;
                if sym >= 256 {
                    break;
                }
            }
            skip = false;
            br.refill();
            if (br.bits & 0xff00_0000) == 0 {
                return -1;
            }
            let mut lz = br.bits.leading_zeros() as i32;
            let mut n = br.read_bits_no_refill(2 * (lz + 1)) - 2 + 1;
            if sym + n > 256 {
                return -1;
            }
            br.refill();
            num_symbols += n;
            while n > 0 {
                if br.bits < thres {
                    return -1;
                }
                lz = br.bits.leading_zeros() as i32;
                let v = br.read_bits_no_refill(lz + forced_bits + 1) + ((lz - 1) << forced_bits);
                let codelen = (-(v & 1) ^ (v >> 1)) + ((avg_bits_x4 + 2) >> 2);
                if !(1..=11).contains(&codelen) {
                    return -1;
                }
                avg_bits_x4 = codelen + ((3 * avg_bits_x4 + 2) >> 2);
                br.refill();
                syms[code_prefix[codelen as usize] as usize] = sym as u8;
                code_prefix[codelen as usize] += 1;
                sym += 1;
                n -= 1;
            }
            if sym == 256 {
                break;
            }
        }
        if sym == 256 && num_symbols >= 2 {
            return num_symbols;
        }
        return -1;
    }

    let num_symbols = br.read_bits_no_refill(8);
    if num_symbols == 0 {
        return -1;
    }
    if num_symbols == 1 {
        syms[0] = br.read_bits_no_refill(8) as u8;
    } else {
        let codelen_bits = br.read_bits_no_refill(3);
        if codelen_bits > 4 {
            return -1;
        }
        for _ in 0..num_symbols {
            br.refill();
            let sym = br.read_bits_no_refill(8);
            let codelen = br.read_bits_no_refill_zero(codelen_bits) + 1;
            if codelen > 11 {
                return -1;
            }
            syms[code_prefix[codelen as usize] as usize] = sym as u8;
            code_prefix[codelen as usize] += 1;
        }
    }
    num_symbols
}

fn huff_read_code_lengths_new(
    br: &mut BitReader<'_>,
    syms: &mut [u8],
    code_prefix: &mut [u32; 12],
) -> i32 {
    let forced_bits = br.read_bits_no_refill(2);
    let num_symbols = br.read_bits_no_refill(8) + 1;
    let fluff = br.read_fluff(num_symbols);

    let mut code_len = [0u8; 544];
    let back_bytes = ((24 - br.bitpos + 7) as u32 >> 3) as isize;
    let mut br2 = BitReader2 {
        buf: br.buf,
        pos: (br.pos - back_bytes) as usize,
        bitpos: (br.bitpos - 24) & 7,
    };
    let total = (num_symbols + fluff) as usize;
    if !decode_golomb_rice_lengths(&mut code_len, total, &mut br2) {
        return -1;
    }
    let clear_end = (total + 16).min(code_len.len());
    code_len[total..clear_end].fill(0);
    if !decode_golomb_rice_bits(&mut code_len, num_symbols as usize, forced_bits as u32, &mut br2) {
        return -1;
    }

    br.bitpos = 24;
    br.pos = br2.pos as isize;
    br.bits = 0;
    br.refill();
    br.bits = br.bits.wrapping_shl(br2.bitpos as u32);
    br.bitpos += br2.bitpos;

    let mut running_sum = 0x1ei32;
    for cl_item in code_len.iter_mut().take(num_symbols as usize) {
        let mut v = i32::from(*cl_item);
        v = -(v & 1) ^ (v >> 1);
        let cl = v + (running_sum >> 2) + 1;
        if !(1..=11).contains(&cl) {
            return -1;
        }
        *cl_item = cl as u8;
        running_sum += v;
    }

    let mut rng = [HuffRange::default(); 128];
    let ranges = huff_convert_to_ranges(
        &mut rng,
        num_symbols,
        fluff,
        &code_len[num_symbols as usize..],
        br,
    );
    if ranges <= 0 {
        return -1;
    }
    let mut cp = 0usize;
    for r in rng.iter().take(ranges as usize) {
        let mut sym = i32::from(r.symbol);
        let mut n = i32::from(r.num);
        while n > 0 {
            let cl = code_len[cp] as usize;
            cp += 1;
            syms[code_prefix[cl] as usize] = sym as u8;
            code_prefix[cl] += 1;
            sym += 1;
            n -= 1;
        }
    }
    num_symbols
}

struct HuffRevLut {
    bits2len: [u8; 2048],
    bits2sym: [u8; 2048],
}

fn huff_make_rev_lut(
    prefix_org: &[u32; 12],
    prefix_cur: &[u32; 12],
    syms: &[u8],
) -> Option<HuffRevLut> {
    let mut fwd_len = [0u8; 2048];
    let mut fwd_sym = [0u8; 2048];
    let mut curr_slot = 0u32;

    for i in 1u32..11 {
        let start = prefix_org[i as usize];
        let count = prefix_cur[i as usize].wrapping_sub(start);
        if count == 0 {
            continue;
        }
        let step_size = 1u32 << (11 - i);
        let num_to_set = count << (11 - i);
        if curr_slot + num_to_set > 2048 {
            return None;
        }
        for k in 0..num_to_set {
            fwd_len[(curr_slot + k) as usize] = i as u8;
        }
        let mut p = curr_slot;
        for j in 0..count {
            let sym = syms[(start + j) as usize];
            for k in 0..step_size {
                fwd_sym[(p + k) as usize] = sym;
            }
            p += step_size;
        }
        curr_slot += num_to_set;
    }
    let count11 = prefix_cur[11].wrapping_sub(prefix_org[11]);
    if count11 != 0 {
        if curr_slot + count11 > 2048 {
            return None;
        }
        for k in 0..count11 {
            fwd_len[(curr_slot + k) as usize] = 11;
            fwd_sym[(curr_slot + k) as usize] = syms[(prefix_org[11] + k) as usize];
        }
        curr_slot += count11;
    }
    if curr_slot != 2048 {
        return None;
    }
    let mut lut = HuffRevLut {
        bits2len: [0u8; 2048],
        bits2sym: [0u8; 2048],
    };
    for i in 0u32..2048 {
        let rev = reverse_bits_11(i) as usize;
        lut.bits2len[rev] = fwd_len[i as usize];
        lut.bits2sym[rev] = fwd_sym[i as usize];
    }
    Some(lut)
}

fn decode_bytes_core(
    dst: &mut [u8],
    src: &[u8],
    mut s: isize,
    mut s_mid: isize,
    mut s_end: isize,
    lut: &HuffRevLut,
) -> bool {
    if s > s_mid {
        return false;
    }
    let s_mid_org = s_mid;
    let mut src_bits = 0u32;
    let mut src_mid_bits = 0u32;
    let mut src_end_bits = 0u32;
    let mut src_bp = 0i32;
    let mut src_mid_bp = 0i32;
    let mut src_end_bp = 0i32;
    let mut d = 0usize;
    let dst_len = dst.len();

    if s_end - s_mid >= 4 && dst_len >= 6 {
        let limit = dst_len - 5;
        s_end -= 4;
        while d < limit && s <= s_mid && s_mid <= s_end {
            src_bits |= read_u32_le(src, s as usize) << (src_bp as u32);
            s += ((31 - src_bp) >> 3) as isize;
            src_end_bits |= read_u32_be(src, s_end as usize) << (src_end_bp as u32);
            s_end -= ((31 - src_end_bp) >> 3) as isize;
            src_mid_bits |= read_u32_le(src, s_mid as usize) << (src_mid_bp as u32);
            s_mid += ((31 - src_mid_bp) >> 3) as isize;

            src_bp |= 0x18;
            src_end_bp |= 0x18;
            src_mid_bp |= 0x18;

            let mut k = (src_bits & 0x7FF) as usize;
            let mut n = i32::from(lut.bits2len[k]);
            src_bits >>= n as u32;
            src_bp -= n;
            dst[d] = lut.bits2sym[k];

            k = (src_end_bits & 0x7FF) as usize;
            n = i32::from(lut.bits2len[k]);
            src_end_bits >>= n as u32;
            src_end_bp -= n;
            dst[d + 1] = lut.bits2sym[k];

            k = (src_mid_bits & 0x7FF) as usize;
            n = i32::from(lut.bits2len[k]);
            src_mid_bits >>= n as u32;
            src_mid_bp -= n;
            dst[d + 2] = lut.bits2sym[k];

            k = (src_bits & 0x7FF) as usize;
            n = i32::from(lut.bits2len[k]);
            src_bits >>= n as u32;
            src_bp -= n;
            dst[d + 3] = lut.bits2sym[k];

            k = (src_end_bits & 0x7FF) as usize;
            n = i32::from(lut.bits2len[k]);
            src_end_bits >>= n as u32;
            src_end_bp -= n;
            dst[d + 4] = lut.bits2sym[k];

            k = (src_mid_bits & 0x7FF) as usize;
            n = i32::from(lut.bits2len[k]);
            src_mid_bits >>= n as u32;
            src_mid_bp -= n;
            dst[d + 5] = lut.bits2sym[k];

            d += 6;
        }
        s_end += 4;
        s -= (src_bp >> 3) as isize;
        src_bp &= 7;
        s_end += (src_end_bp >> 3) as isize;
        src_end_bp &= 7;
        s_mid -= (src_mid_bp >> 3) as isize;
        src_mid_bp &= 7;
    }

    while d < dst_len {
        if s_mid - s <= 1 {
            if s_mid - s == 1 {
                src_bits |= u32::from(src[s as usize]) << (src_bp as u32);
            }
        } else {
            src_bits |= u32::from(read_u16_le(src, s as usize)) << (src_bp as u32);
        }
        let mut k = (src_bits & 0x7FF) as usize;
        let mut n = i32::from(lut.bits2len[k]);
        src_bp -= n;
        src_bits >>= n as u32;
        dst[d] = lut.bits2sym[k];
        d += 1;
        s += ((7 - src_bp) >> 3) as isize;
        src_bp &= 7;

        if d < dst_len {
            if s_end - s_mid <= 1 {
                if s_end - s_mid == 1 {
                    src_end_bits |= u32::from(src[s_mid as usize]) << (src_end_bp as u32);
                    src_mid_bits |= u32::from(src[s_mid as usize]) << (src_mid_bp as u32);
                }
            } else {
                let v = u32::from(read_u16_le(src, (s_end - 2) as usize));
                src_end_bits |= (((v >> 8) | (v << 8)) & 0xffff) << (src_end_bp as u32);
                src_mid_bits |= u32::from(read_u16_le(src, s_mid as usize)) << (src_mid_bp as u32);
            }
            k = (src_end_bits & 0x7FF) as usize;
            n = i32::from(lut.bits2len[k]);
            dst[d] = lut.bits2sym[k];
            d += 1;
            src_end_bp -= n;
            src_end_bits >>= n as u32;
            s_end -= ((7 - src_end_bp) >> 3) as isize;
            src_end_bp &= 7;

            if d < dst_len {
                k = (src_mid_bits & 0x7FF) as usize;
                n = i32::from(lut.bits2len[k]);
                dst[d] = lut.bits2sym[k];
                d += 1;
                src_mid_bp -= n;
                src_mid_bits >>= n as u32;
                s_mid += ((7 - src_mid_bp) >> 3) as isize;
                src_mid_bp &= 7;
            }
        }
        if s > s_mid || s_mid > s_end {
            return false;
        }
    }
    s == s_mid_org && s_end == s_mid
}

fn decode_bytes_type12(src: &[u8], dst: &mut [u8], typ: i32) -> isize {
    let mut br = BitReader::new(src, 0, src.len());
    let mut code_prefix = CODE_PREFIX_INIT;
    let mut syms = [0u8; 1280];

    let num_syms = if br.read_bit_no_refill() == 0 {
        huff_read_code_lengths_old(&mut br, &mut syms, &mut code_prefix)
    } else if br.read_bit_no_refill() == 0 {
        huff_read_code_lengths_new(&mut br, &mut syms, &mut code_prefix)
    } else {
        return -1;
    };
    if num_syms < 1 {
        return -1;
    }
    let pos_i = br.pos - ((24 - br.bitpos) / 8) as isize;
    if pos_i < 0 {
        return -1;
    }
    let mut pos = pos_i as usize;
    if num_syms == 1 {
        dst.fill(syms[0]);
        return src.len() as isize;
    }

    let Some(rev_lut) = huff_make_rev_lut(&CODE_PREFIX_INIT, &code_prefix, &syms) else {
        return -1;
    };

    if typ == 1 {
        if pos + 3 > src.len() {
            return -1;
        }
        let split_mid = usize::from(read_u16_le(src, pos));
        pos += 2;
        if pos + split_mid > src.len() {
            return -1;
        }
        if !decode_bytes_core(
            dst,
            src,
            pos as isize,
            (pos + split_mid) as isize,
            src.len() as isize,
            &rev_lut,
        ) {
            return -1;
        }
    } else {
        if pos + 6 > src.len() {
            return -1;
        }
        let half = (dst.len() + 1) >> 1;
        let split_mid = (read_u32_le(src, pos) & 0xFF_FFFF) as usize;
        pos += 3;
        if split_mid > src.len() - pos {
            return -1;
        }
        let src_mid = pos + split_mid;
        let split_left = usize::from(read_u16_le(src, pos));
        pos += 2;
        if src_mid - pos < split_left + 2 || src.len() - src_mid < 3 {
            return -1;
        }
        let split_right = usize::from(read_u16_le(src, src_mid));
        if src.len() - (src_mid + 2) < split_right + 2 {
            return -1;
        }
        if !decode_bytes_core(
            &mut dst[..half],
            src,
            pos as isize,
            (pos + split_left) as isize,
            src_mid as isize,
            &rev_lut,
        ) {
            return -1;
        }
        if !decode_bytes_core(
            &mut dst[half..],
            src,
            (src_mid + 2) as isize,
            (src_mid + 2 + split_right) as isize,
            src.len() as isize,
            &rev_lut,
        ) {
            return -1;
        }
    }
    src.len() as isize
}

fn get_block_size(src: &[u8], dest_capacity: usize) -> Option<(usize, usize)> {
    if src.len() < 2 {
        return None;
    }
    let chunk_type = (src[0] >> 4) & 0x7;
    if chunk_type == 0 {
        let (src_size, hdr) = if src[0] >= 0x80 {
            (((usize::from(src[0]) << 8) | usize::from(src[1])) & 0xFFF, 2)
        } else {
            if src.len() < 3 {
                return None;
            }
            let sz = (usize::from(src[0]) << 16) | (usize::from(src[1]) << 8) | usize::from(src[2]);
            if (sz & !0x3ffff) != 0 {
                return None;
            }
            (sz, 3)
        };
        if src_size > dest_capacity || src.len() - hdr < src_size {
            return None;
        }
        return Some((hdr + src_size, src_size));
    }
    if chunk_type >= 6 {
        return None;
    }
    let (src_size, dst_size, hdr) = if src[0] >= 0x80 {
        if src.len() < 3 {
            return None;
        }
        let v = (u32::from(src[0]) << 16) | (u32::from(src[1]) << 8) | u32::from(src[2]);
        let ss = (v & 0x3ff) as usize;
        let ds = ss + (((v >> 10) & 0x3ff) as usize) + 1;
        (ss, ds, 3)
    } else {
        if src.len() < 5 {
            return None;
        }
        let v = (u32::from(src[1]) << 24)
            | (u32::from(src[2]) << 16)
            | (u32::from(src[3]) << 8)
            | u32::from(src[4]);
        let ss = (v & 0x3ffff) as usize;
        let ds = ((((v >> 18) | (u32::from(src[0]) << 14)) & 0x3FFFF) as usize) + 1;
        if ss >= ds {
            return None;
        }
        (ss, ds, 5)
    };
    if src.len() - hdr < src_size || dst_size > dest_capacity {
        return None;
    }
    Some((src_size, dst_size))
}

/// Decodes a Kraken entropy-coded byte stream into a newly allocated Vec (or slices into `src` if raw).
pub fn decode_bytes_vec(src: &[u8], max_dst: usize) -> Option<(Vec<u8>, usize)> {
    if src.len() < 2 {
        return None;
    }
    let chunk_type = (src[0] >> 4) & 0x7;
    if chunk_type == 0 {
        let (src_size, hdr) = if src[0] >= 0x80 {
            (((usize::from(src[0]) << 8) | usize::from(src[1])) & 0xFFF, 2)
        } else {
            if src.len() < 3 {
                return None;
            }
            let sz = (usize::from(src[0]) << 16) | (usize::from(src[1]) << 8) | usize::from(src[2]);
            if (sz & !0x3ffff) != 0 {
                return None;
            }
            (sz, 3)
        };
        if src_size > max_dst || src.len() - hdr < src_size {
            return None;
        }
        return Some((src[hdr..hdr + src_size].to_vec(), hdr + src_size));
    }

    let (src_size, dst_size, hdr) = if src[0] >= 0x80 {
        if src.len() < 3 {
            return None;
        }
        let v = (u32::from(src[0]) << 16) | (u32::from(src[1]) << 8) | u32::from(src[2]);
        let ss = (v & 0x3ff) as usize;
        let ds = ss + (((v >> 10) & 0x3ff) as usize) + 1;
        (ss, ds, 3)
    } else {
        if src.len() < 5 {
            return None;
        }
        let v = (u32::from(src[1]) << 24)
            | (u32::from(src[2]) << 16)
            | (u32::from(src[3]) << 8)
            | u32::from(src[4]);
        let ss = (v & 0x3ffff) as usize;
        let ds = ((((v >> 18) | (u32::from(src[0]) << 14)) & 0x3FFFF) as usize) + 1;
        if ss >= ds {
            return None;
        }
        (ss, ds, 5)
    };
    if src.len() - hdr < src_size || dst_size > max_dst {
        return None;
    }

    let payload = &src[hdr..hdr + src_size];
    let mut dst = vec![0u8; dst_size];
    let used = match chunk_type {
        1 => decode_tans(payload, &mut dst),
        2 | 4 => decode_bytes_type12(payload, &mut dst, i32::from(chunk_type >> 1)),
        3 => decode_rle(payload, &mut dst),
        5 => decode_recursive(payload, &mut dst),
        _ => return None,
    };
    if used != src_size as isize {
        return None;
    }
    Some((dst, hdr + src_size))
}

fn decode_bytes_into(dst_buf: &mut [u8], src: &[u8]) -> Option<(usize, usize)> {
    let (vec, consumed) = decode_bytes_vec(src, dst_buf.len())?;
    let n = vec.len();
    dst_buf[..n].copy_from_slice(&vec);
    Some((n, consumed))
}

fn decode_multi_array(src: &[u8], dst: &mut [u8], array_count: usize) -> Option<(usize, usize)> {
    if src.len() < 4 {
        return None;
    }
    let mut pos = 0usize;
    let first = src[pos];
    pos += 1;
    if (first & 0x80) == 0 {
        return None;
    }
    let num_arrays = usize::from(first & 0x3f);

    if num_arrays == 0 {
        let mut d = 0usize;
        let mut total_size = 0usize;
        for _ in 0..array_count {
            let (n_out, n_in) = decode_bytes_into(&mut dst[d..], &src[pos..])?;
            d += n_out;
            pos += n_in;
            total_size += n_out;
        }
        return Some((total_size, pos));
    }

    let mut entropy_data: Vec<Vec<u8>> = Vec::with_capacity(num_arrays);
    let mut entropy_pos: Vec<usize> = vec![0; num_arrays];
    let mut total_size = 0usize;
    for _ in 0..num_arrays {
        let (chunk, n_in) = decode_bytes_vec(&src[pos..], dst.len().max(0x6C000))?;
        total_size += chunk.len();
        entropy_data.push(chunk);
        pos += n_in;
    }

    if src.len() - pos < 3 {
        return None;
    }
    let q = usize::from(read_u16_le(src, pos));
    pos += 2;

    let (_, num_indexes) = get_block_size(&src[pos..], total_size)?;
    let mut num_lens = num_indexes.checked_sub(array_count)?;
    if num_lens < 1 {
        return None;
    }

    let mut interval_len_log2 = vec![0u8; num_indexes];
    let mut interval_indexes = vec![0u8; num_indexes];

    if (q & 0x8000) != 0 {
        let (n_out, n_in) = decode_bytes_into(&mut interval_indexes, &src[pos..])?;
        if n_out != num_indexes {
            return None;
        }
        pos += n_in;
        for i in 0..num_indexes {
            let t = interval_indexes[i];
            interval_len_log2[i] = t >> 4;
            interval_indexes[i] = t & 0xF;
        }
        num_lens = num_indexes;
    } else {
        let ll_chunk = num_indexes - array_count;
        let (n_out, n_in) = decode_bytes_into(&mut interval_indexes, &src[pos..])?;
        if n_out != num_indexes {
            return None;
        }
        pos += n_in;
        let (n_out2, n_in2) = decode_bytes_into(&mut interval_len_log2[..ll_chunk], &src[pos..])?;
        if n_out2 != ll_chunk {
            return None;
        }
        pos += n_in2;
        for &v in &interval_len_log2[..ll_chunk] {
            if v > 16 {
                return None;
            }
        }
    }

    let varbits_comp_len = q & 0x3FFF;
    if src.len() - pos < varbits_comp_len {
        return None;
    }
    let mut decoded_intervals = vec![0u32; num_lens];
    let mut f = pos;
    let mut bits_f = 0u32;
    let mut bits_b = 0u32;
    let mut bitpos_f = 24i32;
    let mut bitpos_b = 24i32;
    let src_end_actual = pos + varbits_comp_len;
    let mut b = src_end_actual;

    let mut i = 0usize;
    while i + 2 <= num_lens {
        bits_f |= read_u32_be(src, f) >> ((24 - bitpos_f) as u32);
        f += ((bitpos_f + 7) >> 3) as usize;
        bits_b |= read_u32_le_back(src, b) >> ((24 - bitpos_b) as u32);
        b = b.wrapping_sub(((bitpos_b + 7) >> 3) as usize);

        let nb_f = usize::from(interval_len_log2[i]);
        let nb_b = usize::from(interval_len_log2[i + 1]);
        bits_f = (bits_f | 1).rotate_left(nb_f as u32);
        bitpos_f += (nb_f as i32) - 8 * ((bitpos_f + 7) >> 3);
        bits_b = (bits_b | 1).rotate_left(nb_b as u32);
        bitpos_b += (nb_b as i32) - 8 * ((bitpos_b + 7) >> 3);

        let val_f = bits_f & BITMASKS[nb_f];
        bits_f &= !BITMASKS[nb_f];
        let val_b = bits_b & BITMASKS[nb_b];
        bits_b &= !BITMASKS[nb_b];
        decoded_intervals[i] = val_f;
        decoded_intervals[i + 1] = val_b;
        i += 2;
    }
    if i < num_lens {
        bits_f |= read_u32_be(src, f) >> ((24 - bitpos_f) as u32);
        let nb_f = usize::from(interval_len_log2[i]);
        bits_f = (bits_f | 1).rotate_left(nb_f as u32);
        decoded_intervals[i] = bits_f & BITMASKS[nb_f];
    }

    if interval_indexes[num_indexes - 1] != 0 {
        return None;
    }
    let mut indi = 0usize;
    let mut leni = 0usize;
    let inc_leni = if (q & 0x8000) != 0 { 1 } else { 0 };
    let mut d = 0usize;
    for _ in 0..array_count {
        if indi >= num_indexes {
            return None;
        }
        loop {
            let source = usize::from(interval_indexes[indi]);
            indi += 1;
            if source == 0 {
                break;
            }
            if source > num_arrays || leni >= num_lens {
                return None;
            }
            let cur_len = decoded_intervals[leni] as usize;
            leni += 1;
            let ep = entropy_pos[source - 1];
            let ed = &entropy_data[source - 1];
            if cur_len > ed.len() - ep || cur_len > dst.len() - d {
                return None;
            }
            dst[d..d + cur_len].copy_from_slice(&ed[ep..ep + cur_len]);
            entropy_pos[source - 1] += cur_len;
            d += cur_len;
        }
        leni += inc_leni;
    }
    if indi != num_indexes || leni != num_lens {
        return None;
    }
    for idx in 0..num_arrays {
        if entropy_pos[idx] != entropy_data[idx].len() {
            return None;
        }
    }
    Some((total_size, src_end_actual))
}

fn decode_recursive(src: &[u8], dst: &mut [u8]) -> isize {
    if src.len() < 6 {
        return -1;
    }
    let mut n = usize::from(src[0] & 0x7f);
    if n < 2 {
        return -1;
    }
    if (src[0] & 0x80) == 0 {
        let mut pos = 1usize;
        let mut d = 0usize;
        while n > 0 {
            let Some((n_out, used)) = decode_bytes_into(&mut dst[d..], &src[pos..]) else {
                return -1;
            };
            d += n_out;
            pos += used;
            n -= 1;
        }
        if d != dst.len() {
            return -1;
        }
        return pos as isize;
    }
    let Some((total, used)) = decode_multi_array(src, dst, 1) else {
        return -1;
    };
    if total != dst.len() {
        return -1;
    }
    used as isize
}

fn decode_rle(src: &[u8], dst: &mut [u8]) -> isize {
    if src.len() <= 1 {
        if src.len() != 1 {
            return -1;
        }
        dst.fill(src[0]);
        return 1;
    }
    let owned_cmd: Vec<u8>;
    let cmd_buf: &[u8] = if src[0] != 0 {
        let Some((mut out, n)) = decode_bytes_vec(src, 0x6C000) else {
            return -1;
        };
        if n == 0 {
            return -1;
        }
        out.extend_from_slice(&src[n..]);
        owned_cmd = out;
        &owned_cmd
    } else {
        &src[1..]
    };

    let mut cp = 0usize;
    let mut cp_end = cmd_buf.len();
    let mut d = 0usize;
    let dst_end = dst.len();
    let mut rle_byte = 0u8;

    while cp < cp_end {
        let cmd = u32::from(cmd_buf[cp_end - 1]);
        if cmd.wrapping_sub(1) >= 0x2f {
            cp_end -= 1;
            let n_copy = ((!cmd) & 0xF) as usize;
            let n_rle = (cmd >> 4) as usize;
            if dst_end - d < n_copy + n_rle || cp_end - cp < n_copy {
                return -1;
            }
            dst[d..d + n_copy].copy_from_slice(&cmd_buf[cp..cp + n_copy]);
            cp += n_copy;
            d += n_copy;
            dst[d..d + n_rle].fill(rle_byte);
            d += n_rle;
        } else if cmd >= 0x10 {
            if cp_end - cp < 2 {
                return -1;
            }
            let data = i32::from(read_u16_le(cmd_buf, cp_end - 2)) - 4096;
            cp_end -= 2;
            let n_copy = (data & 0x3F) as usize;
            let n_rle = (data >> 6) as usize;
            if dst_end - d < n_copy + n_rle || cp_end - cp < n_copy {
                return -1;
            }
            dst[d..d + n_copy].copy_from_slice(&cmd_buf[cp..cp + n_copy]);
            cp += n_copy;
            d += n_copy;
            dst[d..d + n_rle].fill(rle_byte);
            d += n_rle;
        } else if cmd == 1 {
            if cp >= cp_end - 1 {
                return -1;
            }
            rle_byte = cmd_buf[cp];
            cp += 1;
            cp_end -= 1;
        } else if cmd >= 9 {
            if cp_end - cp < 2 {
                return -1;
            }
            let n_rle = ((i32::from(read_u16_le(cmd_buf, cp_end - 2)) - 0x8ff) * 128) as usize;
            cp_end -= 2;
            if dst_end - d < n_rle {
                return -1;
            }
            dst[d..d + n_rle].fill(rle_byte);
            d += n_rle;
        } else {
            if cp_end - cp < 2 {
                return -1;
            }
            let n_copy = ((i32::from(read_u16_le(cmd_buf, cp_end - 2)) - 511) * 64) as usize;
            cp_end -= 2;
            if cp_end - cp < n_copy || dst_end - d < n_copy {
                return -1;
            }
            dst[d..d + n_copy].copy_from_slice(&cmd_buf[cp..cp + n_copy]);
            d += n_copy;
            cp += n_copy;
        }
    }
    if cp_end != cp || d != dst_end {
        return -1;
    }
    src.len() as isize
}

struct TansData {
    a_used: usize,
    b_used: usize,
    a: [u8; 256],
    b: [u32; 256],
}

#[derive(Clone, Copy, Default)]
struct TansLutEnt {
    x: u32,
    bits_x: u8,
    symbol: u8,
    w: u16,
}

fn tans_decode_table(br: &mut BitReader<'_>, l_bits: i32, td: &mut TansData) -> bool {
    br.refill();
    if br.read_bit_no_refill() != 0 {
        let q = br.read_bits_no_refill(3);
        let num_symbols = br.read_bits_no_refill(8) + 1;
        if num_symbols < 2 {
            return false;
        }
        let fluff = br.read_fluff(num_symbols);
        let total_rice = (fluff + num_symbols) as usize;
        let mut rice = [0u8; 528];
        let back_bytes = ((24 - br.bitpos + 7) as u32 >> 3) as isize;
        let mut br2 = BitReader2 {
            buf: br.buf,
            pos: (br.pos - back_bytes) as usize,
            bitpos: (br.bitpos - 24) & 7,
        };
        if !decode_golomb_rice_lengths(&mut rice, total_rice, &mut br2) {
            return false;
        }
        let clear_end = (total_rice + 16).min(rice.len());
        rice[total_rice..clear_end].fill(0);
        br.bitpos = 24;
        br.pos = br2.pos as isize;
        br.bits = 0;
        br.refill();
        br.bits = br.bits.wrapping_shl(br2.bitpos as u32);
        br.bitpos += br2.bitpos;

        let mut rng = [HuffRange::default(); 133];
        let ranges = huff_convert_to_ranges(
            &mut rng,
            num_symbols,
            fluff,
            &rice[num_symbols as usize..],
            br,
        );
        if ranges < 0 {
            return false;
        }
        br.refill();

        let l = 1i32 << l_bits;
        let mut rice_idx = 0usize;
        let mut average = 6i32;
        let mut sum = 0i32;
        let mut a_idx = 0usize;
        let mut b_idx = 0usize;
        for r in rng.iter().take(ranges as usize) {
            let mut sym = i32::from(r.symbol);
            let mut num = i32::from(r.num);
            while num > 0 {
                br.refill();
                let nextra = q + i32::from(rice[rice_idx]);
                rice_idx += 1;
                if nextra > 15 {
                    return false;
                }
                let mut v = br.read_bits_no_refill_zero(nextra) + (1 << nextra) - (1 << q);
                let avg_div4 = average >> 2;
                let mut limit = 2 * avg_div4;
                if v <= limit {
                    v = avg_div4 + (-(v & 1) ^ ((v as u32) >> 1) as i32);
                }
                if limit > v {
                    limit = v;
                }
                v += 1;
                average += limit - avg_div4;
                if v == 1 {
                    td.a[a_idx] = sym as u8;
                    a_idx += 1;
                } else if v >= 2 {
                    td.b[b_idx] = ((sym as u32) << 16) + (v as u32);
                    b_idx += 1;
                }
                sum += v;
                sym += 1;
                num -= 1;
            }
        }
        td.a_used = a_idx;
        td.b_used = b_idx;
        return sum == l;
    }

    let mut seen = [false; 256];
    let l = 1i32 << l_bits;
    let mut count = br.read_bits_no_refill(3) + 1;
    let bits_per_sym = bsr(l_bits as u32) + 1;
    let max_delta_bits = br.read_bits_no_refill(bits_per_sym);
    if max_delta_bits == 0 || max_delta_bits > l_bits {
        return false;
    }
    let mut weight = 0i32;
    let mut total_weights = 0i32;
    let mut a_idx = 0usize;
    let mut b_idx = 0usize;
    while count > 0 {
        br.refill();
        let sym = br.read_bits_no_refill(8) as usize;
        if seen[sym] {
            return false;
        }
        let delta = br.read_bits_no_refill(max_delta_bits);
        weight += delta;
        if weight == 0 {
            return false;
        }
        seen[sym] = true;
        if weight == 1 {
            td.a[a_idx] = sym as u8;
            a_idx += 1;
        } else {
            td.b[b_idx] = ((sym as u32) << 16) + (weight as u32);
            b_idx += 1;
        }
        total_weights += weight;
        count -= 1;
    }
    br.refill();
    let sym = br.read_bits_no_refill(8) as usize;
    if seen[sym] {
        return false;
    }
    if l - total_weights < weight || l - total_weights <= 1 {
        return false;
    }
    td.b[b_idx] = ((sym as u32) << 16) + ((l - total_weights) as u32);
    b_idx += 1;
    td.a_used = a_idx;
    td.b_used = b_idx;
    td.a[..a_idx].sort_unstable();
    td.b[..b_idx].sort_unstable();
    true
}

fn tans_init_lut(td: &TansData, l_bits: i32, lut: &mut [TansLutEnt]) {
    let l = 1usize << (l_bits as u32);
    let slots_left = l - td.a_used;
    let sa = slots_left >> 2;
    let mut ptr = [0usize; 4];
    ptr[0] = 0;
    let mut sb = sa + usize::from((slots_left & 3) > 0);
    ptr[1] = sb;
    sb += sa + usize::from((slots_left & 3) > 1);
    ptr[2] = sb;
    sb += sa + usize::from((slots_left & 3) > 2);
    ptr[3] = sb;

    for i in 0..td.a_used {
        lut[slots_left + i] = TansLutEnt {
            w: 0,
            bits_x: l_bits as u8,
            symbol: td.a[i],
            x: (l - 1) as u32,
        };
    }

    let mut weights_sum = 0i32;
    for i in 0..td.b_used {
        let weight = (td.b[i] & 0xffff) as i32;
        let symbol = (td.b[i] >> 16) as u8;
        if weight > 4 {
            let sym_bits = bsr(weight as u32);
            let mut z = l_bits - sym_bits;
            let mut le = TansLutEnt {
                symbol,
                bits_x: z as u8,
                x: (1u32 << (z as u32)) - 1,
                w: (((l as i32) - 1) & (weight << z)) as u16,
            };
            let mut add = 1i32 << z;
            let mut x = (1i32 << (sym_bits + 1)) - weight;
            for (j, ptr_j) in ptr.iter_mut().enumerate() {
                let mut dst = *ptr_j;
                let y = (weight + ((weights_sum - (j as i32) - 1) & 3)) >> 2;
                if x >= y {
                    for _ in 0..y {
                        lut[dst] = le;
                        dst += 1;
                        le.w = le.w.wrapping_add(add as u16);
                    }
                    x -= y;
                } else {
                    for _ in 0..x {
                        lut[dst] = le;
                        dst += 1;
                        le.w = le.w.wrapping_add(add as u16);
                    }
                    z -= 1;
                    add >>= 1;
                    le.bits_x = z as u8;
                    le.w = 0;
                    le.x >>= 1;
                    for _ in 0..(y - x) {
                        lut[dst] = le;
                        dst += 1;
                        le.w = le.w.wrapping_add(add as u16);
                    }
                    x = weight;
                }
                *ptr_j = dst;
            }
        } else {
            let mut bits_mask = (((1u32 << (weight as u32)) - 1) << ((weights_sum & 3) as u32))
                | ((((1u32 << (weight as u32)) - 1) << ((weights_sum & 3) as u32)) >> 4);
            let mut ww = weight;
            for _ in 0..weight {
                let idx = bsf(bits_mask) as usize;
                bits_mask &= bits_mask - 1;
                let wb = bsr(ww as u32);
                let shift = (l_bits - wb) as u32;
                lut[ptr[idx]] = TansLutEnt {
                    symbol,
                    bits_x: shift as u8,
                    x: (1u32 << shift) - 1,
                    w: (((l as i32) - 1) & (ww << shift)) as u16,
                };
                ptr[idx] += 1;
                ww += 1;
            }
        }
        weights_sum += weight;
    }
}

fn decode_tans(src: &[u8], dst: &mut [u8]) -> isize {
    if src.len() < 8 || dst.len() < 5 {
        return -1;
    }
    let mut br = BitReader::new(src, 0, src.len());
    if br.read_bit_no_refill() != 0 {
        return -1;
    }
    let l_bits = br.read_bits_no_refill(2) + 8;
    let mut td = TansData {
        a_used: 0,
        b_used: 0,
        a: [0u8; 256],
        b: [0u32; 256],
    };
    if !tans_decode_table(&mut br, l_bits, &mut td) {
        return -1;
    }
    let pos_i = br.pos - ((24 - br.bitpos) / 8) as isize;
    if pos_i < 0 || (pos_i as usize) >= src.len() {
        return -1;
    }
    let pos = pos_i as usize;

    let mut lut = vec![TansLutEnt::default(); 1usize << (l_bits as u32)];
    tans_init_lut(&td, l_bits, &mut lut);

    let l_mask = (1u32 << (l_bits as u32)) - 1;
    let mut ptr_f = pos as isize;
    let mut ptr_b = src.len() as isize;
    let mut bits_f = read_u32_le(src, ptr_f as usize);
    ptr_f += 4;
    let mut bits_b = read_u32_be_back(src, ptr_b as usize);
    ptr_b -= 4;
    let mut bitpos_f = 32i32;
    let mut bitpos_b = 32i32;

    let mut state0 = bits_f & l_mask;
    let mut state1 = bits_b & l_mask;
    bits_f >>= l_bits as u32;
    bitpos_f -= l_bits;
    bits_b >>= l_bits as u32;
    bitpos_b -= l_bits;

    let mut state2 = bits_f & l_mask;
    let mut state3 = bits_b & l_mask;
    bits_f >>= l_bits as u32;
    bitpos_f -= l_bits;
    bits_b >>= l_bits as u32;
    bitpos_b -= l_bits;

    bits_f |= read_u32_le(src, ptr_f as usize) << (bitpos_f as u32);
    ptr_f += ((31 - bitpos_f) >> 3) as isize;
    bitpos_f |= 24;

    let mut state4 = bits_f & l_mask;
    bits_f >>= l_bits as u32;
    bitpos_f -= l_bits;

    ptr_f -= (bitpos_f >> 3) as isize;
    bitpos_f &= 7;
    ptr_b += (bitpos_b >> 3) as isize;
    bitpos_b &= 7;

    if ptr_f > ptr_b {
        return -1;
    }

    let mut d = 0usize;
    let dst_end = dst.len() - 5;

    macro_rules! step_f {
        ($state:ident) => {
            let e = lut[$state as usize];
            dst[d] = e.symbol;
            d += 1;
            bitpos_f -= i32::from(e.bits_x);
            $state = (bits_f & e.x) + u32::from(e.w);
            bits_f >>= u32::from(e.bits_x);
            if d >= dst_end {
                break;
            }
        };
    }
    macro_rules! step_b {
        ($state:ident) => {
            let e = lut[$state as usize];
            dst[d] = e.symbol;
            d += 1;
            bitpos_b -= i32::from(e.bits_x);
            $state = (bits_b & e.x) + u32::from(e.w);
            bits_b >>= u32::from(e.bits_x);
            if d >= dst_end {
                break;
            }
        };
    }

    while d < dst_end {
        bits_f |= read_u32_le(src, ptr_f as usize) << (bitpos_f as u32);
        ptr_f += ((31 - bitpos_f) >> 3) as isize;
        bitpos_f |= 24;
        step_f!(state0);
        step_f!(state1);

        bits_f |= read_u32_le(src, ptr_f as usize) << (bitpos_f as u32);
        ptr_f += ((31 - bitpos_f) >> 3) as isize;
        bitpos_f |= 24;
        step_f!(state2);
        step_f!(state3);

        bits_f |= read_u32_le(src, ptr_f as usize) << (bitpos_f as u32);
        ptr_f += ((31 - bitpos_f) >> 3) as isize;
        bitpos_f |= 24;
        step_f!(state4);

        bits_b |= read_u32_be_back(src, ptr_b as usize) << (bitpos_b as u32);
        ptr_b -= ((31 - bitpos_b) >> 3) as isize;
        bitpos_b |= 24;
        step_b!(state0);
        step_b!(state1);

        bits_b |= read_u32_be_back(src, ptr_b as usize) << (bitpos_b as u32);
        ptr_b -= ((31 - bitpos_b) >> 3) as isize;
        bitpos_b |= 24;
        step_b!(state2);
        step_b!(state3);

        bits_b |= read_u32_be_back(src, ptr_b as usize) << (bitpos_b as u32);
        ptr_b -= ((31 - bitpos_b) >> 3) as isize;
        bitpos_b |= 24;
        step_b!(state4);
    }

    if (ptr_b - ptr_f) + ((bitpos_f >> 3) as isize) + ((bitpos_b >> 3) as isize) != 0 {
        return -1;
    }
    if ((state0 | state1 | state2 | state3 | state4) & !0xFF) != 0 {
        return -1;
    }
    dst[dst_end] = state0 as u8;
    dst[dst_end + 1] = state1 as u8;
    dst[dst_end + 2] = state2 as u8;
    dst[dst_end + 3] = state3 as u8;
    dst[dst_end + 4] = state4 as u8;
    src.len() as isize
}
