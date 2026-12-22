package config

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestParseKV(t *testing.T) {
	input := `
; semicolon comment
:: batch comment
# hash comment

KEY_A=value1
  KEY_B =  value with spaces  
DUP=first
DUP=second
INVALID_LINE
`
	kv, err := ParseKV(strings.NewReader(input))
	if err != nil {
		t.Fatalf("ParseKV failed: %v", err)
	}
	if kv["KEY_A"] != "value1" {
		t.Errorf("KEY_A = %q, want %q", kv["KEY_A"], "value1")
	}
	if kv["KEY_B"] != "value with spaces" {
		t.Errorf("KEY_B = %q, want %q", kv["KEY_B"], "value with spaces")
	}
	if kv["DUP"] != "second" {
		t.Errorf("DUP = %q, want %q", kv["DUP"], "second")
	}
	if _, ok := kv["INVALID_LINE"]; ok {
		t.Errorf("INVALID_LINE should have been skipped")
	}
}

func TestLoadFromRepoRoot(t *testing.T) {
	repoRoot := filepath.Join("..", "..", "..", "..", "..")
	if _, err := os.Stat(filepath.Join(repoRoot, "config", "settings.txt")); err != nil {
		t.Skipf("local config/settings.txt not present: %v", err)
	}
	cfg, err := Load(repoRoot)
	if err != nil {
		t.Fatalf("Load(%s) failed: %v", repoRoot, err)
	}
	if cfg.Language != "german" {
		t.Errorf("Language = %q, want german", cfg.Language)
	}
	if cfg.Version == "" {
		t.Errorf("Version should not be empty")
	}
	if cfg.OpusBitrate != DefaultOpusBitrate {
		t.Errorf("OpusBitrate = %q, want %q", cfg.OpusBitrate, DefaultOpusBitrate)
	}
	if cfg.OpusGainDB != DefaultOpusGainDB {
		t.Errorf("OpusGainDB = %q, want %q", cfg.OpusGainDB, DefaultOpusGainDB)
	}
	if cfg.Amounts.ExpectedAmountAudios != 47956 {
		t.Errorf("ExpectedAmountAudios = %d, want 47956", cfg.Amounts.ExpectedAmountAudios)
	}
	if cfg.Amounts.ExpectedAmountAudiosWithDLC != 48008 {
		t.Errorf("ExpectedAmountAudiosWithDLC = %d, want 48008", cfg.Amounts.ExpectedAmountAudiosWithDLC)
	}
}

func TestFindObrePakAndBSAs(t *testing.T) {
	tmp := t.TempDir()
	obreDir := filepath.Join(tmp, "obre")
	origDir := filepath.Join(tmp, "orig")
	backupDir := filepath.Join(tmp, "backup")

	// Gamepass pak
	pakPath := filepath.Join(obreDir, "Paks", "OblivionRemastered-WinGDK.pak")
	writeBytes(t, pakPath, []byte("pak"))

	// Original base BSAs with known sizes
	writeBytes(t, filepath.Join(origDir, BaseBSANames[0]), make([]byte, 10))
	for _, name := range BaseBSANames[1:] {
		writeBytes(t, filepath.Join(origDir, name), []byte("x"))
	}
	// Optional DLC with English size -> ignored with warning
	writeBytes(t, filepath.Join(origDir, OptionalDLCBSANames[0]), make([]byte, 20))

	// Backup BSAs
	writeBytes(t, filepath.Join(backupDir, BaseBSANames[0]), []byte("b"))

	cfg := &Config{
		DirObre:     obreDir,
		DirOriginal: origDir,
		DirBackup:   backupDir,
		Amounts: Amounts{
			ExpectedSizeBase: 10,
			ExpectedSizeDLC:  20,
		},
	}

	gotPak, err := cfg.FindObrePak()
	if err != nil {
		t.Fatalf("FindObrePak failed: %v", err)
	}
	if gotPak != pakPath {
		t.Errorf("FindObrePak = %q, want %q", gotPak, pakPath)
	}

	origRes, err := cfg.ResolveOriginalBSAs()
	if err != nil {
		t.Fatalf("ResolveOriginalBSAs failed: %v", err)
	}
	if len(origRes.Base) != len(BaseBSANames) {
		t.Errorf("got %d base BSAs, want %d", len(origRes.Base), len(BaseBSANames))
	}
	if !origRes.HasOptionalDLC {
		t.Errorf("expected HasOptionalDLC = true")
	}

	remasterBSAs, usingBackup, err := cfg.ResolveRemasterBSAs()
	if err != nil {
		t.Fatalf("ResolveRemasterBSAs failed: %v", err)
	}
	if !usingBackup || len(remasterBSAs) != 1 {
		t.Errorf("ResolveRemasterBSAs = (%v, %v), want backup with 1 file", remasterBSAs, usingBackup)
	}

	// Size mismatch should fail when IgnoreMismatch=false
	cfg.Amounts.ExpectedSizeBase = 999
	if _, err := cfg.ResolveOriginalBSAs(); err == nil {
		t.Errorf("expected error on size mismatch when IgnoreMismatch=false")
	}
	cfg.IgnoreMismatch = true
	origRes, err = cfg.ResolveOriginalBSAs()
	if err != nil {
		t.Fatalf("expected mismatch allowed when IgnoreMismatch=true, got: %v", err)
	}
	if len(origRes.Warnings) == 0 {
		t.Errorf("expected warning on mismatch when IgnoreMismatch=true")
	}
}

func writeBytes(t *testing.T, path string, data []byte) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatalf("mkdir %s: %v", path, err)
	}
	if err := os.WriteFile(path, data, 0o644); err != nil {
		t.Fatalf("write %s: %v", path, err)
	}
}
