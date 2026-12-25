use std::fs;
use std::path::Path;

use crate::audio;
use crate::audio::opus::CeltEncoder;
use crate::audio::resample::resample_and_gain;

use super::SAMPLE_RATE;

pub trait Encoder: Send + Sync {
    fn encode_bytes(&self, input: &[u8]) -> Result<Vec<u8>, String>;
    fn encode_file(&self, input_path: &Path) -> Result<Vec<u8>, String>;
}

/// 100% Pure Safe-Rust audio transcoder:
/// decodes MP3, Bink Audio (`BIKi`), or WAV in-tree, downmixes to mono,
/// resamples to 48 kHz with polyphase Kaiser-sinc + linear dB gain,
/// and encodes RFC 6716 CELT Opus wrapped in Wwise OPUS_WEM (`0x3041`).
pub struct NativeEncoder {
    pub bitrate_bps: u32,
    pub gain_db: f64,
    gain_linear: f32,
}

impl NativeEncoder {
    pub fn new(bitrate: &str, gain_db_str: &str) -> Result<Self, String> {
        let bitrate_bps = parse_bitrate(bitrate)?;
        let mut gain_db = 0.0f64;
        let trimmed = gain_db_str.trim();
        if !trimmed.is_empty() && trimmed != "0" {
            gain_db = trimmed
                .parse::<f64>()
                .map_err(|e| format!("invalid OPUS_GAIN_DB {gain_db_str:?}: {e}"))?;
        }
        let gain_linear = 10.0f64.powf(gain_db / 20.0) as f32;
        Ok(Self {
            bitrate_bps,
            gain_db,
            gain_linear,
        })
    }
}

fn parse_bitrate(s: &str) -> Result<u32, String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Ok(96_000);
    }
    let lower = trimmed.to_ascii_lowercase();
    let (num_str, mult) = if let Some(prefix) = lower.strip_suffix('k') {
        (prefix, 1_000u32)
    } else if let Some(prefix) = lower.strip_suffix('m') {
        (prefix, 1_000_000u32)
    } else {
        (lower.as_str(), 1u32)
    };
    let n = num_str
        .trim()
        .parse::<u32>()
        .map_err(|e| format!("invalid OPUS_BITRATE {s:?}: {e}"))?;
    let bps = n
        .checked_mul(mult)
        .filter(|&v| v > 0)
        .ok_or_else(|| format!("invalid OPUS_BITRATE {s:?}"))?;
    Ok(bps)
}

fn decode_auto(input: &[u8]) -> Result<audio::DecodedAudio, String> {
    if input.len() >= 4 && &input[0..3] == b"BIK" {
        audio::bink::decode_bink_audio(input)
    } else if input.len() >= 4 && &input[0..4] == b"OggS" {
        audio::ogg::decode_ogg(input)
    } else if input.len() >= 12 && &input[0..4] == b"RIFF" && &input[8..12] == b"WAVE" {
        audio::wav::decode_wav(input)
    } else {
        audio::mp3::decode_mp3(input)
    }
}

impl Encoder for NativeEncoder {
    fn encode_bytes(&self, input: &[u8]) -> Result<Vec<u8>, String> {
        let decoded = decode_auto(input)?;
        let sample_rate = decoded.sample_rate;
        let mono = decoded.into_mono();
        let pcm_48k = resample_and_gain(&mono, sample_rate, SAMPLE_RATE, self.gain_linear);
        CeltEncoder::encode_pcm_to_wem(&pcm_48k, self.bitrate_bps)
    }

    fn encode_file(&self, input_path: &Path) -> Result<Vec<u8>, String> {
        let data = fs::read(input_path)
            .map_err(|e| format!("read {}: {e}", input_path.display()))?;
        self.encode_bytes(&data)
    }
}
