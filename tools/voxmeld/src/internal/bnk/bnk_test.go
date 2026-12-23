package bnk

import (
	"bytes"
	"encoding/binary"
	"testing"
)

func makeFakeBNK(codec []byte, mediaID, fileSize uint32) []byte {
	var buf bytes.Buffer
	buf.WriteString("BKHDxxxxDIDXyyyy")
	buf.Write(codec)
	buf.WriteByte(0x00) // dummy byte
	_ = binary.Write(&buf, binary.LittleEndian, mediaID)
	_ = binary.Write(&buf, binary.LittleEndian, fileSize)
	buf.WriteString("DATAzzzz")
	return buf.Bytes()
}

func TestPatchPreservesOpusAndUpdatesSize(t *testing.T) {
	orig := makeFakeBNK(CodecVorbis, 12345678, 999)
	patched, mediaID, err := Patch(orig, 42424)
	if err != nil {
		t.Fatalf("Patch failed: %v", err)
	}
	if mediaID != 12345678 {
		t.Errorf("mediaID = %d, want 12345678", mediaID)
	}

	// Verify original slice wasn't mutated.
	if !bytes.Contains(orig, CodecVorbis) {
		t.Errorf("original BNK buffer was mutated")
	}

	codec, gotID, gotSize, err := ReadReference(patched)
	if err != nil {
		t.Fatalf("ReadReference failed: %v", err)
	}
	if !bytes.Equal(codec, CodecOpus) {
		t.Errorf("codec = %x, want %x", codec, CodecOpus)
	}
	if gotID != 12345678 || gotSize != 42424 {
		t.Errorf("got (id=%d, size=%d), want (12345678, 42424)", gotID, gotSize)
	}
}

func TestPatchAcceptsPCMAndOpus(t *testing.T) {
	for _, tc := range []struct {
		name  string
		codec []byte
	}{
		{"opus", CodecOpus},
		{"pcm", CodecPCM},
		{"vorbis", CodecVorbis},
	} {
		t.Run(tc.name, func(t *testing.T) {
			in := makeFakeBNK(tc.codec, 42, 10)
			out, id, err := Patch(in, 2048)
			if err != nil {
				t.Fatalf("Patch(%s): %v", tc.name, err)
			}
			if id != 42 {
				t.Errorf("id = %d, want 42", id)
			}
			c, _, sz, err := ReadReference(out)
			if err != nil {
				t.Fatalf("ReadReference: %v", err)
			}
			if !bytes.Equal(c, CodecOpus) || sz != 2048 {
				t.Errorf("got (%x, %d), want (%x, 2048)", c, sz, CodecOpus)
			}
		})
	}
}

func TestExpandTargetsFanout(t *testing.T) {
	// argonian -> argonian, khajiit (x 3 variants = 6)
	arg := ExpandTargets("argonian_m_hello_0001_1.mp3")
	if len(arg) != 6 {
		t.Fatalf("argonian fanout = %d, want 6", len(arg))
	}
	if arg[0].PrimaryPath != "Content/WwiseAudio/Event/English(US)/Play_argonian_m_hello_0001_1.bnk" {
		t.Errorf("unexpected primary path: %s", arg[0].PrimaryPath)
	}
	if arg[5].PrimaryPath != "Content/WwiseAudio/Event/English(US)/Play_khajiit_m_beggar_hello_0001_1.bnk" {
		t.Errorf("unexpected last path: %s", arg[5].PrimaryPath)
	}
	if arg[5].FallbackPath != "Content/WwiseAudio/Event/English(US)/Play_khajiit_m_beggar_hello_0001_1_sid.bnk" {
		t.Errorf("unexpected fallback path: %s", arg[5].FallbackPath)
	}

	// high_elf -> high_elf, dark_elf, wood_elf (x 3 variants = 9)
	he := ExpandTargets("high_elf_f_greet_0002_1.wem")
	if len(he) != 9 {
		t.Fatalf("high_elf fanout = %d, want 9", len(he))
	}

	// scripted video -> 1 video BNK
	vid := ExpandTargets("scripted_intro_play.bik")
	if len(vid) != 1 || !vid[0].IsVideo {
		t.Fatalf("scripted fanout = %+v, want 1 video target", vid)
	}
	if vid[0].PrimaryPath != "Content/WwiseAudio/Event/scripted_intro_play.bnk" {
		t.Errorf("unexpected video path: %s", vid[0].PrimaryPath)
	}

	if got := MediaOutPath(12345, false); got != "Content/WwiseAudio/Media/English(US)/12345.wem" {
		t.Errorf("MediaOutPath(voice) = %q", got)
	}
	if got := MediaOutPath(12345, true); got != "Content/WwiseAudio/Media/12345.wem" {
		t.Errorf("MediaOutPath(video) = %q", got)
	}
}
