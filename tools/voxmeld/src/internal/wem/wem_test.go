package wem

import (
	"bytes"
	"context"
	"encoding/binary"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

func makeOggPage(granule uint64, packet []byte, continued bool) []byte {
	var segs []byte
	rem := len(packet)
	for rem >= 255 {
		segs = append(segs, 255)
		rem -= 255
	}
	if !continued {
		segs = append(segs, byte(rem))
	} else if rem > 0 {
		segs = append(segs, byte(rem))
	}

	var buf bytes.Buffer
	buf.WriteString("OggS")
	buf.WriteByte(0) // version
	buf.WriteByte(0) // header type
	_ = binary.Write(&buf, binary.LittleEndian, granule)
	_ = binary.Write(&buf, binary.LittleEndian, uint32(1)) // serial
	_ = binary.Write(&buf, binary.LittleEndian, uint32(0)) // page seq
	_ = binary.Write(&buf, binary.LittleEndian, uint32(0)) // checksum (not checked)
	buf.WriteByte(byte(len(segs)))
	buf.Write(segs)
	buf.Write(packet)
	return buf.Bytes()
}

func makeOpusHead(channels byte, preSkip uint16) []byte {
	head := make([]byte, 19)
	copy(head[0:8], "OpusHead")
	head[8] = 1
	head[9] = channels
	binary.LittleEndian.PutUint16(head[10:12], preSkip)
	binary.LittleEndian.PutUint32(head[12:16], SampleRate)
	return head
}

func TestParseOggOpusHardenings(t *testing.T) {
	head := makeOpusHead(1, 312)
	tags := []byte("OpusTags\x00\x00\x00\x00\x00\x00\x00\x00")
	audio := []byte{0xFC, 0x01, 0x02, 0x03}

	// Valid stream where final page has granule == -1 (must keep previous valid granule 1272).
	var good bytes.Buffer
	good.Write(makeOggPage(0, head, false))
	good.Write(makeOggPage(0, tags, false))
	good.Write(makeOggPage(1272, audio, false))
	good.Write(makeOggPage(^uint64(0), audio, false))

	st, err := ParseOggOpus(good.Bytes())
	if err != nil {
		t.Fatalf("ParseOggOpus valid failed: %v", err)
	}
	if st.PreSkip != 312 {
		t.Errorf("PreSkip = %d, want 312", st.PreSkip)
	}
	if st.FinalGranule != 1272 {
		t.Errorf("FinalGranule = %d, want 1272 (must ignore ^uint64(0))", st.FinalGranule)
	}
	if len(st.Packets) != 2 {
		t.Errorf("len(Packets) = %d, want 2", len(st.Packets))
	}

	// Build & validate WEM
	wem, err := BuildWem(st)
	if err != nil {
		t.Fatalf("BuildWem failed: %v", err)
	}
	info, err := ValidateWem(wem)
	if err != nil {
		t.Fatalf("ValidateWem failed: %v", err)
	}
	if info.Samples != 960 || info.PacketCount != 2 || info.DataBytes != len(audio)*2 {
		t.Errorf("unexpected WemInfo: %+v", info)
	}

	// Reject stereo OpusHead
	var stereo bytes.Buffer
	stereo.Write(makeOggPage(0, makeOpusHead(2, 312), false))
	stereo.Write(makeOggPage(0, tags, false))
	stereo.Write(makeOggPage(1272, audio, false))
	if _, err := ParseOggOpus(stereo.Bytes()); err == nil || !strings.Contains(err.Error(), "mono") {
		t.Errorf("expected mono rejection, got: %v", err)
	}

	// Reject invalid OpusTags
	var badTags bytes.Buffer
	badTags.Write(makeOggPage(0, head, false))
	badTags.Write(makeOggPage(0, []byte("NotTags!"), false))
	badTags.Write(makeOggPage(1272, audio, false))
	if _, err := ParseOggOpus(badTags.Bytes()); err == nil || !strings.Contains(err.Error(), "OpusTags") {
		t.Errorf("expected OpusTags rejection, got: %v", err)
	}

	// Reject truncated pending packet at EOF
	var trunc bytes.Buffer
	trunc.Write(makeOggPage(0, head, false))
	trunc.Write(makeOggPage(0, tags, false))
	// Single 255-byte segment with no terminating <255 segment
	trunc.Write(makeOggPage(1272, bytes.Repeat([]byte{0xAA}, 255), true))
	if _, err := ParseOggOpus(trunc.Bytes()); err == nil || !strings.Contains(err.Error(), "pending") {
		t.Errorf("expected pending EOF rejection, got: %v", err)
	}
}

func TestFFmpegStreamingEncodeEndToEnd(t *testing.T) {
	repoRoot := filepath.Join("..", "..", "..", "..", "..")
	ffmpegPath, err := FindFFmpeg(repoRoot)
	if err != nil {
		t.Skipf("ffmpeg not available: %v", err)
	}

	// Generate a 1-second 440 Hz mono MP3 into memory using ffmpeg.
	genCmd := exec.Command(ffmpegPath,
		"-hide_banner", "-loglevel", "error",
		"-f", "lavfi", "-i", "sine=frequency=440:duration=1",
		"-ac", "1", "-ar", "44100",
		"-b:a", "64k",
		"-f", "mp3", "pipe:1",
	)
	mp3Bytes, err := genCmd.Output()
	if err != nil {
		t.Fatalf("generate test MP3 failed: %v", err)
	}

	enc, err := NewFFmpegEncoder(ffmpegPath, "96k", "-4.6")
	if err != nil {
		t.Fatalf("NewFFmpegEncoder failed: %v", err)
	}

	// Test streaming EncodeBytes (pipe:0 -> pipe:1, zero temp files).
	wemBytes, err := enc.EncodeBytes(context.Background(), mp3Bytes)
	if err != nil {
		t.Fatalf("EncodeBytes failed: %v", err)
	}
	info, err := ValidateWem(wemBytes)
	if err != nil {
		t.Fatalf("ValidateWem(EncodeBytes) failed: %v", err)
	}
	if info.FormatTag != FormatOpusWEM || info.Channels != 1 || info.SampleRate != 48000 {
		t.Errorf("unexpected format info: %+v", info)
	}
	if info.Samples < 45000 || info.Samples > 52000 {
		t.Errorf("expected ~48000 samples for 1s audio, got %d", info.Samples)
	}
	if info.PacketCount < 48 || info.PacketCount > 55 {
		t.Errorf("expected ~50 packets (20ms each) for 1s audio, got %d", info.PacketCount)
	}

	// Test EncodeFile path (used for seekable containers like BIK).
	tmpMP3 := filepath.Join(t.TempDir(), "test.mp3")
	if err := os.WriteFile(tmpMP3, mp3Bytes, 0o644); err != nil {
		t.Fatalf("write temp mp3: %v", err)
	}
	wemFileBytes, err := enc.EncodeFile(context.Background(), tmpMP3)
	if err != nil {
		t.Fatalf("EncodeFile failed: %v", err)
	}
	if _, err := ValidateWem(wemFileBytes); err != nil {
		t.Fatalf("ValidateWem(EncodeFile) failed: %v", err)
	}
}

func TestLibavInProcessEncoder(t *testing.T) {
	repoRoot := filepath.Join("..", "..", "..", "..", "..")
	ffmpegPath, err := FindFFmpeg(repoRoot)
	if err != nil {
		t.Skipf("ffmpeg not available: %v", err)
	}

	genCmd := exec.Command(ffmpegPath,
		"-hide_banner", "-loglevel", "error",
		"-f", "lavfi", "-i", "sine=frequency=440:duration=1",
		"-ac", "1", "-ar", "44100",
		"-b:a", "64k",
		"-f", "mp3", "pipe:1",
	)
	mp3Bytes, err := genCmd.Output()
	if err != nil {
		t.Fatalf("generate test MP3 failed: %v", err)
	}

	enc, err := NewLibavEncoder("96k", "-4.6")
	if err != nil {
		t.Fatalf("NewLibavEncoder: %v", err)
	}

	// EncodeBytes (in-memory)
	wemBytes, err := enc.EncodeBytes(context.Background(), mp3Bytes)
	if err != nil {
		t.Fatalf("Libav EncodeBytes failed: %v", err)
	}
	info, err := ValidateWem(wemBytes)
	if err != nil {
		t.Fatalf("ValidateWem(Libav EncodeBytes): %v", err)
	}
	if info.Samples < 45000 || info.Samples > 52000 {
		t.Errorf("unexpected samples: %d", info.Samples)
	}
	if info.PacketCount < 48 || info.PacketCount > 55 {
		t.Errorf("unexpected packets: %d", info.PacketCount)
	}

	// EncodeFile
	tmpMP3 := filepath.Join(t.TempDir(), "test.mp3")
	if err := os.WriteFile(tmpMP3, mp3Bytes, 0o644); err != nil {
		t.Fatalf("write temp mp3: %v", err)
	}
	wemFileBytes, err := enc.EncodeFile(context.Background(), tmpMP3)
	if err != nil {
		t.Fatalf("Libav EncodeFile failed: %v", err)
	}
	if _, err := ValidateWem(wemFileBytes); err != nil {
		t.Fatalf("ValidateWem(Libav EncodeFile): %v", err)
	}

	sess, err := enc.NewSession()
	if err != nil {
		t.Fatalf("NewSession: %v", err)
	}
	defer sess.Close()
	for i := 0; i < 5; i++ {
		out, err := sess.EncodeBytes(context.Background(), mp3Bytes)
		if err != nil {
			t.Fatalf("session EncodeBytes #%d: %v", i, err)
		}
		if _, err := ValidateWem(out); err != nil {
			t.Fatalf("ValidateWem(session #%d): %v", i, err)
		}
	}
}
