package pak

import (
	"bytes"
	"path/filepath"
	"strings"
	"testing"
)

func TestPathHashV11MatchesRepak(t *testing.T) {
	// Verified directly against repak.exe pack output for "Content/WwiseAudio/Event/a.bnk" (seed=0).
	const want uint64 = 0x6768D371BC79657E
	got := pathHashV11("Content/WwiseAudio/Event/a.bnk", 0)
	if got != want {
		t.Errorf("pathHashV11 = 0x%016X, want 0x%016X", got, want)
	}
}

func TestStreamWriteAndReadRoundTrip(t *testing.T) {
	tmp := t.TempDir()
	pakPath := filepath.Join(tmp, "test.pak")

	files := map[string][]byte{
		"Content/WwiseAudio/Event/English(US)/Play_argonian_m_hello_0001_1.bnk": []byte("BNK-DATA-12345"),
		"Content/WwiseAudio/Media/English(US)/998877.wem":                        []byte("RIFF-WEM-DATA-67890"),
		"Content/WwiseAudio/Event/scripted_intro_play.bnk":                       []byte("VIDEO-BNK"),
	}

	w, err := Create(pakPath, "../../../OblivionRemastered")
	if err != nil {
		t.Fatalf("Create: %v", err)
	}
	for k, v := range files {
		if err := w.WriteFile(k, v); err != nil {
			t.Fatalf("WriteFile %s: %v", k, err)
		}
	}
	if err := w.Close(); err != nil {
		t.Fatalf("Close: %v", err)
	}

	r, err := Open(pakPath)
	if err != nil {
		t.Fatalf("Open: %v", err)
	}
	defer r.Close()

	if r.MountPoint != "../../../OblivionRemastered" {
		t.Errorf("MountPoint = %q", r.MountPoint)
	}
	if len(r.Entries) != len(files) {
		t.Fatalf("len(Entries) = %d, want %d", len(r.Entries), len(files))
	}
	for k, want := range files {
		e, ok := r.Entries[strings.ToLower(k)]
		if !ok {
			t.Fatalf("missing entry %s", k)
		}
		got, err := r.ReadEntry(e)
		if err != nil {
			t.Fatalf("ReadEntry %s: %v", k, err)
		}
		if !bytes.Equal(got, want) {
			t.Errorf("content mismatch for %s: got %q, want %q", k, string(got), string(want))
		}
	}
}
