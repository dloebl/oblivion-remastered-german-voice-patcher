package kraken

import (
	"encoding/binary"
	"math/bits"
)

var kRiceCodeBits2Value = [256]uint32{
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
}

var kRiceCodeBits2Len = [256]uint8{
	0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3, 3, 4, 1, 2, 2, 3, 2, 3, 3, 4, 2, 3, 3, 4, 3, 4, 4, 5,
	1, 2, 2, 3, 2, 3, 3, 4, 2, 3, 3, 4, 3, 4, 4, 5, 2, 3, 3, 4, 3, 4, 4, 5, 3, 4, 4, 5, 4, 5, 5, 6,
	1, 2, 2, 3, 2, 3, 3, 4, 2, 3, 3, 4, 3, 4, 4, 5, 2, 3, 3, 4, 3, 4, 4, 5, 3, 4, 4, 5, 4, 5, 5, 6,
	2, 3, 3, 4, 3, 4, 4, 5, 3, 4, 4, 5, 4, 5, 5, 6, 3, 4, 4, 5, 4, 5, 5, 6, 4, 5, 5, 6, 5, 6, 6, 7,
	1, 2, 2, 3, 2, 3, 3, 4, 2, 3, 3, 4, 3, 4, 4, 5, 2, 3, 3, 4, 3, 4, 4, 5, 3, 4, 4, 5, 4, 5, 5, 6,
	2, 3, 3, 4, 3, 4, 4, 5, 3, 4, 4, 5, 4, 5, 5, 6, 3, 4, 4, 5, 4, 5, 5, 6, 4, 5, 5, 6, 5, 6, 6, 7,
	2, 3, 3, 4, 3, 4, 4, 5, 3, 4, 4, 5, 4, 5, 5, 6, 3, 4, 4, 5, 4, 5, 5, 6, 4, 5, 5, 6, 5, 6, 6, 7,
	3, 4, 4, 5, 4, 5, 5, 6, 4, 5, 5, 6, 5, 6, 6, 7, 4, 5, 5, 6, 5, 6, 6, 7, 5, 6, 6, 7, 6, 7, 7, 8,
}

var bitmasks = [32]uint32{
	0x1, 0x3, 0x7, 0xf, 0x1f, 0x3f, 0x7f, 0xff,
	0x1ff, 0x3ff, 0x7ff, 0xfff, 0x1fff, 0x3fff, 0x7fff, 0xffff,
	0x1ffff, 0x3ffff, 0x7ffff, 0xfffff, 0x1fffff, 0x3fffff, 0x7fffff,
	0xffffff, 0x1ffffff, 0x3ffffff, 0x7ffffff, 0xfffffff, 0x1fffffff, 0x3fffffff, 0x7fffffff, 0xffffffff,
}

func decodeGolombRiceLengths(dst []byte, size int, br *bitReader2) bool {
	if br.pos >= len(br.buf) {
		return false
	}
	count := -br.bitpos
	v := uint32(br.buf[br.pos]) & (255 >> uint(br.bitpos))
	br.pos++
	d := 0
	for {
		if v == 0 {
			count += 8
		} else {
			x := kRiceCodeBits2Value[v]
			lo := uint32(count) + (x & 0x0f0f0f0f)
			hi := (x >> 4) & 0x0f0f0f0f
			binary.LittleEndian.PutUint32(dst[d:d+4], lo)
			binary.LittleEndian.PutUint32(dst[d+4:d+8], hi)
			d += int(kRiceCodeBits2Len[v])
			if d >= size {
				break
			}
			count = int(x >> 28)
		}
		if br.pos >= len(br.buf) {
			return false
		}
		v = uint32(br.buf[br.pos])
		br.pos++
	}
	if d > size {
		n := d - size
		for n > 0 {
			v &= v - 1
			n--
		}
	}
	bitpos := 0
	if (v & 1) == 0 {
		br.pos--
		bitpos = 8 - bsf(v)
	}
	br.bitpos = bitpos
	return true
}

func decodeGolombRiceBits(dst []byte, size int, bitcount uint, br *bitReader2) bool {
	if bitcount == 0 {
		return true
	}
	bitsReq := uint(br.bitpos) + bitcount*uint(size)
	bytesReq := (bitsReq + 7) >> 3
	if int(bytesReq) > len(br.buf)-br.pos {
		return false
	}
	p := br.pos
	bitpos := br.bitpos
	br.pos = p + int(bitsReq>>3)
	br.bitpos = int(bitsReq & 7)

	for i := 0; i < size; i++ {
		totalBits := bitpos + int(bitcount)
		byteIdx := p + (totalBits-1)>>3
		_ = byteIdx
		// Read bitcount bits MSB-first starting at (p, bitpos).
		var val uint32
		curP := p + (bitpos >> 3)
		curB := bitpos & 7
		rem := int(bitcount)
		for rem > 0 {
			avail := 8 - curB
			if avail > rem {
				avail = rem
			}
			chunk := (uint32(br.buf[curP]) >> uint(8-curB-avail)) & ((1 << uint(avail)) - 1)
			val = (val << uint(avail)) | chunk
			curB += avail
			if curB == 8 {
				curB = 0
				curP++
			}
			rem -= avail
		}
		dst[i] = byte((uint32(dst[i]) << bitcount) | val)
		bitpos += int(bitcount)
	}
	return true
}

type huffRange struct {
	symbol uint16
	num    uint16
}

func huffConvertToRanges(rng []huffRange, numSymbols int, P int, symlen []byte, br *bitReader) int {
	numRanges := P >> 1
	symIdx := 0
	slPos := 0

	if (P & 1) != 0 {
		br.refill()
		v := int(symlen[slPos])
		slPos++
		if v >= 8 {
			return -1
		}
		symIdx = br.readBitsNoRefill(v+1) + (1 << uint(v+1)) - 1
	}

	symsUsed := 0
	for i := 0; i < numRanges; i++ {
		br.refill()
		v := int(symlen[slPos])
		if v >= 9 {
			return -1
		}
		num := br.readBitsNoRefillZero(v) + (1 << uint(v))
		v = int(symlen[slPos+1])
		if v >= 8 {
			return -1
		}
		space := br.readBitsNoRefill(v+1) + (1 << uint(v+1)) - 1
		rng[i] = huffRange{symbol: uint16(symIdx), num: uint16(num)}
		symsUsed += num
		symIdx += num + space
		slPos += 2
	}

	if symIdx >= 256 || symsUsed >= numSymbols || symIdx+numSymbols-symsUsed > 256 {
		return -1
	}
	rng[numRanges] = huffRange{symbol: uint16(symIdx), num: uint16(numSymbols - symsUsed)}
	return numRanges + 1
}

var codePrefixInit = [12]uint32{0x0, 0x0, 0x2, 0x6, 0xE, 0x1E, 0x3E, 0x7E, 0xFE, 0x1FE, 0x2FE, 0x3FE}

func huffReadCodeLengthsOld(br *bitReader, syms []byte, codePrefix *[12]uint32) int {
	if br.readBitNoRefill() != 0 {
		avgBitsX4 := 32
		forcedBits := br.readBitsNoRefill(2)
		thres := uint32(1) << uint(31-(20>>uint(forcedBits)))
		sym := 0
		numSymbols := 0
		skip := br.readBit() != 0
		for {
			if !skip {
				if (br.bits & 0xff000000) == 0 {
					return -1
				}
				lz := bits.LeadingZeros32(br.bits)
				sym += br.readBitsNoRefill(2*(lz+1)) - 2 + 1
				if sym >= 256 {
					break
				}
			}
			skip = false
			br.refill()
			if (br.bits & 0xff000000) == 0 {
				return -1
			}
			lz := bits.LeadingZeros32(br.bits)
			n := br.readBitsNoRefill(2*(lz+1)) - 2 + 1
			if sym+n > 256 {
				return -1
			}
			br.refill()
			numSymbols += n
			for n > 0 {
				if br.bits < thres {
					return -1
				}
				lz = bits.LeadingZeros32(br.bits)
				v := br.readBitsNoRefill(lz+forcedBits+1) + ((lz - 1) << uint(forcedBits))
				codelen := (-(v & 1) ^ (v >> 1)) + ((avgBitsX4 + 2) >> 2)
				if codelen < 1 || codelen > 11 {
					return -1
				}
				avgBitsX4 = codelen + ((3*avgBitsX4 + 2) >> 2)
				br.refill()
				syms[codePrefix[codelen]] = byte(sym)
				codePrefix[codelen]++
				sym++
				n--
			}
			if sym == 256 {
				break
			}
		}
		if sym == 256 && numSymbols >= 2 {
			return numSymbols
		}
		return -1
	}

	numSymbols := br.readBitsNoRefill(8)
	if numSymbols == 0 {
		return -1
	}
	if numSymbols == 1 {
		syms[0] = byte(br.readBitsNoRefill(8))
	} else {
		codelenBits := br.readBitsNoRefill(3)
		if codelenBits > 4 {
			return -1
		}
		for i := 0; i < numSymbols; i++ {
			br.refill()
			sym := br.readBitsNoRefill(8)
			codelen := br.readBitsNoRefillZero(codelenBits) + 1
			if codelen > 11 {
				return -1
			}
			syms[codePrefix[codelen]] = byte(sym)
			codePrefix[codelen]++
		}
	}
	return numSymbols
}

func huffReadCodeLengthsNew(br *bitReader, syms []byte, codePrefix *[12]uint32) int {
	forcedBits := br.readBitsNoRefill(2)
	numSymbols := br.readBitsNoRefill(8) + 1
	fluff := br.readFluff(numSymbols)

	var codeLen [544]byte
	br2 := bitReader2{
		buf:    br.buf,
		pos:    br.pos - int(uint(24-br.bitpos+7)>>3),
		bitpos: (br.bitpos - 24) & 7,
	}
	if !decodeGolombRiceLengths(codeLen[:], numSymbols+fluff, &br2) {
		return -1
	}
	for i := numSymbols + fluff; i < numSymbols+fluff+16 && i < len(codeLen); i++ {
		codeLen[i] = 0
	}
	if !decodeGolombRiceBits(codeLen[:], numSymbols, uint(forcedBits), &br2) {
		return -1
	}

	br.bitpos = 24
	br.pos = br2.pos
	br.bits = 0
	br.refill()
	br.bits <<= uint(br2.bitpos)
	br.bitpos += br2.bitpos

	runningSum := 0x1e
	for i := 0; i < numSymbols; i++ {
		v := int(codeLen[i])
		v = -(v & 1) ^ (v >> 1)
		cl := v + (runningSum >> 2) + 1
		if cl < 1 || cl > 11 {
			return -1
		}
		codeLen[i] = byte(cl)
		runningSum += v
	}

	var rng [128]huffRange
	ranges := huffConvertToRanges(rng[:], numSymbols, fluff, codeLen[numSymbols:], br)
	if ranges <= 0 {
		return -1
	}
	cp := 0
	for i := 0; i < ranges; i++ {
		sym := int(rng[i].symbol)
		n := int(rng[i].num)
		for n > 0 {
			cl := codeLen[cp]
			cp++
			syms[codePrefix[cl]] = byte(sym)
			codePrefix[cl]++
			sym++
			n--
		}
	}
	return numSymbols
}

type huffRevLut struct {
	bits2len [2048]uint8
	bits2sym [2048]uint8
}

func huffMakeRevLut(prefixOrg, prefixCur *[12]uint32, syms []byte) (huffRevLut, bool) {
	var lut huffRevLut
	var fwdLen [2048]uint8
	var fwdSym [2048]uint8
	currSlot := uint32(0)

	for i := uint32(1); i < 11; i++ {
		start := prefixOrg[i]
		count := prefixCur[i] - start
		if count == 0 {
			continue
		}
		stepSize := uint32(1) << (11 - i)
		numToSet := count << (11 - i)
		if currSlot+numToSet > 2048 {
			return lut, false
		}
		for k := uint32(0); k < numToSet; k++ {
			fwdLen[currSlot+k] = uint8(i)
		}
		p := currSlot
		for j := uint32(0); j < count; j++ {
			sym := syms[start+j]
			for k := uint32(0); k < stepSize; k++ {
				fwdSym[p+k] = sym
			}
			p += stepSize
		}
		currSlot += numToSet
	}
	if count11 := prefixCur[11] - prefixOrg[11]; count11 != 0 {
		if currSlot+count11 > 2048 {
			return lut, false
		}
		for k := uint32(0); k < count11; k++ {
			fwdLen[currSlot+k] = 11
			fwdSym[currSlot+k] = syms[prefixOrg[11]+k]
		}
		currSlot += count11
	}
	if currSlot != 2048 {
		return lut, false
	}
	for i := uint32(0); i < 2048; i++ {
		rev := reverseBits11(i)
		lut.bits2len[rev] = fwdLen[i]
		lut.bits2sym[rev] = fwdSym[i]
	}
	return lut, true
}

func decodeBytesCore(dst, src []byte, s, sMid, sEnd int, lut *huffRevLut) bool {
	if s > sMid {
		return false
	}
	sMidOrg := sMid
	var srcBits, srcMidBits, srcEndBits uint32
	var srcBP, srcMidBP, srcEndBP int
	d := 0
	dstLen := len(dst)

	if sEnd-sMid >= 4 && dstLen >= 6 {
		limit := dstLen - 5
		sEnd -= 4
		for d < limit && s <= sMid && sMid <= sEnd {
			srcBits |= readU32LE(src, s) << uint(srcBP)
			s += (31 - srcBP) >> 3
			srcEndBits |= readU32BE(src, sEnd) << uint(srcEndBP)
			sEnd -= (31 - srcEndBP) >> 3
			srcMidBits |= readU32LE(src, sMid) << uint(srcMidBP)
			sMid += (31 - srcMidBP) >> 3

			srcBP |= 0x18
			srcEndBP |= 0x18
			srcMidBP |= 0x18

			k := srcBits & 0x7FF
			n := int(lut.bits2len[k])
			srcBits >>= uint(n)
			srcBP -= n
			dst[d+0] = lut.bits2sym[k]

			k = srcEndBits & 0x7FF
			n = int(lut.bits2len[k])
			srcEndBits >>= uint(n)
			srcEndBP -= n
			dst[d+1] = lut.bits2sym[k]

			k = srcMidBits & 0x7FF
			n = int(lut.bits2len[k])
			srcMidBits >>= uint(n)
			srcMidBP -= n
			dst[d+2] = lut.bits2sym[k]

			k = srcBits & 0x7FF
			n = int(lut.bits2len[k])
			srcBits >>= uint(n)
			srcBP -= n
			dst[d+3] = lut.bits2sym[k]

			k = srcEndBits & 0x7FF
			n = int(lut.bits2len[k])
			srcEndBits >>= uint(n)
			srcEndBP -= n
			dst[d+4] = lut.bits2sym[k]

			k = srcMidBits & 0x7FF
			n = int(lut.bits2len[k])
			srcMidBits >>= uint(n)
			srcMidBP -= n
			dst[d+5] = lut.bits2sym[k]

			d += 6
		}
		sEnd += 4
		s -= srcBP >> 3
		srcBP &= 7
		sEnd += srcEndBP >> 3
		srcEndBP &= 7
		sMid -= srcMidBP >> 3
		srcMidBP &= 7
	}

	for d < dstLen {
		if sMid-s <= 1 {
			if sMid-s == 1 {
				srcBits |= uint32(src[s]) << uint(srcBP)
			}
		} else {
			srcBits |= uint32(readU16LE(src, s)) << uint(srcBP)
		}
		k := srcBits & 0x7FF
		n := int(lut.bits2len[k])
		srcBP -= n
		srcBits >>= uint(n)
		dst[d] = lut.bits2sym[k]
		d++
		s += (7 - srcBP) >> 3
		srcBP &= 7

		if d < dstLen {
			if sEnd-sMid <= 1 {
				if sEnd-sMid == 1 {
					srcEndBits |= uint32(src[sMid]) << uint(srcEndBP)
					srcMidBits |= uint32(src[sMid]) << uint(srcMidBP)
				}
			} else {
				v := uint32(readU16LE(src, sEnd-2))
				srcEndBits |= (((v >> 8) | (v << 8)) & 0xffff) << uint(srcEndBP)
				srcMidBits |= uint32(readU16LE(src, sMid)) << uint(srcMidBP)
			}
			k = srcEndBits & 0x7FF
			n = int(lut.bits2len[k])
			dst[d] = lut.bits2sym[k]
			d++
			srcEndBP -= n
			srcEndBits >>= uint(n)
			sEnd -= (7 - srcEndBP) >> 3
			srcEndBP &= 7

			if d < dstLen {
				k = srcMidBits & 0x7FF
				n = int(lut.bits2len[k])
				dst[d] = lut.bits2sym[k]
				d++
				srcMidBP -= n
				srcMidBits >>= uint(n)
				sMid += (7 - srcMidBP) >> 3
				srcMidBP &= 7
			}
		}
		if s > sMid || sMid > sEnd {
			return false
		}
	}
	return s == sMidOrg && sEnd == sMid
}

func decodeBytesType12(src []byte, dst []byte, typ int) int {
	br := newBitReader(src, 0, len(src))
	codePrefix := codePrefixInit
	var syms [1280]byte
	var numSyms int

	if br.readBitNoRefill() == 0 {
		numSyms = huffReadCodeLengthsOld(&br, syms[:], &codePrefix)
	} else if br.readBitNoRefill() == 0 {
		numSyms = huffReadCodeLengthsNew(&br, syms[:], &codePrefix)
	} else {
		return -1
	}
	if numSyms < 1 {
		return -1
	}
	pos := br.pos - ((24 - br.bitpos) / 8)
	if numSyms == 1 {
		for i := range dst {
			dst[i] = syms[0]
		}
		return len(src)
	}

	revLut, ok := huffMakeRevLut(&codePrefixInit, &codePrefix, syms[:])
	if !ok {
		return -1
	}

	if typ == 1 {
		if pos+3 > len(src) {
			return -1
		}
		splitMid := int(readU16LE(src, pos))
		pos += 2
		if pos+splitMid > len(src) {
			return -1
		}
		if !decodeBytesCore(dst, src, pos, pos+splitMid, len(src), &revLut) {
			return -1
		}
	} else {
		if pos+6 > len(src) {
			return -1
		}
		half := (len(dst) + 1) >> 1
		splitMid := int(readU32LE(src, pos) & 0xFFFFFF)
		pos += 3
		if splitMid > len(src)-pos {
			return -1
		}
		srcMid := pos + splitMid
		splitLeft := int(readU16LE(src, pos))
		pos += 2
		if srcMid-pos < splitLeft+2 || len(src)-srcMid < 3 {
			return -1
		}
		splitRight := int(readU16LE(src, srcMid))
		if len(src)-(srcMid+2) < splitRight+2 {
			return -1
		}
		if !decodeBytesCore(dst[:half], src, pos, pos+splitLeft, srcMid, &revLut) {
			return -1
		}
		if !decodeBytesCore(dst[half:], src, srcMid+2, srcMid+2+splitRight, len(src), &revLut) {
			return -1
		}
	}
	return len(src)
}

func getBlockSize(src []byte, destCapacity int) (int, int) {
	if len(src) < 2 {
		return -1, -1
	}
	chunkType := (src[0] >> 4) & 0x7
	if chunkType == 0 {
		var srcSize, hdr int
		if src[0] >= 0x80 {
			srcSize = (int(src[0])<<8 | int(src[1])) & 0xFFF
			hdr = 2
		} else {
			if len(src) < 3 {
				return -1, -1
			}
			srcSize = int(src[0])<<16 | int(src[1])<<8 | int(src[2])
			if (srcSize &^ 0x3ffff) != 0 {
				return -1, -1
			}
			hdr = 3
		}
		if srcSize > destCapacity || len(src)-hdr < srcSize {
			return -1, -1
		}
		return hdr + srcSize, srcSize
	}
	if chunkType >= 6 {
		return -1, -1
	}
	var srcSize, dstSize, hdr int
	if src[0] >= 0x80 {
		if len(src) < 3 {
			return -1, -1
		}
		v := uint32(src[0])<<16 | uint32(src[1])<<8 | uint32(src[2])
		srcSize = int(v & 0x3ff)
		dstSize = srcSize + int((v>>10)&0x3ff) + 1
		hdr = 3
	} else {
		if len(src) < 5 {
			return -1, -1
		}
		v := uint32(src[1])<<24 | uint32(src[2])<<16 | uint32(src[3])<<8 | uint32(src[4])
		srcSize = int(v & 0x3ffff)
		dstSize = int(((v >> 18) | (uint32(src[0]) << 14))&0x3FFFF) + 1
		if srcSize >= dstSize {
			return -1, -1
		}
		hdr = 5
	}
	if len(src)-hdr < srcSize || dstSize > destCapacity {
		return -1, -1
	}
	return srcSize, dstSize
}

func decodeBytes(dstBuf []byte, src []byte, forceCopy bool, scratch []byte) (out []byte, consumed int, ok bool) {
	if len(src) < 2 {
		return nil, -1, false
	}
	chunkType := (src[0] >> 4) & 0x7
	if chunkType == 0 {
		var srcSize, hdr int
		if src[0] >= 0x80 {
			srcSize = (int(src[0])<<8 | int(src[1])) & 0xFFF
			hdr = 2
		} else {
			if len(src) < 3 {
				return nil, -1, false
			}
			srcSize = int(src[0])<<16 | int(src[1])<<8 | int(src[2])
			if (srcSize &^ 0x3ffff) != 0 {
				return nil, -1, false
			}
			hdr = 3
		}
		if srcSize > len(dstBuf) || len(src)-hdr < srcSize {
			return nil, -1, false
		}
		if forceCopy {
			copy(dstBuf[:srcSize], src[hdr:hdr+srcSize])
			return dstBuf[:srcSize], hdr + srcSize, true
		}
		return src[hdr : hdr+srcSize], hdr + srcSize, true
	}

	var srcSize, dstSize, hdr int
	if src[0] >= 0x80 {
		if len(src) < 3 {
			return nil, -1, false
		}
		v := uint32(src[0])<<16 | uint32(src[1])<<8 | uint32(src[2])
		srcSize = int(v & 0x3ff)
		dstSize = srcSize + int((v>>10)&0x3ff) + 1
		hdr = 3
	} else {
		if len(src) < 5 {
			return nil, -1, false
		}
		v := uint32(src[1])<<24 | uint32(src[2])<<16 | uint32(src[3])<<8 | uint32(src[4])
		srcSize = int(v & 0x3ffff)
		dstSize = int(((v >> 18) | (uint32(src[0]) << 14))&0x3FFFF) + 1
		if srcSize >= dstSize {
			return nil, -1, false
		}
		hdr = 5
	}
	if len(src)-hdr < srcSize || dstSize > len(dstBuf) {
		return nil, -1, false
	}

	subScratch := scratch
	// Avoid overlapping dstBuf when dstBuf points to the start of scratch.
	if len(dstBuf) > 0 && len(scratch) > 0 && &dstBuf[0] == &scratch[0] {
		if len(scratch) < dstSize {
			return nil, -1, false
		}
		subScratch = scratch[dstSize:]
	}

	payload := src[hdr : hdr+srcSize]
	dst := dstBuf[:dstSize]
	var used int
	switch chunkType {
	case 1:
		used = decodeTans(payload, dst, subScratch)
	case 2, 4:
		used = decodeBytesType12(payload, dst, int(chunkType>>1))
	case 3:
		used = decodeRLE(payload, dst, subScratch)
	case 5:
		used = decodeRecursive(payload, dst, subScratch)
	default:
		return nil, -1, false
	}
	if used != srcSize {
		return nil, -1, false
	}
	return dst, hdr + srcSize, true
}

func decodeMultiArray(src, dst []byte, arrayCount int, forceCopy bool, scratch []byte) (arrays [][]byte, totalSize int, consumed int, ok bool) {
	if len(src) < 4 {
		return nil, 0, -1, false
	}
	pos := 0
	numArrays := int(src[pos])
	pos++
	if (numArrays & 0x80) == 0 {
		return nil, 0, -1, false
	}
	numArrays &= 0x3f

	dstIsScratch := len(dst) > 0 && len(scratch) > 0 && &dst[0] == &scratch[0]
	dstEnd := len(dst)
	if dstIsScratch {
		half := (len(scratch) - 0xc000) >> 1
		if half < 0 {
			return nil, 0, -1, false
		}
		dstEnd = half
		scratch = scratch[half:]
	}

	arrays = make([][]byte, arrayCount)
	if numArrays == 0 {
		d := 0
		for i := 0; i < arrayCount; i++ {
			chunk, n, good := decodeBytes(dst[d:dstEnd], src[pos:], forceCopy, scratch)
			if !good {
				return nil, 0, -1, false
			}
			arrays[i] = chunk
			d += len(chunk)
			pos += n
			totalSize += len(chunk)
		}
		return arrays, totalSize, pos, true
	}

	entropyData := make([][]byte, numArrays)
	sc := 0
	for i := 0; i < numArrays; i++ {
		chunk, n, good := decodeBytes(scratch[sc:], src[pos:], forceCopy, scratch[sc:])
		if !good {
			return nil, 0, -1, false
		}
		entropyData[i] = chunk
		sc += len(chunk)
		totalSize += len(chunk)
		pos += n
	}

	if len(src)-pos < 3 {
		return nil, 0, -1, false
	}
	Q := int(readU16LE(src, pos))
	pos += 2

	_, numIndexes := getBlockSize(src[pos:], totalSize)
	if numIndexes < 0 {
		return nil, 0, -1, false
	}
	numLens := numIndexes - arrayCount
	if numLens < 1 {
		return nil, 0, -1, false
	}
	if len(scratch)-sc < numIndexes*2 {
		return nil, 0, -1, false
	}
	intervalLenLog2 := scratch[sc : sc+numIndexes]
	sc += numIndexes
	intervalIndexes := scratch[sc : sc+numIndexes]
	sc += numIndexes

	if (Q & 0x8000) != 0 {
		idxOut, n, good := decodeBytes(intervalIndexes, src[pos:], true, scratch[sc:])
		if !good || len(idxOut) != numIndexes {
			return nil, 0, -1, false
		}
		pos += n
		for i := 0; i < numIndexes; i++ {
			t := idxOut[i]
			intervalLenLog2[i] = t >> 4
			intervalIndexes[i] = t & 0xF
		}
		numLens = numIndexes
	} else {
		llChunk := numIndexes - arrayCount
		idxOut, n, good := decodeBytes(intervalIndexes, src[pos:], true, scratch[sc:])
		if !good || len(idxOut) != numIndexes {
			return nil, 0, -1, false
		}
		pos += n
		llOut, n2, good := decodeBytes(intervalLenLog2[:llChunk], src[pos:], true, scratch[sc:])
		if !good || len(llOut) != llChunk {
			return nil, 0, -1, false
		}
		pos += n2
		for i := 0; i < llChunk; i++ {
			if intervalLenLog2[i] > 16 {
				return nil, 0, -1, false
			}
		}
	}

	varbitsCompLen := Q & 0x3FFF
	if len(src)-pos < varbitsCompLen {
		return nil, 0, -1, false
	}
	decodedIntervals := make([]uint32, numLens)
	f := pos
	var bitsF, bitsB uint32
	bitposF, bitposB := 24, 24
	srcEndActual := pos + varbitsCompLen
	b := srcEndActual

	i := 0
	for ; i+2 <= numLens; i += 2 {
		bitsF |= readU32BE(src, f) >> uint(24-bitposF)
		f += (bitposF + 7) >> 3
		bitsB |= readU32LEBack(src, b) >> uint(24-bitposB)
		b -= (bitposB + 7) >> 3

		nbF := int(intervalLenLog2[i])
		nbB := int(intervalLenLog2[i+1])
		bitsF = bits.RotateLeft32(bitsF|1, nbF)
		bitposF += nbF - 8*((bitposF+7)>>3)
		bitsB = bits.RotateLeft32(bitsB|1, nbB)
		bitposB += nbB - 8*((bitposB+7)>>3)

		valF := bitsF & bitmasks[nbF]
		bitsF &^= bitmasks[nbF]
		valB := bitsB & bitmasks[nbB]
		bitsB &^= bitmasks[nbB]
		decodedIntervals[i] = valF
		decodedIntervals[i+1] = valB
	}
	if i < numLens {
		bitsF |= readU32BE(src, f) >> uint(24-bitposF)
		nbF := int(intervalLenLog2[i])
		bitsF = bits.RotateLeft32(bitsF|1, nbF)
		decodedIntervals[i] = bitsF & bitmasks[nbF]
	}

	if intervalIndexes[numIndexes-1] != 0 {
		return nil, 0, -1, false
	}
	indi, leni := 0, 0
	incLeni := 0
	if (Q & 0x8000) != 0 {
		incLeni = 1
	}
	d := 0
	for arri := 0; arri < arrayCount; arri++ {
		startD := d
		if indi >= numIndexes {
			return nil, 0, -1, false
		}
		for {
			source := int(intervalIndexes[indi])
			indi++
			if source == 0 {
				break
			}
			if source > numArrays || leni >= numLens {
				return nil, 0, -1, false
			}
			curLen := int(decodedIntervals[leni])
			leni++
			if curLen > len(entropyData[source-1]) || curLen > dstEnd-d {
				return nil, 0, -1, false
			}
			copy(dst[d:d+curLen], entropyData[source-1][:curLen])
			entropyData[source-1] = entropyData[source-1][curLen:]
			d += curLen
		}
		leni += incLeni
		arrays[arri] = dst[startD:d]
	}
	if indi != numIndexes || leni != numLens {
		return nil, 0, -1, false
	}
	for i := 0; i < numArrays; i++ {
		if len(entropyData[i]) != 0 {
			return nil, 0, -1, false
		}
	}
	return arrays, totalSize, srcEndActual, true
}

func decodeRecursive(src, dst, scratch []byte) int {
	if len(src) < 6 {
		return -1
	}
	n := int(src[0] & 0x7f)
	if n < 2 {
		return -1
	}
	if (src[0] & 0x80) == 0 {
		pos := 1
		d := 0
		for n > 0 {
			chunk, used, ok := decodeBytes(dst[d:], src[pos:], true, scratch)
			if !ok {
				return -1
			}
			d += len(chunk)
			pos += used
			n--
		}
		if d != len(dst) {
			return -1
		}
		return pos
	}
	_, total, used, ok := decodeMultiArray(src, dst, 1, true, scratch)
	if !ok || total != len(dst) {
		return -1
	}
	return used
}

func decodeRLE(src, dst, scratch []byte) int {
	if len(src) <= 1 {
		if len(src) != 1 {
			return -1
		}
		for i := range dst {
			dst[i] = src[0]
		}
		return 1
	}
	cmdBuf := src[1:]
	if src[0] != 0 {
		out, n, ok := decodeBytes(scratch, src, true, scratch)
		if !ok || n <= 0 {
			return -1
		}
		rem := len(src) - n
		cmdLen := len(out) + rem
		if cmdLen > len(scratch) {
			return -1
		}
		copy(scratch[len(out):cmdLen], src[n:])
		cmdBuf = scratch[:cmdLen]
	}

	cp, cpEnd := 0, len(cmdBuf)
	d, dstEnd := 0, len(dst)
	var rleByte byte

	for cp < cpEnd {
		cmd := uint32(cmdBuf[cpEnd-1])
		if cmd-1 >= 0x2f {
			cpEnd--
			nCopy := int((^cmd) & 0xF)
			nRle := int(cmd >> 4)
			if dstEnd-d < nCopy+nRle || cpEnd-cp < nCopy {
				return -1
			}
			copy(dst[d:d+nCopy], cmdBuf[cp:cp+nCopy])
			cp += nCopy
			d += nCopy
			for i := 0; i < nRle; i++ {
				dst[d+i] = rleByte
			}
			d += nRle
		} else if cmd >= 0x10 {
			if cpEnd-cp < 2 {
				return -1
			}
			data := int(readU16LE(cmdBuf, cpEnd-2)) - 4096
			cpEnd -= 2
			nCopy := data & 0x3F
			nRle := data >> 6
			if dstEnd-d < nCopy+nRle || cpEnd-cp < nCopy {
				return -1
			}
			copy(dst[d:d+nCopy], cmdBuf[cp:cp+nCopy])
			cp += nCopy
			d += nCopy
			for i := 0; i < nRle; i++ {
				dst[d+i] = rleByte
			}
			d += nRle
		} else if cmd == 1 {
			if cp >= cpEnd-1 {
				return -1
			}
			rleByte = cmdBuf[cp]
			cp++
			cpEnd--
		} else if cmd >= 9 {
			if cpEnd-cp < 2 {
				return -1
			}
			nRle := (int(readU16LE(cmdBuf, cpEnd-2)) - 0x8ff) * 128
			cpEnd -= 2
			if dstEnd-d < nRle {
				return -1
			}
			for i := 0; i < nRle; i++ {
				dst[d+i] = rleByte
			}
			d += nRle
		} else {
			if cpEnd-cp < 2 {
				return -1
			}
			nCopy := (int(readU16LE(cmdBuf, cpEnd-2)) - 511) * 64
			cpEnd -= 2
			if cpEnd-cp < nCopy || dstEnd-d < nCopy {
				return -1
			}
			copy(dst[d:d+nCopy], cmdBuf[cp:cp+nCopy])
			d += nCopy
			cp += nCopy
		}
	}
	if cpEnd != cp || d != dstEnd {
		return -1
	}
	return len(src)
}

type tansData struct {
	aUsed int
	bUsed int
	A     [256]uint8
	B     [256]uint32
}

type tansLutEnt struct {
	x      uint32
	bitsX  uint8
	symbol uint8
	w      uint16
}

func insertionSortU8(a []uint8) {
	for i := 1; i < len(a); i++ {
		t := a[i]
		j := i
		for ; j > 0 && t < a[j-1]; j-- {
			a[j] = a[j-1]
		}
		a[j] = t
	}
}

func insertionSortU32(a []uint32) {
	for i := 1; i < len(a); i++ {
		t := a[i]
		j := i
		for ; j > 0 && t < a[j-1]; j-- {
			a[j] = a[j-1]
		}
		a[j] = t
	}
}

func tansDecodeTable(br *bitReader, lBits int, td *tansData) bool {
	br.refill()
	if br.readBitNoRefill() != 0 {
		Q := br.readBitsNoRefill(3)
		numSymbols := br.readBitsNoRefill(8) + 1
		if numSymbols < 2 {
			return false
		}
		fluff := br.readFluff(numSymbols)
		totalRice := fluff + numSymbols
		var rice [528]uint8
		br2 := bitReader2{
			buf:    br.buf,
			pos:    br.pos - int(uint(24-br.bitpos+7)>>3),
			bitpos: (br.bitpos - 24) & 7,
		}
		if !decodeGolombRiceLengths(rice[:], totalRice, &br2) {
			return false
		}
		for i := totalRice; i < totalRice+16 && i < len(rice); i++ {
			rice[i] = 0
		}
		br.bitpos = 24
		br.pos = br2.pos
		br.bits = 0
		br.refill()
		br.bits <<= uint(br2.bitpos)
		br.bitpos += br2.bitpos

		var rng [133]huffRange
		ranges := huffConvertToRanges(rng[:], numSymbols, fluff, rice[numSymbols:], br)
		if ranges < 0 {
			return false
		}
		br.refill()

		L := 1 << uint(lBits)
		riceIdx := 0
		average := 6
		sum := 0
		aIdx, bIdx := 0, 0
		for ri := 0; ri < ranges; ri++ {
			sym := int(rng[ri].symbol)
			num := int(rng[ri].num)
			for num > 0 {
				br.refill()
				nextra := Q + int(rice[riceIdx])
				riceIdx++
				if nextra > 15 {
					return false
				}
				v := br.readBitsNoRefillZero(nextra) + (1 << uint(nextra)) - (1 << uint(Q))
				avgDiv4 := average >> 2
				limit := 2 * avgDiv4
				if v <= limit {
					v = avgDiv4 + (-(v & 1) ^ int(uint32(v)>>1))
				}
				if limit > v {
					limit = v
				}
				v++
				average += limit - avgDiv4
				if v == 1 {
					td.A[aIdx] = uint8(sym)
					aIdx++
				} else if v >= 2 {
					td.B[bIdx] = (uint32(sym) << 16) + uint32(v)
					bIdx++
				}
				sum += v
				sym++
				num--
			}
		}
		td.aUsed = aIdx
		td.bUsed = bIdx
		return sum == L
	}

	var seen [256]bool
	L := 1 << uint(lBits)
	count := br.readBitsNoRefill(3) + 1
	bitsPerSym := bsr(uint32(lBits)) + 1
	maxDeltaBits := br.readBitsNoRefill(bitsPerSym)
	if maxDeltaBits == 0 || maxDeltaBits > lBits {
		return false
	}
	weight := 0
	totalWeights := 0
	aIdx, bIdx := 0, 0
	for count > 0 {
		br.refill()
		sym := br.readBitsNoRefill(8)
		if seen[sym] {
			return false
		}
		delta := br.readBitsNoRefill(maxDeltaBits)
		weight += delta
		if weight == 0 {
			return false
		}
		seen[sym] = true
		if weight == 1 {
			td.A[aIdx] = uint8(sym)
			aIdx++
		} else {
			td.B[bIdx] = (uint32(sym) << 16) + uint32(weight)
			bIdx++
		}
		totalWeights += weight
		count--
	}
	br.refill()
	sym := br.readBitsNoRefill(8)
	if seen[sym] {
		return false
	}
	if L-totalWeights < weight || L-totalWeights <= 1 {
		return false
	}
	td.B[bIdx] = (uint32(sym) << 16) + uint32(L-totalWeights)
	bIdx++
	td.aUsed = aIdx
	td.bUsed = bIdx
	insertionSortU8(td.A[:aIdx])
	insertionSortU32(td.B[:bIdx])
	return true
}

func tansInitLut(td *tansData, lBits int, lut []tansLutEnt) {
	L := 1 << uint(lBits)
	slotsLeft := L - td.aUsed
	sa := slotsLeft >> 2
	var ptr [4]int
	ptr[0] = 0
	sb := sa
	if (slotsLeft & 3) > 0 {
		sb++
	}
	ptr[1] = sb
	sb += sa
	if (slotsLeft & 3) > 1 {
		sb++
	}
	ptr[2] = sb
	sb += sa
	if (slotsLeft & 3) > 2 {
		sb++
	}
	ptr[3] = sb

	for i := 0; i < td.aUsed; i++ {
		lut[slotsLeft+i] = tansLutEnt{
			w:      0,
			bitsX:  uint8(lBits),
			symbol: td.A[i],
			x:      uint32(L - 1),
		}
	}

	weightsSum := 0
	for i := 0; i < td.bUsed; i++ {
		weight := int(td.B[i] & 0xffff)
		symbol := uint8(td.B[i] >> 16)
		if weight > 4 {
			symBits := bsr(uint32(weight))
			Z := lBits - symBits
			le := tansLutEnt{
				symbol: symbol,
				bitsX:  uint8(Z),
				x:      uint32((1 << uint(Z)) - 1),
				w:      uint16((L - 1) & (weight << uint(Z))),
			}
			add := 1 << uint(Z)
			X := (1 << uint(symBits+1)) - weight
			for j := 0; j < 4; j++ {
				dst := ptr[j]
				Y := (weight + ((weightsSum - j - 1) & 3)) >> 2
				if X >= Y {
					for n := 0; n < Y; n++ {
						lut[dst] = le
						dst++
						le.w += uint16(add)
					}
					X -= Y
				} else {
					for n := 0; n < X; n++ {
						lut[dst] = le
						dst++
						le.w += uint16(add)
					}
					Z--
					add >>= 1
					le.bitsX = uint8(Z)
					le.w = 0
					le.x >>= 1
					for n := 0; n < Y-X; n++ {
						lut[dst] = le
						dst++
						le.w += uint16(add)
					}
					X = weight
				}
				ptr[j] = dst
			}
		} else {
			bitsMask := uint32(((1 << uint(weight)) - 1) << uint(weightsSum&3))
			bitsMask |= bitsMask >> 4
			ww := weight
			for n := weight; n > 0; n-- {
				idx := bsf(bitsMask)
				bitsMask &= bitsMask - 1
				wb := bsr(uint32(ww))
				lut[ptr[idx]] = tansLutEnt{
					symbol: symbol,
					bitsX:  uint8(lBits - wb),
					x:      uint32((1 << uint(lBits-wb)) - 1),
					w:      uint16((L - 1) & (ww << uint(lBits-wb))),
				}
				ptr[idx]++
				ww++
			}
		}
		weightsSum += weight
	}
}

func decodeTans(src, dst, _ []byte) int {
	if len(src) < 8 || len(dst) < 5 {
		return -1
	}
	br := newBitReader(src, 0, len(src))
	if br.readBitNoRefill() != 0 {
		return -1
	}
	lBits := br.readBitsNoRefill(2) + 8
	var td tansData
	if !tansDecodeTable(&br, lBits, &td) {
		return -1
	}
	pos := br.pos - (24-br.bitpos)/8
	if pos >= len(src) {
		return -1
	}

	lut := make([]tansLutEnt, 1<<uint(lBits))
	tansInitLut(&td, lBits, lut)

	lMask := uint32((1 << uint(lBits)) - 1)
	ptrF := pos
	ptrB := len(src)
	bitsF := readU32LE(src, ptrF)
	ptrF += 4
	bitsB := readU32BEBack(src, ptrB)
	ptrB -= 4
	bitposF, bitposB := 32, 32

	state0 := bitsF & lMask
	state1 := bitsB & lMask
	bitsF >>= uint(lBits)
	bitposF -= lBits
	bitsB >>= uint(lBits)
	bitposB -= lBits

	state2 := bitsF & lMask
	state3 := bitsB & lMask
	bitsF >>= uint(lBits)
	bitposF -= lBits
	bitsB >>= uint(lBits)
	bitposB -= lBits

	bitsF |= readU32LE(src, ptrF) << uint(bitposF)
	ptrF += (31 - bitposF) >> 3
	bitposF |= 24

	state4 := bitsF & lMask
	bitsF >>= uint(lBits)
	bitposF -= lBits

	ptrF -= bitposF >> 3
	bitposF &= 7
	ptrB += bitposB >> 3
	bitposB &= 7

	if ptrF > ptrB {
		return -1
	}

	d := 0
	dstEnd := len(dst) - 5
	for d < dstEnd {
		// forward 0, 1
		bitsF |= readU32LE(src, ptrF) << uint(bitposF)
		ptrF += (31 - bitposF) >> 3
		bitposF |= 24
		e := lut[state0]
		dst[d] = e.symbol
		d++
		bitposF -= int(e.bitsX)
		state0 = (bitsF & e.x) + uint32(e.w)
		bitsF >>= uint(e.bitsX)
		if d >= dstEnd {
			break
		}
		e = lut[state1]
		dst[d] = e.symbol
		d++
		bitposF -= int(e.bitsX)
		state1 = (bitsF & e.x) + uint32(e.w)
		bitsF >>= uint(e.bitsX)
		if d >= dstEnd {
			break
		}

		// forward 2, 3
		bitsF |= readU32LE(src, ptrF) << uint(bitposF)
		ptrF += (31 - bitposF) >> 3
		bitposF |= 24
		e = lut[state2]
		dst[d] = e.symbol
		d++
		bitposF -= int(e.bitsX)
		state2 = (bitsF & e.x) + uint32(e.w)
		bitsF >>= uint(e.bitsX)
		if d >= dstEnd {
			break
		}
		e = lut[state3]
		dst[d] = e.symbol
		d++
		bitposF -= int(e.bitsX)
		state3 = (bitsF & e.x) + uint32(e.w)
		bitsF >>= uint(e.bitsX)
		if d >= dstEnd {
			break
		}

		// forward 4
		bitsF |= readU32LE(src, ptrF) << uint(bitposF)
		ptrF += (31 - bitposF) >> 3
		bitposF |= 24
		e = lut[state4]
		dst[d] = e.symbol
		d++
		bitposF -= int(e.bitsX)
		state4 = (bitsF & e.x) + uint32(e.w)
		bitsF >>= uint(e.bitsX)
		if d >= dstEnd {
			break
		}

		// backward 0, 1
		bitsB |= readU32BEBack(src, ptrB) << uint(bitposB)
		ptrB -= (31 - bitposB) >> 3
		bitposB |= 24
		e = lut[state0]
		dst[d] = e.symbol
		d++
		bitposB -= int(e.bitsX)
		state0 = (bitsB & e.x) + uint32(e.w)
		bitsB >>= uint(e.bitsX)
		if d >= dstEnd {
			break
		}
		e = lut[state1]
		dst[d] = e.symbol
		d++
		bitposB -= int(e.bitsX)
		state1 = (bitsB & e.x) + uint32(e.w)
		bitsB >>= uint(e.bitsX)
		if d >= dstEnd {
			break
		}

		// backward 2, 3
		bitsB |= readU32BEBack(src, ptrB) << uint(bitposB)
		ptrB -= (31 - bitposB) >> 3
		bitposB |= 24
		e = lut[state2]
		dst[d] = e.symbol
		d++
		bitposB -= int(e.bitsX)
		state2 = (bitsB & e.x) + uint32(e.w)
		bitsB >>= uint(e.bitsX)
		if d >= dstEnd {
			break
		}
		e = lut[state3]
		dst[d] = e.symbol
		d++
		bitposB -= int(e.bitsX)
		state3 = (bitsB & e.x) + uint32(e.w)
		bitsB >>= uint(e.bitsX)
		if d >= dstEnd {
			break
		}

		// backward 4
		bitsB |= readU32BEBack(src, ptrB) << uint(bitposB)
		ptrB -= (31 - bitposB) >> 3
		bitposB |= 24
		e = lut[state4]
		dst[d] = e.symbol
		d++
		bitposB -= int(e.bitsX)
		state4 = (bitsB & e.x) + uint32(e.w)
		bitsB >>= uint(e.bitsX)
		if d >= dstEnd {
			break
		}
	}

	if (ptrB-ptrF)+(bitposF>>3)+(bitposB>>3) != 0 {
		return -1
	}
	if ((state0 | state1 | state2 | state3 | state4) &^ 0xFF) != 0 {
		return -1
	}
	dst[dstEnd+0] = byte(state0)
	dst[dstEnd+1] = byte(state1)
	dst[dstEnd+2] = byte(state2)
	dst[dstEnd+3] = byte(state3)
	dst[dstEnd+4] = byte(state4)
	return len(src)
}
