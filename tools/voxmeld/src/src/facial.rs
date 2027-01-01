//! End-to-end lipsync animation generator (`-phase lipsync`):
//! reads vanilla target paths and `SKEL_HumanoidHeadRig` schema from
//! `OblivionRemastered-Windows.utoc/.ucas`, converts original `.lip` files
//! (with PCM-RMS fallback for lines without `.lip`) into MetaHuman FACS curves,
//! serializes UE 5.3 Zen `UAnimSequence` `.uasset` chunks, and packs them into
//! a Zlib-compressed IoStore container (`.utoc` v5 + `.ucas` + 339-byte `.pak` stub).

use std::collections::HashMap;
use std::fs::{self, File};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::audio;
use crate::bsa;
use crate::config::Config;
use crate::facs;
use crate::iostore::{
    self, IoStoreWriter, PackedPackageMeta, VanillaFacialEntry, FACIAL_MOUNT_POINT,
};
use crate::lip;
use crate::mapping::{self, OriginalEntry};
use crate::progress::{fmt_duration, ProgressBoard};
use crate::zen_anim::ZenAnimTemplate;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum SourceKey {
    Lip(String),
    AudioArchive(String),
    CustomFile(String),
}

struct FacialJob {
    source: SourceKey,
    targets: Vec<VanillaFacialEntry>,
}

struct CompressedBatch {
    packages: Vec<PackedPackageMeta>,
    total_uncomp_len: u64,
    blocks: Vec<(Vec<u8>, u32, u8)>,
}

/// Normalizes a UE5 facial directory race folder (e.g. `HighElf`, `DarkSeducer`)
/// to the space-separated lowercase race name used in `raceAlternatives.txt`.
fn normalize_facial_race(race: &str) -> String {
    match race.to_ascii_lowercase().as_str() {
        "highelf" => "high elf".to_string(),
        "woodelf" => "wood elf".to_string(),
        "darkelf" => "dark elf".to_string(),
        "darkseducer" => "dark seducer".to_string(),
        "goldensaint" => "golden saint".to_string(),
        other => other.to_string(),
    }
}

/// Resolves a `VanillaFacialEntry` (e.g. `Generic/Nord/F/A_generic_hello_0003aaa9_1.uasset`,
/// `Generic/Imperial/F/beggar/A_imperial_f_beggar_crime_greeting_0002a36c_1.uasset`,
/// or `Martin/altvoice/A_martin_altvoice_mq01_...uasset`) to a localized `OriginalEntry`.
fn match_facial_entry<'a>(
    entry: &VanillaFacialEntry,
    eng: &mapping::Engine,
    by_race_gender_stem: &'a HashMap<(String, String, String), &'a OriginalEntry>,
    by_gender_stem: &'a HashMap<(String, String), &'a OriginalEntry>,
    by_stem: &'a HashMap<String, &'a OriginalEntry>,
) -> Option<&'a OriginalEntry> {
    let raw_stem = entry.asset_name.to_ascii_lowercase();
    let stem = raw_stem.strip_prefix("a_").unwrap_or(&raw_stem);
    let clean_stem = if let Some((_, rest)) = stem.split_once("_beggar_") {
        rest.to_string()
    } else if let Some((_, rest)) = stem.split_once("_altvoice_") {
        rest.to_string()
    } else {
        stem.to_string()
    };

    let parts: Vec<&str> = entry.rel_path.split('/').collect();
    if (parts.len() == 4 || parts.len() == 5) && parts[0].eq_ignore_ascii_case("generic") {
        let race_norm = normalize_facial_race(parts[1]);
        let orig_race = eng
            .race_alternatives
            .get(&race_norm)
            .cloned()
            .unwrap_or_else(|| race_norm.replace(' ', "_"));
        let gender = parts[2].to_ascii_lowercase();

        if let Some(&hit) = by_race_gender_stem.get(&(orig_race, gender.clone(), clean_stem.clone()))
        {
            return Some(hit);
        }
        if let Some(&hit) = by_gender_stem.get(&(gender, clean_stem.clone())) {
            return Some(hit);
        }
    }

    by_stem.get(&clean_stem).copied()
}

pub fn run_phase_lipsync(
    cfg: &Config,
    eng: &mapping::Engine,
    mod_root: &Path,
    workers: usize,
    board: &ProgressBoard,
    row: usize,
) -> Result<(), String> {
    let t0 = Instant::now();
    let workers = workers.max(1);

    let utoc_path = cfg.dir_obre.join("Paks").join("OblivionRemastered-Windows.utoc");
    let ucas_path = cfg.dir_obre.join("Paks").join("OblivionRemastered-Windows.ucas");
    if !utoc_path.is_file() || !ucas_path.is_file() {
        return Err(format!(
            "vanilla IoStore not found at {} / {}",
            utoc_path.display(),
            ucas_path.display()
        ));
    }

    board.update(row, "Reading vanilla animation manifest...");
    let manifest = iostore::read_vanilla_facial_manifest(&utoc_path, &ucas_path)?;
    let template = Arc::new(ZenAnimTemplate::from_vanilla_uasset(&manifest.sample_uasset)?);
    let ucas_index = Arc::new(manifest.ucas_index);
    let ucas_path_arc = Arc::new(ucas_path);
    board.update(
        row,
        format!(
            "Indexed {} vanilla targets ({}) | matching .lip...",
            manifest.entries.len(),
            fmt_duration(t0.elapsed())
        ),
    );

    let orig_res = cfg.resolve_original_bsas()?;
    let mut orig_paths = orig_res.base.clone();
    orig_paths.extend(orig_res.optional_dlc.clone());
    let orig_set = Arc::new(bsa::ArchiveSet::open_set(&orig_paths)?);
    let custom_dir = cfg.custom_dir();

    let all_orig_paths = orig_set.all_paths();
    let orig_index = eng.build_original_index(
        &all_orig_paths,
        orig_res.has_optional_dlc,
        Some(|rel: &str| custom_dir.join(rel).is_file()),
    );

    // Map lowercased .lip archive path -> exact archive path inside orig_set.
    let mut lip_archive_map: HashMap<String, String> = HashMap::new();
    for p in &all_orig_paths {
        let lower = mapping::normalize_path(p);
        if lower.ends_with(".lip") {
            lip_archive_map.insert(lower, p.clone());
        }
    }

    // Build lookup indexes from orig_index for fast matching against vanilla facial paths.
    let mut by_race_gender_stem: HashMap<(String, String, String), &OriginalEntry> =
        HashMap::with_capacity(orig_index.len());
    let mut by_gender_stem: HashMap<(String, String), &OriginalEntry> =
        HashMap::with_capacity(orig_index.len());
    let mut by_stem: HashMap<String, &OriginalEntry> = HashMap::with_capacity(orig_index.len());

    for entry in orig_index.values() {
        // renamed_path: sound/voice/<dlc>/<race>/<gender>/<file>.mp3
        let parts: Vec<&str> = entry.renamed_path.split('/').collect();
        if parts.len() != 6 {
            continue;
        }
        let race = parts[3].to_string();
        let gender = parts[4].to_string();
        let stem = parts[5]
            .strip_suffix(".mp3")
            .unwrap_or(parts[5])
            .to_string();
        by_race_gender_stem
            .entry((race, gender.clone(), stem.clone()))
            .or_insert(entry);
        by_gender_stem
            .entry((gender, stem.clone()))
            .or_insert(entry);
        by_stem.entry(stem).or_insert(entry);
    }

    // Group matched vanilla facial entries by unique source (.lip or audio fallback).
    let mut groups: HashMap<SourceKey, Vec<VanillaFacialEntry>> = HashMap::new();
    let mut matched_lip = 0usize;
    let mut matched_audio_fallback = 0usize;

    for v in manifest.entries {
        let Some(orig) = match_facial_entry(
            &v,
            eng,
            &by_race_gender_stem,
            &by_gender_stem,
            &by_stem,
        ) else {
            continue;
        };

        let key = if orig.is_custom {
            matched_audio_fallback += 1;
            SourceKey::CustomFile(orig.custom_path.clone())
        } else {
            let norm_mp3 = mapping::normalize_path(&orig.archive_path);
            let lip_norm = if let Some(base) = norm_mp3.strip_suffix(".mp3") {
                format!("{base}.lip")
            } else {
                String::new()
            };
            if let Some(lip_raw) = lip_archive_map.get(&lip_norm) {
                matched_lip += 1;
                SourceKey::Lip(lip_raw.clone())
            } else {
                matched_audio_fallback += 1;
                SourceKey::AudioArchive(orig.archive_path.clone())
            }
        };
        groups.entry(key).or_default().push(v);
    }

    let total_targets = matched_lip + matched_audio_fallback;
    let jobs: Vec<FacialJob> = groups
        .into_iter()
        .map(|(source, targets)| FacialJob { source, targets })
        .collect();

    board.update(
        row,
        format!(
            "Matched {total_targets} targets ({matched_lip} .lip, {matched_audio_fallback} fallback) | {workers} workers..."
        ),
    );

    let container_name = format!(
        "{}-lipsync-oblivion-remastered-voxmeld_{}_P",
        cfg.language, cfg.version
    );
    let out_base = mod_root
        .join("Content")
        .join("Paks")
        .join("~mods")
        .join(&container_name);

    let mut writer = IoStoreWriter::create(
        &out_base,
        &container_name,
        FACIAL_MOUNT_POINT,
        template.imported_package_ids.clone(),
    )?;

    let job_iter = Arc::new(Mutex::new(jobs.into_iter()));
    let (tx, rx) = sync_channel::<Result<CompressedBatch, String>>(workers * 2);
    let done_targets = Arc::new(AtomicUsize::new(0));
    let parse_errs = Arc::new(AtomicUsize::new(0));
    let custom_dir_arc = Arc::new(custom_dir);

    let write_res: Result<(), String> = std::thread::scope(|s| {
        for _ in 0..workers {
            let job_iter = Arc::clone(&job_iter);
            let tx = tx.clone();
            let orig_set = Arc::clone(&orig_set);
            let template = Arc::clone(&template);
            let ucas_index = Arc::clone(&ucas_index);
            let ucas_path = Arc::clone(&ucas_path_arc);
            let parse_errs = Arc::clone(&parse_errs);
            let custom_dir = Arc::clone(&custom_dir_arc);

            s.spawn(move || {
                let mut ucas_file = File::open(ucas_path.as_ref()).ok();
                loop {
                    let job = {
                        let mut guard = job_iter.lock().unwrap();
                        guard.next()
                    };
                    let Some(job) = job else { break };

                    let lip_data = match &job.source {
                        SourceKey::Lip(path) => match orig_set.read_file(path) {
                            Ok(Some(raw)) => match lip::parse_lip(&raw) {
                                Ok(d) => d,
                                Err(_) => {
                                    parse_errs.fetch_add(1, Ordering::Relaxed);
                                    continue;
                                }
                            },
                            _ => {
                                parse_errs.fetch_add(1, Ordering::Relaxed);
                                continue;
                            }
                        },
                        SourceKey::AudioArchive(path) => match orig_set.read_file(path) {
                            Ok(Some(raw)) => match audio::decode_auto(&raw) {
                                Ok(dec) => {
                                    let sr = dec.sample_rate;
                                    let mono = dec.into_mono();
                                    lip::fallback_from_pcm(&mono, sr)
                                }
                                Err(_) => {
                                    parse_errs.fetch_add(1, Ordering::Relaxed);
                                    continue;
                                }
                            },
                            _ => {
                                parse_errs.fetch_add(1, Ordering::Relaxed);
                                continue;
                            }
                        },
                        SourceKey::CustomFile(rel) => match fs::read(custom_dir.join(rel)) {
                            Ok(raw) => match audio::decode_auto(&raw) {
                                Ok(dec) => {
                                    let sr = dec.sample_rate;
                                    let mono = dec.into_mono();
                                    lip::fallback_from_pcm(&mono, sr)
                                }
                                Err(_) => {
                                    parse_errs.fetch_add(1, Ordering::Relaxed);
                                    continue;
                                }
                            },
                            Err(_) => {
                                parse_errs.fetch_add(1, Ordering::Relaxed);
                                continue;
                            }
                        },
                    };

                    let facs_anim = facs::map_lip_to_facs(&lip_data);
                    let mut fallback_encoded: Option<crate::zen_anim::EncodedCurveStream> = None;

                    let mut packages = Vec::with_capacity(job.targets.len());
                    let mut batch_buf = Vec::new();
                    for t in job.targets {
                        // Extract each target's own vanilla upper-face / mood context so unique
                        // & altvoice NPCs (e.g. Savlian Matius, Martin) keep their bespoke
                        // vanilla eye/brow/cheek performance instead of inheriting another
                        // target's expressions from the same `.lip` group.
                        let hybrid = ucas_file.as_mut().and_then(|uf| {
                            let ctx = ucas_index
                                .read_chunk(uf, t.chunk_off, t.chunk_len)
                                .and_then(|raw| {
                                    ZenAnimTemplate::extract_vanilla_facial_context(
                                        &raw,
                                        facs_anim.sequence_length,
                                    )
                                })
                                .ok()?;
                            if !ctx.upper_curves.is_empty()
                                || !ctx.mouth_mood_curves.is_empty()
                                || ctx.jaw_open_p95.is_some()
                            {
                                Some(ZenAnimTemplate::encode_hybrid_curves(&facs_anim, ctx))
                            } else {
                                None
                            }
                        });
                        let encoded_ref = match &hybrid {
                            Some(enc) => enc,
                            None => fallback_encoded
                                .get_or_insert_with(|| ZenAnimTemplate::encode_curves(&facs_anim)),
                        };

                        let uasset =
                            template.build_uasset(&t.package_path, &t.asset_name, encoded_ref);
                        let local_offset = batch_buf.len() as u64;
                        let uncomp_len = uasset.len() as u64;
                        let chunk_hash = IoStoreWriter::chunk_hash_20(&uasset);
                        batch_buf.extend_from_slice(&uasset);
                        packages.push(PackedPackageMeta {
                            rel_path: t.rel_path,
                            package_id: t.package_id,
                            local_offset,
                            uncomp_len,
                            chunk_hash,
                        });
                    }
                    let total_uncomp_len = batch_buf.len() as u64;
                    let blocks = IoStoreWriter::compress_chunk_blocks(&batch_buf, true);

                    if tx
                        .send(Ok(CompressedBatch {
                            packages,
                            total_uncomp_len,
                            blocks,
                        }))
                        .is_err()
                    {
                        break;
                    }
                }
            });
        }
        drop(tx);

        let mut last_print = Instant::now();
        let interval = if board.is_tty() {
            Duration::from_millis(250)
        } else {
            Duration::from_secs(2)
        };
        for msg in rx {
            let batch = msg?;
            let batch_count = batch.packages.len();
            writer.write_package_batch_precompressed(
                batch.packages,
                batch.total_uncomp_len,
                &batch.blocks,
            )?;
            let n = done_targets.fetch_add(batch_count, Ordering::Relaxed) + batch_count;
            if last_print.elapsed() >= interval || n == total_targets {
                let pct = (n * 100) / total_targets.max(1);
                board.update(
                    row,
                    format!(
                        "{n}/{total_targets} ({pct}%) | {:.1} MB ucas | {} err | {}",
                        (writer.ucas_bytes_written() as f64) / (1024.0 * 1024.0),
                        parse_errs.load(Ordering::Relaxed),
                        fmt_duration(t0.elapsed())
                    ),
                );
                last_print = Instant::now();
            }
        }
        Ok(())
    });

    write_res?;
    writer.close()?;

    board.finish(
        row,
        format!(
            "Done | {} assets | {:.1} MB ucas | {} err | {}",
            writer.package_count(),
            (writer.ucas_bytes_written() as f64) / (1024.0 * 1024.0),
            parse_errs.load(Ordering::Relaxed),
            fmt_duration(t0.elapsed())
        ),
    );
    Ok(())
}
