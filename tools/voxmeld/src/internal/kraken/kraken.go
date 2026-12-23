// Package kraken implements a pure-Go Oodle Kraken decompressor (decoder type 6)
// based on the format reverse-engineered in https://github.com/powzix/ooz.
package kraken

import (
	"errors"
	"fmt"
	"sync"
)

const scratchSize = 0x6C000

var scratchPool = sync.Pool{
	New: func() any {
		b := make([]byte, scratchSize)
		return &b
	},
}

type header struct {
	decoderType    int
	restartDecoder bool
	uncompressed   bool
	useChecksums   bool
}

type quantumHeader struct {
	compressedSize     uint32
	checksum           uint32
	flag1              uint8
	flag2              uint8
	wholeMatchDistance uint32
}

type lzTable struct {
	cmdStream  []byte
	litStream  []byte
	offsStream []int32
	lenStream  []int32
}

// Decompress decodes an Oodle Kraken compressed block (src) into a newly
// allocated buffer of size dstLen (or exact dstLen bytes).
func Decompress(src []byte, dstLen int) ([]byte, error) {
	if dstLen < 0 {
		return nil, errors.New("negative destination length")
	}
	dst := make([]byte, dstLen)
	if dstLen == 0 {
		if len(src) != 0 {
			return nil, errors.New("unexpected trailing input for empty output")
		}
		return dst, nil
	}

	sp := scratchPool.Get().(*[]byte)
	defer scratchPool.Put(sp)
	scratch := *sp
	var hdr header
	srcPos := 0
	offset := 0
	rem := dstLen

	for rem > 0 {
		if (offset & 0x3FFFF) == 0 {
			nextPos, ok := parseHeader(&hdr, src, srcPos)
			if !ok {
				return nil, fmt.Errorf("invalid Oodle header at offset %d", srcPos)
			}
			srcPos = nextPos
			if hdr.decoderType != 6 {
				return nil, fmt.Errorf("unsupported Oodle decoder type %d (only Kraken=6 supported)", hdr.decoderType)
			}
		}

		dstChunk := rem
		if dstChunk > 0x40000 {
			dstChunk = 0x40000
		}

		if hdr.uncompressed {
			if len(src)-srcPos < dstChunk {
				return nil, errors.New("truncated uncompressed Oodle block")
			}
			copy(dst[offset:offset+dstChunk], src[srcPos:srcPos+dstChunk])
			srcPos += dstChunk
			offset += dstChunk
			rem -= dstChunk
			continue
		}

		var qhdr quantumHeader
		nextPos, ok := parseQuantumHeader(&qhdr, src, srcPos, hdr.useChecksums)
		if !ok {
			return nil, fmt.Errorf("invalid Kraken quantum header at offset %d", srcPos)
		}
		srcPos = nextPos
		if uint32(len(src)-srcPos) < qhdr.compressedSize {
			return nil, errors.New("truncated Kraken quantum payload")
		}
		if qhdr.compressedSize > uint32(dstChunk) {
			return nil, errors.New("Kraken quantum compressed size exceeds output size")
		}

		if qhdr.compressedSize == 0 {
			if qhdr.wholeMatchDistance != 0 {
				if int(qhdr.wholeMatchDistance) > offset {
					return nil, errors.New("Kraken whole-match distance out of range")
				}
				d := offset
				s := offset - int(qhdr.wholeMatchDistance)
				for i := 0; i < dstChunk; i++ {
					dst[d+i] = dst[s+i]
				}
			} else {
				val := byte(qhdr.checksum)
				for i := 0; i < dstChunk; i++ {
					dst[offset+i] = val
				}
			}
			offset += dstChunk
			rem -= dstChunk
			continue
		}

		if int(qhdr.compressedSize) == dstChunk {
			copy(dst[offset:offset+dstChunk], src[srcPos:srcPos+dstChunk])
			srcPos += dstChunk
			offset += dstChunk
			rem -= dstChunk
			continue
		}

		used, err := decodeQuantum(dst, offset, dstChunk, src[srcPos:srcPos+int(qhdr.compressedSize)], scratch)
		if err != nil {
			return nil, err
		}
		if used != int(qhdr.compressedSize) {
			return nil, fmt.Errorf("Kraken quantum consumed %d bytes, expected %d", used, qhdr.compressedSize)
		}
		srcPos += used
		offset += dstChunk
		rem -= dstChunk
	}

	if srcPos != len(src) {
		return nil, fmt.Errorf("trailing bytes after Kraken stream: %d", len(src)-srcPos)
	}
	return dst, nil
}

func parseHeader(hdr *header, src []byte, pos int) (int, bool) {
	if pos+2 > len(src) {
		return pos, false
	}
	b := src[pos]
	if (b & 0xF) != 0xC {
		return pos, false
	}
	if ((b >> 4) & 3) != 0 {
		return pos, false
	}
	hdr.restartDecoder = ((b >> 7) & 1) != 0
	hdr.uncompressed = ((b >> 6) & 1) != 0
	b2 := src[pos+1]
	hdr.decoderType = int(b2 & 0x7F)
	hdr.useChecksums = (b2 >> 7) != 0
	return pos + 2, true
}

func parseQuantumHeader(hdr *quantumHeader, src []byte, pos int, useChecksum bool) (int, bool) {
	if pos+3 > len(src) {
		return pos, false
	}
	v := uint32(src[pos])<<16 | uint32(src[pos+1])<<8 | uint32(src[pos+2])
	size := v & 0x3FFFF
	if size != 0x3FFFF {
		hdr.compressedSize = size + 1
		hdr.flag1 = uint8((v >> 18) & 1)
		hdr.flag2 = uint8((v >> 19) & 1)
		if useChecksum {
			if pos+6 > len(src) {
				return pos, false
			}
			hdr.checksum = uint32(src[pos+3])<<16 | uint32(src[pos+4])<<8 | uint32(src[pos+5])
			return pos + 6, true
		}
		return pos + 3, true
	}
	v >>= 18
	if v == 1 {
		if pos+4 > len(src) {
			return pos, false
		}
		hdr.checksum = uint32(src[pos+3])
		hdr.compressedSize = 0
		hdr.wholeMatchDistance = 0
		return pos + 4, true
	}
	return pos, false
}

func decodeQuantum(dstAll []byte, offset, dstLen int, src []byte, scratch []byte) (int, error) {
	srcPos := 0
	dstPos := offset
	dstEnd := offset + dstLen

	for dstPos < dstEnd {
		dstCount := dstEnd - dstPos
		if dstCount > 0x20000 {
			dstCount = 0x20000
		}
		if len(src)-srcPos < 4 {
			return -1, errors.New("truncated Kraken sub-chunk header")
		}
		chunkHdr := int(src[srcPos+2]) | int(src[srcPos+1])<<8 | int(src[srcPos])<<16
		var srcUsed int
		if (chunkHdr & 0x800000) == 0 {
			out, used, ok := decodeBytes(dstAll[dstPos:dstPos+dstCount], src[srcPos:], false, scratch)
			if !ok || len(out) != dstCount {
				return -1, errors.New("failed to decode entropy-only Kraken chunk")
			}
			if len(out) > 0 && &out[0] != &dstAll[dstPos] {
				copy(dstAll[dstPos:dstPos+dstCount], out)
			}
			srcUsed = used
		} else {
			srcPos += 3
			srcUsed = chunkHdr & 0x7FFFF
			mode := (chunkHdr >> 19) & 0xF
			if len(src)-srcPos < srcUsed {
				return -1, errors.New("truncated Kraken LZ sub-chunk")
			}
			if srcUsed < dstCount {
				var lzt lzTable
				if !readLzTable(mode, src[srcPos:srcPos+srcUsed], dstAll, dstPos, dstCount, scratch, &lzt) {
					return -1, fmt.Errorf("failed to read Kraken LZ table (mode=%d)", mode)
				}
				if !processLzRuns(mode, dstAll, dstPos, dstCount, &lzt) {
					return -1, fmt.Errorf("failed to process Kraken LZ runs (mode=%d)", mode)
				}
			} else if srcUsed > dstCount || mode != 0 {
				return -1, errors.New("invalid uncompressed Kraken LZ sub-chunk")
			} else {
				copy(dstAll[dstPos:dstPos+dstCount], src[srcPos:srcPos+dstCount])
			}
		}
		srcPos += srcUsed
		dstPos += dstCount
	}
	return srcPos, nil
}

func unpackOffsets(src []byte, packedOffs, packedOffsExtra []byte, multiDistScale int, packedLen []byte, offsOut, lenOut []int32) bool {
	brA := newBitReader(src, 0, len(src))
	brB := newBitReaderBackward(src, 0, len(src))

	if brB.bits < 0x2000 {
		return false
	}
	n := bsr(brB.bits)
	n = 31 - n
	brB.bitpos += n
	brB.bits <<= uint(n)
	brB.refillBackward()
	n++
	u32LenSize := int((brB.bits >> uint(32-n)) - 1)
	brB.bitpos += n
	brB.bits <<= uint(n)
	brB.refillBackward()

	if multiDistScale == 0 {
		i := 0
		for i < len(packedOffs) {
			offsOut[i] = -int32(brA.readDistance(uint32(packedOffs[i])))
			i++
			if i == len(packedOffs) {
				break
			}
			offsOut[i] = -int32(brB.readDistanceB(uint32(packedOffs[i])))
			i++
		}
	} else {
		i := 0
		for i < len(packedOffs) {
			cmd := uint32(packedOffs[i])
			shift := int(cmd >> 3)
			if shift > 26 {
				return false
			}
			offs := ((8 + (cmd & 7)) << uint(shift)) | brA.readMoreThan24Bits(shift)
			offsOut[i] = 8 - int32(offs)
			i++
			if i == len(packedOffs) {
				break
			}
			cmd = uint32(packedOffs[i])
			shift = int(cmd >> 3)
			if shift > 26 {
				return false
			}
			offs = ((8 + (cmd & 7)) << uint(shift)) | brB.readMoreThan24BitsB(shift)
			offsOut[i] = 8 - int32(offs)
			i++
		}
		if multiDistScale != 1 {
			scale := int32(multiDistScale)
			for j := range offsOut {
				offsOut[j] = scale*offsOut[j] - int32(packedOffsExtra[j])
			}
		}
	}

	if u32LenSize > 512 || u32LenSize < 0 {
		return false
	}
	var u32Lens [512]uint32
	i := 0
	for ; i+1 < u32LenSize; i += 2 {
		v0, ok := brA.readLength()
		if !ok {
			return false
		}
		v1, ok := brB.readLengthB()
		if !ok {
			return false
		}
		u32Lens[i] = v0
		u32Lens[i+1] = v1
	}
	if i < u32LenSize {
		v0, ok := brA.readLength()
		if !ok {
			return false
		}
		u32Lens[i] = v0
	}

	pA := brA.pos - ((24 - brA.bitpos) >> 3)
	pB := brB.pos + ((24 - brB.bitpos) >> 3)
	if pA != pB {
		return false
	}

	li := 0
	for j, b := range packedLen {
		v := uint32(b)
		if v == 255 {
			if li >= u32LenSize {
				return false
			}
			v = u32Lens[li] + 255
			li++
		}
		lenOut[j] = int32(v + 3)
	}
	return li == u32LenSize
}

func readLzTable(mode int, src []byte, dstAll []byte, dstOffset, dstCount int, scratch []byte, lzt *lzTable) bool {
	if mode > 1 || len(src) < 13 {
		return false
	}
	pos := 0
	if dstOffset == 0 {
		copy(dstAll[dstOffset:dstOffset+8], src[0:8])
		pos = 8
	}
	if (src[pos] & 0x80) != 0 {
		return false
	}

	sc := 0
	maxLit := len(scratch) - sc
	if maxLit > dstCount {
		maxLit = dstCount
	}
	lit, n, ok := decodeBytes(scratch[sc:sc+maxLit], src[pos:], false, scratch[sc:])
	if !ok {
		return false
	}
	lzt.litStream = lit
	pos += n
	sc += len(lit)

	maxCmd := len(scratch) - sc
	if maxCmd > dstCount {
		maxCmd = dstCount
	}
	cmd, n, ok := decodeBytes(scratch[sc:sc+maxCmd], src[pos:], false, scratch[sc:])
	if !ok {
		return false
	}
	lzt.cmdStream = cmd
	pos += n
	sc += len(cmd)

	if len(src)-pos < 3 {
		return false
	}

	offsScaling := 0
	var packedOffs, packedOffsExtra []byte
	if (src[pos] & 0x80) != 0 {
		offsScaling = int(src[pos]) - 127
		pos++
		maxOffs := len(scratch) - sc
		if maxOffs > len(cmd) {
			maxOffs = len(cmd)
		}
		packedOffs, n, ok = decodeBytes(scratch[sc:sc+maxOffs], src[pos:], false, scratch[sc:])
		if !ok {
			return false
		}
		pos += n
		sc += len(packedOffs)
		if offsScaling != 1 {
			maxExtra := len(scratch) - sc
			if maxExtra > len(packedOffs) {
				maxExtra = len(packedOffs)
			}
			packedOffsExtra, n, ok = decodeBytes(scratch[sc:sc+maxExtra], src[pos:], false, scratch[sc:])
			if !ok || len(packedOffsExtra) != len(packedOffs) {
				return false
			}
			pos += n
			sc += len(packedOffsExtra)
		}
	} else {
		maxOffs := len(scratch) - sc
		if maxOffs > len(cmd) {
			maxOffs = len(cmd)
		}
		packedOffs, n, ok = decodeBytes(scratch[sc:sc+maxOffs], src[pos:], false, scratch[sc:])
		if !ok {
			return false
		}
		pos += n
		sc += len(packedOffs)
	}

	maxLen := len(scratch) - sc
	if lim := dstCount >> 2; maxLen > lim {
		maxLen = lim
	}
	packedLen, n, ok := decodeBytes(scratch[sc:sc+maxLen], src[pos:], false, scratch[sc:])
	if !ok {
		return false
	}
	pos += n

	lzt.offsStream = make([]int32, len(packedOffs))
	lzt.lenStream = make([]int32, len(packedLen))
	return unpackOffsets(src[pos:], packedOffs, packedOffsExtra, offsScaling, packedLen, lzt.offsStream, lzt.lenStream)
}

func processLzRuns(mode int, dst []byte, dstOffset, dstCount int, lzt *lzTable) bool {
	d := dstOffset
	if dstOffset == 0 {
		d += 8
	}
	dstEnd := dstOffset + dstCount

	if mode != 0 && mode != 1 {
		return false
	}

	cmd := lzt.cmdStream
	lit := lzt.litStream
	offs := lzt.offsStream
	lens := lzt.lenStream
	li, oi, ni := 0, 0, 0

	var recentOffs [7]int32
	recentOffs[3] = -8
	recentOffs[4] = -8
	recentOffs[5] = -8
	lastOffset := int32(-8)

	for ci := 0; ci < len(cmd); ci++ {
		f := int(cmd[ci])
		litLen := f & 3
		offsIndex := f >> 6
		matchLen := (f >> 2) & 0xF

		if litLen == 3 {
			if ni >= len(lens) {
				return false
			}
			litLen = int(lens[ni])
			ni++
		}
		if d+litLen > dstEnd || li+litLen > len(lit) {
			return false
		}
		if mode == 0 {
			for k := 0; k < litLen; k++ {
				if d+k+int(lastOffset) < 0 {
					return false
				}
				dst[d+k] = lit[li+k] + dst[d+k+int(lastOffset)]
			}
		} else {
			copy(dst[d:d+litLen], lit[li:li+litLen])
		}
		d += litLen
		li += litLen

		if offsIndex == 3 {
			if oi >= len(offs) {
				return false
			}
			recentOffs[6] = offs[oi]
			oi++
		}
		offset := recentOffs[offsIndex+3]
		for k := offsIndex + 3; k > 3; k-- {
			recentOffs[k] = recentOffs[k-1]
		}
		recentOffs[3] = offset
		lastOffset = offset

		copyFrom := d + int(offset)
		if copyFrom < 0 {
			return false
		}

		if matchLen != 15 {
			ml := matchLen + 2
			if d+ml > dstEnd {
				return false
			}
			for k := 0; k < ml; k++ {
				dst[d+k] = dst[copyFrom+k]
			}
			d += ml
		} else {
			if ni >= len(lens) {
				return false
			}
			ml := 14 + int(lens[ni])
			ni++
			if d+ml > dstEnd {
				return false
			}
			for k := 0; k < ml; k++ {
				dst[d+k] = dst[copyFrom+k]
			}
			d += ml
		}
	}

	if oi != len(offs) || ni != len(lens) {
		return false
	}
	finalLen := dstEnd - d
	if finalLen != len(lit)-li {
		return false
	}
	if mode == 0 {
		for k := 0; k < finalLen; k++ {
			if d+k+int(lastOffset) < 0 {
				return false
			}
			dst[d+k] = lit[li+k] + dst[d+k+int(lastOffset)]
		}
	} else {
		copy(dst[d:dstEnd], lit[li:])
	}
	return true
}
