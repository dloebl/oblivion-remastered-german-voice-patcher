//! Pure-Rust parser for The Elder Scrolls IV: Oblivion `.lip` facial animation files.
//!
//! Oblivion `.lip` files store 30 FPS FaceGen morph-target weights across 33 channels:
//! - Channels 0..16: Mouth visemes (`Aah`, `BigAah`, `BMP`, `ChJSh`, `DST`, `Eee`, `Eh`,
//!   `FV`, `I`, `K`, `N`, `Oh`, `OohQ`, `R`, `Th`, `W`)
//! - Channels 16..18: `BlinkL`, `BlinkR`
//! - Channels 18..24: `BrowDnL/R`, `BrowInL/R`, `BrowUpL/R`
//! - Channels 24..30: `LookDn/L/R/Up`, `SquintL/R`
//! - Channels 30..33: `HeadPitch`, `HeadRoll`, `HeadYaw`

pub const LIP_FPS: f32 = 30.0;
pub const LIP_CHANNELS: usize = 33;
const MAX_LIP_FRAMES: usize = 1_000_000;

/// Decoded Oblivion `.lip` facial animation track at 30 FPS.
#[derive(Debug, Clone)]
pub struct LipData {
    /// Timing offset in frames (typically negative, e.g. -3 to -9, so lips lead audio slightly).
    pub frame_offset: i32,
    /// Per-frame weights for all 33 FaceGen channels.
    pub frames: Vec<[f32; LIP_CHANNELS]>,
}

impl LipData {
    /// Duration of the animation in seconds at 30 FPS.
    pub fn duration_secs(&self) -> f32 {
        if self.frames.is_empty() {
            return 0.0;
        }
        (self.frames.len() as f32) / LIP_FPS
    }
}

/// Parses a binary Oblivion `.lip` file (standard 12-byte v1 header or headerless RLE variant).
pub fn parse_lip(data: &[u8]) -> Result<LipData, String> {
    if data.is_empty() {
        return Err("empty .lip file".to_string());
    }

    let (payload_start, is_packed) = if data.len() >= 12
        && u32::from_le_bytes(data[0..4].try_into().unwrap()) == 1
    {
        let packed = u32::from_le_bytes(data[8..12].try_into().unwrap());
        (12usize, packed != 0)
    } else {
        // Headerless RLE variant: single leading marker byte followed directly by zero-RLE payload.
        (1usize, true)
    };

    let unpacked: Vec<u8> = if is_packed {
        let hint = if payload_start == 12 {
            let sz = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
            sz.min(8 * 1024 * 1024)
        } else {
            data.len().saturating_mul(4).min(8 * 1024 * 1024)
        };
        let mut out = Vec::with_capacity(hint);
        let mut i = payload_start;
        while i < data.len() {
            if data[i] == 0x00 {
                if i + 2 >= data.len() {
                    break;
                }
                let count = u16::from_le_bytes([data[i + 1], data[i + 2]]) as usize;
                out.resize(out.len() + count, 0u8);
                i += 3;
            } else {
                out.push(data[i]);
                i += 1;
            }
        }
        out
    } else {
        data[payload_start..].to_vec()
    };

    if unpacked.len() < 8 {
        return Err(format!(
            "truncated unpacked .lip payload ({} bytes)",
            unpacked.len()
        ));
    }

    let num_frames = u32::from_le_bytes(unpacked[0..4].try_into().unwrap()) as usize;
    if num_frames > MAX_LIP_FRAMES {
        return Err(format!("invalid .lip frame count ({num_frames})"));
    }
    let frame_offset = i32::from_le_bytes(unpacked[4..8].try_into().unwrap());

    let frame_bytes = LIP_CHANNELS * 4; // 132 bytes per frame
    let available_frames = (unpacked.len() - 8) / frame_bytes;
    let count = num_frames.min(available_frames);

    let mut frames = Vec::with_capacity(count);
    let mut pos = 8usize;
    for _ in 0..count {
        let mut ch = [0.0f32; LIP_CHANNELS];
        for c in 0..LIP_CHANNELS {
            let v = f32::from_le_bytes(unpacked[pos..pos + 4].try_into().unwrap());
            ch[c] = if v.is_finite() { v } else { 0.0 };
            pos += 4;
        }
        frames.push(ch);
    }

    Ok(LipData {
        frame_offset,
        frames,
    })
}

/// Generates a simple fallback `LipData` from mono PCM samples (at `sample_rate` Hz)
/// using short-time RMS energy for voice lines that lack a `.lip` file.
pub fn fallback_from_pcm(pcm: &[f32], sample_rate: u32) -> LipData {
    if pcm.is_empty() || sample_rate == 0 {
        return LipData {
            frame_offset: 0,
            frames: Vec::new(),
        };
    }
    let samples_per_frame = ((sample_rate as f32) / LIP_FPS).round().max(1.0) as usize;
    let num_frames = pcm.len().div_ceil(samples_per_frame);
    let mut frames = Vec::with_capacity(num_frames);

    // Compute per-frame RMS and peak for normalization.
    let mut rms_vals = Vec::with_capacity(num_frames);
    let mut peak = 0.01f32;
    for fi in 0..num_frames {
        let start = fi * samples_per_frame;
        let end = (start + samples_per_frame).min(pcm.len());
        let mut sum_sq = 0.0f32;
        for &s in &pcm[start..end] {
            sum_sq += s * s;
        }
        let rms = (sum_sq / ((end - start).max(1) as f32)).sqrt();
        if rms > peak {
            peak = rms;
        }
        rms_vals.push(rms);
    }

    let inv_peak = 1.0 / peak;
    for &rms in &rms_vals {
        let mut ch = [0.0f32; LIP_CHANNELS];
        let norm = (rms * inv_peak).clamp(0.0, 1.0);
        // Gate silence below 8% of peak, map speech energy gently to Aah/Eh visemes.
        if norm > 0.08 {
            let open = ((norm - 0.08) / 0.92).powf(0.85);
            ch[0] = open * 0.75; // Aah
            ch[6] = open * 0.25; // Eh
        }
        frames.push(ch);
    }

    LipData {
        frame_offset: 0,
        frames,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_lip_rle_roundtrip() {
        // Construct a minimal valid 2-frame packed .lip file:
        // frame 0: channel 0 (Aah) = 0.5, rest 0
        // frame 1: channel 2 (BMP) = 0.75, rest 0
        let mut raw = Vec::new();
        raw.extend_from_slice(&2u32.to_le_bytes()); // num_frames
        raw.extend_from_slice(&(-3i32).to_le_bytes()); // frame_offset
        let mut f0 = [0.0f32; LIP_CHANNELS];
        f0[0] = 0.5;
        let mut f1 = [0.0f32; LIP_CHANNELS];
        f1[2] = 0.75;
        for f in [f0, f1] {
            for v in f {
                raw.extend_from_slice(&v.to_le_bytes());
            }
        }

        // Zero-RLE compress
        let mut rle = Vec::new();
        let mut i = 0;
        while i < raw.len() {
            if raw[i] == 0 {
                let mut run = 0usize;
                while i + run < raw.len() && raw[i + run] == 0 && run < 65535 {
                    run += 1;
                }
                rle.push(0x00);
                rle.extend_from_slice(&(run as u16).to_le_bytes());
                i += run;
            } else {
                rle.push(raw[i]);
                i += 1;
            }
        }

        let mut file = Vec::new();
        file.extend_from_slice(&1u32.to_le_bytes()); // version
        file.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        file.extend_from_slice(&1u32.to_le_bytes()); // packed
        file.extend_from_slice(&rle);

        let parsed = parse_lip(&file).unwrap();
        assert_eq!(parsed.frame_offset, -3);
        assert_eq!(parsed.frames.len(), 2);
        assert!((parsed.frames[0][0] - 0.5).abs() < 1e-6);
        assert!((parsed.frames[1][2] - 0.75).abs() < 1e-6);
        assert_eq!(parsed.frames[0][1], 0.0);
    }

    #[test]
    fn test_parse_lip_headerless_rle() {
        let mut raw = Vec::new();
        raw.extend_from_slice(&1u32.to_le_bytes()); // num_frames
        raw.extend_from_slice(&(-5i32).to_le_bytes()); // frame_offset
        let mut f0 = [0.0f32; LIP_CHANNELS];
        f0[6] = 0.625; // Eh
        for v in f0 {
            raw.extend_from_slice(&v.to_le_bytes());
        }

        let mut file = vec![0x02u8]; // non-v1 leading marker byte
        let mut i = 0;
        while i < raw.len() {
            if raw[i] == 0 {
                let mut run = 0usize;
                while i + run < raw.len() && raw[i + run] == 0 && run < 65535 {
                    run += 1;
                }
                file.push(0x00);
                file.extend_from_slice(&(run as u16).to_le_bytes());
                i += run;
            } else {
                file.push(raw[i]);
                i += 1;
            }
        }

        let parsed = parse_lip(&file).unwrap();
        assert_eq!(parsed.frame_offset, -5);
        assert_eq!(parsed.frames.len(), 1);
        assert!((parsed.frames[0][6] - 0.625).abs() < 1e-6);
    }

    #[test]
    fn test_parse_lip_rejects_excessive_frames() {
        let mut file = Vec::new();
        file.extend_from_slice(&1u32.to_le_bytes()); // version
        file.extend_from_slice(&8u32.to_le_bytes()); // unpacked size
        file.extend_from_slice(&0u32.to_le_bytes()); // unpacked
        file.extend_from_slice(&((MAX_LIP_FRAMES as u32) + 1).to_le_bytes());
        file.extend_from_slice(&0i32.to_le_bytes());
        assert!(parse_lip(&file).is_err());
    }

    #[test]
    fn test_fallback_from_pcm() {
        let mut pcm = vec![0.0f32; 4800];
        for s in pcm[1600..3200].iter_mut() {
            *s = 0.5;
        }
        let lip = fallback_from_pcm(&pcm, 48000);
        assert_eq!(lip.frames.len(), 3);
        assert_eq!(lip.frames[0][0], 0.0);
        assert!(lip.frames[1][0] > 0.5);
        assert_eq!(lip.frames[2][0], 0.0);
    }
}
