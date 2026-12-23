package kraken

import (
	"encoding/binary"
	"math/bits"
)

// bitReader reads bits MSB-first (forward or backward) matching ooz's BitReader.
type bitReader struct {
	buf    []byte
	pos    int // next byte index (or exclusive end when reading backwards)
	end    int // exclusive end (forward) or inclusive start (backward)
	bits   uint32
	bitpos int
}

func newBitReader(buf []byte, pos, end int) bitReader {
	br := bitReader{buf: buf, pos: pos, end: end, bitpos: 24}
	br.refill()
	return br
}

func newBitReaderBackward(buf []byte, start, end int) bitReader {
	br := bitReader{buf: buf, pos: end, end: start, bitpos: 24}
	br.refillBackward()
	return br
}

func (b *bitReader) refill() {
	for b.bitpos > 0 {
		var v byte
		if b.pos < b.end {
			v = b.buf[b.pos]
		}
		b.bits |= uint32(v) << uint(b.bitpos)
		b.bitpos -= 8
		b.pos++
	}
}

func (b *bitReader) refillBackward() {
	for b.bitpos > 0 {
		b.pos--
		var v byte
		if b.pos >= b.end {
			v = b.buf[b.pos]
		}
		b.bits |= uint32(v) << uint(b.bitpos)
		b.bitpos -= 8
	}
}

func (b *bitReader) readBit() int {
	b.refill()
	r := int(b.bits >> 31)
	b.bits <<= 1
	b.bitpos++
	return r
}

func (b *bitReader) readBitNoRefill() int {
	r := int(b.bits >> 31)
	b.bits <<= 1
	b.bitpos++
	return r
}

func (b *bitReader) readBitsNoRefill(n int) int {
	r := int(b.bits >> uint(32-n))
	b.bits <<= uint(n)
	b.bitpos += n
	return r
}

func (b *bitReader) readBitsNoRefillZero(n int) int {
	r := int((b.bits >> 1) >> uint(31-n))
	b.bits <<= uint(n)
	b.bitpos += n
	return r
}

func (b *bitReader) readMoreThan24Bits(n int) uint32 {
	var rv uint32
	if n <= 24 {
		rv = uint32(b.readBitsNoRefillZero(n))
	} else {
		rv = uint32(b.readBitsNoRefill(24)) << uint(n-24)
		b.refill()
		rv += uint32(b.readBitsNoRefill(n - 24))
	}
	b.refill()
	return rv
}

func (b *bitReader) readMoreThan24BitsB(n int) uint32 {
	var rv uint32
	if n <= 24 {
		rv = uint32(b.readBitsNoRefillZero(n))
	} else {
		rv = uint32(b.readBitsNoRefill(24)) << uint(n-24)
		b.refillBackward()
		rv += uint32(b.readBitsNoRefill(n - 24))
	}
	b.refillBackward()
	return rv
}

func (b *bitReader) readDistance(v uint32) uint32 {
	var rv uint32
	if v < 0xF0 {
		n := int((v >> 4) + 4)
		w := bits.RotateLeft32(b.bits|1, n)
		b.bitpos += n
		m := uint32((2 << uint(n)) - 1)
		b.bits = w &^ m
		rv = ((w & m) << 4) + (v & 0xF) - 248
	} else {
		n := int(v - 0xF0 + 4)
		w := bits.RotateLeft32(b.bits|1, n)
		b.bitpos += n
		m := uint32((2 << uint(n)) - 1)
		b.bits = w &^ m
		rv = 8322816 + ((w & m) << 12)
		b.refill()
		rv += b.bits >> 20
		b.bitpos += 12
		b.bits <<= 12
	}
	b.refill()
	return rv
}

func (b *bitReader) readDistanceB(v uint32) uint32 {
	var rv uint32
	if v < 0xF0 {
		n := int((v >> 4) + 4)
		w := bits.RotateLeft32(b.bits|1, n)
		b.bitpos += n
		m := uint32((2 << uint(n)) - 1)
		b.bits = w &^ m
		rv = ((w & m) << 4) + (v & 0xF) - 248
	} else {
		n := int(v - 0xF0 + 4)
		w := bits.RotateLeft32(b.bits|1, n)
		b.bitpos += n
		m := uint32((2 << uint(n)) - 1)
		b.bits = w &^ m
		rv = 8322816 + ((w & m) << 12)
		b.refillBackward()
		rv += b.bits >> 20
		b.bitpos += 12
		b.bits <<= 12
	}
	b.refillBackward()
	return rv
}

func (b *bitReader) readLength() (uint32, bool) {
	if b.bits == 0 {
		return 0, false
	}
	n := bits.LeadingZeros32(b.bits)
	if n > 12 {
		return 0, false
	}
	b.bitpos += n
	b.bits <<= uint(n)
	b.refill()
	n += 7
	b.bitpos += n
	rv := (b.bits >> uint(32-n)) - 64
	b.bits <<= uint(n)
	b.refill()
	return rv, true
}

func (b *bitReader) readLengthB() (uint32, bool) {
	if b.bits == 0 {
		return 0, false
	}
	n := bits.LeadingZeros32(b.bits)
	if n > 12 {
		return 0, false
	}
	b.bitpos += n
	b.bits <<= uint(n)
	b.refillBackward()
	n += 7
	b.bitpos += n
	rv := (b.bits >> uint(32-n)) - 64
	b.bits <<= uint(n)
	b.refillBackward()
	return rv, true
}

func (b *bitReader) readFluff(numSymbols int) int {
	if numSymbols == 256 {
		return 0
	}
	x := 257 - numSymbols
	if x > numSymbols {
		x = numSymbols
	}
	x *= 2
	y := bsr(uint32(x-1)) + 1
	v := b.bits >> uint(32-y)
	z := uint32(1<<uint(y)) - uint32(x)
	if (v >> 1) >= z {
		b.bits <<= uint(y)
		b.bitpos += y
		return int(v - z)
	}
	b.bits <<= uint(y - 1)
	b.bitpos += y - 1
	return int(v >> 1)
}

// bsr returns floor(log2(x)) for x > 0 (matching MSVC _BitScanReverse).
func bsr(x uint32) int {
	return 31 - bits.LeadingZeros32(x)
}

// bsf returns the index of the lowest set bit for x > 0 (matching MSVC _BitScanForward).
func bsf(x uint32) int {
	return bits.TrailingZeros32(x)
}

type bitReader2 struct {
	buf    []byte
	pos    int
	bitpos int
}

func readU16LE(b []byte, off int) uint16 {
	return binary.LittleEndian.Uint16(b[off:])
}

func readU32LE(b []byte, off int) uint32 {
	if off+4 <= len(b) {
		return binary.LittleEndian.Uint32(b[off:])
	}
	var tmp [4]byte
	if off < len(b) {
		copy(tmp[:], b[off:])
	}
	return binary.LittleEndian.Uint32(tmp[:])
}

func readU32BE(b []byte, off int) uint32 {
	if off+4 <= len(b) {
		return binary.BigEndian.Uint32(b[off:])
	}
	var tmp [4]byte
	if off < len(b) {
		copy(tmp[:], b[off:])
	}
	return binary.BigEndian.Uint32(tmp[:])
}

func readU32BEBack(b []byte, end int) uint32 {
	if end >= 4 {
		return binary.BigEndian.Uint32(b[end-4:])
	}
	var tmp [4]byte
	if end > 0 {
		copy(tmp[4-end:], b[:end])
	}
	return binary.BigEndian.Uint32(tmp[:])
}

func readU32LEBack(b []byte, end int) uint32 {
	if end >= 4 {
		return binary.LittleEndian.Uint32(b[end-4:])
	}
	var tmp [4]byte
	if end > 0 {
		copy(tmp[4-end:], b[:end])
	}
	return binary.LittleEndian.Uint32(tmp[:])
}

// reverseBits11 reverses the lowest 11 bits of x.
func reverseBits11(x uint32) uint32 {
	return uint32(bits.Reverse16(uint16(x)) >> 5)
}
