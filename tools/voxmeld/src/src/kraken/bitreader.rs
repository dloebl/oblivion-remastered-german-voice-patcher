pub struct BitReader<'a> {
    pub buf: &'a [u8],
    pub pos: isize, // next byte index (or exclusive end when reading backwards)
    pub end: isize, // exclusive end (forward) or inclusive start (backward)
    pub bits: u32,
    pub bitpos: i32,
}

impl<'a> BitReader<'a> {
    pub fn new(buf: &'a [u8], pos: usize, end: usize) -> Self {
        let mut br = Self {
            buf,
            pos: pos as isize,
            end: end as isize,
            bits: 0,
            bitpos: 24,
        };
        br.refill();
        br
    }

    pub fn new_backward(buf: &'a [u8], start: usize, end: usize) -> Self {
        let mut br = Self {
            buf,
            pos: end as isize,
            end: start as isize,
            bits: 0,
            bitpos: 24,
        };
        br.refill_backward();
        br
    }

    #[inline]
    pub fn refill(&mut self) {
        while self.bitpos > 0 {
            let v = if self.pos >= 0 && self.pos < self.end {
                self.buf[self.pos as usize]
            } else {
                0
            };
            self.bits |= u32::from(v) << (self.bitpos as u32);
            self.bitpos -= 8;
            self.pos += 1;
        }
    }

    #[inline]
    pub fn refill_backward(&mut self) {
        while self.bitpos > 0 {
            self.pos -= 1;
            let v = if self.pos >= self.end && (self.pos as usize) < self.buf.len() {
                self.buf[self.pos as usize]
            } else {
                0
            };
            self.bits |= u32::from(v) << (self.bitpos as u32);
            self.bitpos -= 8;
        }
    }

    #[inline]
    pub fn read_bit(&mut self) -> i32 {
        self.refill();
        let r = (self.bits >> 31) as i32;
        self.bits <<= 1;
        self.bitpos += 1;
        r
    }

    #[inline]
    pub fn read_bit_no_refill(&mut self) -> i32 {
        let r = (self.bits >> 31) as i32;
        self.bits <<= 1;
        self.bitpos += 1;
        r
    }

    #[inline]
    pub fn read_bits_no_refill(&mut self, n: i32) -> i32 {
        let r = (self.bits >> (32 - n) as u32) as i32;
        self.bits = self.bits.wrapping_shl(n as u32);
        self.bitpos += n;
        r
    }

    #[inline]
    pub fn read_bits_no_refill_zero(&mut self, n: i32) -> i32 {
        let r = ((self.bits >> 1) >> (31 - n) as u32) as i32;
        self.bits = self.bits.wrapping_shl(n as u32);
        self.bitpos += n;
        r
    }

    #[inline]
    pub fn read_more_than_24_bits(&mut self, n: i32) -> u32 {
        let rv = if n <= 24 {
            self.read_bits_no_refill_zero(n) as u32
        } else {
            let hi = (self.read_bits_no_refill(24) as u32) << (n - 24) as u32;
            self.refill();
            hi.wrapping_add(self.read_bits_no_refill(n - 24) as u32)
        };
        self.refill();
        rv
    }

    #[inline]
    pub fn read_more_than_24_bits_b(&mut self, n: i32) -> u32 {
        let rv = if n <= 24 {
            self.read_bits_no_refill_zero(n) as u32
        } else {
            let hi = (self.read_bits_no_refill(24) as u32) << (n - 24) as u32;
            self.refill_backward();
            hi.wrapping_add(self.read_bits_no_refill(n - 24) as u32)
        };
        self.refill_backward();
        rv
    }

    #[inline]
    pub fn read_distance(&mut self, v: u32) -> u32 {
        let rv = if v < 0xF0 {
            let n = ((v >> 4) + 4) as i32;
            let w = (self.bits | 1).rotate_left(n as u32);
            self.bitpos += n;
            let m = (2u32 << (n as u32)).wrapping_sub(1);
            self.bits = w & !m;
            (((w & m) << 4).wrapping_add(v & 0xF)).wrapping_sub(248)
        } else {
            let n = (v - 0xF0 + 4) as i32;
            let w = (self.bits | 1).rotate_left(n as u32);
            self.bitpos += n;
            let m = (2u32 << (n as u32)).wrapping_sub(1);
            self.bits = w & !m;
            let mut rv = 8_322_816u32.wrapping_add((w & m) << 12);
            self.refill();
            rv = rv.wrapping_add(self.bits >> 20);
            self.bitpos += 12;
            self.bits <<= 12;
            rv
        };
        self.refill();
        rv
    }

    #[inline]
    pub fn read_distance_b(&mut self, v: u32) -> u32 {
        let rv = if v < 0xF0 {
            let n = ((v >> 4) + 4) as i32;
            let w = (self.bits | 1).rotate_left(n as u32);
            self.bitpos += n;
            let m = (2u32 << (n as u32)).wrapping_sub(1);
            self.bits = w & !m;
            (((w & m) << 4).wrapping_add(v & 0xF)).wrapping_sub(248)
        } else {
            let n = (v - 0xF0 + 4) as i32;
            let w = (self.bits | 1).rotate_left(n as u32);
            self.bitpos += n;
            let m = (2u32 << (n as u32)).wrapping_sub(1);
            self.bits = w & !m;
            let mut rv = 8_322_816u32.wrapping_add((w & m) << 12);
            self.refill_backward();
            rv = rv.wrapping_add(self.bits >> 20);
            self.bitpos += 12;
            self.bits <<= 12;
            rv
        };
        self.refill_backward();
        rv
    }

    #[inline]
    pub fn read_length(&mut self) -> Option<u32> {
        if self.bits == 0 {
            return None;
        }
        let mut n = self.bits.leading_zeros() as i32;
        if n > 12 {
            return None;
        }
        self.bitpos += n;
        self.bits = self.bits.wrapping_shl(n as u32);
        self.refill();
        n += 7;
        self.bitpos += n;
        let rv = (self.bits >> (32 - n) as u32).wrapping_sub(64);
        self.bits = self.bits.wrapping_shl(n as u32);
        self.refill();
        Some(rv)
    }

    #[inline]
    pub fn read_length_b(&mut self) -> Option<u32> {
        if self.bits == 0 {
            return None;
        }
        let mut n = self.bits.leading_zeros() as i32;
        if n > 12 {
            return None;
        }
        self.bitpos += n;
        self.bits = self.bits.wrapping_shl(n as u32);
        self.refill_backward();
        n += 7;
        self.bitpos += n;
        let rv = (self.bits >> (32 - n) as u32).wrapping_sub(64);
        self.bits = self.bits.wrapping_shl(n as u32);
        self.refill_backward();
        Some(rv)
    }

    #[inline]
    pub fn read_fluff(&mut self, num_symbols: i32) -> i32 {
        if num_symbols == 256 {
            return 0;
        }
        let mut x = 257 - num_symbols;
        if x > num_symbols {
            x = num_symbols;
        }
        x *= 2;
        let y = bsr((x - 1) as u32) + 1;
        let v = self.bits >> (32 - y) as u32;
        let z = (1u32 << (y as u32)).wrapping_sub(x as u32);
        if (v >> 1) >= z {
            self.bits = self.bits.wrapping_shl(y as u32);
            self.bitpos += y;
            return (v - z) as i32;
        }
        self.bits = self.bits.wrapping_shl((y - 1) as u32);
        self.bitpos += y - 1;
        (v >> 1) as i32
    }
}

#[inline]
pub fn bsr(x: u32) -> i32 {
    31 - x.leading_zeros() as i32
}

#[inline]
pub fn bsf(x: u32) -> i32 {
    x.trailing_zeros() as i32
}

pub struct BitReader2<'a> {
    pub buf: &'a [u8],
    pub pos: usize,
    pub bitpos: i32,
}

#[inline]
pub fn read_u16_le(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

#[inline]
pub fn read_u32_le(b: &[u8], off: usize) -> u32 {
    if off + 4 <= b.len() {
        u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
    } else {
        let mut tmp = [0u8; 4];
        if off < b.len() {
            let n = b.len() - off;
            tmp[..n].copy_from_slice(&b[off..]);
        }
        u32::from_le_bytes(tmp)
    }
}

#[inline]
pub fn read_u32_be(b: &[u8], off: usize) -> u32 {
    if off + 4 <= b.len() {
        u32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
    } else {
        let mut tmp = [0u8; 4];
        if off < b.len() {
            let n = b.len() - off;
            tmp[..n].copy_from_slice(&b[off..]);
        }
        u32::from_be_bytes(tmp)
    }
}

#[inline]
pub fn read_u32_be_back(b: &[u8], end: usize) -> u32 {
    if end >= 4 {
        u32::from_be_bytes([b[end - 4], b[end - 3], b[end - 2], b[end - 1]])
    } else {
        let mut tmp = [0u8; 4];
        if end > 0 {
            tmp[4 - end..].copy_from_slice(&b[..end]);
        }
        u32::from_be_bytes(tmp)
    }
}

#[inline]
pub fn read_u32_le_back(b: &[u8], end: usize) -> u32 {
    if end >= 4 {
        u32::from_le_bytes([b[end - 4], b[end - 3], b[end - 2], b[end - 1]])
    } else {
        let mut tmp = [0u8; 4];
        if end > 0 {
            tmp[4 - end..].copy_from_slice(&b[..end]);
        }
        u32::from_le_bytes(tmp)
    }
}

#[inline]
pub fn reverse_bits_11(x: u32) -> u32 {
    u32::from((x as u16).reverse_bits() >> 5)
}
