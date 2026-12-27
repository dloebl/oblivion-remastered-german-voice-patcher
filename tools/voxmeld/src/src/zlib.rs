//! Pure-Rust RFC 1950 (Zlib) and RFC 1951 (DEFLATE) codec with zero dependencies.

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
    131, 163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

pub fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65521;
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for chunk in data.chunks(5552) {
        for &b in chunk {
            s1 += u32::from(b);
            s2 += s1;
        }
        s1 %= MOD_ADLER;
        s2 %= MOD_ADLER;
    }
    (s2 << 16) | s1
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    bits: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            bits: 0,
        }
    }

    #[inline]
    fn ensure(&mut self, n: u32) {
        while self.bits < n && self.pos < self.data.len() {
            self.buf |= u64::from(self.data[self.pos]) << self.bits;
            self.pos += 1;
            self.bits += 8;
        }
    }

    #[inline]
    fn read_bits(&mut self, n: u32) -> Result<u32, String> {
        if n == 0 {
            return Ok(0);
        }
        self.ensure(n);
        if self.bits < n {
            return Err("unexpected EOF in deflate bitstream".to_string());
        }
        let val = (self.buf & ((1u64 << n) - 1)) as u32;
        self.buf >>= n;
        self.bits -= n;
        Ok(val)
    }

    fn align_byte(&mut self) {
        let drop = self.bits & 7;
        self.buf >>= drop;
        self.bits -= drop;
    }

    fn read_u16_le_aligned(&mut self) -> Result<u16, String> {
        let lo = self.read_bits(8)?;
        let hi = self.read_bits(8)?;
        Ok((lo | (hi << 8)) as u16)
    }

    fn read_exact_aligned(&mut self, n: usize, out: &mut Vec<u8>) -> Result<(), String> {
        // Drain any whole bytes sitting in bit buffer first.
        let mut rem = n;
        while rem > 0 && self.bits >= 8 {
            out.push((self.buf & 0xFF) as u8);
            self.buf >>= 8;
            self.bits -= 8;
            rem -= 1;
        }
        if self.pos + rem > self.data.len() {
            return Err("unexpected EOF in stored deflate block".to_string());
        }
        out.extend_from_slice(&self.data[self.pos..self.pos + rem]);
        self.pos += rem;
        Ok(())
    }

    fn byte_position(&self) -> usize {
        self.pos - (self.bits as usize / 8)
    }
}

struct HuffTable {
    // Fast 9-bit lookup: low 12 bits = symbol, high 4 bits = code length (0 = slow path)
    fast: [u16; 512],
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffTable {
    fn from_lengths(lengths: &[u8]) -> Result<Self, String> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            if l > 15 {
                return Err(format!("invalid huffman code length {l}"));
            }
            if l > 0 {
                counts[l as usize] += 1;
            }
        }

        let mut offsets = [0u16; 16];
        let mut total = 0u16;
        for bits in 1..16 {
            offsets[bits] = total;
            total += counts[bits];
        }

        let mut symbols = vec![0u16; total as usize];
        let mut next_code = [0u32; 16];
        let mut code = 0u32;
        for bits in 1..16 {
            code = (code + u32::from(counts[bits - 1])) << 1;
            next_code[bits] = code;
        }

        let mut fast = [0u16; 512];
        let mut sym_off = offsets;
        for (sym, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let l = len as usize;
            let idx = sym_off[l] as usize;
            symbols[idx] = sym as u16;
            sym_off[l] += 1;

            let c = next_code[l];
            next_code[l] += 1;
            if l <= 9 {
                let rev = (c.reverse_bits() >> (32 - l)) as usize;
                let step = 1usize << l;
                let entry = ((l as u16) << 12) | (sym as u16);
                let mut slot = rev;
                while slot < 512 {
                    fast[slot] = entry;
                    slot += step;
                }
            }
        }

        Ok(Self {
            fast,
            counts,
            symbols,
        })
    }

    #[inline]
    fn decode(&self, br: &mut BitReader<'_>) -> Result<u16, String> {
        br.ensure(15);
        if br.bits >= 1 {
            let entry = self.fast[(br.buf & 0x1FF) as usize];
            let len = u32::from(entry >> 12);
            if len > 0 && br.bits >= len {
                br.buf >>= len;
                br.bits -= len;
                return Ok(entry & 0x0FFF);
            }
        }

        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0i32;
        for len in 1..=15 {
            let bit = br.read_bits(1)? as i32;
            code |= bit;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                return Ok(self.symbols[(index + (code - first)) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("invalid huffman code in deflate stream".to_string())
    }
}

fn fixed_tables() -> (HuffTable, HuffTable) {
    let mut lit_lens = [0u8; 288];
    lit_lens[..144].fill(8);
    lit_lens[144..256].fill(9);
    lit_lens[256..280].fill(7);
    lit_lens[280..288].fill(8);
    let dist_lens = [5u8; 32];
    (
        HuffTable::from_lengths(&lit_lens).unwrap(),
        HuffTable::from_lengths(&dist_lens).unwrap(),
    )
}

pub fn decompress_zlib(src: &[u8]) -> Result<Vec<u8>, String> {
    if src.len() < 6 {
        return Err("zlib stream too short".to_string());
    }
    let cmf = src[0];
    let flg = src[1];
    if (cmf & 0x0F) != 8 {
        return Err(format!("unsupported zlib compression method {}", cmf & 0x0F));
    }
    if ((u16::from(cmf) << 8) | u16::from(flg)) % 31 != 0 {
        return Err("invalid zlib header checksum".to_string());
    }
    if (flg & 0x20) != 0 {
        return Err("preset zlib dictionary not supported".to_string());
    }

    let mut br = BitReader::new(&src[2..]);
    let mut out = Vec::new();
    let (fixed_lit, fixed_dist) = fixed_tables();

    loop {
        let bfinal = br.read_bits(1)?;
        let btype = br.read_bits(2)?;
        match btype {
            0 => {
                br.align_byte();
                let len = br.read_u16_le_aligned()?;
                let nlen = br.read_u16_le_aligned()?;
                if len != !nlen {
                    return Err("stored deflate block length mismatch".to_string());
                }
                br.read_exact_aligned(usize::from(len), &mut out)?;
            }
            1 => {
                decode_huffman_block(&mut br, &fixed_lit, &fixed_dist, &mut out)?;
            }
            2 => {
                let hlit = (br.read_bits(5)? + 257) as usize;
                let hdist = (br.read_bits(5)? + 1) as usize;
                let hclen = (br.read_bits(4)? + 4) as usize;
                let mut cl_lens = [0u8; 19];
                for i in 0..hclen {
                    cl_lens[CL_ORDER[i]] = br.read_bits(3)? as u8;
                }
                let cl_table = HuffTable::from_lengths(&cl_lens)?;
                let mut lengths = vec![0u8; hlit + hdist];
                let mut idx = 0usize;
                while idx < lengths.len() {
                    let sym = cl_table.decode(&mut br)?;
                    match sym {
                        0..=15 => {
                            lengths[idx] = sym as u8;
                            idx += 1;
                        }
                        16 => {
                            if idx == 0 {
                                return Err("invalid repeat code 16 at start".to_string());
                            }
                            let rep = (br.read_bits(2)? + 3) as usize;
                            let prev = lengths[idx - 1];
                            if idx + rep > lengths.len() {
                                return Err("code length repeat overflow".to_string());
                            }
                            lengths[idx..idx + rep].fill(prev);
                            idx += rep;
                        }
                        17 => {
                            let rep = (br.read_bits(3)? + 3) as usize;
                            if idx + rep > lengths.len() {
                                return Err("zero repeat 17 overflow".to_string());
                            }
                            idx += rep;
                        }
                        18 => {
                            let rep = (br.read_bits(7)? + 11) as usize;
                            if idx + rep > lengths.len() {
                                return Err("zero repeat 18 overflow".to_string());
                            }
                            idx += rep;
                        }
                        _ => return Err(format!("invalid code-length symbol {sym}")),
                    }
                }
                let lit_table = HuffTable::from_lengths(&lengths[..hlit])?;
                let dist_table = HuffTable::from_lengths(&lengths[hlit..])?;
                decode_huffman_block(&mut br, &lit_table, &dist_table, &mut out)?;
            }
            _ => return Err("invalid deflate block type 3".to_string()),
        }
        if bfinal != 0 {
            break;
        }
    }

    br.align_byte();
    let trailer_off = 2 + br.byte_position();
    if trailer_off + 4 <= src.len() {
        let want = u32::from_be_bytes(src[trailer_off..trailer_off + 4].try_into().unwrap());
        let got = adler32(&out);
        if got != want {
            return Err(format!(
                "zlib adler32 mismatch: got 0x{got:08X}, want 0x{want:08X}"
            ));
        }
    }
    Ok(out)
}

fn decode_huffman_block(
    br: &mut BitReader<'_>,
    lit_table: &HuffTable,
    dist_table: &HuffTable,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    loop {
        let sym = lit_table.decode(br)?;
        if sym < 256 {
            out.push(sym as u8);
        } else if sym == 256 {
            break;
        } else {
            let lidx = (sym - 257) as usize;
            if lidx >= LEN_BASE.len() {
                return Err(format!("invalid length symbol {sym}"));
            }
            let extra = br.read_bits(u32::from(LEN_EXTRA[lidx]))? as usize;
            let length = usize::from(LEN_BASE[lidx]) + extra;

            let dsym = dist_table.decode(br)? as usize;
            if dsym >= DIST_BASE.len() {
                return Err(format!("invalid distance symbol {dsym}"));
            }
            let dextra = br.read_bits(u32::from(DIST_EXTRA[dsym]))? as usize;
            let dist = usize::from(DIST_BASE[dsym]) + dextra;
            if dist == 0 || dist > out.len() {
                return Err(format!("invalid deflate distance {dist} at len {}", out.len()));
            }
            let start = out.len() - dist;
            for i in 0..length {
                let b = out[start + i];
                out.push(b);
            }
        }
    }
    Ok(())
}

struct BitWriter {
    out: Vec<u8>,
    buf: u64,
    bits: u32,
}

impl BitWriter {
    fn new(cap: usize) -> Self {
        Self {
            out: Vec::with_capacity(cap),
            buf: 0,
            bits: 0,
        }
    }

    #[inline]
    fn write_bits(&mut self, val: u32, n: u32) {
        self.buf |= u64::from(val) << self.bits;
        self.bits += n;
        while self.bits >= 8 {
            self.out.push((self.buf & 0xFF) as u8);
            self.buf >>= 8;
            self.bits -= 8;
        }
    }

    #[inline]
    fn write_fixed_lit(&mut self, sym: u16) {
        let (code, len) = match sym {
            0..=143 => (0x30 + u32::from(sym), 8),
            144..=255 => (0x190 + u32::from(sym - 144), 9),
            256..=279 => (u32::from(sym - 256), 7),
            280..=287 => (0xC0 + u32::from(sym - 280), 8),
            _ => unreachable!(),
        };
        let rev = code.reverse_bits() >> (32 - len);
        self.write_bits(rev, len);
    }

    #[inline]
    fn write_fixed_dist(&mut self, dsym: u32) {
        let rev = dsym.reverse_bits() >> 27;
        self.write_bits(rev, 5);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            self.out.push((self.buf & 0xFF) as u8);
        }
        self.out
    }
}

/// LZ77 token buffered for two-pass Dynamic/Fixed Huffman DEFLATE encoding.
#[derive(Clone, Copy)]
enum Token {
    Lit(u8),
    Match { len: u16, dist: u16 },
}

#[inline]
fn len_to_idx(len: usize) -> usize {
    LEN_BASE
        .iter()
        .rposition(|&b| usize::from(b) <= len)
        .unwrap()
}

#[inline]
fn dist_to_idx(dist: usize) -> usize {
    DIST_BASE
        .iter()
        .rposition(|&b| usize::from(b) <= dist)
        .unwrap()
}

/// Builds canonical Huffman code lengths for `freqs`, strictly limited to `max_bits`
/// and guaranteed to satisfy Kraft's inequality (`sum(2^(max_bits - len)) == 2^max_bits`).
fn build_huffman_lengths(freqs: &[u32], max_bits: u8) -> Vec<u8> {
    let n = freqs.len();
    let mut lens = vec![0u8; n];
    let mut active: Vec<(u32, usize)> = freqs
        .iter()
        .enumerate()
        .filter(|&(_, &f)| f > 0)
        .map(|(i, &f)| (f, i))
        .collect();

    if active.is_empty() {
        return lens;
    }
    if active.len() == 1 {
        lens[active[0].1] = 1;
        return lens;
    }

    // Standard Huffman tree construction over at most 286 symbols.
    // Nodes 0..n are leaves; internal nodes are n..
    let mut nodes: Vec<(u64, usize, usize)> = Vec::with_capacity(active.len() * 2);
    let mut heap: Vec<(u64, usize)> = Vec::with_capacity(active.len());
    for &(f, sym) in &active {
        let id = nodes.len();
        nodes.push((u64::from(f), sym, usize::MAX));
        heap.push((u64::from(f), id));
    }

    while heap.len() > 1 {
        // Pop two smallest weight nodes.
        let mut min1 = 0;
        for i in 1..heap.len() {
            if heap[i].0 < heap[min1].0 {
                min1 = i;
            }
        }
        let (w1, id1) = heap.swap_remove(min1);

        let mut min2 = 0;
        for i in 1..heap.len() {
            if heap[i].0 < heap[min2].0 {
                min2 = i;
            }
        }
        let (w2, id2) = heap.swap_remove(min2);

        let parent = nodes.len();
        nodes.push((w1 + w2, id1, id2));
        heap.push((w1 + w2, parent));
    }

    // Compute depths via DFS from root.
    let root = heap[0].1;
    let mut stack = vec![(root, 0u8)];
    let mut overflow = false;
    while let Some((id, depth)) = stack.pop() {
        let (_, left, right) = nodes[id];
        if right == usize::MAX {
            let d = depth.max(1);
            if d > max_bits {
                overflow = true;
            }
            lens[left] = d.min(max_bits);
        } else {
            stack.push((left, depth + 1));
            stack.push((right, depth + 1));
        }
    }

    if overflow {
        // Enforce Kraft's inequality after clamping to `max_bits`.
        // Sort active symbols by (length ascending, freq descending).
        active.sort_by(|a, b| lens[a.1].cmp(&lens[b.1]).then_with(|| b.0.cmp(&a.0)));
        let max_kraft: i64 = 1i64 << max_bits;
        let mut kraft: i64 = active
            .iter()
            .map(|&(_, sym)| 1i64 << (max_bits - lens[sym]))
            .sum();

        // If overfull (kraft > max_kraft), lengthen the longest symbols < max_bits.
        while kraft > max_kraft {
            let mut changed = false;
            for &(_, sym) in active.iter().rev() {
                if lens[sym] < max_bits {
                    let old_w = 1i64 << (max_bits - lens[sym]);
                    lens[sym] += 1;
                    let new_w = 1i64 << (max_bits - lens[sym]);
                    kraft -= old_w - new_w;
                    changed = true;
                    break;
                }
            }
            if !changed {
                break;
            }
        }
        // If underfull (kraft < max_kraft), shorten symbols where possible without exceeding max_kraft.
        while kraft < max_kraft {
            let mut changed = false;
            for &(_, sym) in &active {
                if lens[sym] > 1 {
                    let gain = 1i64 << (max_bits - lens[sym]);
                    if kraft + gain <= max_kraft {
                        lens[sym] -= 1;
                        kraft += gain;
                        changed = true;
                        break;
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }

    lens
}

/// Assigns bit-reversed canonical DEFLATE Huffman codes from code lengths.
fn assign_canonical_codes(lens: &[u8]) -> Vec<(u32, u8)> {
    let mut bl_count = [0u32; 16];
    for &l in lens {
        if l > 0 {
            bl_count[usize::from(l)] += 1;
        }
    }
    let mut next_code = [0u32; 16];
    let mut code = 0u32;
    for bits in 1..=15 {
        code = (code + bl_count[bits - 1]) << 1;
        next_code[bits] = code;
    }
    let mut out = vec![(0u32, 0u8); lens.len()];
    for (sym, &l) in lens.iter().enumerate() {
        if l > 0 {
            let c = next_code[usize::from(l)];
            next_code[usize::from(l)] += 1;
            let rev = c.reverse_bits() >> (32 - u32::from(l));
            out[sym] = (rev, l);
        }
    }
    out
}

/// RLE-encodes code lengths using RFC 1951 symbols 0..=18.
fn rle_encode_lengths(lengths: &[u8]) -> Vec<(u8, u8, u8)> {
    // Returns (sym, extra_bits_val, extra_bits_count)
    let mut out = Vec::with_capacity(lengths.len());
    let mut i = 0;
    while i < lengths.len() {
        let v = lengths[i];
        let mut run = 1usize;
        while i + run < lengths.len() && lengths[i + run] == v {
            run += 1;
        }
        if v == 0 {
            let mut rem = run;
            while rem >= 11 {
                let take = rem.min(138);
                out.push((18, (take - 11) as u8, 7));
                rem -= take;
            }
            if rem >= 3 {
                out.push((17, (rem - 3) as u8, 3));
                rem = 0;
            }
            while rem > 0 {
                out.push((0, 0, 0));
                rem -= 1;
            }
        } else {
            out.push((v, 0, 0));
            let mut rem = run - 1;
            while rem >= 3 {
                let take = rem.min(6);
                out.push((16, (take - 3) as u8, 2));
                rem -= take;
            }
            while rem > 0 {
                out.push((v, 0, 0));
                rem -= 1;
            }
        }
        i += run;
    }
    out
}

fn encode_fixed_block(tokens: &[Token]) -> Vec<u8> {
    let mut bw = BitWriter::new(tokens.len() + 16);
    bw.out.push(0x78);
    bw.out.push(0x9C);
    bw.write_bits(1, 1); // BFINAL=1
    bw.write_bits(1, 2); // BTYPE=01 (Fixed Huffman)
    for &tok in tokens {
        match tok {
            Token::Lit(b) => bw.write_fixed_lit(u16::from(b)),
            Token::Match { len, dist } => {
                let lidx = len_to_idx(usize::from(len));
                bw.write_fixed_lit(257 + lidx as u16);
                let lextra = u32::from(LEN_EXTRA[lidx]);
                if lextra > 0 {
                    bw.write_bits((usize::from(len) - usize::from(LEN_BASE[lidx])) as u32, lextra);
                }
                let didx = dist_to_idx(usize::from(dist));
                bw.write_fixed_dist(didx as u32);
                let dextra = u32::from(DIST_EXTRA[didx]);
                if dextra > 0 {
                    bw.write_bits((usize::from(dist) - usize::from(DIST_BASE[didx])) as u32, dextra);
                }
            }
        }
    }
    bw.write_fixed_lit(256); // EOB
    bw.finish()
}

fn encode_dynamic_block(tokens: &[Token]) -> Vec<u8> {
    let mut lit_freqs = [0u32; 286];
    let mut dist_freqs = [0u32; 30];
    lit_freqs[256] = 1; // EOB
    for &tok in tokens {
        match tok {
            Token::Lit(b) => lit_freqs[usize::from(b)] += 1,
            Token::Match { len, dist } => {
                lit_freqs[257 + len_to_idx(usize::from(len))] += 1;
                dist_freqs[dist_to_idx(usize::from(dist))] += 1;
            }
        }
    }
    // RFC 1951 requires at least 1 distance code length >= 1.
    if dist_freqs.iter().all(|&f| f == 0) {
        dist_freqs[0] = 1;
    }

    let lit_lens = build_huffman_lengths(&lit_freqs, 15);
    let dist_lens = build_huffman_lengths(&dist_freqs, 15);
    let lit_codes = assign_canonical_codes(&lit_lens);
    let dist_codes = assign_canonical_codes(&dist_lens);

    let mut hlit = 286usize;
    while hlit > 257 && lit_lens[hlit - 1] == 0 {
        hlit -= 1;
    }
    let mut hdist = 30usize;
    while hdist > 1 && dist_lens[hdist - 1] == 0 {
        hdist -= 1;
    }

    let mut combined = Vec::with_capacity(hlit + hdist);
    combined.extend_from_slice(&lit_lens[..hlit]);
    combined.extend_from_slice(&dist_lens[..hdist]);
    let rle = rle_encode_lengths(&combined);

    let mut cl_freqs = [0u32; 19];
    for &(sym, _, _) in &rle {
        cl_freqs[usize::from(sym)] += 1;
    }
    let cl_lens = build_huffman_lengths(&cl_freqs, 7);
    let cl_codes = assign_canonical_codes(&cl_lens);

    let mut hclen = 19usize;
    while hclen > 4 && cl_lens[CL_ORDER[hclen - 1]] == 0 {
        hclen -= 1;
    }

    let mut bw = BitWriter::new(tokens.len() + 64);
    bw.out.push(0x78);
    bw.out.push(0x9C);
    bw.write_bits(1, 1); // BFINAL=1
    bw.write_bits(2, 2); // BTYPE=10 (Dynamic Huffman)
    bw.write_bits((hlit - 257) as u32, 5);
    bw.write_bits((hdist - 1) as u32, 5);
    bw.write_bits((hclen - 4) as u32, 4);

    for &idx in &CL_ORDER[..hclen] {
        bw.write_bits(u32::from(cl_lens[idx]), 3);
    }
    for &(sym, extra_val, extra_bits) in &rle {
        let (code, bits) = cl_codes[usize::from(sym)];
        bw.write_bits(code, u32::from(bits));
        if extra_bits > 0 {
            bw.write_bits(u32::from(extra_val), u32::from(extra_bits));
        }
    }

    for &tok in tokens {
        match tok {
            Token::Lit(b) => {
                let (code, bits) = lit_codes[usize::from(b)];
                bw.write_bits(code, u32::from(bits));
            }
            Token::Match { len, dist } => {
                let lidx = len_to_idx(usize::from(len));
                let (lcode, lbits) = lit_codes[257 + lidx];
                bw.write_bits(lcode, u32::from(lbits));
                let lextra = u32::from(LEN_EXTRA[lidx]);
                if lextra > 0 {
                    bw.write_bits((usize::from(len) - usize::from(LEN_BASE[lidx])) as u32, lextra);
                }
                let didx = dist_to_idx(usize::from(dist));
                let (dcode, dbits) = dist_codes[didx];
                bw.write_bits(dcode, u32::from(dbits));
                let dextra = u32::from(DIST_EXTRA[didx]);
                if dextra > 0 {
                    bw.write_bits((usize::from(dist) - usize::from(DIST_BASE[didx])) as u32, dextra);
                }
            }
        }
    }
    let (eob_code, eob_bits) = lit_codes[256];
    bw.write_bits(eob_code, u32::from(eob_bits));
    bw.finish()
}

/// Compresses `src` into a standard RFC 1950 Zlib stream using hash-chain LZ77,
/// lazy matching, and Dynamic Huffman DEFLATE (automatically choosing the smaller
/// of Dynamic vs. Fixed Huffman).
pub fn compress_zlib(src: &[u8]) -> Vec<u8> {
    const HASH_SIZE: usize = 1 << 15;
    const WIN_MASK: usize = 0x7FFF;
    const MAX_CHAIN: usize = 16;

    let mut head = vec![u32::MAX; HASH_SIZE];
    let mut prev = vec![u32::MAX; 1 << 15];
    let mut tokens: Vec<Token> = Vec::with_capacity(src.len() / 2 + 16);

    #[inline]
    fn hash3(src: &[u8], pos: usize) -> usize {
        (((usize::from(src[pos]) << 10)
            ^ (usize::from(src[pos + 1]) << 5)
            ^ usize::from(src[pos + 2]))
            & (HASH_SIZE - 1)) as usize
    }

    let insert = |pos: usize, head: &mut [u32], prev: &mut [u32]| -> u32 {
        let h = hash3(src, pos);
        let p = head[h];
        prev[pos & WIN_MASK] = p;
        head[h] = pos as u32;
        p
    };

    let find_match = |pos: usize, mut cur: u32, prev: &[u32]| -> (usize, usize) {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        let max_l = (src.len() - pos).min(258);
        if max_l < 3 {
            return (0, 0);
        }
        let mut steps = 0usize;
        while cur != u32::MAX && steps < MAX_CHAIN {
            let p = cur as usize;
            if p >= pos {
                break;
            }
            let dist = pos - p;
            if dist > 32768 {
                break;
            }
            // Quick reject on first byte and current best_len byte.
            if src[p] == src[pos]
                && (best_len < 3 || (best_len < max_l && src[p + best_len] == src[pos + best_len]))
            {
                let mut l = 1usize;
                while l < max_l && src[p + l] == src[pos + l] {
                    l += 1;
                }
                if l >= 3 && l > best_len {
                    best_len = l;
                    best_dist = dist;
                    if best_len >= 128 {
                        break;
                    }
                }
            }
            let next = prev[p & WIN_MASK];
            if next >= cur {
                break;
            }
            cur = next;
            steps += 1;
        }
        (best_len, best_dist)
    };

    let mut pos = 0usize;
    while pos < src.len() {
        if pos + 3 <= src.len() {
            let p0 = insert(pos, &mut head, &mut prev);
            let (best_len, best_dist) = find_match(pos, p0, &prev);

            if best_len >= 3 {
                // Lazy matching: check if pos + 1 yields a strictly better match (>= best_len + 2).
                let mut inserted_next = false;
                if best_len < 32 && pos + 4 <= src.len() {
                    let p1 = insert(pos + 1, &mut head, &mut prev);
                    inserted_next = true;
                    let (next_len, next_dist) = find_match(pos + 1, p1, &prev);
                    if next_len >= best_len + 2 {
                        tokens.push(Token::Lit(src[pos]));
                        tokens.push(Token::Match {
                            len: next_len as u16,
                            dist: next_dist as u16,
                        });
                        let end = pos + 1 + next_len;
                        let mut k = pos + 2;
                        let limit = end.min(src.len().saturating_sub(2)).min(pos + 1 + 16);
                        while k < limit {
                            insert(k, &mut head, &mut prev);
                            k += 1;
                        }
                        pos = end;
                        continue;
                    }
                }

                tokens.push(Token::Match {
                    len: best_len as u16,
                    dist: best_dist as u16,
                });
                let end = pos + best_len;
                let mut k = if inserted_next { pos + 2 } else { pos + 1 };
                let limit = end.min(src.len().saturating_sub(2)).min(pos + 16);
                while k < limit {
                    insert(k, &mut head, &mut prev);
                    k += 1;
                }
                pos = end;
                continue;
            }
        }
        tokens.push(Token::Lit(src[pos]));
        pos += 1;
    }

    let mut out = if tokens.len() >= 48 {
        let dyn_buf = encode_dynamic_block(&tokens);
        let fix_buf = encode_fixed_block(&tokens);
        if dyn_buf.len() < fix_buf.len() {
            dyn_buf
        } else {
            fix_buf
        }
    } else {
        encode_fixed_block(&tokens)
    };
    out.extend_from_slice(&adler32(src).to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_zlib_roundtrip_variants() {
        let mut big = Vec::new();
        for i in 0..4000u32 {
            big.extend_from_slice(b"Oblivion Remastered German Voice Patcher ");
            big.extend_from_slice(&i.to_le_bytes());
        }
        let mut pseudo_rand = Vec::with_capacity(8192);
        let mut x = 0x1234_5678u32;
        for _ in 0..8192 {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            pseudo_rand.push((x >> 24) as u8);
        }

        for data in [
            &b""[..],
            &b"a"[..],
            &b"hello world hello world hello world!"[..],
            &big[..],
            &pseudo_rand[..],
        ] {
            let comp = compress_zlib(data);
            let decomp = decompress_zlib(&comp).unwrap();
            assert_eq!(decomp, data);
        }
    }
}
