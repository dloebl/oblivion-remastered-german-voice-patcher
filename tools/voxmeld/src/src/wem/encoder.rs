use std::env;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{build_wem, parse_ogg_opus, validate_wem, SAMPLE_RATE};

pub trait Encoder: Send + Sync {
    fn encode_bytes(&self, input: &[u8]) -> Result<Vec<u8>, String>;
    fn encode_file(&self, input_path: &Path) -> Result<Vec<u8>, String>;
}

pub struct FFmpegEncoder {
    pub ffmpeg_path: PathBuf,
    pub bitrate: String,
    pub gain_db: f64,
}

impl FFmpegEncoder {
    pub fn new(ffmpeg_path: PathBuf, bitrate: &str, gain_db_str: &str) -> Result<Self, String> {
        if ffmpeg_path.as_os_str().is_empty() {
            return Err("ffmpeg path must not be empty".to_string());
        }
        let bitrate = if bitrate.is_empty() {
            "96k".to_string()
        } else {
            bitrate.to_string()
        };
        let mut gain = 0.0f64;
        let trimmed = gain_db_str.trim();
        if !trimmed.is_empty() && trimmed != "0" {
            gain = trimmed
                .parse::<f64>()
                .map_err(|e| format!("invalid OPUS_GAIN_DB {gain_db_str:?}: {e}"))?;
        }
        Ok(Self {
            ffmpeg_path,
            bitrate,
            gain_db: gain,
        })
    }

    fn build_args(&self, input_spec: &str) -> Vec<String> {
        let mut args = vec![
            "-hide_banner".to_string(),
            "-loglevel".to_string(),
            "error".to_string(),
            "-i".to_string(),
            input_spec.to_string(),
            "-vn".to_string(),
        ];
        if self.gain_db != 0.0 {
            args.push("-af".to_string());
            args.push(format!("volume={:.2}dB", self.gain_db));
        }
        args.extend([
            "-ac".to_string(),
            "1".to_string(),
            "-ar".to_string(),
            SAMPLE_RATE.to_string(),
            "-c:a".to_string(),
            "libopus".to_string(),
            "-b:a".to_string(),
            self.bitrate.clone(),
            "-vbr".to_string(),
            "on".to_string(),
            "-application".to_string(),
            "audio".to_string(),
            "-frame_duration".to_string(),
            "20".to_string(),
            "-f".to_string(),
            "opus".to_string(),
            "pipe:1".to_string(),
        ]);
        args
    }

    fn wrap_output(stdout: &[u8]) -> Result<Vec<u8>, String> {
        let st = parse_ogg_opus(stdout).map_err(|e| format!("parse ogg opus: {e}"))?;
        let wem = build_wem(&st).map_err(|e| format!("build wem: {e}"))?;
        validate_wem(&wem).map_err(|e| format!("validate wem: {e}"))?;
        Ok(wem)
    }
}

impl Encoder for FFmpegEncoder {
    fn encode_bytes(&self, input: &[u8]) -> Result<Vec<u8>, String> {
        let mut child = Command::new(&self.ffmpeg_path)
            .args(self.build_args("pipe:0"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("ffmpeg spawn: {e}"))?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(input)
                .map_err(|e| format!("ffmpeg stdin: {e}"))?;
        }
        let out = child
            .wait_with_output()
            .map_err(|e| format!("ffmpeg wait: {e}"))?;
        if !out.status.success() {
            let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return if msg.is_empty() {
                Err(format!("ffmpeg exited with {}", out.status))
            } else {
                Err(format!("ffmpeg exited with {} ({msg})", out.status))
            };
        }
        Self::wrap_output(&out.stdout)
    }

    fn encode_file(&self, input_path: &Path) -> Result<Vec<u8>, String> {
        let input_str = input_path.to_string_lossy();
        let out = Command::new(&self.ffmpeg_path)
            .args(self.build_args(&input_str))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("ffmpeg run: {e}"))?;
        if !out.status.success() {
            let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return if msg.is_empty() {
                Err(format!("ffmpeg exited with {}", out.status))
            } else {
                Err(format!("ffmpeg exited with {} ({msg})", out.status))
            };
        }
        Self::wrap_output(&out.stdout)
    }
}

/// Locates `ffmpeg.exe` (or `ffmpeg` on Unix) relative to `repo_root`, next to the executable, or in `PATH`.
pub fn find_ffmpeg(repo_root: &Path) -> Result<PathBuf, String> {
    let exe_name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let mut candidates = vec![
        repo_root
            .join("tools")
            .join("sound2wem")
            .join("ffmpeg-master-latest-win64-gpl-shared")
            .join("bin")
            .join(exe_name),
        repo_root
            .join("sound2wem")
            .join("ffmpeg-master-latest-win64-gpl-shared")
            .join("bin")
            .join(exe_name),
    ];
    if let Ok(exe) = env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            candidates.push(
                exe_dir
                    .join("..")
                    .join("sound2wem")
                    .join("ffmpeg-master-latest-win64-gpl-shared")
                    .join("bin")
                    .join(exe_name),
            );
        }
    }
    for c in candidates {
        if c.is_file() {
            return Ok(c);
        }
    }
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            let p = dir.join(exe_name);
            if p.is_file() {
                return Ok(p);
            }
        }
    }
    Err("ffmpeg.exe not found (checked tools/sound2wem/... and PATH)".to_string())
}
