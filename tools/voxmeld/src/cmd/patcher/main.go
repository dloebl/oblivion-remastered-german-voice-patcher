package main

import (
	"context"
	"flag"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/dloebl/voxmeld/internal/bnk"
	"github.com/dloebl/voxmeld/internal/bsa"
	"github.com/dloebl/voxmeld/internal/config"
	"github.com/dloebl/voxmeld/internal/mapping"
	"github.com/dloebl/voxmeld/internal/pak"
	"github.com/dloebl/voxmeld/internal/wem"
)

func main() {
	repoRoot := flag.String("root", ".", "path to patcher repository root")
	phase := flag.String("phase", "check", "phase to run: check, bsa, wem, pak, all, verify, diff-bsa")
	inputFile := flag.String("in", "", "input audio/video file (for -phase wem)")
	outputFile := flag.String("out", "", "output file (for -phase wem) or Mod output directory (for bsa/pak/all)")
	obreDir := flag.String("obre", "", "override DIRECTORY_OBRE")
	origDir := flag.String("orig", "", "override DIRECTORY_ORIGINAL")
	backupDir := flag.String("backup", "", "override DIRECTORY_BACKUP")
	bitrate := flag.String("bitrate", "", "override OPUS_BITRATE (e.g. 96k)")
	gainDB := flag.String("gain", "", "override OPUS_GAIN_DB (e.g. -4.6)")
	workers := flag.Int("workers", runtime.NumCPU(), "parallel encode workers for pak/all")
	encoderMode := flag.String("encoder", "libav", "audio encoder backend: libav (in-process), pipe (ffmpeg.exe)")
	complexity := flag.Int("complexity", 3, "libopus complexity 0..10 (3=fast default, 10=max analysis)")
	pakPathFlag := flag.String("pak", "", "path to .pak file (for -phase verify)")
	baselineDir := flag.String("baseline", "", "path to baseline Mod/BSA directory (for -phase diff-bsa)")
	ignoreMismatch := flag.Bool("ignore-mismatch", false, "ignore original BSA size mismatch")
	flag.Parse()

	cfg, err := loadConfigWithOverrides(*repoRoot, *obreDir, *origDir, *backupDir, *bitrate, *gainDB, *ignoreMismatch)
	if err != nil {
		fmt.Fprintf(os.Stderr, "ERROR: %v\n", err)
		os.Exit(1)
	}

	eng, err := mapping.Load(cfg.CustomDir(), cfg.Language)
	if err != nil {
		fmt.Fprintf(os.Stderr, "ERROR: %v\n", err)
		os.Exit(1)
	}

	modRoot := filepath.Join(cfg.RepoRoot, "Mod")
	if *outputFile != "" && *phase != "wem" {
		modRoot = *outputFile
	}

	start := time.Now()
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
		if err := runPhaseBSA(cfg, eng, modRoot); err != nil {
			fmt.Fprintf(os.Stderr, "ERROR: %v\n", err)
			os.Exit(1)
		}
	case "wem":
		if err := runPhaseWEM(cfg, *encoderMode, *complexity, *inputFile, *outputFile); err != nil {
			fmt.Fprintf(os.Stderr, "ERROR: %v\n", err)
			os.Exit(1)
		}
	case "pak":
		if err := runPhasePAK(cfg, eng, modRoot, *workers, *encoderMode, *complexity); err != nil {
			fmt.Fprintf(os.Stderr, "ERROR: %v\n", err)
			os.Exit(1)
		}
	case "all":
		// BSA patching (~15s I/O) and PAK encoding (~90s CPU) write to disjoint
		// directories, so run them concurrently to hide the BSA cost completely.
		var (
			wg     sync.WaitGroup
			bsaErr error
			pakErr error
		)
		wg.Add(2)
		go func() {
			defer wg.Done()
			bsaErr = runPhaseBSA(cfg, eng, modRoot)
		}()
		go func() {
			defer wg.Done()
			pakErr = runPhasePAK(cfg, eng, modRoot, *workers, *encoderMode, *complexity)
		}()
		wg.Wait()
		if bsaErr != nil {
			fmt.Fprintf(os.Stderr, "ERROR: BSA phase failed: %v\n", bsaErr)
			os.Exit(1)
		}
		if pakErr != nil {
			fmt.Fprintf(os.Stderr, "ERROR: PAK phase failed: %v\n", pakErr)
			os.Exit(1)
		}
		var ms runtime.MemStats
		runtime.ReadMemStats(&ms)
		fmt.Printf("\nALL DONE in %s (HeapAlloc=%.1f MB, TotalAlloc=%.1f MB, Sys=%.1f MB)\n",
			time.Since(start).Round(time.Millisecond),
			float64(ms.HeapAlloc)/(1024*1024),
			float64(ms.TotalAlloc)/(1024*1024),
			float64(ms.Sys)/(1024*1024))
	case "verify":
		targetPak := *pakPathFlag
		if targetPak == "" {
			targetPak = filepath.Join(modRoot, "Content", "Paks", "~mods",
				fmt.Sprintf("german-voices-oblivion-remastered-voxmeld_%s_P.pak", cfg.Version))
		}
		if err := runPhaseVerify(targetPak); err != nil {
			fmt.Fprintf(os.Stderr, "ERROR: %v\n", err)
			os.Exit(1)
		}
	case "diff-bsa":
		if *baselineDir == "" {
			fmt.Fprintln(os.Stderr, "ERROR: -baseline <dir> is required for -phase diff-bsa")
			os.Exit(2)
		}
		newDir := filepath.Join(modRoot, "Content", "Dev", "ObvData", "Data")
		if err := runPhaseDiffBSA(*baselineDir, newDir); err != nil {
			fmt.Fprintf(os.Stderr, "ERROR: %v\n", err)
			os.Exit(1)
		}
	default:
		fmt.Fprintf(os.Stderr, "ERROR: unknown phase %q (available: check, bsa, wem, pak, all, verify, diff-bsa)\n", *phase)
		os.Exit(2)
	}
}

func loadConfigWithOverrides(repoRoot, obre, orig, backup, bitrate, gain string, ignoreMismatch bool) (*config.Config, error) {
	cfg, err := config.Load(repoRoot)
	if err != nil {
		// Allow running via CLI flags even when config/settings.txt does not exist.
		if obre == "" && orig == "" {
			return nil, err
		}
		verBytes, vErr := os.ReadFile(filepath.Join(repoRoot, "config", "version.txt"))
		if vErr != nil {
			return nil, fmt.Errorf("read version.txt: %w", vErr)
		}
		rawAmounts, aErr := config.ParseKVFile(filepath.Join(repoRoot, "custom", config.DefaultLanguage, "amounts.txt"))
		if aErr != nil {
			return nil, fmt.Errorf("read amounts.txt: %w", aErr)
		}
		cfg = &config.Config{
			RepoRoot:    repoRoot,
			Language:    config.DefaultLanguage,
			Version:     strings.TrimSpace(string(verBytes)),
			OpusBitrate: config.DefaultOpusBitrate,
			OpusGainDB:  config.DefaultOpusGainDB,
		}
		fmt.Sscanf(rawAmounts["EXPECTED_SIZE_BASE"], "%d", &cfg.Amounts.ExpectedSizeBase)
		fmt.Sscanf(rawAmounts["EXPECTED_SIZE_DLC"], "%d", &cfg.Amounts.ExpectedSizeDLC)
		fmt.Sscanf(rawAmounts["EXPECTED_AMOUNT_AUDIOS"], "%d", &cfg.Amounts.ExpectedAmountAudios)
		fmt.Sscanf(rawAmounts["EXPECTED_AMOUNT_AUDIOS_WITH_DLC"], "%d", &cfg.Amounts.ExpectedAmountAudiosWithDLC)
		fmt.Sscanf(rawAmounts["EXPECTED_AMOUNT_BNKS"], "%d", &cfg.Amounts.ExpectedAmountBNKs)
		fmt.Sscanf(rawAmounts["EXPECTED_AMOUNT_BNKS_WITH_DLC"], "%d", &cfg.Amounts.ExpectedAmountBNKsWithDLC)
	}
	if obre != "" {
		cfg.DirObre = obre
	}
	if orig != "" {
		cfg.DirOriginal = orig
	}
	if backup != "" {
		cfg.DirBackup = backup
	}
	if bitrate != "" {
		cfg.OpusBitrate = bitrate
	}
	if gain != "" {
		cfg.OpusGainDB = gain
	}
	if ignoreMismatch {
		cfg.IgnoreMismatch = true
	}
	return cfg, nil
}

func createEncoder(cfg *config.Config, mode string, complexity int) (wem.Encoder, string, error) {
	switch strings.ToLower(mode) {
	case "libav":
		enc, err := wem.NewLibavEncoder(cfg.OpusBitrate, cfg.OpusGainDB)
		if err == nil {
			enc.Complexity = complexity
			return enc, fmt.Sprintf("libav (in-process, complexity=%d)", complexity), nil
		}
		// Graceful fallback to ffmpeg.exe pipe if CGO libav isn't compiled in.
		ffmpegPath, fErr := wem.FindFFmpeg(cfg.RepoRoot)
		if fErr != nil {
			return nil, "", fmt.Errorf("libav: %v; pipe fallback: %w", err, fErr)
		}
		pe, fErr := wem.NewFFmpegEncoder(ffmpegPath, cfg.OpusBitrate, cfg.OpusGainDB)
		if fErr != nil {
			return nil, "", fErr
		}
		return pe, "ffmpeg pipe (fallback)", nil
	case "pipe":
		ffmpegPath, err := wem.FindFFmpeg(cfg.RepoRoot)
		if err != nil {
			return nil, "", err
		}
		pe, err := wem.NewFFmpegEncoder(ffmpegPath, cfg.OpusBitrate, cfg.OpusGainDB)
		if err != nil {
			return nil, "", err
		}
		return pe, "ffmpeg pipe", nil
	default:
		return nil, "", fmt.Errorf("unknown encoder %q (available: libav, pipe)", mode)
	}
}

func runPhaseWEM(cfg *config.Config, mode string, complexity int, inPath, outPath string) error {
	enc, label, err := createEncoder(cfg, mode, complexity)
	if err != nil {
		return err
	}
	if inPath == "" || outPath == "" {
		fmt.Printf("WEM encoder ready: backend=%s bitrate=%s gain=%s dB\n", label, cfg.OpusBitrate, cfg.OpusGainDB)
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

func runPhaseBSA(cfg *config.Config, eng *mapping.Engine, modRoot string) error {
	t0 := time.Now()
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
	fmt.Printf("[BSA] Opening original BSAs (%d base, %d optional DLC)...\n", len(origRes.Base), len(origRes.OptionalDLC))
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
	fmt.Printf("[BSA] Indexed %d German voice files (expected %d, match=%v)\n", stats.ConvertAudios, stats.ExpectedAudios, stats.MatchesExpected)

	outDir := filepath.Join(modRoot, "Content", "Dev", "ObvData", "Data")
	fmt.Printf("[BSA] Streaming %d Remaster BSAs (backup=%v) -> %s\n", len(remasterPaths), usingBackup, outDir)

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
		fmt.Printf("  %-32s total=%5d replaced=%5d copied=%5d dedup=%5d saved=%.1fMB bytes=%d\n",
			name, ps.TotalFiles, ps.ReplacedFiles, ps.CopiedRawFiles, ps.DedupFiles, float64(ps.BytesSaved)/(1024*1024), ps.BytesWritten)
	}
	fmt.Printf("[BSA] Done in %s\n", time.Since(t0).Round(time.Millisecond))
	return nil
}

type encodeJob struct {
	audioName   string
	isFile      bool
	filePath    string
	isCustom    bool
	customPath  string
	archivePath string
	targets     []resolvedBNK
}

type resolvedBNK struct {
	outPath  string // relative to ../../../OblivionRemastered
	pakKey   string // key in gamePak.Entries (or diskPath if using repak fallback)
	diskPath string // non-empty when reading extracted BNK from temp dir
	isVideo  bool
}

type preparedBNK struct {
	outPath    string
	wemOutPath string
	isVideo    bool
	data       []byte
}

type encodedResult struct {
	job     encodeJob
	wemData []byte
	bnks    []preparedBNK
	err     error
}

func runPhasePAK(cfg *config.Config, eng *mapping.Engine, modRoot string, workers int, encoderMode string, complexity int) error {
	t0 := time.Now()
	if workers < 1 {
		workers = runtime.NumCPU()
	}

	origRes, err := cfg.ResolveOriginalBSAs()
	if err != nil {
		return err
	}
	pakPath, err := cfg.FindObrePak()
	if err != nil {
		return err
	}
	enc, encLabel, err := createEncoder(cfg, encoderMode, complexity)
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

	// Check if game PAK uses Oodle and whether we can decompress it in-process.
	var tempEventDir string
	usesOodle := false
	for _, m := range gamePak.CompressionMethods {
		if strings.EqualFold(m, "Oodle") {
			usesOodle = true
			break
		}
	}
	if usesOodle {
		// Probe one Oodle entry; if oo2core_9_win64.dll isn't present, extract Event tree via repak.exe.
		for k, e := range gamePak.Entries {
			if strings.Contains(k, "wwiseaudio/event/") && strings.HasSuffix(k, ".bnk") && e.CompressionMethod != 0 {
				if _, probeErr := gamePak.ReadEntry(e); probeErr != nil {
					repakExe := filepath.Join(cfg.RepoRoot, "tools", "repak", "repak.exe")
					tmpDir, mErr := os.MkdirTemp("", "obre-events-*")
					if mErr != nil {
						return fmt.Errorf("create temp event dir: %w", mErr)
					}
					defer os.RemoveAll(tmpDir)
					fmt.Printf("[PAK] Oodle DLL not found; extracting WwiseAudio/Event via repak.exe...\n")
					cmd := exec.Command(repakExe, "unpack", pakPath, "-o", tmpDir, "-i", "OblivionRemastered/Content/WwiseAudio/Event")
					cmd.Stdout = os.Stdout
					cmd.Stderr = os.Stderr
					if err := cmd.Run(); err != nil {
						return fmt.Errorf("repak unpack events failed: %w", err)
					}
					tempEventDir = tmpDir
				}
				break
			}
		}
	}

	resolveBNK := func(relPath string) (pakKey string, diskPath string, ok bool) {
		// Try both direct path and OblivionRemastered/ prefix (MountPoint ../../../).
		for _, candidate := range []string{relPath, "OblivionRemastered/" + relPath} {
			key := strings.ToLower(candidate)
			if pe, exists := gamePak.Entries[key]; exists {
				if tempEventDir != "" {
					return key, filepath.Join(tempEventDir, filepath.FromSlash(pe.Path)), true
				}
				return key, "", true
			}
		}
		return "", "", false
	}

	var jobs []encodeJob
	// 1. Intro & Outro videos (BIK)
	for _, vid := range []struct {
		src  string
		name string
	}{
		{filepath.Join(cfg.DirOriginal, "Video", "OblivionIntro.bik"), "scripted_intro_play.bik"},
		{filepath.Join(cfg.DirOriginal, "Video", "OblivionOutro.bik"), "scripted_outro_play.bik"},
	} {
		if _, err := os.Stat(vid.src); err != nil {
			continue
		}
		cands := bnk.ExpandTargets(vid.name)
		var rts []resolvedBNK
		for _, c := range cands {
			if pk, dp, ok := resolveBNK(c.PrimaryPath); ok {
				rts = append(rts, resolvedBNK{outPath: c.PrimaryPath, pakKey: pk, diskPath: dp, isVideo: true})
			}
		}
		if len(rts) > 0 {
			jobs = append(jobs, encodeJob{audioName: vid.name, isFile: true, filePath: vid.src, targets: rts})
		}
	}

	// 2. German voice MP3s from original BSAs / custom overrides
	for _, entry := range origIndex {
		if entry.ConvertName == "" {
			continue
		}
		cands := bnk.ExpandTargets(entry.ConvertName)
		var rts []resolvedBNK
		for _, c := range cands {
			if pk, dp, ok := resolveBNK(c.PrimaryPath); ok {
				rts = append(rts, resolvedBNK{outPath: c.PrimaryPath, pakKey: pk, diskPath: dp, isVideo: c.IsVideo})
				continue
			}
			if c.FallbackPath != "" {
				if pk, dp, ok := resolveBNK(c.FallbackPath); ok {
					rts = append(rts, resolvedBNK{outPath: c.FallbackPath, pakKey: pk, diskPath: dp, isVideo: c.IsVideo})
				}
			}
		}
		if len(rts) == 0 {
			continue
		}
		jobs = append(jobs, encodeJob{
			audioName:   entry.ConvertName,
			isCustom:    entry.IsCustom,
			customPath:  entry.CustomPath,
			archivePath: entry.ArchivePath,
			targets:     rts,
		})
	}

	fmt.Printf("[PAK] Prepared %d audio encode jobs (%d workers, backend=%s, bitrate=%s, gain=%s dB)\n",
		len(jobs), workers, encLabel, cfg.OpusBitrate, cfg.OpusGainDB)

	outPakPath := filepath.Join(modRoot, "Content", "Paks", "~mods",
		fmt.Sprintf("german-voices-oblivion-remastered-voxmeld_%s_P.pak", cfg.Version))
	pw, err := pak.Create(outPakPath, "../../../OblivionRemastered")
	if err != nil {
		return fmt.Errorf("create output pak: %w", err)
	}

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()

	jobCh := make(chan encodeJob, workers*2)
	resCh := make(chan encodedResult, workers*2)

	var wg sync.WaitGroup
	for i := 0; i < workers; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			var sess *wem.LibavSession
			if le, ok := enc.(*wem.LibavEncoder); ok {
				if s, sErr := le.NewSession(); sErr == nil {
					sess = s
					defer sess.Close()
				}
			}
			for j := range jobCh {
				var (
					wemData []byte
					err     error
				)
				if j.isFile {
					wemData, err = enc.EncodeFile(ctx, j.filePath)
				} else {
					var mp3Data []byte
					if j.isCustom {
						mp3Data, err = os.ReadFile(filepath.Join(cfg.CustomDir(), j.customPath))
					} else {
						var found bool
						mp3Data, found, err = origSet.ReadFile(j.archivePath)
						if err == nil && !found {
							err = fmt.Errorf("missing archive entry %s", j.archivePath)
						}
					}
					if err == nil {
						if sess != nil {
							wemData, err = sess.EncodeBytes(ctx, mp3Data)
						} else {
							wemData, err = enc.EncodeBytes(ctx, mp3Data)
						}
					}
				}
				var bnks []preparedBNK
				if err == nil {
					bnks = make([]preparedBNK, 0, len(j.targets))
					for _, rt := range j.targets {
						var rawBNK []byte
						var readErr error
						if rt.diskPath != "" {
							rawBNK, readErr = os.ReadFile(rt.diskPath)
						} else {
							rawBNK, readErr = gamePak.ReadEntry(gamePak.Entries[rt.pakKey])
						}
						if readErr != nil {
							err = fmt.Errorf("read bnk %s: %w", rt.outPath, readErr)
							break
						}
						patchedBNK, mediaID, pErr := bnk.Patch(rawBNK, uint32(len(wemData)))
						if pErr != nil {
							continue
						}
						bnks = append(bnks, preparedBNK{
							outPath:    rt.outPath,
							wemOutPath: bnk.MediaOutPath(mediaID, rt.isVideo),
							isVideo:    rt.isVideo,
							data:       patchedBNK,
						})
					}
				}
				resCh <- encodedResult{job: j, wemData: wemData, bnks: bnks, err: err}
			}
		}()
	}

	go func() {
		for _, j := range jobs {
			jobCh <- j
		}
		close(jobCh)
		wg.Wait()
		close(resCh)
	}()

	var (
		doneAudios   int32
		writtenBNKs  int
		writtenWEMs  int
		skippedWEMs  int
		encodeErrs   int
		writtenMedia = make(map[string]bool)
	)
	total := len(jobs)
	lastPrint := time.Now()
	for r := range resCh {
		n := int(atomic.AddInt32(&doneAudios, 1))
		if r.err != nil {
			encodeErrs++
			fmt.Printf("\nWARN: encode %s: %v\n", r.job.audioName, r.err)
			continue
		}
		for _, pb := range r.bnks {
			if err := pw.WriteFile(pb.outPath, pb.data); err != nil {
				_ = pw.Close()
				return fmt.Errorf("write bnk %s: %w", pb.outPath, err)
			}
			wemKey := strings.ToLower(pb.wemOutPath)
			if !writtenMedia[wemKey] {
				if err := pw.WriteFile(pb.wemOutPath, r.wemData); err != nil {
					_ = pw.Close()
					return fmt.Errorf("write wem %s: %w", pb.wemOutPath, err)
				}
				writtenMedia[wemKey] = true
				writtenWEMs++
			} else {
				skippedWEMs++
			}
			writtenBNKs++
		}
		if time.Since(lastPrint) >= 2*time.Second || n == total {
			fmt.Printf("\r[PAK] %d/%d audio files | %d BNKs | %d WEMs (%d dedup) | %d errors | %s",
				n, total, writtenBNKs, writtenWEMs, skippedWEMs, encodeErrs, time.Since(t0).Round(time.Second))
			lastPrint = time.Now()
		}
	}
	fmt.Println()

	if err := pw.Close(); err != nil {
		return fmt.Errorf("finalize pak: %w", err)
	}
	fmt.Printf("[PAK] Wrote %s (bnks=%d wems=%d dedup=%d entries=%d errors=%d elapsed=%s)\n",
		outPakPath, writtenBNKs, writtenWEMs, skippedWEMs, pw.EntryCount(), encodeErrs, time.Since(t0).Round(time.Millisecond))
	return nil
}

func runPhaseVerify(pakPath string) error {
	t0 := time.Now()
	r, err := pak.Open(pakPath)
	if err != nil {
		return err
	}
	defer r.Close()

	checked := 0
	missing := 0
	sizeMismatch := 0
	for _, e := range r.Entries {
		if !strings.HasSuffix(strings.ToLower(e.Path), ".bnk") {
			continue
		}
		data, err := r.ReadEntry(e)
		if err != nil {
			return fmt.Errorf("read %s: %w", e.Path, err)
		}
		_, mediaID, fileSize, err := bnk.ReadReference(data)
		if err != nil {
			return fmt.Errorf("parse %s: %w", e.Path, err)
		}
		isVideo := !strings.Contains(strings.ToLower(e.Path), "/english(us)/")
		wemKey := strings.ToLower(bnk.MediaOutPath(mediaID, isVideo))
		wemEntry, ok := r.Entries[wemKey]
		checked++
		if !ok {
			missing++
			continue
		}
		if uint64(fileSize) != wemEntry.UncompressedSize {
			sizeMismatch++
		}
	}
	fmt.Printf("[VERIFY] %s: checked=%d missing=%d sizeMismatch=%d (%s)\n",
		pakPath, checked, missing, sizeMismatch, time.Since(t0).Round(time.Millisecond))
	if missing > 0 || sizeMismatch > 0 {
		return fmt.Errorf("verification failed: missing=%d sizeMismatch=%d", missing, sizeMismatch)
	}
	return nil
}

func runPhaseDiffBSA(baselineDir, newDir string) error {
	allNames := append(append([]string(nil), config.BaseBSANames...), config.OptionalDLCBSANames...)
	totalDiff := 0
	for _, name := range allNames {
		bp := filepath.Join(baselineDir, name)
		np := filepath.Join(newDir, name)
		if _, err := os.Stat(bp); err != nil {
			continue
		}
		br, err := bsa.Open(bp)
		if err != nil {
			return fmt.Errorf("open baseline %s: %w", name, err)
		}
		nr, err := bsa.Open(np)
		if err != nil {
			_ = br.Close()
			return fmt.Errorf("open new %s: %w", name, err)
		}
		bm, err := br.HashManifest()
		if err != nil {
			_ = br.Close()
			_ = nr.Close()
			return err
		}
		nm, err := nr.HashManifest()
		_ = br.Close()
		_ = nr.Close()
		if err != nil {
			return err
		}
		diff := 0
		for k, bv := range bm {
			if nv, ok := nm[k]; !ok || nv != bv {
				if diff < 10 {
					fmt.Printf("    DIFF %s: baseline=%s new=%s\n", k, bv, nv)
				}
				diff++
			}
		}
		for k := range nm {
			if _, ok := bm[k]; !ok {
				if diff < 10 {
					fmt.Printf("    EXTRA %s\n", k)
				}
				diff++
			}
		}
		totalDiff += diff
		fmt.Printf("  %-32s entries=%5d diffs=%d\n", name, len(bm), diff)
	}
	if totalDiff > 0 {
		return fmt.Errorf("BSA manifest diff found %d differing entries", totalDiff)
	}
	fmt.Println("[DIFF-BSA] 100% byte-identical SHA-256 manifests across all BSAs!")
	return nil
}
