package pak

import (
	"bytes"
	"os"
	"os/exec"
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

func TestRepakReadback(t *testing.T) {
	repakPath := filepath.Join("..", "..", "..", "..", "repak", "repak.exe")
	if _, err := os.Stat(repakPath); err != nil {
		t.Skipf("repak.exe not found at %s: %v", repakPath, err)
	}

	tmp := t.TempDir()
	pakPath := filepath.Join(tmp, "mod.pak")
	unpackDir := filepath.Join(tmp, "unpacked")

	bnkBytes := []byte("PATCHED-BNK-BYTES-FOR-REPAK")
	wemBytes := []byte("OPUS-WEM-BYTES-FOR-REPAK-TEST")

	w, err := Create(pakPath, "../../../OblivionRemastered")
	if err != nil {
		t.Fatalf("Create: %v", err)
	}
	if err := w.WriteFile("Content/WwiseAudio/Event/English(US)/Play_test.bnk", bnkBytes); err != nil {
		t.Fatalf("WriteFile bnk: %v", err)
	}
	if err := w.WriteFile("Content/WwiseAudio/Media/English(US)/42.wem", wemBytes); err != nil {
		t.Fatalf("WriteFile wem: %v", err)
	}
	if err := w.Close(); err != nil {
		t.Fatalf("Close: %v", err)
	}

	listOut, err := exec.Command(repakPath, "list", pakPath).CombinedOutput()
	if err != nil {
		t.Fatalf("repak list failed: %v\n%s", err, string(listOut))
	}
	if !strings.Contains(string(listOut), "Play_test.bnk") || !strings.Contains(string(listOut), "42.wem") {
		t.Fatalf("repak list missing expected entries:\n%s", string(listOut))
	}

	if err := os.MkdirAll(unpackDir, 0o755); err != nil {
		t.Fatalf("mkdir unpackDir: %v", err)
	}
	unpackOut, err := exec.Command(repakPath, "unpack", pakPath, "-o", unpackDir).CombinedOutput()
	if err != nil {
		t.Fatalf("repak unpack failed: %v\n%s", err, string(unpackOut))
	}

	var unpackedFiles []string
	_ = filepath.Walk(unpackDir, func(p string, info os.FileInfo, err error) error {
		if err == nil && !info.IsDir() {
			unpackedFiles = append(unpackedFiles, p)
		}
		return nil
	})
	if len(unpackedFiles) != 2 {
		t.Fatalf("expected 2 unpacked files, got %d: %v", len(unpackedFiles), unpackedFiles)
	}

	gotBNK, err := os.ReadFile(filepath.Join(unpackDir, "OblivionRemastered", "Content", "WwiseAudio", "Event", "English(US)", "Play_test.bnk"))
	if err != nil {
		t.Fatalf("read unpacked bnk (files=%v): %v", unpackedFiles, err)
	}
	if !bytes.Equal(gotBNK, bnkBytes) {
		t.Errorf("unpacked bnk mismatch: got %q, want %q", string(gotBNK), string(bnkBytes))
	}

	gotWEM, err := os.ReadFile(filepath.Join(unpackDir, "OblivionRemastered", "Content", "WwiseAudio", "Media", "English(US)", "42.wem"))
	if err != nil {
		t.Fatalf("read unpacked wem (files=%v): %v", unpackedFiles, err)
	}
	if !bytes.Equal(gotWEM, wemBytes) {
		t.Errorf("unpacked wem mismatch: got %q, want %q", string(gotWEM), string(wemBytes))
	}
}
