package config

import (
	"bufio"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strconv"
	"strings"
)

const (
	DefaultLanguage     = "german"
	DefaultOpusBitrate  = "96k"
	DefaultOpusGainDB   = "-4.6"
	EnglishDLCSizeBytes = 4018605
)

var (
	BaseBSANames = []string{
		"Oblivion - Voices1.bsa",
		"Oblivion - Voices2.bsa",
		"DLCShiveringIsles - Voices.bsa",
		"Knights.bsa",
	}

	OptionalDLCBSANames = []string{
		"DLCHorseArmor.bsa",
		"DLCOrrery.bsa",
		"DLCThievesDen.bsa",
		"DLCVilelair.bsa",
	}
)

type Amounts struct {
	ExpectedSizeBase            int64
	ExpectedSizeDLC             int64
	ExpectedAmountAudios        int
	ExpectedAmountAudiosWithDLC int
	ExpectedAmountBNKs          int
	ExpectedAmountBNKsWithDLC   int
}

type Config struct {
	RepoRoot        string
	Language        string
	Version         string
	DirObre         string
	DirOriginal     string
	DirBackup       string
	RemoveTempFiles bool
	IgnoreMismatch  bool
	OpusBitrate     string
	OpusGainDB      string
	Amounts         Amounts
}

// ParseKV reads KEY=VALUE pairs from r.
// Blank lines and lines starting with ';', '#', or '::' are ignored.
// Duplicate keys are overwritten by later entries (matching Create-Mod.bat).
func ParseKV(r io.Reader) (map[string]string, error) {
	out := make(map[string]string)
	scanner := bufio.NewScanner(r)
	for scanner.Scan() {
		line := strings.TrimSpace(scanner.Text())
		if line == "" || strings.HasPrefix(line, ";") || strings.HasPrefix(line, "#") || strings.HasPrefix(line, "::") {
			continue
		}
		k, v, ok := strings.Cut(line, "=")
		if !ok {
			continue
		}
		key := strings.TrimSpace(k)
		val := strings.TrimSpace(v)
		if key != "" {
			out[key] = val
		}
	}
	if err := scanner.Err(); err != nil {
		return nil, err
	}
	return out, nil
}

// ParseKVFile opens path and parses KEY=VALUE pairs using ParseKV.
func ParseKVFile(path string) (map[string]string, error) {
	f, err := os.Open(path)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	return ParseKV(f)
}

// Load reads config/settings.txt, config/version.txt, and custom/<language>/amounts.txt
// relative to repoRoot.
func Load(repoRoot string) (*Config, error) {
	if repoRoot == "" {
		return nil, errors.New("repo root must not be empty")
	}

	settingsPath := filepath.Join(repoRoot, "config", "settings.txt")
	settings, err := ParseKVFile(settingsPath)
	if err != nil {
		return nil, fmt.Errorf("read settings.txt: %w", err)
	}

	versionPath := filepath.Join(repoRoot, "config", "version.txt")
	verBytes, err := os.ReadFile(versionPath)
	if err != nil {
		return nil, fmt.Errorf("read version.txt: %w", err)
	}

	lang := settings["LANGUAGE"]
	if lang == "" {
		lang = DefaultLanguage
	}

	cfg := &Config{
		RepoRoot:        repoRoot,
		Language:        lang,
		Version:         strings.TrimSpace(string(verBytes)),
		DirObre:         settings["DIRECTORY_OBRE"],
		DirOriginal:     settings["DIRECTORY_ORIGINAL"],
		DirBackup:       settings["DIRECTORY_BACKUP"],
		RemoveTempFiles: strings.EqualFold(settings["REMOVE_TEMP_FILES"], "true"),
		IgnoreMismatch:  strings.EqualFold(settings["IGNORE_MISMATCH"], "true"),
		OpusBitrate:     settings["OPUS_BITRATE"],
		OpusGainDB:      settings["OPUS_GAIN_DB"],
	}
	if cfg.OpusBitrate == "" {
		cfg.OpusBitrate = DefaultOpusBitrate
	}
	if cfg.OpusGainDB == "" {
		cfg.OpusGainDB = DefaultOpusGainDB
	}

	amountsPath := filepath.Join(repoRoot, "custom", cfg.Language, "amounts.txt")
	rawAmounts, err := ParseKVFile(amountsPath)
	if err != nil {
		return nil, fmt.Errorf("read amounts.txt: %w", err)
	}

	amounts, err := parseAmounts(rawAmounts)
	if err != nil {
		return nil, fmt.Errorf("parse amounts.txt: %w", err)
	}
	cfg.Amounts = amounts

	return cfg, nil
}

func parseAmounts(kv map[string]string) (Amounts, error) {
	var a Amounts
	var err error
	if a.ExpectedSizeBase, err = parseInt64Field(kv, "EXPECTED_SIZE_BASE"); err != nil {
		return a, err
	}
	if a.ExpectedSizeDLC, err = parseInt64Field(kv, "EXPECTED_SIZE_DLC"); err != nil {
		return a, err
	}
	if a.ExpectedAmountAudios, err = parseIntField(kv, "EXPECTED_AMOUNT_AUDIOS"); err != nil {
		return a, err
	}
	if a.ExpectedAmountAudiosWithDLC, err = parseIntField(kv, "EXPECTED_AMOUNT_AUDIOS_WITH_DLC"); err != nil {
		return a, err
	}
	if a.ExpectedAmountBNKs, err = parseIntField(kv, "EXPECTED_AMOUNT_BNKS"); err != nil {
		return a, err
	}
	if a.ExpectedAmountBNKsWithDLC, err = parseIntField(kv, "EXPECTED_AMOUNT_BNKS_WITH_DLC"); err != nil {
		return a, err
	}
	return a, nil
}

func parseInt64Field(kv map[string]string, key string) (int64, error) {
	raw, ok := kv[key]
	if !ok || raw == "" {
		return 0, fmt.Errorf("missing required key %s", key)
	}
	v, err := strconv.ParseInt(raw, 10, 64)
	if err != nil {
		return 0, fmt.Errorf("invalid integer for %s=%q: %w", key, raw, err)
	}
	return v, nil
}

func parseIntField(kv map[string]string, key string) (int, error) {
	v, err := parseInt64Field(kv, key)
	if err != nil {
		return 0, err
	}
	return int(v), nil
}

// CustomDir returns the path to custom/ under RepoRoot.
func (c *Config) CustomDir() string {
	return filepath.Join(c.RepoRoot, "custom")
}

// ExpectedAudios returns the expected audio count depending on whether optional DLCs are present.
func (c *Config) ExpectedAudios(hasOptionalDLC bool) int {
	if hasOptionalDLC {
		return c.Amounts.ExpectedAmountAudiosWithDLC
	}
	return c.Amounts.ExpectedAmountAudios
}

// ExpectedBNKs returns the expected BNK count depending on whether optional DLCs are present.
func (c *Config) ExpectedBNKs(hasOptionalDLC bool) int {
	if hasOptionalDLC {
		return c.Amounts.ExpectedAmountBNKsWithDLC
	}
	return c.Amounts.ExpectedAmountBNKs
}

// FindObrePak locates the Oblivion Remastered .pak file (Steam or Xbox Gamepass).
func (c *Config) FindObrePak() (string, error) {
	candidates := []string{
		filepath.Join(c.DirObre, "Paks", "OblivionRemastered-Windows.pak"),
		filepath.Join(c.DirObre, "Paks", "OblivionRemastered-WinGDK.pak"),
	}
	for _, p := range candidates {
		if info, err := os.Stat(p); err == nil && !info.IsDir() {
			return p, nil
		}
	}
	return "", fmt.Errorf("could not find Oblivion Remastered .pak in %s", filepath.Join(c.DirObre, "Paks"))
}

// OriginalBSAResult describes the resolved original Oblivion BSA files.
type OriginalBSAResult struct {
	Base           []string
	OptionalDLC    []string
	HasOptionalDLC bool
	Warnings       []string
}

// ResolveOriginalBSAs validates the original Oblivion base BSAs and detects optional German DLCs.
func (c *Config) ResolveOriginalBSAs() (OriginalBSAResult, error) {
	var res OriginalBSAResult

	voices1 := filepath.Join(c.DirOriginal, BaseBSANames[0])
	info, err := os.Stat(voices1)
	if err != nil {
		return res, fmt.Errorf("could not find original BSA %s: %w", voices1, err)
	}
	if info.Size() != c.Amounts.ExpectedSizeBase {
		msg := fmt.Sprintf("original %s size mismatch: got %d, expected %d bytes", BaseBSANames[0], info.Size(), c.Amounts.ExpectedSizeBase)
		if !c.IgnoreMismatch {
			return res, errors.New(msg)
		}
		res.Warnings = append(res.Warnings, msg)
	}

	for _, name := range BaseBSANames {
		p := filepath.Join(c.DirOriginal, name)
		if _, err := os.Stat(p); err != nil {
			return res, fmt.Errorf("missing original base BSA %s: %w", p, err)
		}
		res.Base = append(res.Base, p)
	}

	dlc1 := filepath.Join(c.DirOriginal, OptionalDLCBSANames[0])
	if dlcInfo, err := os.Stat(dlc1); err == nil && !dlcInfo.IsDir() {
		switch dlcInfo.Size() {
		case c.Amounts.ExpectedSizeDLC:
			res.HasOptionalDLC = true
			for _, name := range OptionalDLCBSANames {
				p := filepath.Join(c.DirOriginal, name)
				if _, err := os.Stat(p); err == nil {
					res.OptionalDLC = append(res.OptionalDLC, p)
				}
			}
		case EnglishDLCSizeBytes:
			res.Warnings = append(res.Warnings, "optional DLC found but appears to be English (GOTY Deluxe); ignoring optional DLC")
		default:
			res.Warnings = append(res.Warnings, fmt.Sprintf("optional DLC %s size %d != expected %d; treating as missing", OptionalDLCBSANames[0], dlcInfo.Size(), c.Amounts.ExpectedSizeDLC))
		}
	}

	return res, nil
}

// ResolveRemasterBSAs locates the Oblivion Remastered BSAs, preferring DirBackup when present.
func (c *Config) ResolveRemasterBSAs() (paths []string, usingBackup bool, err error) {
	allNames := append(append([]string(nil), BaseBSANames...), OptionalDLCBSANames...)

	var dataDir string
	if c.DirBackup != "" {
		if _, err := os.Stat(filepath.Join(c.DirBackup, BaseBSANames[0])); err == nil {
			dataDir = c.DirBackup
			usingBackup = true
		}
	}
	if dataDir == "" {
		candidate := filepath.Join(c.DirObre, "Dev", "ObvData", "Data")
		if _, err := os.Stat(filepath.Join(candidate, BaseBSANames[0])); err != nil {
			return nil, false, fmt.Errorf("could not find Remaster .bsa files in backup or %s", candidate)
		}
		dataDir = candidate
	}

	for _, name := range allNames {
		p := filepath.Join(dataDir, name)
		if info, err := os.Stat(p); err == nil && !info.IsDir() {
			paths = append(paths, p)
		}
	}
	return paths, usingBackup, nil
}
