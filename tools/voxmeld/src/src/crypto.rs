/// Pure-Rust FIPS 180-4 SHA-1.
pub fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];

    let bit_len = (data.len() as u64) * 8;
    let rem = data.len() % 64;
    let pad_len = if rem < 56 { 56 - rem } else { 120 - rem };

    let mut process_block = |block: &[u8; 64]| {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    };

    let full_blocks = data.len() / 64;
    for i in 0..full_blocks {
        let block: &[u8; 64] = data[i * 64..(i + 1) * 64].try_into().unwrap();
        process_block(block);
    }

    let mut tail = [0u8; 128];
    tail[..rem].copy_from_slice(&data[full_blocks * 64..]);
    tail[rem] = 0x80;
    let total_tail = rem + pad_len + 8;
    tail[total_tail - 8..total_tail].copy_from_slice(&bit_len.to_be_bytes());
    for chunk in tail[..total_tail].chunks_exact(64) {
        let block: &[u8; 64] = chunk.try_into().unwrap();
        process_block(block);
    }

    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Pure-Rust FIPS 180-4 SHA-256.
pub fn sha256_digest(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];

    let bit_len = (data.len() as u64) * 8;
    let rem = data.len() % 64;
    let pad_len = if rem < 56 { 56 - rem } else { 120 - rem };

    let mut process_block = |block: &[u8; 64]| {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    };

    let full_blocks = data.len() / 64;
    for i in 0..full_blocks {
        let block: &[u8; 64] = data[i * 64..(i + 1) * 64].try_into().unwrap();
        process_block(block);
    }

    let mut tail = [0u8; 128];
    tail[..rem].copy_from_slice(&data[full_blocks * 64..]);
    tail[rem] = 0x80;
    let total_tail = rem + pad_len + 8;
    tail[total_tail - 8..total_tail].copy_from_slice(&bit_len.to_be_bytes());
    for chunk in tail[..total_tail].chunks_exact(64) {
        let block: &[u8; 64] = chunk.try_into().unwrap();
        process_block(block);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

// ============================================================================
// Pure Safe-Rust BLAKE3 (official specification, zero heap allocations)
// ============================================================================

const B3_IV: [u32; 8] = [
    0x6A09E667, 0xBB67AE85, 0x3C6EF372, 0xA54FF53A,
    0x510E527F, 0x9B05688C, 0x1F83D9AB, 0x5BE0CD19,
];
const B3_MSG_PERM: [usize; 16] = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];
const B3_CHUNK_LEN: usize = 1024;
const B3_CHUNK_START: u32 = 1 << 0;
const B3_CHUNK_END: u32 = 1 << 1;
const B3_PARENT: u32 = 1 << 2;
const B3_ROOT: u32 = 1 << 3;

#[inline(always)]
fn b3_g(state: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize, mx: u32, my: u32) {
    state[a] = state[a].wrapping_add(state[b]).wrapping_add(mx);
    state[d] = (state[d] ^ state[a]).rotate_right(16);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_right(12);
    state[a] = state[a].wrapping_add(state[b]).wrapping_add(my);
    state[d] = (state[d] ^ state[a]).rotate_right(8);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_right(7);
}

#[inline(always)]
fn b3_round(state: &mut [u32; 16], m: &[u32; 16]) {
    b3_g(state, 0, 4, 8, 12, m[0], m[1]);
    b3_g(state, 1, 5, 9, 13, m[2], m[3]);
    b3_g(state, 2, 6, 10, 14, m[4], m[5]);
    b3_g(state, 3, 7, 11, 15, m[6], m[7]);
    b3_g(state, 0, 5, 10, 15, m[8], m[9]);
    b3_g(state, 1, 6, 11, 12, m[10], m[11]);
    b3_g(state, 2, 7, 8, 13, m[12], m[13]);
    b3_g(state, 3, 4, 9, 14, m[14], m[15]);
}

#[inline(always)]
fn b3_permute(m: &mut [u32; 16]) {
    let mut next = [0u32; 16];
    for i in 0..16 {
        next[i] = m[B3_MSG_PERM[i]];
    }
    *m = next;
}

#[inline(always)]
fn b3_compress(
    cv: &[u32; 8],
    block_words: &[u32; 16],
    counter: u64,
    block_len: u32,
    flags: u32,
) -> [u32; 16] {
    let mut state = [
        cv[0],
        cv[1],
        cv[2],
        cv[3],
        cv[4],
        cv[5],
        cv[6],
        cv[7],
        B3_IV[0],
        B3_IV[1],
        B3_IV[2],
        B3_IV[3],
        counter as u32,
        (counter >> 32) as u32,
        block_len,
        flags,
    ];
    let mut m = *block_words;
    b3_round(&mut state, &m);
    b3_permute(&mut m);
    b3_round(&mut state, &m);
    b3_permute(&mut m);
    b3_round(&mut state, &m);
    b3_permute(&mut m);
    b3_round(&mut state, &m);
    b3_permute(&mut m);
    b3_round(&mut state, &m);
    b3_permute(&mut m);
    b3_round(&mut state, &m);
    b3_permute(&mut m);
    b3_round(&mut state, &m);

    for i in 0..8 {
        state[i] ^= state[i + 8];
        state[i + 8] ^= cv[i];
    }
    state
}

#[inline(always)]
fn b3_first8(state: [u32; 16]) -> [u32; 8] {
    [
        state[0], state[1], state[2], state[3], state[4], state[5], state[6], state[7],
    ]
}

#[inline(always)]
fn b3_words_from_block(block: &[u8]) -> [u32; 16] {
    let mut padded = [0u8; 64];
    padded[..block.len()].copy_from_slice(block);
    let mut words = [0u32; 16];
    for i in 0..16 {
        words[i] = u32::from_le_bytes([
            padded[i * 4],
            padded[i * 4 + 1],
            padded[i * 4 + 2],
            padded[i * 4 + 3],
        ]);
    }
    words
}

fn b3_chunk_output(chunk: &[u8], chunk_counter: u64, is_root: bool) -> [u32; 8] {
    let mut cv = B3_IV;
    if chunk.is_empty() {
        let words = [0u32; 16];
        let mut flags = B3_CHUNK_START | B3_CHUNK_END;
        if is_root {
            flags |= B3_ROOT;
        }
        return b3_first8(b3_compress(&cv, &words, chunk_counter, 0, flags));
    }
    let num_blocks = (chunk.len() + 63) / 64;
    for b in 0..num_blocks {
        let start = b * 64;
        let end = (start + 64).min(chunk.len());
        let block = &chunk[start..end];
        let words = b3_words_from_block(block);
        let mut flags = 0u32;
        if b == 0 {
            flags |= B3_CHUNK_START;
        }
        if b + 1 == num_blocks {
            flags |= B3_CHUNK_END;
            if is_root {
                flags |= B3_ROOT;
            }
        }
        cv = b3_first8(b3_compress(&cv, &words, chunk_counter, block.len() as u32, flags));
    }
    cv
}

#[inline]
fn b3_parent_cv(left: &[u32; 8], right: &[u32; 8], is_root: bool) -> [u32; 8] {
    let mut words = [0u32; 16];
    words[..8].copy_from_slice(left);
    words[8..].copy_from_slice(right);
    let flags = if is_root {
        B3_PARENT | B3_ROOT
    } else {
        B3_PARENT
    };
    b3_first8(b3_compress(&B3_IV, &words, 0, 64, flags))
}

/// Pure Safe-Rust BLAKE3 256-bit digest (zero heap allocations).
pub fn blake3_digest(data: &[u8]) -> [u8; 32] {
    let root_words = if data.len() <= B3_CHUNK_LEN {
        b3_chunk_output(data, 0, true)
    } else {
        let mut cv_stack = [[0u32; 8]; 54];
        let mut stack_len = 0usize;
        let num_chunks = (data.len() + B3_CHUNK_LEN - 1) / B3_CHUNK_LEN;

        for c in 0..num_chunks {
            let start = c * B3_CHUNK_LEN;
            let end = (start + B3_CHUNK_LEN).min(data.len());
            let mut new_cv = b3_chunk_output(&data[start..end], c as u64, false);

            let is_last = c + 1 == num_chunks;
            if !is_last {
                let mut total_chunks = (c + 1) as u64;
                while (total_chunks & 1) == 0 {
                    stack_len -= 1;
                    new_cv = b3_parent_cv(&cv_stack[stack_len], &new_cv, false);
                    total_chunks >>= 1;
                }
                cv_stack[stack_len] = new_cv;
                stack_len += 1;
            } else {
                while stack_len > 1 {
                    stack_len -= 1;
                    new_cv = b3_parent_cv(&cv_stack[stack_len], &new_cv, false);
                }
                new_cv = b3_parent_cv(&cv_stack[0], &new_cv, true);
                let mut out = [0u8; 32];
                for (i, word) in new_cv.iter().enumerate() {
                    out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_le_bytes());
                }
                return out;
            }
        }
        unreachable!()
    };

    let mut out = [0u8; 32];
    for (i, word) in root_words.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

pub fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0F) as usize] as char);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sha1_vectors() {
        assert_eq!(
            hex_lower(&sha1_digest(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex_lower(&sha1_digest(b"")),
            "da39a3ee5e6b4b0d3255bfef95601890afd80709"
        );
    }

    #[test]
    fn test_sha256_vectors() {
        assert_eq!(
            hex_lower(&sha256_digest(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex_lower(&sha256_digest(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex_lower(&sha256_digest(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn test_blake3_vectors() {
        assert_eq!(
            hex_lower(&blake3_digest(b"")),
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
        );
        assert_eq!(
            hex_lower(&blake3_digest(b"abc")),
            "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
        );
        // Verify multi-chunk Merkle tree matches direct parent combination for 2 chunks (2048 bytes)
        let data: Vec<u8> = (0..2048u32).map(|i| (i % 251) as u8).collect();
        let left = b3_chunk_output(&data[..1024], 0, false);
        let right = b3_chunk_output(&data[1024..], 1, false);
        let expected_words = b3_parent_cv(&left, &right, true);
        let mut expected = [0u8; 32];
        for (i, w) in expected_words.iter().enumerate() {
            expected[i * 4..(i + 1) * 4].copy_from_slice(&w.to_le_bytes());
        }
        assert_eq!(blake3_digest(&data), expected);
    }
}
