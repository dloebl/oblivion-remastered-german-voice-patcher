use std::collections::HashMap;
use std::path::Path;

use crate::config;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginalEntry {
    pub renamed_path: String,
    pub archive_path: String,
    pub custom_path: String,
    pub is_custom: bool,
    pub convert_name: String,
}

#[derive(Debug, Clone)]
pub struct Engine {
    pub language: String,
    pub folder_map: HashMap<String, String>,
    pub race_alternatives: HashMap<String, String>,
    pub replacements: HashMap<String, String>,
    pub replacements_optional: HashMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ValidationStats {
    pub original_entries: usize,
    pub convert_audios: usize,
    pub expected_audios: usize,
    pub matches_expected: bool,
    pub remaster_checked: usize,
    pub remaster_matched: usize,
    pub remaster_missing: usize,
}

impl Engine {
    pub fn load(custom_dir: &Path, language: &str) -> Result<Self, String> {
        let language = config::normalize_language(language);
        let lang_dir = custom_dir.join(&language);

        let folders_raw = config::parse_kv_file(&lang_dir.join("folders.txt"))
            .map_err(|e| format!("read folders.txt: {e}"))?;
        let races_raw = config::parse_kv_file(&lang_dir.join("raceAlternatives.txt"))
            .map_err(|e| format!("read raceAlternatives.txt: {e}"))?;
        let repl_raw = config::parse_kv_file(&lang_dir.join("replacements.txt"))
            .map_err(|e| format!("read replacements.txt: {e}"))?;
        let repl_opt_raw =
            config::parse_kv_file(&lang_dir.join("replacements-optional.txt")).unwrap_or_default();

        let folder_map = folders_raw
            .into_iter()
            .map(|(k, v)| (k.to_lowercase(), v.to_lowercase()))
            .collect();
        let race_alternatives = races_raw
            .into_iter()
            .map(|(k, v)| (k.to_lowercase(), v.to_lowercase()))
            .collect();
        let replacements = repl_raw
            .into_iter()
            .map(|(k, v)| (normalize_path(&k), normalize_path(&v)))
            .collect();
        let replacements_optional = repl_opt_raw
            .into_iter()
            .map(|(k, v)| (normalize_path(&k), normalize_path(&v)))
            .collect();

        Ok(Self {
            language: language.to_string(),
            folder_map,
            race_alternatives,
            replacements,
            replacements_optional,
        })
    }

    /// Virtually renames the localized race folder segment in
    /// `sound/voice/<dlc>/<race>/...` using `folder_map`.
    pub fn apply_folder_rename(&self, norm_path: &str) -> String {
        let mut parts: Vec<&str> = norm_path.split('/').collect();
        if parts.len() < 5 || parts[0] != "sound" || parts[1] != "voice" {
            return norm_path.to_string();
        }
        if let Some(en_race) = self.folder_map.get(parts[3]) {
            parts[3] = en_race.as_str();
            return parts.join("/");
        }
        norm_path.to_string()
    }

    /// Constructs an in-memory map from normalized renamed voice path to `OriginalEntry`.
    pub fn build_original_index<F>(
        &self,
        raw_archive_paths: &[String],
        has_optional_dlc: bool,
        mut custom_exists: Option<F>,
    ) -> HashMap<String, OriginalEntry>
    where
        F: FnMut(&str) -> bool,
    {
        let mut index = HashMap::with_capacity(raw_archive_paths.len());

        // Step 1: virtual folder rename for all sound/voice/**/*.mp3 entries.
        // In self-sourced English mode, the Remaster BSAs contain both canonical 2006 race
        // folders (e.g. `high_elf`, `argonian`, `imperial`, `nord`) and split Remaster copies
        // (`dark_elf`, `wood_elf`, `khajiit`, `breton`, `orc`) plus `altvoice`/`beggar`
        // subfolders. Index canonical 2006 races first and only fall back to split-race
        // entries when no canonical entry exists (e.g. DLCVileLair breton/m).
        if self.language == "original" {
            let mut deferred_split: Vec<(String, String, String)> = Vec::new();
            for raw in raw_archive_paths {
                let norm = normalize_path(raw);
                if !is_voice_mp3(&norm) {
                    continue;
                }
                let renamed = self.apply_folder_rename(&norm);
                let parts: Vec<&str> = renamed.split('/').collect();
                if parts.len() != 6 {
                    // Skip 7-segment altvoice/beggar subfolders (fanned out via expand_targets).
                    continue;
                }
                let race = parts[3];
                let canonical = self
                    .race_alternatives
                    .get(&race.replace('_', " "))
                    .map(String::as_str);
                if let Some(canon) = canonical {
                    if canon != race {
                        let canon_path = format!(
                            "sound/voice/{}/{}/{}/{}",
                            parts[2], canon, parts[4], parts[5]
                        );
                        deferred_split.push((renamed, canon_path, raw.clone()));
                        continue;
                    }
                }
                let conv = convert_name_from_renamed_path(&renamed).unwrap_or_default();
                index.insert(
                    renamed.clone(),
                    OriginalEntry {
                        renamed_path: renamed,
                        archive_path: raw.clone(),
                        custom_path: String::new(),
                        is_custom: false,
                        convert_name: conv,
                    },
                );
            }
            for (renamed, canon_path, raw) in deferred_split {
                if !index.contains_key(&canon_path) {
                    let conv = convert_name_from_renamed_path(&renamed).unwrap_or_default();
                    index.insert(
                        renamed.clone(),
                        OriginalEntry {
                            renamed_path: renamed,
                            archive_path: raw,
                            custom_path: String::new(),
                            is_custom: false,
                            convert_name: conv,
                        },
                    );
                }
            }
        } else {
            for raw in raw_archive_paths {
                let norm = normalize_path(raw);
                if !is_voice_mp3(&norm) {
                    continue;
                }
                let renamed = self.apply_folder_rename(&norm);
                let conv = convert_name_from_renamed_path(&renamed).unwrap_or_default();
                index.insert(
                    renamed.clone(),
                    OriginalEntry {
                        renamed_path: renamed,
                        archive_path: raw.clone(),
                        custom_path: String::new(),
                        is_custom: false,
                        convert_name: conv,
                    },
                );
            }
        }

        // Step 2: apply replacements.txt (and replacements-optional.txt if DLC present).
        let mut apply_table = |table: &HashMap<String, String>| {
            for (target, replacement) in table {
                let is_cust = custom_exists
                    .as_mut()
                    .map(|f| f(replacement))
                    .unwrap_or(false);
                if is_cust {
                    let conv = convert_name_from_renamed_path(target).unwrap_or_default();
                    index.insert(
                        target.clone(),
                        OriginalEntry {
                            renamed_path: target.clone(),
                            archive_path: String::new(),
                            custom_path: replacement.clone(),
                            is_custom: true,
                            convert_name: conv,
                        },
                    );
                    continue;
                }
                if let Some(src_entry) = index.get(replacement).cloned() {
                    let conv = convert_name_from_renamed_path(target).unwrap_or_default();
                    index.insert(
                        target.clone(),
                        OriginalEntry {
                            renamed_path: target.clone(),
                            archive_path: src_entry.archive_path,
                            custom_path: src_entry.custom_path,
                            is_custom: src_entry.is_custom,
                            convert_name: conv,
                        },
                    );
                }
            }
        };

        apply_table(&self.replacements);
        if has_optional_dlc {
            apply_table(&self.replacements_optional);
        }

        index
    }

    /// Resolves a Remaster BSA voice path to the corresponding German `OriginalEntry`.
    pub fn match_remaster_voice<'a>(
        &self,
        raw_remaster_path: &str,
        orig_index: &'a HashMap<String, OriginalEntry>,
    ) -> Option<&'a OriginalEntry> {
        let norm = normalize_path(raw_remaster_path);
        if !is_voice_mp3(&norm) {
            return None;
        }
        let parts: Vec<&str> = norm.split('/').collect();
        let (dlc, race, variant, file_name) = match parts.len() {
            6 => (parts[2], parts[3], parts[4], parts[5]),
            7 => {
                if parts[5] != "altvoice" && parts[5] != "beggar" {
                    return None;
                }
                (parts[2], parts[3], parts[4], parts[6])
            }
            _ => return None,
        };

        let file_alt = file_name
            .replace("_altvoice_", "_")
            .replace("_beggar_", "_");

        let orig_race = self
            .race_alternatives
            .get(race)
            .map(String::as_str)
            .unwrap_or(race);

        let lookup = format!("sound/voice/{dlc}/{orig_race}/{variant}/{file_alt}");
        orig_index.get(&lookup)
    }
}

/// Converts backslashes to forward slashes, strips leading "./" and "/",
/// cleans path segments (matching Go's `path.Clean`), and lowercases.
pub fn normalize_path(p: &str) -> String {
    let mut s = p.replace('\\', "/");
    if let Some(stripped) = s.strip_prefix("./") {
        s = stripped.to_string();
    }
    if let Some(stripped) = s.strip_prefix('/') {
        s = stripped.to_string();
    }
    let cleaned = clean_posix_path(&s);
    if cleaned == "." {
        return String::new();
    }
    cleaned.to_lowercase()
}

fn clean_posix_path(p: &str) -> String {
    if p.is_empty() {
        return ".".to_string();
    }
    let rooted = p.starts_with('/');
    let mut stack: Vec<&str> = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if let Some(&last) = stack.last() {
                    if last != ".." {
                        stack.pop();
                    } else if !rooted {
                        stack.push("..");
                    }
                } else if !rooted {
                    stack.push("..");
                }
            }
            _ => stack.push(seg),
        }
    }
    if stack.is_empty() {
        if rooted { "/".to_string() } else { ".".to_string() }
    } else if rooted {
        format!("/{}", stack.join("/"))
    } else {
        stack.join("/")
    }
}

pub fn is_voice_mp3(norm_path: &str) -> bool {
    norm_path.starts_with("sound/voice/") && norm_path.ends_with(".mp3")
}

pub fn convert_name_from_renamed_path(renamed_path: &str) -> Option<String> {
    let parts: Vec<&str> = renamed_path.split('/').collect();
    if parts.len() != 6 || parts[0] != "sound" || parts[1] != "voice" {
        return None;
    }
    Some(format!("{}_{}_{}", parts[3], parts[4], parts[5]))
}

pub fn validate_counts(
    orig_index: &HashMap<String, OriginalEntry>,
    expected_audios: usize,
) -> ValidationStats {
    let conv = orig_index
        .values()
        .filter(|e| !e.convert_name.is_empty())
        .count();
    ValidationStats {
        original_entries: orig_index.len(),
        convert_audios: conv,
        expected_audios,
        matches_expected: conv == expected_audios,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::path::PathBuf;

    #[test]
    fn test_load_german_mappings() {
        let custom_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("custom");
        let eng = Engine::load(&custom_dir, "german").unwrap();
        assert_eq!(eng.folder_map.get("hochelf").map(String::as_str), Some("high_elf"));
        assert_eq!(
            eng.folder_map.get("dunkler verführer").map(String::as_str),
            Some("dark_seducer")
        );
        assert_eq!(
            eng.race_alternatives.get("khajiit").map(String::as_str),
            Some("argonian")
        );
        assert_eq!(
            eng.race_alternatives.get("dark elf").map(String::as_str),
            Some("high_elf")
        );
        assert_eq!(eng.race_alternatives.get("orc").map(String::as_str), Some("nord"));
        assert!(!eng.replacements.is_empty());
        assert!(!eng.replacements_optional.is_empty());
    }

    #[test]
    fn test_load_french_mappings() {
        let custom_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("custom");
        let eng = Engine::load(&custom_dir, "french").unwrap();
        assert_eq!(eng.folder_map.get("haut elfe").map(String::as_str), Some("high_elf"));
        assert_eq!(
            eng.folder_map.get("vil séducteur").map(String::as_str),
            Some("dark_seducer")
        );
        assert_eq!(
            eng.race_alternatives.get("khajiit").map(String::as_str),
            Some("argonian")
        );
        assert_eq!(
            eng.race_alternatives.get("dark elf").map(String::as_str),
            Some("high_elf")
        );
        assert_eq!(eng.race_alternatives.get("orc").map(String::as_str), Some("nord"));
        assert!(eng.replacements.len() >= 1000);
    }

    #[test]
    fn test_load_original_mappings_and_dedup() {
        let custom_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("custom");
        let eng = Engine::load(&custom_dir, "original").unwrap();
        assert_eq!(eng.language, "original");
        assert_eq!(eng.folder_map.get("high elf").map(String::as_str), Some("high_elf"));
        assert_eq!(eng.race_alternatives.get("khajiit").map(String::as_str), Some("argonian"));

        // `english` alias resolves to `original`.
        let eng_alias = Engine::load(&custom_dir, "english").unwrap();
        assert_eq!(eng_alias.language, "original");

        let raw_remaster = vec![
            r"Sound\Voice\Oblivion.esm\High Elf\M\hello_0001_1.mp3".to_string(),
            r"Sound\Voice\Oblivion.esm\Dark Elf\M\hello_0001_1.mp3".to_string(),
            r"Sound\Voice\Oblivion.esm\Dark Elf\M\altvoice\hello_0001_1.mp3".to_string(),
            r"Sound\Voice\DLCVileLair.esp\Breton\M\vile_0001_1.mp3".to_string(),
        ];
        let idx = eng.build_original_index::<fn(&str) -> bool>(&raw_remaster, true, None);
        // Canonical high_elf is kept; duplicate dark_elf and altvoice subfolder are skipped.
        assert!(idx.contains_key("sound/voice/oblivion.esm/high_elf/m/hello_0001_1.mp3"));
        assert!(!idx.contains_key("sound/voice/oblivion.esm/dark_elf/m/hello_0001_1.mp3"));
        assert!(!idx.contains_key("sound/voice/oblivion.esm/dark_elf/m/altvoice/hello_0001_1.mp3"));
        // Split-race entry without a canonical counterpart (DLCVileLair breton/m) is preserved.
        assert!(idx.contains_key("sound/voice/dlcvilelair.esp/breton/m/vile_0001_1.mp3"));
    }

    #[test]
    fn test_virtual_rename_replace_and_match() {
        let eng = Engine {
            language: "german".to_string(),
            folder_map: HashMap::from([
                ("hochelf".to_string(), "high_elf".to_string()),
                ("argonier".to_string(), "argonian".to_string()),
            ]),
            race_alternatives: HashMap::from([
                ("dark elf".to_string(), "high_elf".to_string()),
                ("khajiit".to_string(), "argonian".to_string()),
            ]),
            replacements: HashMap::from([
                (
                    "sound/voice/oblivion.esm/high_elf/m/target_1.mp3".to_string(),
                    "sound/voice/oblivion.esm/high_elf/m/source_1.mp3".to_string(),
                ),
                (
                    "sound/voice/oblivion.esm/high_elf/f/custom_1.mp3".to_string(),
                    "custom/override/custom_1.mp3".to_string(),
                ),
            ]),
            replacements_optional: HashMap::from([(
                "sound/voice/dlchorsearmor.esp/nord/f/dlc_1.mp3".to_string(),
                "sound/voice/dlchorsearmor.esp/nord/f/dlc_src_1.mp3".to_string(),
            )]),
        };

        let raw_orig: Vec<String> = [
            r"Sound\Voice\Oblivion.esm\Hochelf\M\source_1.mp3",
            r"Sound\Voice\Oblivion.esm\Argonier\M\line_0001_1.mp3",
            r"Sound\Voice\DLCHorseArmor.esp\Nord\F\dlc_src_1.mp3",
            r"Sound\Voice\Oblivion.esm\Hochelf\M\ignored.lip",
            r"Meshes\armor\iron.nif",
            r"Textures\sky\cloud.dds",
            r"Sound\FX\hit.wav",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let custom_files: HashSet<&str> = HashSet::from(["custom/override/custom_1.mp3"]);
        let idx = eng.build_original_index(
            &raw_orig,
            true,
            Some(|rel: &str| custom_files.contains(rel)),
        );

        for k in [
            "sound/voice/oblivion.esm/high_elf/m/ignored.lip",
            "meshes/armor/iron.nif",
            "textures/sky/cloud.dds",
            "sound/fx/hit.wav",
        ] {
            assert!(!idx.contains_key(k), "unexpected entry: {k}");
        }

        let arg = idx
            .get("sound/voice/oblivion.esm/argonian/m/line_0001_1.mp3")
            .unwrap();
        assert_eq!(arg.convert_name, "argonian_m_line_0001_1.mp3");

        let rep = idx
            .get("sound/voice/oblivion.esm/high_elf/m/target_1.mp3")
            .unwrap();
        assert_eq!(rep.archive_path, r"Sound\Voice\Oblivion.esm\Hochelf\M\source_1.mp3");

        let cust = idx
            .get("sound/voice/oblivion.esm/high_elf/f/custom_1.mp3")
            .unwrap();
        assert!(cust.is_custom);

        assert!(idx.contains_key("sound/voice/dlchorsearmor.esp/nord/f/dlc_1.mp3"));

        let idx_no_dlc = eng.build_original_index(&raw_orig, false, None::<fn(&str) -> bool>);
        assert!(!idx_no_dlc.contains_key("sound/voice/dlchorsearmor.esp/nord/f/dlc_1.mp3"));

        let m1 = eng
            .match_remaster_voice(
                "sound/voice/oblivion.esm/dark elf/m/altvoice/target_altvoice_1.mp3",
                &idx,
            )
            .unwrap();
        assert_eq!(m1.renamed_path, "sound/voice/oblivion.esm/high_elf/m/target_1.mp3");

        let m2 = eng
            .match_remaster_voice(
                "sound/voice/oblivion.esm/khajiit/m/beggar/line_beggar_0001_1.mp3",
                &idx,
            )
            .unwrap();
        assert_eq!(m2.convert_name, "argonian_m_line_0001_1.mp3");

        let stats = validate_counts(&idx, 6);
        assert!(stats.matches_expected);
        assert_eq!(stats.convert_audios, 6);
    }
}
