package mapping

import (
	"path/filepath"
	"testing"
)

func TestLoadGermanMappings(t *testing.T) {
	customDir := filepath.Join("..", "..", "..", "..", "..", "custom")
	eng, err := Load(customDir, "german")
	if err != nil {
		t.Fatalf("Load german mappings failed: %v", err)
	}
	if eng.FolderMap["hochelf"] != "high_elf" {
		t.Errorf("FolderMap[hochelf] = %q, want high_elf", eng.FolderMap["hochelf"])
	}
	if eng.FolderMap["dunkler verführer"] != "dark_seducer" {
		t.Errorf("FolderMap[dunkler verführer] = %q, want dark_seducer", eng.FolderMap["dunkler verführer"])
	}
	if eng.RaceAlternatives["khajiit"] != "argonian" {
		t.Errorf("RaceAlternatives[khajiit] = %q, want argonian", eng.RaceAlternatives["khajiit"])
	}
	if eng.RaceAlternatives["dark elf"] != "high_elf" {
		t.Errorf("RaceAlternatives[dark elf] = %q, want high_elf", eng.RaceAlternatives["dark elf"])
	}
	if eng.RaceAlternatives["orc"] != "nord" {
		t.Errorf("RaceAlternatives[orc] = %q, want nord", eng.RaceAlternatives["orc"])
	}
	if len(eng.Replacements) == 0 {
		t.Errorf("expected non-empty Replacements table")
	}
	if len(eng.ReplacementsOptional) == 0 {
		t.Errorf("expected non-empty ReplacementsOptional table")
	}
}

func TestVirtualRenameReplaceAndMatch(t *testing.T) {
	eng := &Engine{
		Language: "german",
		FolderMap: map[string]string{
			"hochelf":  "high_elf",
			"argonier": "argonian",
		},
		RaceAlternatives: map[string]string{
			"dark elf": "high_elf",
			"khajiit":  "argonian",
		},
		Replacements: map[string]string{
			"sound/voice/oblivion.esm/high_elf/m/target_1.mp3": "sound/voice/oblivion.esm/high_elf/m/source_1.mp3",
			"sound/voice/oblivion.esm/high_elf/f/custom_1.mp3": "custom/override/custom_1.mp3",
		},
		ReplacementsOptional: map[string]string{
			"sound/voice/dlchorsearmor.esp/nord/f/dlc_1.mp3": "sound/voice/dlchorsearmor.esp/nord/f/dlc_src_1.mp3",
		},
	}

	rawOrig := []string{
		`Sound\Voice\Oblivion.esm\Hochelf\M\source_1.mp3`,
		`Sound\Voice\Oblivion.esm\Argonier\M\line_0001_1.mp3`,
		`Sound\Voice\DLCHorseArmor.esp\Nord\F\dlc_src_1.mp3`,
		`Sound\Voice\Oblivion.esm\Hochelf\M\ignored.lip`,
		`Meshes\armor\iron.nif`,
		`Textures\sky\cloud.dds`,
		`Sound\FX\hit.wav`,
	}

	customFiles := map[string]bool{
		"custom/override/custom_1.mp3": true,
	}
	idx := eng.BuildOriginalIndex(rawOrig, true, func(rel string) bool {
		return customFiles[rel]
	})

	// Ignored files must not be present
	for _, k := range []string{
		"sound/voice/oblivion.esm/high_elf/m/ignored.lip",
		"meshes/armor/iron.nif",
		"textures/sky/cloud.dds",
		"sound/fx/hit.wav",
	} {
		if _, ok := idx[k]; ok {
			t.Errorf("unexpected entry in index: %s", k)
		}
	}

	// Folder rename + convert name
	argEntry, ok := idx["sound/voice/oblivion.esm/argonian/m/line_0001_1.mp3"]
	if !ok {
		t.Fatalf("missing renamed argonian entry")
	}
	if argEntry.ConvertName != "argonian_m_line_0001_1.mp3" {
		t.Errorf("ConvertName = %q, want argonian_m_line_0001_1.mp3", argEntry.ConvertName)
	}

	// Base replacement from archive
	repEntry, ok := idx["sound/voice/oblivion.esm/high_elf/m/target_1.mp3"]
	if !ok {
		t.Fatalf("missing replaced target_1 entry")
	}
	if repEntry.ArchivePath != `Sound\Voice\Oblivion.esm\Hochelf\M\source_1.mp3` {
		t.Errorf("ArchivePath = %q, want original source_1.mp3", repEntry.ArchivePath)
	}

	// Custom replacement override
	custEntry, ok := idx["sound/voice/oblivion.esm/high_elf/f/custom_1.mp3"]
	if !ok || !custEntry.IsCustom {
		t.Fatalf("expected custom override entry, got (%+v, %v)", custEntry, ok)
	}

	// Optional DLC replacement
	if _, ok := idx["sound/voice/dlchorsearmor.esp/nord/f/dlc_1.mp3"]; !ok {
		t.Errorf("expected optional DLC replacement entry")
	}

	// Without optional DLC, dlc_1 should not be added
	idxNoDLC := eng.BuildOriginalIndex(rawOrig, false, nil)
	if _, ok := idxNoDLC["sound/voice/dlchorsearmor.esp/nord/f/dlc_1.mp3"]; ok {
		t.Errorf("did not expect optional DLC replacement when hasOptionalDLC=false")
	}

	// Remaster voice match: dark elf -> high_elf with altvoice prefix
	match, ok := eng.MatchRemasterVoice(`sound/voice/oblivion.esm/dark elf/m/altvoice/target_altvoice_1.mp3`, idx)
	if !ok {
		t.Fatalf("expected altvoice dark elf match")
	}
	if match.RenamedPath != "sound/voice/oblivion.esm/high_elf/m/target_1.mp3" {
		t.Errorf("matched %q, want target_1.mp3", match.RenamedPath)
	}

	// Remaster voice match: khajiit -> argonian with beggar prefix
	match2, ok := eng.MatchRemasterVoice(`sound/voice/oblivion.esm/khajiit/m/beggar/line_beggar_0001_1.mp3`, idx)
	if !ok {
		t.Fatalf("expected beggar khajiit match")
	}
	if match2.ConvertName != "argonian_m_line_0001_1.mp3" {
		t.Errorf("matched ConvertName = %q, want argonian_m_line_0001_1.mp3", match2.ConvertName)
	}

	stats := ValidateCounts(idx, 6)
	if !stats.MatchesExpected || stats.ConvertAudios != 6 {
		t.Errorf("ValidateCounts = %+v, want ConvertAudios=6 MatchesExpected=true", stats)
	}
}
