package bsa

import (
	"bytes"
	"crypto/sha256"
	"encoding/binary"
	"encoding/hex"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"sort"
	"strings"
	"testing"
)

// buildTestBSA writes a minimal valid TES4 BSA for testing.
func buildTestBSA(t *testing.T, dstPath string, archiveFlags uint32, folders []struct {
	name  string
	files []struct {
		name       string
		data       []byte
		compressed bool
	}
}) {
	t.Helper()

	type builtFile struct {
		name    string
		hash    uint64
		encoded []byte
		rawSize uint32
	}
	type builtFolder struct {
		name  string
		hash  uint64
		files []builtFile
	}

	var (
		bfs             []builtFolder
		totalFiles      uint32
		totalFolderName uint32
		totalFileName   uint32
	)
	for _, f := range folders {
		totalFolderName += uint32(len(f.name) + 1)
		bf := builtFolder{name: f.name, hash: HashFolder(f.name)}
		for _, fl := range f.files {
			totalFiles++
			totalFileName += uint32(len(fl.name) + 1)
			enc, rawSize, err := EncodeEntryData(f.name, fl.name, fl.data, archiveFlags, fl.compressed)
			if err != nil {
				t.Fatalf("EncodeEntryData %s/%s: %v", f.name, fl.name, err)
			}
			bf.files = append(bf.files, builtFile{
				name:    fl.name,
				hash:    HashFile(fl.name),
				encoded: enc,
				rawSize: rawSize,
			})
		}
		bfs = append(bfs, bf)
	}

	// Sort folders & files by hash (standard TES4 order for BSArch).
	sort.Slice(bfs, func(i, j int) bool { return bfs[i].hash < bfs[j].hash })
	for i := range bfs {
		sort.Slice(bfs[i].files, func(a, b int) bool { return bfs[i].files[a].hash < bfs[i].files[b].hash })
	}

	hdr := Header{
		Version:               VersionTES4,
		Offset:                HeaderSize,
		ArchiveFlags:          archiveFlags,
		FolderCount:           uint32(len(bfs)),
		FileCount:             totalFiles,
		TotalFolderNameLength: totalFolderName,
		TotalFileNameLength:   totalFileName,
		FileFlags:             0x0110,
	}

	var buf bytes.Buffer
	if err := writeHeader(&buf, hdr); err != nil {
		t.Fatalf("writeHeader: %v", err)
	}

	cur := uint32(HeaderSize) + uint32(len(bfs))*16
	for _, bf := range bfs {
		var rec [16]byte
		binary.LittleEndian.PutUint64(rec[0:8], bf.hash)
		binary.LittleEndian.PutUint32(rec[8:12], uint32(len(bf.files)))
		binary.LittleEndian.PutUint32(rec[12:16], cur+totalFileName)
		buf.Write(rec[:])
		cur += 1 + uint32(len(bf.name)+1) + uint32(len(bf.files))*16
	}

	dataOffset := cur + totalFileName
	for _, bf := range bfs {
		nameWithNull := bf.name + "\x00"
		buf.WriteByte(byte(len(nameWithNull)))
		buf.WriteString(nameWithNull)
		for _, fl := range bf.files {
			var rec [16]byte
			binary.LittleEndian.PutUint64(rec[0:8], fl.hash)
			binary.LittleEndian.PutUint32(rec[8:12], fl.rawSize)
			binary.LittleEndian.PutUint32(rec[12:16], dataOffset)
			buf.Write(rec[:])
			dataOffset += fl.rawSize & SizeMask
		}
	}

	for _, bf := range bfs {
		for _, fl := range bf.files {
			buf.WriteString(fl.name)
			buf.WriteByte(0)
		}
	}

	for _, bf := range bfs {
		for _, fl := range bf.files {
			buf.Write(fl.encoded)
		}
	}

	if err := os.WriteFile(dstPath, buf.Bytes(), 0o644); err != nil {
		t.Fatalf("write test BSA: %v", err)
	}
}

func shaHex(b []byte) string {
	s := sha256.Sum256(b)
	return hex.EncodeToString(s[:])
}

func TestRoundTripAndPatchCopy(t *testing.T) {
	tmp := t.TempDir()
	origMP3 := []byte("ORIGINAL-MP3-DATA-0123456789")
	lipData := []byte("LIP-SYNC-BYTES-ABCDEF")
	germanMP3 := []byte("GERMAN-MP3-REPLACEMENT-PAYLOAD-9876543210-LONGER")

	cases := []struct {
		name  string
		flags uint32
		comp  bool
	}{
		{"uncompressed", FlagIncludeDirNames | FlagIncludeFileNames, false},
		{"compressed_embedded", FlagIncludeDirNames | FlagIncludeFileNames | FlagCompressed | FlagEmbedFileNames, true},
	}

	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			srcPath := filepath.Join(tmp, tc.name+"_src.bsa")
			dstPath := filepath.Join(tmp, tc.name+"_dst.bsa")

			buildTestBSA(t, srcPath, tc.flags, []struct {
				name  string
				files []struct {
					name       string
					data       []byte
					compressed bool
				}
			}{
				{
					name: `sound\voice\oblivion.esm\high_elf\m`,
					files: []struct {
						name       string
						data       []byte
						compressed bool
					}{
						{name: "line_0001_1.mp3", data: origMP3, compressed: false},
						{name: "line_0001_1.lip", data: lipData, compressed: tc.comp},
					},
				},
			})

			r, err := Open(srcPath)
			if err != nil {
				t.Fatalf("Open src: %v", err)
			}
			defer r.Close()

			manifest, err := r.HashManifest()
			if err != nil {
				t.Fatalf("HashManifest src: %v", err)
			}
			mp3Key := "sound/voice/oblivion.esm/high_elf/m/line_0001_1.mp3"
			lipKey := "sound/voice/oblivion.esm/high_elf/m/line_0001_1.lip"
			if manifest[mp3Key] != shaHex(origMP3) {
				t.Fatalf("src mp3 hash mismatch")
			}
			if manifest[lipKey] != shaHex(lipData) {
				t.Fatalf("src lip hash mismatch")
			}

			stats, err := PatchCopy(r, dstPath, func(e Entry) ([]byte, bool, error) {
				if e.Path == mp3Key {
					return germanMP3, true, nil
				}
				return nil, false, nil
			})
			if err != nil {
				t.Fatalf("PatchCopy: %v", err)
			}
			if stats.TotalFiles != 2 || stats.ReplacedFiles != 1 || stats.CopiedRawFiles != 1 {
				t.Fatalf("unexpected stats: %+v", stats)
			}

			r2, err := Open(dstPath)
			if err != nil {
				t.Fatalf("Open dst: %v", err)
			}
			defer r2.Close()

			manifest2, err := r2.HashManifest()
			if err != nil {
				t.Fatalf("HashManifest dst: %v", err)
			}
			if manifest2[mp3Key] != shaHex(germanMP3) {
				t.Errorf("dst mp3 hash mismatch: got %s, want %s", manifest2[mp3Key], shaHex(germanMP3))
			}
			if manifest2[lipKey] != shaHex(lipData) {
				t.Errorf("dst lip hash mismatch: got %s, want %s", manifest2[lipKey], shaHex(lipData))
			}
		})
	}
}

func TestDecodeBSANameLatin1(t *testing.T) {
	// Windows-1252 / ISO-8859-1 byte 0xFC for 'ü' in "dunkler verführer"
	raw := append([]byte("sound\\voice\\oblivion.esm\\dunkler verf"), 0xFC)
	raw = append(raw, []byte("hrer\\f\x00")...)
	got := decodeBSAName(raw)
	want := `sound\voice\oblivion.esm\dunkler verführer\f`
	if got != want {
		t.Errorf("decodeBSAName = %q, want %q", got, want)
	}
	if gotASCII := decodeBSAName([]byte("plain/ascii\x00")); gotASCII != "plain/ascii" {
		t.Errorf("decodeBSAName(ascii) = %q, want plain/ascii", gotASCII)
	}
}

func TestBSArchReadback(t *testing.T) {
	if runtime.GOOS != "windows" {
		t.Skip("BSArch.exe readback test only runs on Windows")
	}
	bsarchPath := filepath.Join("..", "..", "..", "..", "BSArch", "BSArch.exe")
	if _, err := os.Stat(bsarchPath); err != nil {
		t.Skipf("BSArch.exe not found at %s: %v", bsarchPath, err)
	}

	tmp := t.TempDir()
	srcPath := filepath.Join(tmp, "src.bsa")
	dstPath := filepath.Join(tmp, "patched.bsa")
	unpackDir := filepath.Join(tmp, "unpacked")

	origMP3 := []byte("ORIGINAL-VOICE-LINE-FOR-BSARCH-TEST")
	newMP3 := []byte("PATCHED-GERMAN-VOICE-LINE-FOR-BSARCH-TEST")

	buildTestBSA(t, srcPath, FlagIncludeDirNames|FlagIncludeFileNames, []struct {
		name  string
		files []struct {
			name       string
			data       []byte
			compressed bool
		}
	}{
		{
			name: `sound\voice\oblivion.esm\argonian\m`,
			files: []struct {
				name       string
				data       []byte
				compressed bool
			}{
				{name: "hello_0001_1.mp3", data: origMP3, compressed: false},
			},
		},
	})

	r, err := Open(srcPath)
	if err != nil {
		t.Fatalf("Open: %v", err)
	}
	defer r.Close()

	_, err = PatchCopy(r, dstPath, func(e Entry) ([]byte, bool, error) {
		return newMP3, true, nil
	})
	if err != nil {
		t.Fatalf("PatchCopy: %v", err)
	}

	// List with BSArch.exe
	listCmd := exec.Command(bsarchPath, dstPath, "-list")
	listOut, err := listCmd.CombinedOutput()
	if err != nil {
		t.Fatalf("BSArch list failed: %v\n%s", err, string(listOut))
	}
	if !strings.Contains(strings.ToLower(string(listOut)), "hello_0001_1.mp3") {
		t.Fatalf("BSArch list missing hello_0001_1.mp3:\n%s", string(listOut))
	}

	// Unpack with BSArch.exe and verify exact bytes
	if err := os.MkdirAll(unpackDir, 0o755); err != nil {
		t.Fatalf("mkdir unpackDir: %v", err)
	}
	unpackCmd := exec.Command(bsarchPath, "unpack", dstPath, unpackDir)
	unpackOut, err := unpackCmd.CombinedOutput()
	if err != nil {
		t.Fatalf("BSArch unpack failed: %v\n%s", err, string(unpackOut))
	}
	gotPath := filepath.Join(unpackDir, "sound", "voice", "oblivion.esm", "argonian", "m", "hello_0001_1.mp3")
	gotBytes, err := os.ReadFile(gotPath)
	if err != nil {
		t.Fatalf("read unpacked file: %v", err)
	}
	if !bytes.Equal(gotBytes, newMP3) {
		t.Fatalf("BSArch unpacked bytes mismatch: got %q, want %q", string(gotBytes), string(newMP3))
	}
}
