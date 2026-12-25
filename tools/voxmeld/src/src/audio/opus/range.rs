//! RFC 6716 §4.1 Range Encoder (`ec_enc`) in 100% Safe Rust.

const EC_SYM_BITS: u32 = 8;
const EC_CODE_BITS: u32 = 32;
const EC_SYM_MAX: u32 = (1 << EC_SYM_BITS) - 1;
const EC_CODE_SHIFT: u32 = EC_CODE_BITS - EC_SYM_BITS - 1; // 23
const EC_CODE_TOP: u32 = 1 << (EC_CODE_BITS - 1); // 0x8000_0000
const EC_CODE_BOT: u32 = EC_CODE_TOP >> EC_SYM_BITS; // 0x0080_0000
const EC_UINT_BITS: u32 = 8;

pub struct EcEnc {
    buf: [u8; 1280],
    storage: usize,
    /// Offset of the next raw-bits byte from the end of `buf` (grows inward from `storage`).
    end_offs: usize,
    end_window: u32,
    nend_bits: i32,
    nbits_total: i32,
    /// Offset of next range-coded byte from start of `buf`.
    offs: usize,
    rng: u32,
    val: u32,
    ext: u32,
    rem: i32,
    error: bool,
}

impl EcEnc {
    pub fn new(size: usize) -> Self {
        debug_assert!(size <= 1280);
        Self {
            buf: [0u8; 1280],
            storage: size.min(1280),
            end_offs: 0,
            end_window: 0,
            nend_bits: 0,
            nbits_total: (EC_CODE_BITS as i32) + 1,
            offs: 0,
            rng: EC_CODE_TOP,
            val: 0,
            ext: 0,
            rem: -1,
            error: false,
        }
    }

    pub fn storage(&self) -> usize {
        self.storage
    }

    pub fn has_error(&self) -> bool {
        self.error
    }

    fn write_byte(&mut self, value: u32) {
        if self.offs + self.end_offs >= self.storage {
            self.error = true;
            return;
        }
        self.buf[self.offs] = (value & 0xFF) as u8;
        self.offs += 1;
    }

    fn write_byte_at_end(&mut self, value: u32) {
        if self.offs + self.end_offs >= self.storage {
            self.error = true;
            return;
        }
        self.end_offs += 1;
        let idx = self.storage - self.end_offs;
        self.buf[idx] = (value & 0xFF) as u8;
    }

    fn carry_out(&mut self, c: i32) {
        if c != (EC_SYM_MAX as i32) {
            let carry = c >> (EC_SYM_BITS as i32);
            if self.rem >= 0 {
                self.write_byte((self.rem + carry) as u32);
            }
            if self.ext > 0 {
                let sym = (EC_SYM_MAX.wrapping_add(carry as u32)) & EC_SYM_MAX;
                while self.ext > 0 {
                    self.write_byte(sym);
                    self.ext -= 1;
                }
            }
            self.rem = c & (EC_SYM_MAX as i32);
        } else {
            self.ext += 1;
        }
    }

    #[inline]
    fn normalize(&mut self) {
        while self.rng <= EC_CODE_BOT {
            self.carry_out((self.val >> EC_CODE_SHIFT) as i32);
            self.val = (self.val << EC_SYM_BITS) & (EC_CODE_TOP - 1);
            self.rng <<= EC_SYM_BITS;
            self.nbits_total += EC_SYM_BITS as i32;
        }
    }

    /// Encodes a symbol with probability `(fh - fl) / ft`.
    pub fn encode(&mut self, fl: u32, fh: u32, ft: u32) {
        let r = self.rng / ft;
        if fl > 0 {
            self.val = self.val.wrapping_add(self.rng - r * (ft - fl));
            self.rng = r * (fh - fl);
        } else {
            self.rng -= r * (ft - fh);
        }
        self.normalize();
    }

    /// Encodes a symbol with probability `(fh - fl) / 2^ftb`.
    pub fn encode_bin(&mut self, fl: u32, fh: u32, ftb: u32) {
        let r = self.rng >> ftb;
        if fl > 0 {
            self.val = self.val.wrapping_add(self.rng - r * ((1u32 << ftb) - fl));
            self.rng = r * (fh - fl);
        } else {
            self.rng -= r * ((1u32 << ftb) - fh);
        }
        self.normalize();
    }

    /// Encodes a binary flag with `P(1) = 2^(-logp)`.
    pub fn enc_bit_logp(&mut self, val: i32, logp: u32) {
        let r = self.rng;
        let l = self.val;
        let s = r >> logp;
        let r_minus_s = r - s;
        if val != 0 {
            self.val = l.wrapping_add(r_minus_s);
            self.rng = s;
        } else {
            self.rng = r_minus_s;
        }
        self.normalize();
    }

    /// Encodes a symbol using an inverse cumulative distribution function (`icdf`),
    /// matching RFC 6716 §4.1.3.2 (`ec_enc_icdf`).
    pub fn enc_icdf(&mut self, s: usize, icdf: &[u8], ftb: u32) {
        let r = self.rng >> ftb;
        if s > 0 {
            self.val = self.val.wrapping_add(self.rng - r * u32::from(icdf[s - 1]));
            self.rng = r * u32::from(icdf[s - 1] - icdf[s]);
        } else {
            self.rng -= r * u32::from(icdf[0]);
        }
        self.normalize();
    }

    /// Encodes `bits` raw bits (LSB-first) at the end of the packet buffer (RFC 6716 §4.1.3.1).
    pub fn enc_bits(&mut self, fl: u32, bits: u32) {
        if bits == 0 {
            return;
        }
        let mut window = self.end_window;
        let mut used = self.nend_bits;
        if used + (bits as i32) > 32 {
            while used >= (EC_SYM_BITS as i32) {
                self.write_byte_at_end(window & EC_SYM_MAX);
                window >>= EC_SYM_BITS;
                used -= EC_SYM_BITS as i32;
            }
        }
        window |= (fl & ((1u32.wrapping_shl(bits)).wrapping_sub(1))) << (used as u32);
        used += bits as i32;
        self.end_window = window;
        self.nend_bits = used;
        self.nbits_total += bits as i32;
    }

    /// Encodes a uniformly distributed integer `fl` in `0..ft` (RFC 6716 §4.1.3.3).
    pub fn enc_uint(&mut self, fl: u32, ft: u32) {
        debug_assert!(ft > 1 && fl < ft);
        let ft_m1 = ft - 1;
        let ftb = 32 - ft_m1.leading_zeros();
        if ftb > EC_UINT_BITS {
            let shift = ftb - EC_UINT_BITS;
            let ft_top = (ft_m1 >> shift) + 1;
            let fl_top = fl >> shift;
            self.encode(fl_top, fl_top + 1, ft_top);
            self.enc_bits(fl & ((1u32 << shift) - 1), shift);
        } else {
            self.encode(fl, fl + 1, ft);
        }
    }

    /// Returns the number of whole bits used so far (upper bound).
    #[inline]
    pub fn tell(&self) -> i32 {
        self.nbits_total - (32 - self.rng.leading_zeros() as i32)
    }

    /// Returns the number of bits used so far in 1/8-bit units (`BITRES = 3`).
    pub fn tell_frac(&self) -> i32 {
        let nbits = (self.nbits_total) << 3;
        let mut l = (32 - self.rng.leading_zeros()) as i32;
        let mut r = self.rng >> ((l - 16).max(0) as u32);
        for _ in 0..3 {
            r = (r * r) >> 15;
            let b = (r >> 16) as i32;
            l = (l << 1) | b;
            r >>= b as u32;
        }
        nbits - l
    }

    /// Finalizes the range-coded stream and writes it into `dst` (must have length `storage`).
    pub fn done_into(mut self, dst: &mut [u8]) {
        let mut l = (EC_CODE_BITS as i32) - (32 - self.rng.leading_zeros() as i32);
        let mut msk = (EC_CODE_TOP - 1) >> (l as u32);
        let mut end = (self.val.wrapping_add(msk)) & !msk;
        if (end | msk) >= self.val.wrapping_add(self.rng) {
            l += 1;
            msk >>= 1;
            end = (self.val.wrapping_add(msk)) & !msk;
        }
        while l > 0 {
            self.carry_out((end >> EC_CODE_SHIFT) as i32);
            end = (end << EC_SYM_BITS) & (EC_CODE_TOP - 1);
            l -= EC_SYM_BITS as i32;
        }
        if self.rem >= 0 || self.ext > 0 {
            self.carry_out(0);
        }

        let mut window = self.end_window;
        let mut used = self.nend_bits;
        while used >= (EC_SYM_BITS as i32) {
            self.write_byte_at_end(window & EC_SYM_MAX);
            window >>= EC_SYM_BITS;
            used -= EC_SYM_BITS as i32;
        }
        if !self.error {
            let gap_start = self.offs;
            let gap_end = self.storage - self.end_offs;
            for b in &mut self.buf[gap_start..gap_end] {
                *b = 0;
            }
            if used > 0 {
                if self.end_offs >= self.storage {
                    self.error = true;
                } else {
                    let l_rem = -l;
                    if self.offs + self.end_offs >= self.storage && l_rem < used {
                        window &= (1u32 << (l_rem.max(0) as u32)) - 1;
                        self.error = true;
                    }
                    let idx = self.storage - self.end_offs - 1;
                    self.buf[idx] |= (window & 0xFF) as u8;
                }
            }
        }
        dst.copy_from_slice(&self.buf[..self.storage]);
    }

    /// Finalizes the range-coded stream and returns the encoded byte buffer.
    pub fn done(self) -> Vec<u8> {
        let mut out = vec![0u8; self.storage];
        self.done_into(&mut out);
        out
    }
}

/// Encodes a signed Laplace-distributed value `val` using `(fs, decay)` (RFC 6716 §4.3.2.1,
/// exact bit-for-bit match with `laplace.c:ec_laplace_encode`).
pub fn ec_laplace_encode(enc: &mut EcEnc, val: &mut i32, mut fs: u32, decay: u32) {
    const LAPLACE_LOG_MINP: u32 = 0;
    const LAPLACE_MINP: u32 = 1 << LAPLACE_LOG_MINP; // 1
    const LAPLACE_NMIN: u32 = 16;

    let mut v = *val;
    let mut fl = 0u32;
    if v != 0 {
        let s: i32 = if v < 0 { -1 } else { 0 };
        v = (v + s) ^ s; // abs(v)
        fl = fs;
        let ft = 32768u32 - LAPLACE_MINP * (2 * LAPLACE_NMIN) - fs;
        fs = ((u64::from(ft) * u64::from(16384u32 - decay)) >> 15) as u32;

        let mut i = 1i32;
        while fs > 0 && i < v {
            fs *= 2;
            fl += fs + 2 * LAPLACE_MINP;
            fs = ((u64::from(fs) * u64::from(decay)) >> 15) as u32;
            i += 1;
        }
        if fs == 0 {
            let mut ndi_max = ((32768 - fl + LAPLACE_MINP - 1) >> LAPLACE_LOG_MINP) as i32;
            ndi_max = (ndi_max - s) >> 1;
            let di = (v - i).min(ndi_max - 1);
            fl += ((2 * di + 1 + s) as u32) * LAPLACE_MINP;
            fs = LAPLACE_MINP.min(32768 - fl);
            *val = (i + di + s) ^ s;
        } else {
            fs += LAPLACE_MINP;
            if s == 0 {
                fl += fs;
            }
        }
    }
    enc.encode_bin(fl, fl + fs, 15);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_range_encoder_basic_no_error() {
        let mut enc = EcEnc::new(64);
        enc.enc_bit_logp(0, 15);
        enc.enc_bit_logp(1, 3);
        enc.enc_uint(42, 100);
        enc.enc_uint(12345, 50000);
        enc.enc_bits(0b10110, 5);
        assert!(!enc.has_error());
        assert!(enc.tell() > 0 && enc.tell() < 64 * 8);
        let out = enc.done();
        assert_eq!(out.len(), 64);
    }
}
