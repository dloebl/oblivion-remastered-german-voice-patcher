package main

import (
	"flag"
	"fmt"
	"os"

	"github.com/dloebl/voxmeld/internal/config"
	"github.com/dloebl/voxmeld/internal/mapping"
)

func main() {
	repoRoot := flag.String("root", ".", "path to patcher repository root")
	phase := flag.String("phase", "check", "phase to run: check")
	flag.Parse()

	cfg, err := config.Load(*repoRoot)
	if err != nil {
		fmt.Fprintf(os.Stderr, "ERROR: %v\n", err)
		os.Exit(1)
	}

	eng, err := mapping.Load(cfg.CustomDir(), cfg.Language)
	if err != nil {
		fmt.Fprintf(os.Stderr, "ERROR: %v\n", err)
		os.Exit(1)
	}

	switch *phase {
	case "check":
		fmt.Printf("Oblivion Remastered German Voice Patcher (%s)\n", cfg.Version)
		fmt.Printf("  Language:        %s\n", cfg.Language)
		fmt.Printf("  Opus bitrate:    %s\n", cfg.OpusBitrate)
		fmt.Printf("  Opus gain (dB):  %s\n", cfg.OpusGainDB)
		fmt.Printf("  Ignore mismatch: %v\n", cfg.IgnoreMismatch)
		fmt.Printf("  Expected audios: %d (with DLC: %d)\n", cfg.Amounts.ExpectedAmountAudios, cfg.Amounts.ExpectedAmountAudiosWithDLC)
		fmt.Printf("  Expected BNKs:   %d (with DLC: %d)\n", cfg.Amounts.ExpectedAmountBNKs, cfg.Amounts.ExpectedAmountBNKsWithDLC)
		fmt.Printf("  Folder renames:  %d\n", len(eng.FolderMap))
		fmt.Printf("  Race alts:       %d\n", len(eng.RaceAlternatives))
		fmt.Printf("  Replacements:    %d (optional: %d)\n", len(eng.Replacements), len(eng.ReplacementsOptional))
	default:
		fmt.Fprintf(os.Stderr, "ERROR: unknown phase %q (available: check)\n", *phase)
		os.Exit(2)
	}
}
