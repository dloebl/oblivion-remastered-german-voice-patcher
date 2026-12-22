package main

import (
	"context"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/dloebl/voxmeld/internal/bnk"
	"github.com/dloebl/voxmeld/internal/bsa"
	"github.com/dloebl/voxmeld/internal/config"
	"github.com/dloebl/voxmeld/internal/mapping"
	"github.com/dloebl/voxmeld/internal/pak"
	"github.com/dloebl/voxmeld/internal/wem"
)

func main() {
	repoRoot := flag.String("root", ".", "path to patcher repository root")
	phase := flag.String("phase", "check", "phase to run: check, bsa, wem, pak")
	inputFile := flag.String("in", "", "input audio/video file (for -phase wem)")
	outputFile := flag.String("out", "", "output .wem file (for -phase wem)")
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
	case "bsa":
		if err := runPhaseBSA(cfg, eng); err != nil {
			fmt.Fprintf(os.Stderr, "ERROR: %v\n", err)
			os.Exit(1)
		}
	case "wem":
		if err := runPhaseWEM(cfg, *inputFile, *outputFile); err != nil {
			fmt.Fprintf(os.Stderr, "ERROR: %v\n", err)
			os.Exit(1)
		}
	case "pak":
		if err := runPhasePAK(cfg, eng); err != nil {
			fmt.Fprintf(os.Stderr, "ERROR: %v\n", err)
			os.Exit(1)
		}
	default:
		fmt.Fprintf(os.Stderr, "ERROR: unknown phase %q (available: check, bsa, wem, pak)\n", *phase)
		os.Exit(2)
	}
}

func runPhasePAK(cfg *config.Config, eng *mapping.Engine) error {
	origRes, err := cfg.ResolveOriginalBSAs()
	if err != nil {
		return err
	}
	pakPath, err := cfg.FindObrePak()
	if err != nil {
		return err
	}
	ffmpegPath, err := wem.FindFFmpeg(cfg.RepoRoot)
	if err != nil {
		return err
	}
	enc, err := wem.NewFFmpegEncoder(ffmpegPath, cfg.OpusBitrate, cfg.OpusGainDB)
	if err != nil {
		return err
	}

	origPaths := append(append([]string(nil), origRes.Base...), origRes.OptionalDLC...)
	origSet, err := bsa.OpenSet(origPaths)
	if err != nil {
		return err
	}
	defer origSet.Close()

	origIndex := eng.BuildOriginalIndex(origSet.AllPaths(), origRes.HasOptionalDLC, func(relPath string) bool {
		info, err := os.Stat(filepath.Join(cfg.CustomDir(), relPath))
		return err == nil && !info.IsDir()
	})

	gamePak, err := pak.Open(pakPath)
	if err != nil {
		return fmt.Errorf("open game pak %s: %w", pakPath, err)
	}
	defer gamePak.Close()

	outPakPath := filepath.Join(cfg.RepoRoot, "Mod", "Content", "Paks", "~mods",
		fmt.Sprintf("german-voices-oblivion-remastered-voxmeld_%s_P.pak", cfg.Version))
	pw, err := pak.Create(outPakPath, "../../../OblivionRemastered")
	if err != nil {
		return fmt.Errorf("create output pak: %w", err)
	}

	ctx := context.Background()
	writtenBNKs := 0
	for _, entry := range origIndex {
		if entry.ConvertName == "" {
			continue
		}
		targets := bnk.ExpandTargets(entry.ConvertName)
		if len(targets) == 0 {
			continue
		}

		// Resolve matching BNK entries before spending CPU encoding audio.
		type resolvedTarget struct {
			cand     bnk.Candidate
			pakEntry pak.Entry
		}
		var resolved []resolvedTarget
		for _, t := range targets {
			if pe, ok := gamePak.Entries[strings.ToLower(t.PrimaryPath)]; ok {
				resolved = append(resolved, resolvedTarget{cand: t, pakEntry: pe})
				continue
			}
			if t.FallbackPath != "" {
				if pe, ok := gamePak.Entries[strings.ToLower(t.FallbackPath)]; ok {
					resolved = append(resolved, resolvedTarget{cand: t, pakEntry: pe})
				}
			}
		}
		if len(resolved) == 0 {
			continue
		}

		var mp3Data []byte
		if entry.IsCustom {
			mp3Data, err = os.ReadFile(filepath.Join(cfg.CustomDir(), entry.CustomPath))
		} else {
			var found bool
			mp3Data, found, err = origSet.ReadFile(entry.ArchivePath)
			if err == nil && !found {
				continue
			}
		}
		if err != nil {
			_ = pw.Close()
			return fmt.Errorf("read %s: %w", entry.RenamedPath, err)
		}

		wemData, err := enc.EncodeBytes(ctx, mp3Data)
		if err != nil {
			_ = pw.Close()
			return fmt.Errorf("encode %s: %w", entry.ConvertName, err)
		}

		for _, rt := range resolved {
			rawBNK, err := gamePak.ReadEntry(rt.pakEntry)
			if err != nil {
				_ = pw.Close()
				return fmt.Errorf("read bnk %s: %w", rt.pakEntry.Path, err)
			}
			patchedBNK, mediaID, err := bnk.Patch(rawBNK, uint32(len(wemData)))
			if err != nil {
				continue
			}
			if err := pw.WriteFile(rt.pakEntry.Path, patchedBNK); err != nil {
				_ = pw.Close()
				return fmt.Errorf("write bnk %s: %w", rt.pakEntry.Path, err)
			}
			if err := pw.WriteFile(bnk.MediaOutPath(mediaID, rt.cand.IsVideo), wemData); err != nil {
				_ = pw.Close()
				return fmt.Errorf("write wem %d: %w", mediaID, err)
			}
			writtenBNKs++
		}
	}

	if err := pw.Close(); err != nil {
		return fmt.Errorf("finalize pak: %w", err)
	}
	fmt.Printf("Wrote %s (bnks=%d entries=%d)\n", outPakPath, writtenBNKs, pw.EntryCount())
	return nil
}

func runPhaseWEM(cfg *config.Config, inPath, outPath string) error {
	ffmpegPath, err := wem.FindFFmpeg(cfg.RepoRoot)
	if err != nil {
		return err
	}
	enc, err := wem.NewFFmpegEncoder(ffmpegPath, cfg.OpusBitrate, cfg.OpusGainDB)
	if err != nil {
		return err
	}
	if inPath == "" || outPath == "" {
		fmt.Printf("WEM encoder ready: ffmpeg=%s bitrate=%s gain=%s dB\n", ffmpegPath, cfg.OpusBitrate, cfg.OpusGainDB)
		fmt.Printf("Use -in <audio.mp3|video.bik> -out <output.wem> to encode a single file.\n")
		return nil
	}
	data, err := enc.EncodeFile(context.Background(), inPath)
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(outPath), 0o755); err != nil {
		return err
	}
	if err := os.WriteFile(outPath, data, 0o644); err != nil {
		return err
	}
	info, err := wem.ValidateWem(data)
	if err != nil {
		return err
	}
	fmt.Printf("Encoded %s -> %s (bytes=%d samples=%d packets=%d preSkip=%d)\n", inPath, outPath, len(data), info.Samples, info.PacketCount, info.PreSkip)
	return nil
}

func runPhaseBSA(cfg *config.Config, eng *mapping.Engine) error {
	origRes, err := cfg.ResolveOriginalBSAs()
	if err != nil {
		return err
	}
	for _, w := range origRes.Warnings {
		fmt.Printf("WARN: %s\n", w)
	}

	remasterPaths, usingBackup, err := cfg.ResolveRemasterBSAs()
	if err != nil {
		return err
	}
	fmt.Printf("Opening original BSAs (%d base, %d optional DLC)...\n", len(origRes.Base), len(origRes.OptionalDLC))
	origPaths := append(append([]string(nil), origRes.Base...), origRes.OptionalDLC...)
	origSet, err := bsa.OpenSet(origPaths)
	if err != nil {
		return err
	}
	defer origSet.Close()

	origIndex := eng.BuildOriginalIndex(origSet.AllPaths(), origRes.HasOptionalDLC, func(relPath string) bool {
		info, err := os.Stat(filepath.Join(cfg.CustomDir(), relPath))
		return err == nil && !info.IsDir()
	})
	stats := mapping.ValidateCounts(origIndex, cfg.ExpectedAudios(origRes.HasOptionalDLC))
	fmt.Printf("Indexed %d German voice files (expected %d, match=%v)\n", stats.ConvertAudios, stats.ExpectedAudios, stats.MatchesExpected)

	outDir := filepath.Join(cfg.RepoRoot, "Mod", "Content", "Dev", "ObvData", "Data")
	fmt.Printf("Streaming %d Remaster BSAs (backup=%v) -> %s\n", len(remasterPaths), usingBackup, outDir)

	for _, srcPath := range remasterPaths {
		name := filepath.Base(srcPath)
		dstPath := filepath.Join(outDir, name)
		src, err := bsa.Open(srcPath)
		if err != nil {
			return fmt.Errorf("open remaster BSA %s: %w", srcPath, err)
		}
		ps, err := bsa.PatchCopy(src, dstPath, func(e bsa.Entry) ([]byte, bool, error) {
			match, ok := eng.MatchRemasterVoice(e.Path, origIndex)
			if !ok {
				return nil, false, nil
			}
			if match.IsCustom {
				data, err := os.ReadFile(filepath.Join(cfg.CustomDir(), match.CustomPath))
				return data, true, err
			}
			data, found, err := origSet.ReadFile(match.ArchivePath)
			if err != nil || !found {
				return nil, false, err
			}
			return data, true, nil
		})
		_ = src.Close()
		if err != nil {
			return fmt.Errorf("patch BSA %s: %w", name, err)
		}
		fmt.Printf("  %-32s total=%5d replaced=%5d copied=%5d bytes=%d\n", name, ps.TotalFiles, ps.ReplacedFiles, ps.CopiedRawFiles, ps.BytesWritten)
	}
	return nil
}
