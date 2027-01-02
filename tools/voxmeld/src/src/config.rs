use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

pub const DEFAULT_LANGUAGE: &str = "german";
pub const DEFAULT_OPUS_BITRATE: &str = "64k";
pub const DEFAULT_OPUS_GAIN_DB: &str = "-4.6";
pub const ENGLISH_DLC_SIZE_BYTES: u64 = 4_018_605;

/// Normalizes a user-supplied language identifier (e.g. `english`, `en`, `classic` -> `original`).
pub fn normalize_language(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "english" | "en" | "classic" | "original" => "original".to_string(),
        other => other.to_string(),
    }
}

pub const BASE_BSA_NAMES: &[&str] = &[
    "Oblivion - Voices1.bsa",
    "Oblivion - Voices2.bsa",
    "DLCShiveringIsles - Voices.bsa",
    "Knights.bsa",
];

pub const OPTIONAL_DLC_BSA_NAMES: &[&str] = &[
    "DLCHorseArmor.bsa",
    "DLCOrrery.bsa",
    "DLCThievesDen.bsa",
    "DLCVilelair.bsa",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Amounts {
    pub expected_size_base: u64,
    pub expected_size_dlc: u64,
    pub expected_amount_audios: usize,
    pub expected_amount_audios_with_dlc: usize,
    pub expected_amount_bnks: usize,
    pub expected_amount_bnks_with_dlc: usize,
    pub default_opus_gain_db: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub repo_root: PathBuf,
    pub language: String,
    pub version: String,
    pub dir_obre: PathBuf,
    pub dir_original: PathBuf,
    pub dir_backup: PathBuf,
    pub remove_temp_files: bool,
    pub ignore_mismatch: bool,
    pub generate_lipsync: bool,
    pub opus_bitrate: String,
    pub opus_gain_db: String,
    pub amounts: Amounts,
}

#[derive(Debug, Clone, Default)]
pub struct OriginalBsaResult {
    pub base: Vec<PathBuf>,
    pub optional_dlc: Vec<PathBuf>,
    pub has_optional_dlc: bool,
    pub warnings: Vec<String>,
}

/// Reads KEY=VALUE pairs from `r`.
/// Blank lines and lines starting with ';', '#', or '::' are ignored.
/// Duplicate keys are overwritten by later entries (matching Create-Mod.bat).
pub fn parse_kv<R: Read>(r: R) -> io::Result<HashMap<String, String>> {
    let mut out = HashMap::new();
    let reader = BufReader::new(r);
    for line in reader.lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with(';')
            || trimmed.starts_with('#')
            || trimmed.starts_with("::")
        {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            let val = v.trim();
            if !key.is_empty() {
                out.insert(key.to_string(), val.to_string());
            }
        }
    }
    Ok(out)
}

/// Opens `path` and parses KEY=VALUE pairs using `parse_kv`.
pub fn parse_kv_file(path: &Path) -> io::Result<HashMap<String, String>> {
    let f = fs::File::open(path)?;
    parse_kv(f)
}

impl Config {
    /// Loads `config/settings.txt`, `config/version.txt`, and `custom/<language>/amounts.txt`
    /// relative to `repo_root`.
    pub fn load(repo_root: &Path) -> Result<Self, String> {
        Self::load_for_language(repo_root, None)
    }

    /// Loads config relative to `repo_root`, optionally overriding `LANGUAGE` before
    /// reading `custom/<language>/amounts.txt`.
    pub fn load_for_language(repo_root: &Path, language_override: Option<&str>) -> Result<Self, String> {
        if repo_root.as_os_str().is_empty() {
            return Err("repo root must not be empty".to_string());
        }

        let settings_path = repo_root.join("config").join("settings.txt");
        let settings = parse_kv_file(&settings_path)
            .map_err(|e| format!("read settings.txt: {e}"))?;

        let version_path = repo_root.join("config").join("version.txt");
        let version = fs::read_to_string(&version_path)
            .map_err(|e| format!("read version.txt: {e}"))?
            .trim()
            .to_string();

        let language = language_override
            .filter(|s| !s.is_empty())
            .map(normalize_language)
            .or_else(|| {
                settings
                    .get("LANGUAGE")
                    .filter(|s| !s.is_empty())
                    .map(|s| normalize_language(s))
            })
            .unwrap_or_else(|| DEFAULT_LANGUAGE.to_string());

        let opus_bitrate = settings
            .get("OPUS_BITRATE")
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| DEFAULT_OPUS_BITRATE.to_string());

        let amounts_path = repo_root.join("custom").join(&language).join("amounts.txt");
        let raw_amounts = parse_kv_file(&amounts_path)
            .map_err(|e| format!("read amounts.txt: {e}"))?;
        let amounts = parse_amounts(&raw_amounts)
            .map_err(|e| format!("parse amounts.txt: {e}"))?;

        let opus_gain_db = settings
            .get("OPUS_GAIN_DB")
            .filter(|s| !s.is_empty())
            .cloned()
            .or_else(|| amounts.default_opus_gain_db.clone())
            .unwrap_or_else(|| DEFAULT_OPUS_GAIN_DB.to_string());

        Ok(Self {
            repo_root: repo_root.to_path_buf(),
            language,
            version,
            dir_obre: PathBuf::from(settings.get("DIRECTORY_OBRE").map(String::as_str).unwrap_or("")),
            dir_original: PathBuf::from(settings.get("DIRECTORY_ORIGINAL").map(String::as_str).unwrap_or("")),
            dir_backup: PathBuf::from(settings.get("DIRECTORY_BACKUP").map(String::as_str).unwrap_or("")),
            remove_temp_files: settings
                .get("REMOVE_TEMP_FILES")
                .map(|v| v.eq_ignore_ascii_case("true"))
                .unwrap_or(false),
            ignore_mismatch: settings
                .get("IGNORE_MISMATCH")
                .map(|v| v.eq_ignore_ascii_case("true"))
                .unwrap_or(false),
            generate_lipsync: settings
                .get("GENERATE_LIPSYNC")
                .or_else(|| settings.get("GENERATE_FACIAL"))
                .map(|v| !v.eq_ignore_ascii_case("false") && v != "0")
                .unwrap_or(true),
            opus_bitrate,
            opus_gain_db,
            amounts,
        })
    }

    /// Loads config with CLI overrides, allowing execution even when `config/settings.txt`
    /// does not exist if `-obre` or `-orig` was supplied.
    #[allow(clippy::too_many_arguments)]
    pub fn load_with_overrides(
        repo_root: &Path,
        language: &str,
        obre: &str,
        orig: &str,
        backup: &str,
        bitrate: &str,
        gain: &str,
        ignore_mismatch: bool,
    ) -> Result<Self, String> {
        let lang_override = if language.is_empty() {
            None
        } else {
            Some(language)
        };
        let mut cfg = match Self::load_for_language(repo_root, lang_override) {
            Ok(c) => c,
            Err(err) => {
                if obre.is_empty() && orig.is_empty() {
                    return Err(err);
                }
                let effective_lang = lang_override
                    .map(normalize_language)
                    .unwrap_or_else(|| DEFAULT_LANGUAGE.to_string());
                let version = fs::read_to_string(repo_root.join("config").join("version.txt"))
                    .map_err(|e| format!("read version.txt: {e}"))?
                    .trim()
                    .to_string();
                let raw_amounts = parse_kv_file(
                    &repo_root.join("custom").join(&effective_lang).join("amounts.txt"),
                )
                .map_err(|e| format!("read amounts.txt: {e}"))?;
                let default_opus_gain_db = raw_amounts
                    .get("DEFAULT_OPUS_GAIN_DB")
                    .filter(|s| !s.is_empty())
                    .cloned();
                let amounts = Amounts {
                    expected_size_base: raw_amounts
                        .get("EXPECTED_SIZE_BASE")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                    expected_size_dlc: raw_amounts
                        .get("EXPECTED_SIZE_DLC")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                    expected_amount_audios: raw_amounts
                        .get("EXPECTED_AMOUNT_AUDIOS")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                    expected_amount_audios_with_dlc: raw_amounts
                        .get("EXPECTED_AMOUNT_AUDIOS_WITH_DLC")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                    expected_amount_bnks: raw_amounts
                        .get("EXPECTED_AMOUNT_BNKS")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                    expected_amount_bnks_with_dlc: raw_amounts
                        .get("EXPECTED_AMOUNT_BNKS_WITH_DLC")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                    default_opus_gain_db: default_opus_gain_db.clone(),
                };
                Self {
                    repo_root: repo_root.to_path_buf(),
                    language: effective_lang,
                    version,
                    dir_obre: PathBuf::new(),
                    dir_original: PathBuf::new(),
                    dir_backup: PathBuf::new(),
                    remove_temp_files: false,
                    ignore_mismatch: false,
                    generate_lipsync: true,
                    opus_bitrate: DEFAULT_OPUS_BITRATE.to_string(),
                    opus_gain_db: default_opus_gain_db
                        .unwrap_or_else(|| DEFAULT_OPUS_GAIN_DB.to_string()),
                    amounts,
                }
            }
        };

        if !obre.is_empty() {
            cfg.dir_obre = PathBuf::from(obre);
        }
        if !orig.is_empty() {
            cfg.dir_original = PathBuf::from(orig);
        }
        if !backup.is_empty() {
            cfg.dir_backup = PathBuf::from(backup);
        }
        if !bitrate.is_empty() {
            cfg.opus_bitrate = bitrate.to_string();
        }
        if !gain.is_empty() {
            cfg.opus_gain_db = gain.to_string();
        }
        if ignore_mismatch {
            cfg.ignore_mismatch = true;
        }
        Ok(cfg)
    }

    pub fn custom_dir(&self) -> PathBuf {
        self.repo_root.join("custom")
    }

    /// Returns true when the language sources its 2006 voice `.mp3`/`.lip` files
    /// directly from the Oblivion Remastered BSAs (no separate OG Oblivion install needed).
    pub fn uses_remaster_as_source(&self) -> bool {
        self.language == "original"
    }

    pub fn voices_pak_name(&self) -> String {
        format!(
            "{}-voices-oblivion-remastered-voxmeld_{}_P.pak",
            self.language, self.version
        )
    }

    pub fn expected_audios(&self, has_optional_dlc: bool) -> usize {
        if has_optional_dlc {
            self.amounts.expected_amount_audios_with_dlc
        } else {
            self.amounts.expected_amount_audios
        }
    }

    pub fn expected_bnks(&self, has_optional_dlc: bool) -> usize {
        if has_optional_dlc {
            self.amounts.expected_amount_bnks_with_dlc
        } else {
            self.amounts.expected_amount_bnks
        }
    }

    /// Locates the Oblivion Remastered `.pak` file (Steam or Xbox Gamepass).
    pub fn find_obre_pak(&self) -> Result<PathBuf, String> {
        let paks_dir = self.dir_obre.join("Paks");
        for name in ["OblivionRemastered-Windows.pak", "OblivionRemastered-WinGDK.pak"] {
            let candidate = paks_dir.join(name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
        Err(format!(
            "could not find Oblivion Remastered .pak in {}",
            paks_dir.display()
        ))
    }

    /// Locates the Oblivion Remastered IoStore `.utoc`/`.ucas` pair (Steam or Xbox Gamepass).
    pub fn find_obre_iostore(&self) -> Result<(PathBuf, PathBuf), String> {
        let paks_dir = self.dir_obre.join("Paks");
        for stem in ["OblivionRemastered-Windows", "OblivionRemastered-WinGDK"] {
            let utoc = paks_dir.join(format!("{stem}.utoc"));
            let ucas = paks_dir.join(format!("{stem}.ucas"));
            if utoc.is_file() && ucas.is_file() {
                return Ok((utoc, ucas));
            }
        }
        Err(format!(
            "vanilla IoStore (.utoc/.ucas) not found in {}",
            paks_dir.display()
        ))
    }

    /// Validates original Oblivion base BSAs and detects optional DLCs.
    /// In self-sourced mode (`english`), reads directly from the Remaster BSAs
    /// (preferring `dir_backup` when present) so no OG Oblivion install is required.
    pub fn resolve_original_bsas(&self) -> Result<OriginalBsaResult, String> {
        if self.uses_remaster_as_source() {
            let (remaster_paths, _using_backup) = self.resolve_remaster_bsas()?;
            let mut res = OriginalBsaResult::default();
            for p in remaster_paths {
                let name = p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default();
                if name.eq_ignore_ascii_case(BASE_BSA_NAMES[0]) {
                    if let Ok(meta) = fs::metadata(&p) {
                        // Guard against reading compact dummy BSAs from a prior DE/FR install.
                        if meta.len() < 50_000_000 && !self.ignore_mismatch {
                            return Err(format!(
                                "Remaster {} appears to be a dummy BSA ({} bytes); restore original BSAs or set -backup to your unpatched BSA backup folder",
                                p.display(),
                                meta.len()
                            ));
                        }
                    }
                }
                if BASE_BSA_NAMES
                    .iter()
                    .any(|b| b.eq_ignore_ascii_case(name))
                {
                    res.base.push(p);
                } else {
                    res.optional_dlc.push(p);
                }
            }
            res.has_optional_dlc = !res.optional_dlc.is_empty();
            return Ok(res);
        }

        let mut res = OriginalBsaResult::default();

        let voices1 = self.dir_original.join(BASE_BSA_NAMES[0]);
        let meta = fs::metadata(&voices1)
            .map_err(|e| format!("could not find original BSA {}: {e}", voices1.display()))?;
        if meta.len() != self.amounts.expected_size_base {
            let msg = format!(
                "original {} size mismatch: got {}, expected {} bytes",
                BASE_BSA_NAMES[0],
                meta.len(),
                self.amounts.expected_size_base
            );
            if !self.ignore_mismatch {
                return Err(msg);
            }
            res.warnings.push(msg);
        }

        for name in BASE_BSA_NAMES {
            let p = self.dir_original.join(name);
            if fs::metadata(&p).is_err() {
                return Err(format!("missing original base BSA {}", p.display()));
            }
            res.base.push(p);
        }

        let dlc1 = self.dir_original.join(OPTIONAL_DLC_BSA_NAMES[0]);
        if let Ok(dlc_meta) = fs::metadata(&dlc1) {
            if dlc_meta.is_file() {
                let sz = dlc_meta.len();
                if sz == self.amounts.expected_size_dlc {
                    res.has_optional_dlc = true;
                    for name in OPTIONAL_DLC_BSA_NAMES {
                        let p = self.dir_original.join(name);
                        if fs::metadata(&p).is_ok() {
                            res.optional_dlc.push(p);
                        }
                    }
                } else if sz == ENGLISH_DLC_SIZE_BYTES {
                    res.warnings.push(
                        "optional DLC found but appears to be English (GOTY Deluxe); ignoring optional DLC"
                            .to_string(),
                    );
                } else {
                    res.warnings.push(format!(
                        "optional DLC {} size {} != expected {}; treating as missing",
                        OPTIONAL_DLC_BSA_NAMES[0], sz, self.amounts.expected_size_dlc
                    ));
                }
            }
        }

        Ok(res)
    }

    /// Locates the Oblivion Remastered BSAs, preferring `dir_backup` when present.
    pub fn resolve_remaster_bsas(&self) -> Result<(Vec<PathBuf>, bool), String> {
        let mut data_dir: Option<PathBuf> = None;
        let mut using_backup = false;

        if !self.dir_backup.as_os_str().is_empty()
            && self.dir_backup.join(BASE_BSA_NAMES[0]).exists()
        {
            data_dir = Some(self.dir_backup.clone());
            using_backup = true;
        }
        if data_dir.is_none() {
            let candidate = self.dir_obre.join("Dev").join("ObvData").join("Data");
            if !candidate.join(BASE_BSA_NAMES[0]).exists() {
                return Err(format!(
                    "could not find Remaster .bsa files in backup or {}",
                    candidate.display()
                ));
            }
            data_dir = Some(candidate);
        }

        let data_dir = data_dir.unwrap();
        let mut paths = Vec::new();
        for name in BASE_BSA_NAMES.iter().chain(OPTIONAL_DLC_BSA_NAMES.iter()) {
            let p = data_dir.join(name);
            if p.is_file() {
                paths.push(p);
            }
        }
        Ok((paths, using_backup))
    }
}

fn parse_amounts(kv: &HashMap<String, String>) -> Result<Amounts, String> {
    Ok(Amounts {
        expected_size_base: parse_u64_field(kv, "EXPECTED_SIZE_BASE")?,
        expected_size_dlc: parse_u64_field(kv, "EXPECTED_SIZE_DLC")?,
        expected_amount_audios: parse_usize_field(kv, "EXPECTED_AMOUNT_AUDIOS")?,
        expected_amount_audios_with_dlc: parse_usize_field(kv, "EXPECTED_AMOUNT_AUDIOS_WITH_DLC")?,
        expected_amount_bnks: parse_usize_field(kv, "EXPECTED_AMOUNT_BNKS")?,
        expected_amount_bnks_with_dlc: parse_usize_field(kv, "EXPECTED_AMOUNT_BNKS_WITH_DLC")?,
        default_opus_gain_db: kv
            .get("DEFAULT_OPUS_GAIN_DB")
            .filter(|s| !s.is_empty())
            .cloned(),
    })
}

fn parse_u64_field(kv: &HashMap<String, String>, key: &str) -> Result<u64, String> {
    let raw = kv
        .get(key)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("missing required key {key}"))?;
    raw.parse::<u64>()
        .map_err(|e| format!("invalid integer for {key}={raw:?}: {e}"))
}

fn parse_usize_field(kv: &HashMap<String, String>, key: &str) -> Result<usize, String> {
    let v = parse_u64_field(kv, key)?;
    Ok(v as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn write_bytes(path: &Path, data: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    #[test]
    fn test_parse_kv() {
        let input = "\n; semicolon comment\n:: batch comment\n# hash comment\n\nKEY_A=value1\n  KEY_B =  value with spaces  \nDUP=first\nDUP=second\nINVALID_LINE\n";
        let kv = parse_kv(Cursor::new(input)).unwrap();
        assert_eq!(kv.get("KEY_A").map(String::as_str), Some("value1"));
        assert_eq!(kv.get("KEY_B").map(String::as_str), Some("value with spaces"));
        assert_eq!(kv.get("DUP").map(String::as_str), Some("second"));
        assert!(!kv.contains_key("INVALID_LINE"));
    }

    #[test]
    fn test_load_from_repo_root() {
        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..");
        if !repo_root.join("config").join("settings.txt").exists() {
            return;
        }
        let cfg = Config::load_for_language(&repo_root, Some("german")).unwrap();
        assert_eq!(cfg.language, "german");
        assert!(!cfg.version.is_empty());
        assert_eq!(cfg.opus_bitrate, DEFAULT_OPUS_BITRATE);
        assert_eq!(cfg.opus_gain_db, DEFAULT_OPUS_GAIN_DB);
        assert_eq!(cfg.amounts.expected_amount_audios, 48073);
        assert_eq!(cfg.amounts.expected_amount_audios_with_dlc, 48125);

        let cfg_fr = Config::load_for_language(&repo_root, Some("french")).unwrap();
        assert_eq!(cfg_fr.language, "french");
        assert_eq!(cfg_fr.opus_gain_db, "-5.3");
        assert_eq!(cfg_fr.amounts.expected_size_base, 643_336_645);
        assert_eq!(cfg_fr.amounts.expected_amount_audios, 48778);
        assert_eq!(cfg_fr.amounts.expected_amount_bnks, 133812);
        assert!(cfg_fr.voices_pak_name().starts_with("french-voices-"));
        assert!(!cfg_fr.uses_remaster_as_source());

        let cfg_orig = Config::load_for_language(&repo_root, Some("original")).unwrap();
        assert_eq!(cfg_orig.language, "original");
        assert!(cfg_orig.uses_remaster_as_source());
        assert!(cfg_orig.voices_pak_name().starts_with("original-voices-"));

        // `english` acts as an alias for `original`.
        let cfg_en = Config::load_for_language(&repo_root, Some("english")).unwrap();
        assert_eq!(cfg_en.language, "original");
        assert!(cfg_en.uses_remaster_as_source());
        assert!(cfg_en.voices_pak_name().starts_with("original-voices-"));
    }

    #[test]
    fn test_find_obre_pak_and_bsas() {
        let tmp = crate::testutil::TempDir::new();
        let obre_dir = tmp.path().join("obre");
        let orig_dir = tmp.path().join("orig");
        let backup_dir = tmp.path().join("backup");

        let pak_path = obre_dir.join("Paks").join("OblivionRemastered-WinGDK.pak");
        write_bytes(&pak_path, b"pak");

        write_bytes(&orig_dir.join(BASE_BSA_NAMES[0]), &[0u8; 10]);
        for name in &BASE_BSA_NAMES[1..] {
            write_bytes(&orig_dir.join(name), b"x");
        }
        write_bytes(&orig_dir.join(OPTIONAL_DLC_BSA_NAMES[0]), &[0u8; 20]);
        write_bytes(&backup_dir.join(BASE_BSA_NAMES[0]), b"b");

        let mut cfg = Config {
            repo_root: tmp.path().to_path_buf(),
            language: DEFAULT_LANGUAGE.to_string(),
            version: "1.0".to_string(),
            dir_obre: obre_dir,
            dir_original: orig_dir,
            dir_backup: backup_dir,
            remove_temp_files: false,
            ignore_mismatch: false,
            generate_lipsync: true,
            opus_bitrate: DEFAULT_OPUS_BITRATE.to_string(),
            opus_gain_db: DEFAULT_OPUS_GAIN_DB.to_string(),
            amounts: Amounts {
                expected_size_base: 10,
                expected_size_dlc: 20,
                ..Default::default()
            },
        };

        assert_eq!(cfg.find_obre_pak().unwrap(), pak_path);

        let orig_res = cfg.resolve_original_bsas().unwrap();
        assert_eq!(orig_res.base.len(), BASE_BSA_NAMES.len());
        assert!(orig_res.has_optional_dlc);

        let (remaster_bsas, using_backup) = cfg.resolve_remaster_bsas().unwrap();
        assert!(using_backup);
        assert_eq!(remaster_bsas.len(), 1);

        cfg.amounts.expected_size_base = 999;
        assert!(cfg.resolve_original_bsas().is_err());

        cfg.ignore_mismatch = true;
        let orig_res = cfg.resolve_original_bsas().unwrap();
        assert!(!orig_res.warnings.is_empty());
    }
}
