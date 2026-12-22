package wem

import (
	"bytes"
	"encoding/binary"
	"errors"
	"fmt"
)

const (
	FormatOpusWEM uint16 = 0x3041
	SampleRate    uint32 = 48000
	ChannelsMono  uint16 = 1
	FrameSamples  uint16 = 960 // 20 ms at 48 kHz
)

// OggStream is the unwrapped result of an Ogg Opus bitstream.
type OggStream struct {
	Packets      [][]byte // raw audio packets only (OpusHead/OpusTags removed)
	PreSkip      uint16
	FinalGranule uint64
}

// ParseOggOpus walks Ogg pages, reassembles packets, and applies strict validation:
//   - valid OggS capture pattern and segment bounds
//   - no truncated packet left in pending at EOF
//   - tracks granule only when granule != ^uint64(0) (RFC 3533)
//   - validates OpusHead (magic, length, mono channel count) and OpusTags magic
func ParseOggOpus(data []byte) (*OggStream, error) {
	st := &OggStream{}
	var pending []byte
	pos := 0

	for pos+27 <= len(data) {
		if !bytes.Equal(data[pos:pos+4], []byte("OggS")) {
			return nil, fmt.Errorf("no OggS capture pattern at offset %d", pos)
		}
		granule := binary.LittleEndian.Uint64(data[pos+6 : pos+14])
		segCount := int(data[pos+26])
		segTableOff := pos + 27
		if segTableOff+segCount > len(data) {
			return nil, fmt.Errorf("truncated segment table at offset %d", pos)
		}
		segTable := data[segTableOff : segTableOff+segCount]

		bodyOff := segTableOff + segCount
		bodyLen := 0
		for _, s := range segTable {
			bodyLen += int(s)
		}
		if bodyOff+bodyLen > len(data) {
			return nil, fmt.Errorf("truncated page body at offset %d", pos)
		}
		body := data[bodyOff : bodyOff+bodyLen]

		segPos := 0
		for _, s := range segTable {
			pending = append(pending, body[segPos:segPos+int(s)]...)
			segPos += int(s)
			if s < 255 {
				st.Packets = append(st.Packets, pending)
				pending = nil
			}
		}

		// RFC 3533: granule == 0xFFFFFFFFFFFFFFFF means no packet completes on this page.
		if granule != ^uint64(0) {
			st.FinalGranule = granule
		}
		pos = bodyOff + bodyLen
	}

	if pos != len(data) {
		return nil, fmt.Errorf("trailing unparsed bytes at EOF: %d", len(data)-pos)
	}
	if len(pending) != 0 {
		return nil, fmt.Errorf("truncated Ogg packet at EOF (%d pending bytes)", len(pending))
	}
	if len(st.Packets) < 3 {
		return nil, fmt.Errorf("stream holds only %d packets (expected OpusHead, OpusTags, >=1 audio packet)", len(st.Packets))
	}

	head := st.Packets[0]
	if len(head) < 19 || !bytes.HasPrefix(head, []byte("OpusHead")) {
		return nil, fmt.Errorf("first packet is not a valid OpusHead (len=%d)", len(head))
	}
	if ch := head[9]; ch != byte(ChannelsMono) {
		return nil, fmt.Errorf("expected mono Opus stream (1 channel), got %d", ch)
	}
	st.PreSkip = binary.LittleEndian.Uint16(head[10:12])

	tags := st.Packets[1]
	if !bytes.HasPrefix(tags, []byte("OpusTags")) {
		return nil, errors.New("second packet is not OpusTags")
	}

	st.Packets = st.Packets[2:]
	return st, nil
}

// BuildWem wraps an unwrapped mono 48 kHz OpusStream in a Wwise OPUS_WEM (0x3041)
// RIFF/WAVE container.
func BuildWem(st *OggStream) ([]byte, error) {
	if st == nil || len(st.Packets) == 0 {
		return nil, errors.New("no Opus packets to encode")
	}

	var data bytes.Buffer
	seek := make([]byte, 0, len(st.Packets)*2)
	for i, p := range st.Packets {
		if len(p) == 0 {
			return nil, fmt.Errorf("packet %d is empty", i)
		}
		if len(p) > 0xFFFF {
			return nil, fmt.Errorf("packet %d of %d bytes does not fit uint16 seek table", i, len(p))
		}
		seek = binary.LittleEndian.AppendUint16(seek, uint16(len(p)))
		data.Write(p)
	}

	var samples uint32
	if st.FinalGranule > uint64(st.PreSkip) {
		samples = uint32(st.FinalGranule - uint64(st.PreSkip))
	}
	if samples == 0 {
		return nil, errors.New("stream decodes to 0 samples")
	}

	avgBytesPerSec := uint32(uint64(data.Len()) * uint64(SampleRate) / uint64(samples))

	var fmtChunk bytes.Buffer
	_ = binary.Write(&fmtChunk, binary.LittleEndian, FormatOpusWEM)
	_ = binary.Write(&fmtChunk, binary.LittleEndian, ChannelsMono)
	_ = binary.Write(&fmtChunk, binary.LittleEndian, SampleRate)
	_ = binary.Write(&fmtChunk, binary.LittleEndian, avgBytesPerSec)
	_ = binary.Write(&fmtChunk, binary.LittleEndian, uint16(0)) // nBlockAlign
	_ = binary.Write(&fmtChunk, binary.LittleEndian, uint16(0)) // wBitsPerSample
	_ = binary.Write(&fmtChunk, binary.LittleEndian, uint16(18))
	// 18 bytes of Wwise-specific Opus extra data
	_ = binary.Write(&fmtChunk, binary.LittleEndian, FrameSamples)
	fmtChunk.WriteByte(0x01)
	fmtChunk.WriteByte(0x41)
	_ = binary.Write(&fmtChunk, binary.LittleEndian, uint16(0))
	_ = binary.Write(&fmtChunk, binary.LittleEndian, samples)
	_ = binary.Write(&fmtChunk, binary.LittleEndian, uint32(len(st.Packets)))
	_ = binary.Write(&fmtChunk, binary.LittleEndian, st.PreSkip)
	_ = binary.Write(&fmtChunk, binary.LittleEndian, uint16(1))

	var body bytes.Buffer
	body.WriteString("WAVE")
	writeRIFFChunk(&body, "fmt ", fmtChunk.Bytes())
	writeRIFFChunk(&body, "hash", make([]byte, 16))
	writeRIFFChunk(&body, "seek", seek)
	writeRIFFChunk(&body, "data", data.Bytes())

	var out bytes.Buffer
	out.WriteString("RIFF")
	_ = binary.Write(&out, binary.LittleEndian, uint32(body.Len()))
	out.Write(body.Bytes())
	return out.Bytes(), nil
}

func writeRIFFChunk(w *bytes.Buffer, id string, payload []byte) {
	w.WriteString(id)
	_ = binary.Write(w, binary.LittleEndian, uint32(len(payload)))
	w.Write(payload)
	if len(payload)%2 == 1 {
		w.WriteByte(0)
	}
}

// WemInfo holds validated metadata parsed from a Wwise OPUS_WEM buffer.
type WemInfo struct {
	FormatTag   uint16
	Channels    uint16
	SampleRate  uint32
	FrameSize   uint16
	Samples     uint32
	PacketCount uint32
	PreSkip     uint16
	DataBytes   int
	SeekBytes   int
}

// ValidateWem checks the structural invariants of a Wwise OPUS_WEM file:
// fmt 0x3041, mono, 48 kHz, frame size 960, samples > 0, and sum(seek) == len(data).
func ValidateWem(wem []byte) (WemInfo, error) {
	var info WemInfo
	if len(wem) < 12 || string(wem[0:4]) != "RIFF" || string(wem[8:12]) != "WAVE" {
		return info, errors.New("not a RIFF/WAVE container")
	}
	riffSize := int(binary.LittleEndian.Uint32(wem[4:8]))
	if riffSize+8 != len(wem) {
		return info, fmt.Errorf("RIFF size mismatch: header=%d actual=%d", riffSize+8, len(wem))
	}

	var hasFmt, hasSeek, hasData bool
	var seekPayload, dataPayload []byte

	pos := 12
	for pos+8 <= len(wem) {
		id := string(wem[pos : pos+4])
		size := int(binary.LittleEndian.Uint32(wem[pos+4 : pos+8]))
		pos += 8
		if pos+size > len(wem) {
			return info, fmt.Errorf("chunk %q truncated at offset %d", id, pos-8)
		}
		payload := wem[pos : pos+size]
		pos += size
		if size%2 == 1 && pos < len(wem) {
			pos++
		}

		switch id {
		case "fmt ":
			hasFmt = true
			if len(payload) != 36 {
				return info, fmt.Errorf("fmt chunk length = %d, want 36", len(payload))
			}
			info.FormatTag = binary.LittleEndian.Uint16(payload[0:2])
			info.Channels = binary.LittleEndian.Uint16(payload[2:4])
			info.SampleRate = binary.LittleEndian.Uint32(payload[4:8])
			extraSize := binary.LittleEndian.Uint16(payload[16:18])
			if extraSize != 18 {
				return info, fmt.Errorf("fmt extra size = %d, want 18", extraSize)
			}
			info.FrameSize = binary.LittleEndian.Uint16(payload[18:20])
			info.Samples = binary.LittleEndian.Uint32(payload[24:28])
			info.PacketCount = binary.LittleEndian.Uint32(payload[28:32])
			info.PreSkip = binary.LittleEndian.Uint16(payload[32:34])
		case "seek":
			hasSeek = true
			seekPayload = payload
			info.SeekBytes = len(payload)
		case "data":
			hasData = true
			dataPayload = payload
			info.DataBytes = len(payload)
		}
	}

	if !hasFmt || !hasSeek || !hasData {
		return info, fmt.Errorf("missing required chunks (fmt=%v seek=%v data=%v)", hasFmt, hasSeek, hasData)
	}
	if info.FormatTag != FormatOpusWEM {
		return info, fmt.Errorf("fmt tag = 0x%04X, want 0x%04X", info.FormatTag, FormatOpusWEM)
	}
	if info.Channels != ChannelsMono {
		return info, fmt.Errorf("channels = %d, want %d", info.Channels, ChannelsMono)
	}
	if info.SampleRate != SampleRate {
		return info, fmt.Errorf("sample rate = %d, want %d", info.SampleRate, SampleRate)
	}
	if info.FrameSize != FrameSamples {
		return info, fmt.Errorf("frame size = %d, want %d", info.FrameSize, FrameSamples)
	}
	if info.Samples == 0 {
		return info, errors.New("samples must be > 0")
	}
	if len(seekPayload)%2 != 0 {
		return info, fmt.Errorf("seek table length %d is not even", len(seekPayload))
	}
	if uint32(len(seekPayload)/2) != info.PacketCount {
		return info, fmt.Errorf("seek packet count = %d, fmt packet count = %d", len(seekPayload)/2, info.PacketCount)
	}

	sum := 0
	for i := 0; i < len(seekPayload); i += 2 {
		sum += int(binary.LittleEndian.Uint16(seekPayload[i : i+2]))
	}
	if sum != len(dataPayload) {
		return info, fmt.Errorf("sum(seek) = %d != len(data) = %d", sum, len(dataPayload))
	}
	return info, nil
}
