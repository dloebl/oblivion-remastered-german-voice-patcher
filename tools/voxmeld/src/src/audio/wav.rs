use super::DecodedAudio;

/// Decodes an uncompressed PCM (16-bit signed or 32-bit float) RIFF/WAVE buffer.
pub fn decode_wav(data: &[u8]) -> Result<DecodedAudio, String> {
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err("not a RIFF/WAVE file".to_string());
    }
    let mut format_tag = 0u16;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits_per_sample = 0u16;
    let mut pcm_data: Option<&[u8]> = None;

    let mut pos = 12usize;
    while pos + 8 <= data.len() {
        let id = &data[pos..pos + 4];
        let size = u32::from_le_bytes(data[pos + 4..pos + 8].try_into().unwrap()) as usize;
        pos += 8;
        if pos + size > data.len() {
            break;
        }
        let payload = &data[pos..pos + size];
        pos += size + (size & 1);
        match id {
            b"fmt " if payload.len() >= 16 => {
                format_tag = u16::from_le_bytes([payload[0], payload[1]]);
                channels = u16::from_le_bytes([payload[2], payload[3]]);
                sample_rate = u32::from_le_bytes(payload[4..8].try_into().unwrap());
                bits_per_sample = u16::from_le_bytes([payload[14], payload[15]]);
            }
            b"data" => {
                pcm_data = Some(payload);
            }
            _ => {}
        }
    }

    let pcm = pcm_data.ok_or_else(|| "WAV missing data chunk".to_string())?;
    if channels == 0 || sample_rate == 0 {
        return Err("WAV missing valid fmt chunk".to_string());
    }

    let samples = match (format_tag, bits_per_sample) {
        (1, 16) => pcm
            .chunks_exact(2)
            .map(|c| f32::from(i16::from_le_bytes([c[0], c[1]])) / 32768.0)
            .collect(),
        (3, 32) => pcm
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect(),
        (1, 8) => pcm.iter().map(|&b| (f32::from(b) - 128.0) / 128.0).collect(),
        _ => {
            return Err(format!(
                "unsupported WAV format tag={format_tag} bits={bits_per_sample}"
            ))
        }
    };

    Ok(DecodedAudio {
        sample_rate,
        channels,
        samples,
    })
}
