#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use voxmeld::audio::mp3::dummy_mp3_matching_duration;
use voxmeld::bnk;
use voxmeld::bsa;
use voxmeld::config::{self, Config};
use voxmeld::crypto::sha1_digest;
use voxmeld::facial;
use voxmeld::mapping;
use voxmeld::pak;
use voxmeld::progress::{fmt_duration, ProgressBoard};
use voxmeld::wem::{self, Encoder, NativeEncoder};
use voxmeld::zlib::compress_zlib;

struct CliArgs {
    repo_root: String,
    language: String,
    phase: String,
    input_file: String,
    output_file: String,
    obre_dir: String,
    orig_dir: String,
    backup_dir: String,
    bitrate: String,
    gain_db: String,
    workers: usize,
    encoder_mode: String,
    complexity: i32,
    pak_path: String,
    baseline_dir: String,
    ignore_mismatch: bool,
    no_lipsync: bool,
    dummy_bsa: bool,
}

impl Default for CliArgs {
    fn default() -> Self {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        Self {
            repo_root: ".".to_string(),
            language: String::new(),
            phase: "check".to_string(),
            input_file: String::new(),
            output_file: String::new(),
            obre_dir: String::new(),
            orig_dir: String::new(),
            backup_dir: String::new(),
            bitrate: String::new(),
            gain_db: String::new(),
            workers,
            encoder_mode: "native".to_string(),
            complexity: 3,
            pak_path: String::new(),
            baseline_dir: String::new(),
            ignore_mismatch: false,
            no_lipsync: false,
            dummy_bsa: true,
        }
    }
}

fn parse_args() -> Result<CliArgs, String> {
    let mut cfg = CliArgs::default();
    let args: Vec<String> = env::args().skip(1).collect();
    let mut i = 0usize;
    while i < args.len() {
        let raw = &args[i];
        if raw == "-h" || raw == "--help" || raw == "-help" {
            print_usage();
            process::exit(0);
        }
        let stripped = raw
            .strip_prefix("--")
            .or_else(|| raw.strip_prefix('-'))
            .ok_or_else(|| format!("unexpected positional argument: {raw}"))?;

        let (name, inline_val) = match stripped.split_once('=') {
            Some((k, v)) => (k, Some(v)),
            None => (stripped, None),
        };

        let mut next_val = |flag_name: &str| -> Result<String, String> {
            if let Some(v) = inline_val {
                return Ok(v.to_string());
            }
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("flag -{flag_name} requires a value"))
        };

        match name {
            "root" => cfg.repo_root = next_val("root")?,
            "language" | "lang" => cfg.language = next_val("language")?,
            "phase" => cfg.phase = next_val("phase")?,
            "in" => cfg.input_file = next_val("in")?,
            "out" => cfg.output_file = next_val("out")?,
            "obre" => cfg.obre_dir = next_val("obre")?,
            "orig" => cfg.orig_dir = next_val("orig")?,
            "backup" => cfg.backup_dir = next_val("backup")?,
            "bitrate" => cfg.bitrate = next_val("bitrate")?,
            "gain" => cfg.gain_db = next_val("gain")?,
            "workers" => {
                let s = next_val("workers")?;
                cfg.workers = s
                    .parse::<usize>()
                    .map_err(|_| format!("invalid integer for -workers: {s}"))?;
            }
            "encoder" => cfg.encoder_mode = next_val("encoder")?,
            "complexity" => {
                let s = next_val("complexity")?;
                cfg.complexity = s
                    .parse::<i32>()
                    .map_err(|_| format!("invalid integer for -complexity: {s}"))?;
            }
            "pak" => cfg.pak_path = next_val("pak")?,
            "baseline" => cfg.baseline_dir = next_val("baseline")?,
            "ignore-mismatch" => {
                if let Some(v) = inline_val {
                    cfg.ignore_mismatch = v.eq_ignore_ascii_case("true") || v == "1";
                } else {
                    cfg.ignore_mismatch = true;
                }
            }
            "no-lipsync" | "no-facial" => {
                if let Some(v) = inline_val {
                    cfg.no_lipsync = v.eq_ignore_ascii_case("true") || v == "1";
                } else {
                    cfg.no_lipsync = true;
                }
            }
            "dummy-bsa" => {
                if let Some(v) = inline_val {
                    cfg.dummy_bsa = v.eq_ignore_ascii_case("true") || v == "1";
                } else {
                    cfg.dummy_bsa = true;
                }
            }
            "no-dummy-bsa" => {
                if let Some(v) = inline_val {
                    cfg.dummy_bsa = !(v.eq_ignore_ascii_case("true") || v == "1");
                } else {
                    cfg.dummy_bsa = false;
                }
            }
            other => return Err(format!("unknown flag: -{other}")),
        }
        i += 1;
    }
    Ok(cfg)
}

fn print_usage() {
    println!("Usage: patcher [flags]");
    println!("  -root <path>         path to patcher repository root (default \".\")");
    println!("  -language <lang>     override LANGUAGE (german, french, original; alias: english; default \"german\")");
    println!("  -phase <phase>       check, bsa, wem, pak, lipsync, all, verify, diff-bsa (default \"check\")");
    println!("  -in <file>           input audio/video file (for -phase wem)");
    println!("  -out <path>          output file (for -phase wem) or Mod output directory");
    println!("  -obre <dir>          override DIRECTORY_OBRE");
    println!("  -orig <dir>          override DIRECTORY_ORIGINAL");
    println!("  -backup <dir>        override DIRECTORY_BACKUP");
    println!("  -bitrate <rate>      override OPUS_BITRATE (e.g. 96k)");
    println!("  -gain <dB>           override OPUS_GAIN_DB (e.g. -4.6)");
    println!("  -workers <n>         parallel encode workers for pak/all");
    println!("  -encoder <mode>      audio encoder backend: native (default)");
    println!("  -complexity <0..10>  kept for CLI compatibility (ignored by native encoder)");
    println!("  -pak <file>          path to .pak file (for -phase verify)");
    println!("  -baseline <dir>      path to baseline Mod/BSA directory (for -phase diff-bsa)");
    println!("  -ignore-mismatch     ignore original BSA size mismatch");
    println!("  -no-lipsync          skip lipsync animation generation during -phase all");
    println!("  -no-dummy-bsa        keep full voice audio/.lip data in BSAs instead of compact dummies");
}

fn main() {
    let cli = match parse_args() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ERROR: {e}");
            process::exit(2);
        }
    };

    let cfg = match Config::load_with_overrides(
        Path::new(&cli.repo_root),
        &cli.language,
        &cli.obre_dir,
        &cli.orig_dir,
        &cli.backup_dir,
        &cli.bitrate,
        &cli.gain_db,
        cli.ignore_mismatch,
    ) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ERROR: {e}");
            process::exit(1);
        }
    };

    let eng = match mapping::Engine::load(&cfg.custom_dir(), &cfg.language) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("ERROR: {e}");
            process::exit(1);
        }
    };

    let mod_root = if !cli.output_file.is_empty() && cli.phase != "wem" {
        PathBuf::from(&cli.output_file)
    } else {
        cfg.repo_root.join("Mod")
    };

    let start = Instant::now();
    match cli.phase.as_str() {
        "check" => {
            println!("Oblivion Remastered Voice Patcher ({})", cfg.version);
            println!("  Language:        {}", cfg.language);
            println!("  Opus bitrate:    {}", cfg.opus_bitrate);
            println!("  Opus gain (dB):  {}", cfg.opus_gain_db);
            println!("  Ignore mismatch: {}", cfg.ignore_mismatch);
            println!("  Generate lipsync: {}", cfg.generate_lipsync && !cli.no_lipsync);
            println!(
                "  Expected audios: {} (with DLC: {})",
                cfg.amounts.expected_amount_audios, cfg.amounts.expected_amount_audios_with_dlc
            );
            println!(
                "  Expected BNKs:   {} (with DLC: {})",
                cfg.amounts.expected_amount_bnks, cfg.amounts.expected_amount_bnks_with_dlc
            );
            println!("  Folder renames:  {}", eng.folder_map.len());
            println!("  Race alts:       {}", eng.race_alternatives.len());
            println!(
                "  Replacements:    {} (optional: {})",
                eng.replacements.len(),
                eng.replacements_optional.len()
            );
        }
        "bsa" => {
            let board = ProgressBoard::new(&[("BSA", "Starting...")]);
            if let Err(e) = run_phase_bsa(&cfg, &eng, &mod_root, cli.dummy_bsa, &board, 0) {
                eprintln!("ERROR: {e}");
                process::exit(1);
            }
        }
        "wem" => {
            if let Err(e) = run_phase_wem(
                &cfg,
                &cli.encoder_mode,
                cli.complexity,
                &cli.input_file,
                &cli.output_file,
            ) {
                eprintln!("ERROR: {e}");
                process::exit(1);
            }
        }
        "pak" => {
            let board = ProgressBoard::new(&[("PAK", "Starting...")]);
            if let Err(e) = run_phase_pak(
                &cfg,
                &eng,
                &mod_root,
                cli.workers,
                &cli.encoder_mode,
                cli.complexity,
                &board,
                0,
            ) {
                eprintln!("ERROR: {e}");
                process::exit(1);
            }
        }
        "lipsync" => {
            let board = ProgressBoard::new(&[("LIPSYNC", "Starting...")]);
            if let Err(e) =
                facial::run_phase_lipsync(&cfg, &eng, &mod_root, cli.workers, &board, 0)
            {
                eprintln!("ERROR: {e}");
                process::exit(1);
            }
        }
        "all" => {
            let do_lipsync = cfg.generate_lipsync && !cli.no_lipsync;
            let board = if do_lipsync {
                ProgressBoard::new(&[
                    ("BSA", "Starting..."),
                    ("PAK", "Starting..."),
                    ("LIPSYNC", "Starting..."),
                ])
            } else {
                ProgressBoard::new(&[("BSA", "Starting..."), ("PAK", "Starting...")])
            };

            let (bsa_res, pak_res, lip_res) = std::thread::scope(|s| {
                let bsa_handle =
                    s.spawn(|| run_phase_bsa(&cfg, &eng, &mod_root, cli.dummy_bsa, &board, 0));
                let pak_handle = s.spawn(|| {
                    run_phase_pak(
                        &cfg,
                        &eng,
                        &mod_root,
                        cli.workers,
                        &cli.encoder_mode,
                        cli.complexity,
                        &board,
                        1,
                    )
                });
                let lip_handle = if do_lipsync {
                    Some(s.spawn(|| {
                        facial::run_phase_lipsync(&cfg, &eng, &mod_root, cli.workers, &board, 2)
                    }))
                } else {
                    None
                };
                (
                    bsa_handle
                        .join()
                        .unwrap_or_else(|_| Err("BSA thread panicked".to_string())),
                    pak_handle
                        .join()
                        .unwrap_or_else(|_| Err("PAK thread panicked".to_string())),
                    lip_handle
                        .map(|h| {
                            h.join()
                                .unwrap_or_else(|_| Err("LIPSYNC thread panicked".to_string()))
                        })
                        .unwrap_or(Ok(())),
                )
            });
            if let Err(e) = bsa_res {
                eprintln!("ERROR: BSA phase failed: {e}");
                process::exit(1);
            }
            if let Err(e) = pak_res {
                eprintln!("ERROR: PAK phase failed: {e}");
                process::exit(1);
            }
            if let Err(e) = lip_res {
                eprintln!("ERROR: LIPSYNC phase failed: {e}");
                process::exit(1);
            }
            println!("\nALL DONE in {}", fmt_duration(start.elapsed()));
        }
        "verify" => {
            let target_pak = if cli.pak_path.is_empty() {
                mod_root
                    .join("Content")
                    .join("Paks")
                    .join("~mods")
                    .join(cfg.voices_pak_name())
            } else {
                PathBuf::from(&cli.pak_path)
            };
            if let Err(e) = run_phase_verify(&target_pak, &cfg) {
                eprintln!("ERROR: {e}");
                process::exit(1);
            }
        }
        "diff-bsa" => {
            if cli.baseline_dir.is_empty() {
                eprintln!("ERROR: -baseline <dir> is required for -phase diff-bsa");
                process::exit(2);
            }
            let new_dir = mod_root
                .join("Content")
                .join("Dev")
                .join("ObvData")
                .join("Data");
            if let Err(e) = run_phase_diff_bsa(Path::new(&cli.baseline_dir), &new_dir) {
                eprintln!("ERROR: {e}");
                process::exit(1);
            }
        }
        other => {
            eprintln!(
                "ERROR: unknown phase {other:?} (available: check, bsa, wem, pak, lipsync, all, verify, diff-bsa)"
            );
            process::exit(2);
        }
    }
}

fn create_encoder(
    cfg: &Config,
    mode: &str,
    _complexity: i32,
) -> Result<(Arc<dyn Encoder>, String), String> {
    match mode.to_lowercase().as_str() {
        "native" | "rust" | "libav" | "pipe" => {
            let enc = NativeEncoder::new(&cfg.opus_bitrate, &cfg.opus_gain_db)?;
            Ok((
                Arc::new(enc),
                format!("native (CELT, {} bps)", cfg.opus_bitrate),
            ))
        }
        other => Err(format!("unknown encoder {other:?} (available: native)")),
    }
}

fn run_phase_wem(
    cfg: &Config,
    mode: &str,
    complexity: i32,
    in_path: &str,
    out_path: &str,
) -> Result<(), String> {
    let (enc, label) = create_encoder(cfg, mode, complexity)?;
    if in_path.is_empty() || out_path.is_empty() {
        println!(
            "WEM encoder ready: backend={label} bitrate={} gain={} dB",
            cfg.opus_bitrate, cfg.opus_gain_db
        );
        println!("Use -in <audio.mp3|video.bik> -out <output.wem> to encode a single file.");
        return Ok(());
    }
    let data = enc.encode_file(Path::new(in_path))?;
    let out_p = Path::new(out_path);
    if let Some(parent) = out_p.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir: {e}"))?;
        }
    }
    fs::write(out_p, &data).map_err(|e| format!("write {out_path}: {e}"))?;
    let info = wem::validate_wem(&data)?;
    println!(
        "Encoded {in_path} -> {out_path} (bytes={} samples={} packets={} preSkip={})",
        data.len(),
        info.samples,
        info.packet_count,
        info.pre_skip
    );
    Ok(())
}

fn run_phase_bsa(
    cfg: &Config,
    eng: &mapping::Engine,
    mod_root: &Path,
    dummy_bsa: bool,
    board: &ProgressBoard,
    row: usize,
) -> Result<(), String> {
    let t0 = Instant::now();
    let orig_res = cfg.resolve_original_bsas()?;
    for w in &orig_res.warnings {
        board.warn(w);
    }

    let (remaster_paths, _using_backup) = cfg.resolve_remaster_bsas()?;
    board.update(
        row,
        format!(
            "Opening original BSAs ({} base, {} DLC)...",
            orig_res.base.len(),
            orig_res.optional_dlc.len()
        ),
    );
    let mut orig_paths = orig_res.base.clone();
    orig_paths.extend(orig_res.optional_dlc.clone());
    let orig_set = bsa::ArchiveSet::open_set(&orig_paths)?;

    let custom_dir = cfg.custom_dir();
    let orig_index = eng.build_original_index(
        &orig_set.all_paths(),
        orig_res.has_optional_dlc,
        Some(|rel: &str| custom_dir.join(rel).is_file()),
    );
    let stats = mapping::validate_counts(&orig_index, cfg.expected_audios(orig_res.has_optional_dlc));
    board.update(
        row,
        format!(
            "Indexed {} voices | streaming {} BSAs...",
            stats.convert_audios,
            remaster_paths.len()
        ),
    );

    let out_dir = mod_root
        .join("Content")
        .join("Dev")
        .join("ObvData")
        .join("Data");

    let total_bsas = remaster_paths.len();
    let mut written_bsas = 0usize;
    let mut skipped_bsas = 0usize;
    let mut total_replaced = 0usize;
    let mut total_saved_bytes = 0u64;

    for (idx, src_path) in remaster_paths.iter().enumerate() {
        let name = src_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let src = bsa::Reader::open(src_path)
            .map_err(|e| format!("open remaster BSA {}: {e}", src_path.display()))?;

        // Never touch or emit BSAs that contain no German voice replacements
        // (e.g. optional DLC BSAs when the user does not own German DLC files).
        let has_german_voice = src
            .folders
            .iter()
            .flat_map(|f| &f.entries)
            .any(|e| eng.match_remaster_voice(&e.path, &orig_index).is_some());
        if !has_german_voice {
            skipped_bsas += 1;
            continue;
        }

        board.update(
            row,
            format!(
                "{name} ({}/{total_bsas}) | {total_replaced} replaced | {}",
                idx + 1,
                fmt_duration(t0.elapsed())
            ),
        );

        let dst_path = out_dir.join(name);
        // Valid 12-byte empty Oblivion .lip v1 stub (version=1, unpacked_size=0, packed=1).
        const EMPTY_LIP_V1: [u8; 12] = [1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0];

        let ps = bsa::patch_copy_with_zlib(
            &src,
            &dst_path,
            Some(|e: &bsa::Entry| -> Result<Option<Vec<u8>>, String> {
                if dummy_bsa && e.path.starts_with("sound/voice/") && e.path.ends_with(".lip") {
                    return Ok(Some(EMPTY_LIP_V1.to_vec()));
                }
                if let Some(m) = eng.match_remaster_voice(&e.path, &orig_index) {
                    let data = if m.is_custom {
                        fs::read(custom_dir.join(&m.custom_path))
                            .map_err(|err| format!("read custom {}: {err}", m.custom_path))?
                    } else {
                        match orig_set.read_file(&m.archive_path)? {
                            Some(d) => d,
                            None => return Ok(None),
                        }
                    };
                    if dummy_bsa && e.path.ends_with(".mp3") {
                        if let Some(dummy) = dummy_mp3_matching_duration(&data) {
                            return Ok(Some(dummy));
                        }
                    }
                    return Ok(Some(data));
                }
                // In -dummy-bsa mode, also replace remaining English voice MP3s with
                // duration-matched silent dummies (Wwise plays the English audio from PAK).
                if dummy_bsa && e.path.starts_with("sound/voice/") && e.path.ends_with(".mp3") {
                    let orig_en = src.read_entry(e)?;
                    if let Some(dummy) = dummy_mp3_matching_duration(&orig_en) {
                        return Ok(Some(dummy));
                    }
                }
                Ok(None)
            }),
            dummy_bsa,
        )
        .map_err(|e| format!("patch BSA {name}: {e}"))?;

        written_bsas += 1;
        total_replaced += ps.replaced_files;
        total_saved_bytes += ps.bytes_saved;
        board.update(
            row,
            format!(
                "{name} ({}/{total_bsas}) | {total_replaced} replaced | {:.1} MB saved | {}",
                idx + 1,
                (total_saved_bytes as f64) / (1024.0 * 1024.0),
                fmt_duration(t0.elapsed())
            ),
        );
    }
    board.finish(
        row,
        format!(
            "Done | {written_bsas} BSAs ({skipped_bsas} skipped) | {total_replaced} replaced | {:.1} MB saved | {}",
            (total_saved_bytes as f64) / (1024.0 * 1024.0),
            fmt_duration(t0.elapsed())
        ),
    );
    Ok(())
}

struct EncodeJob {
    audio_name: String,
    is_file: bool,
    file_path: PathBuf,
    is_custom: bool,
    custom_path: String,
    archive_path: String,
    base_pak_key: Option<String>,
    targets: Vec<ResolvedBnk>,
}

struct ResolvedBnk {
    out_path: String,
    pak_key: String,
    is_video: bool,
}

struct PreparedBnk {
    out_path: String,
    data: Vec<u8>,
    sha1: [u8; 20],
    zlib_data: Vec<u8>,
    zlib_sha1: [u8; 20],
}

struct EncodedResult {
    audio_name: String,
    wem_data: Vec<u8>,
    wem_sha1: [u8; 20],
    wem_out_paths: Vec<String>,
    bnks: Vec<PreparedBnk>,
    err: Option<String>,
}

fn run_phase_pak(
    cfg: &Config,
    eng: &mapping::Engine,
    mod_root: &Path,
    workers: usize,
    encoder_mode: &str,
    complexity: i32,
    board: &ProgressBoard,
    row: usize,
) -> Result<(), String> {
    let t0 = Instant::now();
    let workers = workers.max(1);

    let orig_res = cfg.resolve_original_bsas()?;
    let pak_path = cfg.find_obre_pak()?;
    let (enc, enc_label) = create_encoder(cfg, encoder_mode, complexity)?;

    let mut orig_paths = orig_res.base.clone();
    orig_paths.extend(orig_res.optional_dlc.clone());
    let orig_set = bsa::ArchiveSet::open_set(&orig_paths)?;

    let custom_dir = cfg.custom_dir();
    let orig_index = eng.build_original_index(
        &orig_set.all_paths(),
        orig_res.has_optional_dlc,
        Some(|rel: &str| custom_dir.join(rel).is_file()),
    );

    let game_pak = pak::Reader::open(&pak_path)
        .map_err(|e| format!("open game pak {}: {e}", pak_path.display()))?;

    let resolve_bnk = |rel_path: &str| -> Option<String> {
        for candidate in [rel_path.to_string(), format!("OblivionRemastered/{rel_path}")] {
            let key = candidate.to_lowercase();
            if game_pak.entries.contains_key(&key) {
                return Some(key);
            }
        }
        None
    };

    let self_sourced = cfg.uses_remaster_as_source();
    let mut jobs: Vec<EncodeJob> = Vec::new();

    // 1. Intro & Outro videos (BIK) — skipped in English mode (already original 2006 English).
    if !self_sourced {
        for (rel_vid, name) in [
            ("OblivionIntro.bik", "scripted_intro_play.bik"),
            ("OblivionOutro.bik", "scripted_outro_play.bik"),
        ] {
            let src = cfg.dir_original.join("Video").join(rel_vid);
            if !src.is_file() {
                continue;
            }
            let mut rts = Vec::new();
            for c in bnk::expand_targets(name) {
                if let Some(pk) = resolve_bnk(&c.primary_path) {
                    rts.push(ResolvedBnk {
                        out_path: c.primary_path,
                        pak_key: pk,
                        is_video: true,
                    });
                }
            }
            if !rts.is_empty() {
                jobs.push(EncodeJob {
                    audio_name: name.to_string(),
                    is_file: true,
                    file_path: src,
                    is_custom: false,
                    custom_path: String::new(),
                    archive_path: String::new(),
                    base_pak_key: None,
                    targets: rts,
                });
            }
        }
    }

    // 2. Voice MP3s from original BSAs / custom overrides (sorted for determinism)
    let mut sorted_entries: Vec<&mapping::OriginalEntry> = orig_index.values().collect();
    sorted_entries.sort_by(|a, b| a.renamed_path.cmp(&b.renamed_path));

    for entry in sorted_entries {
        if entry.convert_name.is_empty() {
            continue;
        }
        let candidates = bnk::expand_targets(&entry.convert_name);
        let mut base_pak_key = None;
        let mut rts = Vec::new();
        for (idx, c) in candidates.into_iter().enumerate() {
            let resolved = resolve_bnk(&c.primary_path)
                .map(|pk| (c.primary_path, pk))
                .or_else(|| {
                    if !c.fallback_path.is_empty() {
                        resolve_bnk(&c.fallback_path).map(|pk| (c.fallback_path, pk))
                    } else {
                        None
                    }
                });
            if let Some((out_path, pk)) = resolved {
                if self_sourced && idx == 0 {
                    // Candidate 0 is the canonical 2006 base BNK, which already plays the
                    // original 2006 English audio in vanilla Remaster; remember it so we can
                    // copy its high-quality vanilla Opus WEM directly to Remaster-changed BNKs.
                    base_pak_key = Some(pk);
                    continue;
                }
                rts.push(ResolvedBnk {
                    out_path,
                    pak_key: pk,
                    is_video: c.is_video,
                });
            }
        }
        if rts.is_empty() {
            continue;
        }
        jobs.push(EncodeJob {
            audio_name: entry.convert_name.clone(),
            is_file: false,
            file_path: PathBuf::new(),
            is_custom: entry.is_custom,
            custom_path: entry.custom_path.clone(),
            archive_path: entry.archive_path.clone(),
            base_pak_key,
            targets: rts,
        });
    }

    // Longest-Job-First scheduling: video files (BIK) first, then largest MP3s first
    // (tie-broken alphabetically by audio_name for determinism). Eliminates end-of-queue tail latency.
    jobs.sort_by(|a, b| {
        b.is_file
            .cmp(&a.is_file)
            .then_with(|| {
                let sa = if a.is_file || a.is_custom {
                    u32::MAX
                } else {
                    orig_set.file_size(&a.archive_path)
                };
                let sb = if b.is_file || b.is_custom {
                    u32::MAX
                } else {
                    orig_set.file_size(&b.archive_path)
                };
                sb.cmp(&sa)
            })
            .then_with(|| a.audio_name.cmp(&b.audio_name))
    });

    let total = jobs.len();
    board.update(
        row,
        format!(
            "0/{total} (0%) | {workers} workers, {}, {} dB",
            cfg.opus_bitrate, cfg.opus_gain_db
        ),
    );

    let out_pak_path = mod_root
        .join("Content")
        .join("Paks")
        .join("~mods")
        .join(cfg.voices_pak_name());
    let mut pw = pak::Writer::create(&out_pak_path, "../../../OblivionRemastered")
        .map_err(|e| format!("create output pak: {e}"))?;

    let (job_tx, job_rx) = sync_channel::<EncodeJob>(workers * 2);
    let (res_tx, res_rx) = sync_channel::<EncodedResult>(workers * 2);
    let job_rx = Arc::new(Mutex::new(job_rx));

    let done_audios = AtomicUsize::new(0);
    let mut written_bnks = 0usize;
    let mut written_wems = 0usize;
    let mut skipped_wems = 0usize;
    let mut encode_errs = 0usize;
    let mut written_media: HashSet<String> = HashSet::new();

    let orig_set_ref = &orig_set;
    let game_pak_ref = &game_pak;
    let custom_dir_ref = &custom_dir;

    let write_res: Result<(), String> = std::thread::scope(|s| {
        for _ in 0..workers {
            let rx = Arc::clone(&job_rx);
            let tx = res_tx.clone();
            let enc_c = Arc::clone(&enc);
            s.spawn(move || {
                loop {
                    let j = {
                        let guard = rx.lock().unwrap();
                        match guard.recv() {
                            Ok(j) => j,
                            Err(_) => break,
                        }
                    };
                    // In self-sourced English mode, inspect the canonical 2006 base BNK first:
                    // skip targets that already point to the exact same media_id, and copy the
                    // vanilla 2006 WEM bytes directly from game_pak into each Remaster-changed
                    // target's own media_id (preserving UE5/Wwise's cooked media_id bindings!).
                    // Fall back to encoding from the BSA MP3 only if no vanilla 2006 base WEM
                    // exists in game_pak.
                    if self_sourced {
                        let base_mid = j.base_pak_key.as_ref().and_then(|bpk| {
                            let entry = game_pak_ref.entries.get(bpk)?;
                            let raw = game_pak_ref.read_entry(entry).ok()?;
                            bnk::read_reference(&raw).ok().map(|(_, mid, _)| mid)
                        });

                        let mut filtered = Vec::with_capacity(j.targets.len());
                        let mut read_err = None;
                        for rt in &j.targets {
                            let entry = &game_pak_ref.entries[&rt.pak_key];
                            match game_pak_ref.read_entry(entry) {
                                Err(e) => {
                                    read_err = Some(format!("read bnk {}: {e}", rt.out_path));
                                    break;
                                }
                                Ok(raw_bnk) => {
                                    if let Ok((codec, media_id, _)) = bnk::read_reference(&raw_bnk)
                                    {
                                        if base_mid == Some(media_id) {
                                            continue;
                                        }
                                        filtered.push((rt, raw_bnk, codec, media_id));
                                    }
                                }
                            }
                        }

                        if let Some(err) = read_err {
                            if tx
                                .send(EncodedResult {
                                    audio_name: j.audio_name,
                                    wem_data: Vec::new(),
                                    wem_sha1: [0u8; 20],
                                    wem_out_paths: Vec::new(),
                                    bnks: Vec::new(),
                                    err: Some(err),
                                })
                                .is_err()
                            {
                                break;
                            }
                            continue;
                        }
                        if filtered.is_empty() {
                            if tx
                                .send(EncodedResult {
                                    audio_name: j.audio_name,
                                    wem_data: Vec::new(),
                                    wem_sha1: [0u8; 20],
                                    wem_out_paths: Vec::new(),
                                    bnks: Vec::new(),
                                    err: None,
                                })
                                .is_err()
                            {
                                break;
                            }
                            continue;
                        }

                        let vanilla_wem = base_mid.and_then(|mid| {
                            let rel = bnk::media_out_path(mid, false);
                            for cand in [rel.clone(), format!("OblivionRemastered/{rel}")] {
                                if let Some(entry) = game_pak_ref.entries.get(&cand.to_lowercase())
                                {
                                    if let Ok(data) = game_pak_ref.read_entry(entry) {
                                        return Some(data);
                                    }
                                }
                            }
                            None
                        });

                        let wem_res = match vanilla_wem {
                            Some(data) => Ok(data),
                            None => match orig_set_ref.read_file(&j.archive_path) {
                                Ok(Some(mp3)) => enc_c.encode_bytes(&mp3),
                                Ok(None) => Err(format!("missing archive entry {}", j.archive_path)),
                                Err(e) => Err(e),
                            },
                        };

                        let res = match wem_res {
                            Err(e) => EncodedResult {
                                audio_name: j.audio_name,
                                wem_data: Vec::new(),
                                wem_sha1: [0u8; 20],
                                wem_out_paths: Vec::new(),
                                bnks: Vec::new(),
                                err: Some(e),
                            },
                            Ok(wem_data) => {
                                let wem_sha1 = sha1_digest(&wem_data);
                                let mut wem_out_paths = Vec::with_capacity(filtered.len());
                                let mut bnks = Vec::new();
                                for (rt, raw_bnk, codec, media_id) in filtered {
                                    wem_out_paths.push(bnk::media_out_path(media_id, rt.is_video));
                                    if codec != bnk::CODEC_OPUS {
                                        if let Ok((patched_bnk, _)) =
                                            bnk::patch(&raw_bnk, wem_data.len() as u32)
                                        {
                                            let bnk_sha1 = sha1_digest(&patched_bnk);
                                            let zlib_data = compress_zlib(&patched_bnk);
                                            let zlib_sha1 = sha1_digest(&zlib_data);
                                            bnks.push(PreparedBnk {
                                                out_path: rt.out_path.clone(),
                                                data: patched_bnk,
                                                sha1: bnk_sha1,
                                                zlib_data,
                                                zlib_sha1,
                                            });
                                        }
                                    }
                                }
                                EncodedResult {
                                    audio_name: j.audio_name,
                                    wem_data,
                                    wem_sha1,
                                    wem_out_paths,
                                    bnks,
                                    err: None,
                                }
                            }
                        };
                        if tx.send(res).is_err() {
                            break;
                        }
                        continue;
                    }

                    let wem_res = if j.is_file {
                        enc_c.encode_file(&j.file_path)
                    } else if j.is_custom {
                        fs::read(custom_dir_ref.join(&j.custom_path))
                            .map_err(|e| format!("read custom {}: {e}", j.custom_path))
                            .and_then(|mp3| enc_c.encode_bytes(&mp3))
                    } else {
                        match orig_set_ref.read_file(&j.archive_path) {
                            Ok(Some(mp3)) => enc_c.encode_bytes(&mp3),
                            Ok(None) => Err(format!("missing archive entry {}", j.archive_path)),
                            Err(e) => Err(e),
                        }
                    };

                    let res = match wem_res {
                        Err(e) => EncodedResult {
                            audio_name: j.audio_name,
                            wem_data: Vec::new(),
                            wem_sha1: [0u8; 20],
                            wem_out_paths: Vec::new(),
                            bnks: Vec::new(),
                            err: Some(e),
                        },
                        Ok(wem_data) => {
                            let wem_sha1 = sha1_digest(&wem_data);
                            let mut wem_out_paths = Vec::with_capacity(j.targets.len());
                            let mut bnks = Vec::new();
                            let mut target_err = None;
                            for rt in &j.targets {
                                let entry = &game_pak_ref.entries[&rt.pak_key];
                                match game_pak_ref.read_entry(entry) {
                                    Err(e) => {
                                        target_err =
                                            Some(format!("read bnk {}: {e}", rt.out_path));
                                        break;
                                    }
                                    Ok(raw_bnk) => {
                                        if let Ok((codec, media_id, _)) =
                                            bnk::read_reference(&raw_bnk)
                                        {
                                            wem_out_paths.push(bnk::media_out_path(
                                                media_id,
                                                rt.is_video,
                                            ));
                                            // Only emit a patched .bnk when the vanilla codec
                                            // differs from Opus (e.g. PCM intro/outro videos).
                                            // Vanilla voice BNKs already use CODEC_OPUS and load
                                            // external .wem files with their actual PAK size.
                                            if codec != bnk::CODEC_OPUS {
                                                if let Ok((patched_bnk, _)) =
                                                    bnk::patch(&raw_bnk, wem_data.len() as u32)
                                                {
                                                    let bnk_sha1 = sha1_digest(&patched_bnk);
                                                    let zlib_data = compress_zlib(&patched_bnk);
                                                    let zlib_sha1 = sha1_digest(&zlib_data);
                                                    bnks.push(PreparedBnk {
                                                        out_path: rt.out_path.clone(),
                                                        data: patched_bnk,
                                                        sha1: bnk_sha1,
                                                        zlib_data,
                                                        zlib_sha1,
                                                    });
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            EncodedResult {
                                audio_name: j.audio_name,
                                wem_data,
                                wem_sha1,
                                wem_out_paths,
                                bnks,
                                err: target_err,
                            }
                        }
                    };
                    if tx.send(res).is_err() {
                        break;
                    }
                }
            });
        }
        drop(job_rx);
        drop(res_tx);

        s.spawn(move || {
            for j in jobs {
                if job_tx.send(j).is_err() {
                    break;
                }
            }
        });

        let mut last_print = Instant::now();
        let interval = if board.is_tty() {
            Duration::from_millis(250)
        } else {
            Duration::from_secs(2)
        };
        while let Ok(r) = res_rx.recv() {
            let n = done_audios.fetch_add(1, Ordering::Relaxed) + 1;
            if let Some(err) = r.err {
                encode_errs += 1;
                board.warn(&format!("encode {}: {err}", r.audio_name));
                continue;
            }
            for pb in r.bnks {
                pw.write_file_zlib_precompressed(
                    &pb.out_path,
                    &pb.data,
                    pb.sha1,
                    &pb.zlib_data,
                    pb.zlib_sha1,
                )
                .map_err(|e| format!("write bnk {}: {e}", pb.out_path))?;
                written_bnks += 1;
            }
            for wem_out_path in r.wem_out_paths {
                let wem_key = wem_out_path.to_lowercase();
                if written_media.insert(wem_key) {
                    pw.write_file_prehashed(&wem_out_path, &r.wem_data, r.wem_sha1)
                        .map_err(|e| format!("write wem {wem_out_path}: {e}"))?;
                    written_wems += 1;
                } else {
                    skipped_wems += 1;
                }
            }
            if last_print.elapsed() >= interval || n == total {
                let pct = (n * 100) / total.max(1);
                board.update(
                    row,
                    format!(
                        "{n}/{total} ({pct}%) | {written_bnks} BNKs | {written_wems} WEMs | {encode_errs} err | {}",
                        fmt_duration(t0.elapsed())
                    ),
                );
                last_print = Instant::now();
            }
        }
        Ok(())
    });

    write_res?;
    pw.close().map_err(|e| format!("finalize pak: {e}"))?;
    let _ = enc_label;
    board.finish(
        row,
        format!(
            "Done | {total} audio | {written_bnks} BNKs | {written_wems} WEMs | {:.1} MB dedup | {encode_errs} err | {}",
            (pw.dedup_bytes_saved() as f64) / (1024.0 * 1024.0),
            fmt_duration(t0.elapsed())
        ),
    );
    Ok(())
}

fn run_phase_verify(pak_path: &Path, cfg: &Config) -> Result<(), String> {
    let t0 = Instant::now();
    let r = pak::Reader::open(pak_path)?;
    let game_pak = cfg
        .find_obre_pak()
        .ok()
        .and_then(|p| pak::Reader::open(&p).ok());

    let mut checked = 0usize;
    let mut wems = 0usize;
    let mut vanilla_refs = 0usize;
    let mut missing = 0usize;
    let mut size_mismatch = 0usize;

    for e in r.entries.values() {
        let lower = e.path.to_lowercase();
        if lower.ends_with(".wem") {
            wems += 1;
            continue;
        }
        if !lower.ends_with(".bnk") {
            continue;
        }
        let data = r
            .read_entry(e)
            .map_err(|err| format!("read {}: {err}", e.path))?;
        let (_, media_id, file_size) = bnk::read_reference(&data)
            .map_err(|err| format!("parse {}: {err}", e.path))?;
        let is_video = !lower.contains("/english(us)/");
        let wem_rel = bnk::media_out_path(media_id, is_video);
        let wem_key = wem_rel.to_lowercase();
        checked += 1;
        if let Some(wem_entry) = r.entries.get(&wem_key) {
            if u64::from(file_size) != wem_entry.uncompressed_size {
                size_mismatch += 1;
            }
        } else if let Some(gp) = &game_pak {
            let vanilla_entry = [wem_rel.clone(), format!("OblivionRemastered/{wem_rel}")]
                .into_iter()
                .find_map(|c| gp.entries.get(&c.to_lowercase()));
            match vanilla_entry {
                None => missing += 1,
                Some(ve) => {
                    vanilla_refs += 1;
                    if u64::from(file_size) != ve.uncompressed_size {
                        size_mismatch += 1;
                    }
                }
            }
        } else {
            missing += 1;
        }
    }

    println!(
        "[VERIFY] {}: bnks={checked} wems={wems} vanillaRefs={vanilla_refs} missing={missing} sizeMismatch={size_mismatch} ({})",
        pak_path.display(),
        fmt_duration(t0.elapsed())
    );
    if (wems == 0 && checked == 0) || missing > 0 || size_mismatch > 0 {
        return Err(format!(
            "verification failed: bnks={checked} wems={wems} missing={missing} sizeMismatch={size_mismatch}"
        ));
    }
    Ok(())
}

fn run_phase_diff_bsa(baseline_dir: &Path, new_dir: &Path) -> Result<(), String> {
    let mut total_diff = 0usize;
    for name in config::BASE_BSA_NAMES
        .iter()
        .chain(config::OPTIONAL_DLC_BSA_NAMES.iter())
    {
        let bp = baseline_dir.join(name);
        let np = new_dir.join(name);
        if !bp.exists() {
            continue;
        }
        let br = bsa::Reader::open(&bp).map_err(|e| format!("open baseline {name}: {e}"))?;
        let nr = bsa::Reader::open(&np).map_err(|e| format!("open new {name}: {e}"))?;
        let bm: HashMap<String, String> = br.hash_manifest()?;
        let nm: HashMap<String, String> = nr.hash_manifest()?;

        let mut diff = 0usize;
        for (k, bv) in &bm {
            match nm.get(k) {
                Some(nv) if nv == bv => {}
                other => {
                    if diff < 10 {
                        println!(
                            "    DIFF {k}: baseline={bv} new={}",
                            other.map(String::as_str).unwrap_or("")
                        );
                    }
                    diff += 1;
                }
            }
        }
        for k in nm.keys() {
            if !bm.contains_key(k) {
                if diff < 10 {
                    println!("    EXTRA {k}");
                }
                diff += 1;
            }
        }
        total_diff += diff;
        println!("  {:<32} entries={:5} diffs={diff}", name, bm.len());
    }
    if total_diff > 0 {
        return Err(format!(
            "BSA manifest diff found {total_diff} differing entries"
        ));
    }
    println!("[DIFF-BSA] 100% byte-identical SHA-256 manifests across all BSAs!");
    Ok(())
}
