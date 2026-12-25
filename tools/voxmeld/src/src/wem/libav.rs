#[cfg(voxmeld_libav)]
mod imp {
    use std::ffi::{c_char, c_int, CString};
    use std::path::{Path, PathBuf};

    use super::super::{build_wem, validate_wem, Encoder, OggStream};

    #[repr(C)]
    struct EncodeResult {
        pkt_data: *mut u8,
        pkt_data_len: usize,
        pkt_sizes: *mut u32,
        pkt_count: usize,
        pre_skip: u16,
        total_samples: u64,
        err: c_int,
    }

    unsafe extern "C" {
        fn voxmeld_libav_init(dll_dir: *const c_char) -> c_int;
        fn voxmeld_encode_bytes_libav(
            buf: *const u8,
            len: c_int,
            bitrate: i64,
            gain_lin: f32,
            complexity: c_int,
        ) -> EncodeResult;
        fn voxmeld_encode_file_libav(
            path: *const c_char,
            bitrate: i64,
            gain_lin: f32,
            complexity: c_int,
        ) -> EncodeResult;
        fn voxmeld_free_result(res: *mut EncodeResult);
    }

    pub struct LibavEncoder {
        pub bitrate: i64,
        pub gain_db: f64,
        pub complexity: i32,
        gain_lin: f32,
    }

    impl LibavEncoder {
        pub fn new(
            repo_root: &Path,
            bitrate_str: &str,
            gain_db_str: &str,
            complexity: i32,
        ) -> Result<Self, String> {
            let dll_dir = find_dll_dir(repo_root);
            let c_dir = dll_dir
                .as_ref()
                .and_then(|p| CString::new(p.to_string_lossy().as_bytes()).ok());
            let dir_ptr = c_dir.as_ref().map_or(std::ptr::null(), |s| s.as_ptr());
            let init_rc = unsafe { voxmeld_libav_init(dir_ptr) };
            if init_rc != 0 {
                return Err(format!(
                    "failed to load FFmpeg DLLs (code {init_rc}); ensure ffmpeg bin/ is in PATH"
                ));
            }

            let bitrate = parse_bitrate(bitrate_str)?;
            let mut gain = 0.0f64;
            let trimmed = gain_db_str.trim();
            if !trimmed.is_empty() && trimmed != "0" {
                gain = trimmed
                    .parse::<f64>()
                    .map_err(|e| format!("invalid OPUS_GAIN_DB {gain_db_str:?}: {e}"))?;
            }
            let gain_lin = if gain != 0.0 {
                10.0f64.powf(gain / 20.0) as f32
            } else {
                1.0f32
            };
            Ok(Self {
                bitrate,
                gain_db: gain,
                complexity,
                gain_lin,
            })
        }
    }

    impl Encoder for LibavEncoder {
        fn encode_bytes(&self, input: &[u8]) -> Result<Vec<u8>, String> {
            if input.is_empty() {
                return Err("empty audio input".to_string());
            }
            let mut res = unsafe {
                voxmeld_encode_bytes_libav(
                    input.as_ptr(),
                    input.len() as c_int,
                    self.bitrate,
                    self.gain_lin,
                    self.complexity as c_int,
                )
            };
            let out = result_to_wem(&res);
            unsafe { voxmeld_free_result(&mut res) };
            out
        }

        fn encode_file(&self, input_path: &Path) -> Result<Vec<u8>, String> {
            let cpath = CString::new(input_path.to_string_lossy().as_bytes())
                .map_err(|e| format!("invalid path: {e}"))?;
            let mut res = unsafe {
                voxmeld_encode_file_libav(
                    cpath.as_ptr(),
                    self.bitrate,
                    self.gain_lin,
                    self.complexity as c_int,
                )
            };
            let out = result_to_wem(&res);
            unsafe { voxmeld_free_result(&mut res) };
            out
        }
    }

    fn result_to_wem(res: &EncodeResult) -> Result<Vec<u8>, String> {
        if res.err != 0 {
            return Err(format!("libav encode failed (code {})", res.err));
        }
        if res.pkt_count == 0 {
            return Err("libav produced 0 Opus packets".to_string());
        }
        let raw_data = unsafe { std::slice::from_raw_parts(res.pkt_data, res.pkt_data_len) };
        let sizes = unsafe { std::slice::from_raw_parts(res.pkt_sizes, res.pkt_count) };

        let mut packets = Vec::with_capacity(res.pkt_count);
        let mut off = 0usize;
        for &sz in sizes {
            let n = sz as usize;
            packets.push(raw_data[off..off + n].to_vec());
            off += n;
        }

        let pre_skip = res.pre_skip;
        let st = OggStream {
            packets,
            pre_skip,
            final_granule: res.total_samples + u64::from(pre_skip),
        };
        let wem = build_wem(&st).map_err(|e| format!("build wem: {e}"))?;
        validate_wem(&wem).map_err(|e| format!("validate wem: {e}"))?;
        Ok(wem)
    }

    fn parse_bitrate(s: &str) -> Result<i64, String> {
        let s = s.trim().to_lowercase();
        if s.is_empty() {
            return Ok(96_000);
        }
        let (num_str, mult) = if let Some(stripped) = s.strip_suffix('k') {
            (stripped, 1000i64)
        } else {
            (s.as_str(), 1i64)
        };
        let v = num_str
            .parse::<i64>()
            .map_err(|_| format!("invalid bitrate {s:?}"))?;
        if v <= 0 {
            return Err(format!("invalid bitrate {s:?}"));
        }
        Ok(v * mult)
    }

    fn find_dll_dir(repo_root: &Path) -> Option<PathBuf> {
        let mut candidates = vec![
            repo_root
                .join("tools")
                .join("sound2wem")
                .join("ffmpeg-master-latest-win64-gpl-shared")
                .join("bin"),
            repo_root
                .join("sound2wem")
                .join("ffmpeg-master-latest-win64-gpl-shared")
                .join("bin"),
        ];
        if let Ok(exe) = std::env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                candidates.push(
                    exe_dir
                        .join("..")
                        .join("sound2wem")
                        .join("ffmpeg-master-latest-win64-gpl-shared")
                        .join("bin"),
                );
            }
        }
        candidates.into_iter().find(|p| p.join("avcodec-63.dll").is_file())
    }
}

#[cfg(not(voxmeld_libav))]
mod imp {
    use std::path::Path;

    use super::super::Encoder;

    pub struct LibavEncoder {
        pub complexity: i32,
    }

    impl LibavEncoder {
        pub fn new(
            _repo_root: &Path,
            _bitrate_str: &str,
            _gain_db_str: &str,
            _complexity: i32,
        ) -> Result<Self, String> {
            Err("in-process libav encoder requires Windows build with FFmpeg headers".to_string())
        }
    }

    impl Encoder for LibavEncoder {
        fn encode_bytes(&self, _input: &[u8]) -> Result<Vec<u8>, String> {
            Err("in-process libav encoder requires Windows build with FFmpeg headers".to_string())
        }

        fn encode_file(&self, _input_path: &Path) -> Result<Vec<u8>, String> {
            Err("in-process libav encoder requires Windows build with FFmpeg headers".to_string())
        }
    }
}

pub use imp::LibavEncoder;
