pub mod bink;
pub mod mp3;
pub mod ogg;
pub mod opus;
pub mod resample;
pub mod wav;

/// Decoded PCM audio in floating-point `[-1.0, 1.0]` interleaved samples.
#[derive(Debug, Clone)]
pub struct DecodedAudio {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
}

impl DecodedAudio {
    /// Downmixes interleaved audio to mono `f32` samples (zero-copy when already mono).
    pub fn into_mono(self) -> Vec<f32> {
        if self.channels <= 1 {
            return self.samples;
        }
        self.to_mono()
    }

    /// Downmixes interleaved audio to mono `f32` samples.
    pub fn to_mono(&self) -> Vec<f32> {
        if self.channels <= 1 {
            return self.samples.clone();
        }
        let ch = usize::from(self.channels);
        let frames = self.samples.len() / ch;
        let inv = 1.0f32 / (ch as f32);
        let mut out = Vec::with_capacity(frames);
        for f in 0..frames {
            let mut sum = 0.0f32;
            for c in 0..ch {
                sum += self.samples[f * ch + c];
            }
            out.push(sum * inv);
        }
        out
    }
}

/// Auto-detects container format (BIK, Ogg, WAV, or MP3) and decodes to floating-point PCM.
pub fn decode_auto(input: &[u8]) -> Result<DecodedAudio, String> {
    if input.len() >= 4 && &input[0..3] == b"BIK" {
        bink::decode_bink_audio(input)
    } else if input.len() >= 4 && &input[0..4] == b"OggS" {
        ogg::decode_ogg(input)
    } else if input.len() >= 12 && &input[0..4] == b"RIFF" && &input[8..12] == b"WAVE" {
        wav::decode_wav(input)
    } else {
        mp3::decode_mp3(input)
    }
}
