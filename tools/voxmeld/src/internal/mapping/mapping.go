package mapping

import (
	"fmt"
	"path"
	"path/filepath"
	"strings"

	"github.com/dloebl/voxmeld/internal/config"
)

// OriginalEntry describes where the bytes for a normalized German voice file come from
// after applying virtual folder renames and replacement fixes.
type OriginalEntry struct {
	// RenamedPath is the normalized virtual path inside the original voice tree
	// using English race folder names (e.g. "sound/voice/oblivion.esm/high_elf/m/foo.mp3").
	RenamedPath string
	// ArchivePath is the original path inside the source BSA (empty if IsCustom is true).
	ArchivePath string
	// CustomPath is the relative path inside custom/ (non-empty if IsCustom is true).
	CustomPath string
	IsCustom   bool
	// ConvertName is the flattened audio name "<race>_<variant>_<filename>" used by
	// the encoder and BNK lookup (matching change-prefix-move-mp3s).
	ConvertName string
}

// Engine holds all in-memory mapping tables loaded from custom/<language>/*.txt.
type Engine struct {
	Language             string
	FolderMap            map[string]string // localized race folder -> english race folder (lowercase keys)
	RaceAlternatives     map[string]string // remaster race folder -> original race folder (lowercase keys)
	Replacements         map[string]string // target path -> replacement path (normalized)
	ReplacementsOptional map[string]string // optional DLC target path -> replacement path (normalized)
}

// Load reads folders.txt, raceAlternatives.txt, replacements.txt, and
// replacements-optional.txt (if present) from customDir/<language>.
func Load(customDir, language string) (*Engine, error) {
	langDir := filepath.Join(customDir, language)

	foldersRaw, err := config.ParseKVFile(filepath.Join(langDir, "folders.txt"))
	if err != nil {
		return nil, fmt.Errorf("read folders.txt: %w", err)
	}
	racesRaw, err := config.ParseKVFile(filepath.Join(langDir, "raceAlternatives.txt"))
	if err != nil {
		return nil, fmt.Errorf("read raceAlternatives.txt: %w", err)
	}
	replRaw, err := config.ParseKVFile(filepath.Join(langDir, "replacements.txt"))
	if err != nil {
		return nil, fmt.Errorf("read replacements.txt: %w", err)
	}

	replOptRaw, err := config.ParseKVFile(filepath.Join(langDir, "replacements-optional.txt"))
	if err != nil {
		// Optional file may not exist for every language pack.
		replOptRaw = nil
	}

	e := &Engine{
		Language:             language,
		FolderMap:            make(map[string]string, len(foldersRaw)),
		RaceAlternatives:     make(map[string]string, len(racesRaw)),
		Replacements:         make(map[string]string, len(replRaw)),
		ReplacementsOptional: make(map[string]string, len(replOptRaw)),
	}
	for k, v := range foldersRaw {
		e.FolderMap[strings.ToLower(k)] = strings.ToLower(v)
	}
	for k, v := range racesRaw {
		e.RaceAlternatives[strings.ToLower(k)] = strings.ToLower(v)
	}
	for k, v := range replRaw {
		e.Replacements[NormalizePath(k)] = NormalizePath(v)
	}
	for k, v := range replOptRaw {
		e.ReplacementsOptional[NormalizePath(k)] = NormalizePath(v)
	}
	return e, nil
}

// NormalizePath converts backslashes to forward slashes, strips leading "./",
// cleans the path, and lowercases it for case-insensitive matching.
func NormalizePath(p string) string {
	p = strings.ReplaceAll(p, "\\", "/")
	p = strings.TrimPrefix(p, "./")
	p = strings.TrimPrefix(p, "/")
	p = path.Clean(p)
	if p == "." {
		return ""
	}
	return strings.ToLower(p)
}

// IsVoiceMP3 reports whether a normalized path is an MP3 under sound/voice/.
func IsVoiceMP3(normPath string) bool {
	return strings.HasPrefix(normPath, "sound/voice/") && strings.HasSuffix(normPath, ".mp3")
}

// ApplyFolderRename virtually renames the localized race folder segment in
// "sound/voice/<dlc>/<race>/..." using FolderMap (e.g. "hochelf" -> "high_elf").
func (e *Engine) ApplyFolderRename(normPath string) string {
	parts := strings.Split(normPath, "/")
	// Expected: sound / voice / <dlc> / <race> / ...
	if len(parts) < 5 || parts[0] != "sound" || parts[1] != "voice" {
		return normPath
	}
	if enRace, ok := e.FolderMap[parts[3]]; ok {
		parts[3] = enRace
		return strings.Join(parts, "/")
	}
	return normPath
}

// ConvertNameFromRenamedPath returns "<race>_<variant>_<filename>" for a renamed
// path of shape "sound/voice/<dlc>/<race>/<variant>/<file>.mp3".
func ConvertNameFromRenamedPath(renamedPath string) (string, bool) {
	parts := strings.Split(renamedPath, "/")
	if len(parts) != 6 || parts[0] != "sound" || parts[1] != "voice" {
		return "", false
	}
	return fmt.Sprintf("%s_%s_%s", parts[3], parts[4], parts[5]), true
}

// BuildOriginalIndex constructs an in-memory map from normalized renamed voice path
// to OriginalEntry, replacing rename-localized-folders, apply-replace-fix, and
// change-prefix-move-mp3s without writing any temporary files.
//
// customExists may be nil if no custom/ override files are checked.
func (e *Engine) BuildOriginalIndex(rawArchivePaths []string, hasOptionalDLC bool, customExists func(relPath string) bool) map[string]OriginalEntry {
	index := make(map[string]OriginalEntry, len(rawArchivePaths))

	// Step 1: virtual folder rename for all sound/voice/**/*.mp3 entries.
	for _, raw := range rawArchivePaths {
		norm := NormalizePath(raw)
		if !IsVoiceMP3(norm) {
			continue
		}
		renamed := e.ApplyFolderRename(norm)
		conv, _ := ConvertNameFromRenamedPath(renamed)
		index[renamed] = OriginalEntry{
			RenamedPath: renamed,
			ArchivePath: raw,
			ConvertName: conv,
		}
	}

	// Step 2: apply replacements.txt (and replacements-optional.txt if DLC present).
	applyTable := func(table map[string]string) {
		for target, replacement := range table {
			if customExists != nil && customExists(replacement) {
				conv, _ := ConvertNameFromRenamedPath(target)
				index[target] = OriginalEntry{
					RenamedPath: target,
					CustomPath:  replacement,
					IsCustom:    true,
					ConvertName: conv,
				}
				continue
			}
			if srcEntry, ok := index[replacement]; ok {
				conv, _ := ConvertNameFromRenamedPath(target)
				index[target] = OriginalEntry{
					RenamedPath: target,
					ArchivePath: srcEntry.ArchivePath,
					CustomPath:  srcEntry.CustomPath,
					IsCustom:    srcEntry.IsCustom,
					ConvertName: conv,
				}
			}
		}
	}

	applyTable(e.Replacements)
	if hasOptionalDLC {
		applyTable(e.ReplacementsOptional)
	}

	return index
}

// MatchRemasterVoice resolves a Remaster BSA voice path such as
// "sound/voice/<dlc>/<race>/<variant>/[altvoice|beggar/]<file>.mp3"
// to the corresponding German OriginalEntry using RaceAlternatives and
// altvoice/beggar filename normalization (replacing apply-voice-fix).
func (e *Engine) MatchRemasterVoice(rawRemasterPath string, origIndex map[string]OriginalEntry) (OriginalEntry, bool) {
	norm := NormalizePath(rawRemasterPath)
	if !IsVoiceMP3(norm) {
		return OriginalEntry{}, false
	}
	parts := strings.Split(norm, "/")
	// Expected:
	//   len 6: sound / voice / <dlc> / <race> / <variant> / <file>
	//   len 7: sound / voice / <dlc> / <race> / <variant> / <altvoice|beggar> / <file>
	var dlc, race, variant, fileName string
	switch len(parts) {
	case 6:
		dlc, race, variant, fileName = parts[2], parts[3], parts[4], parts[5]
	case 7:
		if parts[5] != "altvoice" && parts[5] != "beggar" {
			return OriginalEntry{}, false
		}
		dlc, race, variant, fileName = parts[2], parts[3], parts[4], parts[6]
	default:
		return OriginalEntry{}, false
	}

	fileAlt := strings.ReplaceAll(fileName, "_altvoice_", "_")
	fileAlt = strings.ReplaceAll(fileAlt, "_beggar_", "_")

	origRace := race
	if mapped, ok := e.RaceAlternatives[race]; ok {
		origRace = mapped
	}

	lookup := fmt.Sprintf("sound/voice/%s/%s/%s/%s", dlc, origRace, variant, fileAlt)
	entry, ok := origIndex[lookup]
	return entry, ok
}

// ValidationStats summarizes in-memory mapping counts compared to amounts.txt.
type ValidationStats struct {
	OriginalEntries int
	ConvertAudios   int
	ExpectedAudios  int
	MatchesExpected bool
	RemasterChecked int
	RemasterMatched int
	RemasterMissing int
}

// ValidateCounts checks the number of convertible audio entries (with a valid
// <race>_<variant>_<file> name) against expectedAudios from amounts.txt.
func ValidateCounts(origIndex map[string]OriginalEntry, expectedAudios int) ValidationStats {
	conv := 0
	for _, entry := range origIndex {
		if entry.ConvertName != "" {
			conv++
		}
	}
	return ValidationStats{
		OriginalEntries: len(origIndex),
		ConvertAudios:   conv,
		ExpectedAudios:  expectedAudios,
		MatchesExpected: conv == expectedAudios,
	}
}
