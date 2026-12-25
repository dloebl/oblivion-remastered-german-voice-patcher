pub mod encoder;
pub mod libav;

pub use encoder::{find_ffmpeg, Encoder, FFmpegEncoder};
pub use libav::LibavEncoder;

pub const FORMAT_OPUS_WEM: u16 = 0x3041;
pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS_MONO: u16 = 1;
pub const FRAME_SAMPLES: u16 = 960; // 20 ms at 48 kHz

#[derive(Debug, Clone)]
pub struct OggStream {
    pub packets: Vec<Vec<u8>>,
    pub pre_skip: u16,
    pub final_granule: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WemInfo {
    pub format_tag: u16,
    pub channels: u16,
    pub sample_rate: u32,
    pub frame_size: u16,
    pub samples: u32,
    pub packet_count: u32,
    pub pre_skip: u16,
    pub data_bytes: usize,
    pub seek_bytes: usize,
}

/// Walks Ogg pages, reassembles packets, and applies strict validation.
pub fn parse_ogg_opus(data: &[u8]) -> Result<OggStream, String> {
    let mut packets: Vec<Vec<u8>> = Vec::new();
    let mut final_granule = 0u64;
    let mut pending: Vec<u8> = Vec::new();
    let mut pos = 0usize;

    while pos + 27 <= data.len() {
        if &data[pos..pos + 4] != b"OggS" {
            return Err(format!("no OggS capture pattern at offset {pos}"));
        }
        let granule = u64::from_le_bytes(data[pos + 6..pos + 14].try_into().unwrap());
        let seg_count = usize::from(data[pos + 26]);
        let seg_table_off = pos + 27;
        if seg_table_off + seg_count > data.len() {
            return Err(format!("truncated segment table at offset {pos}"));
        }
        let seg_table = &data[seg_table_off..seg_table_off + seg_count];

        let body_off = seg_table_off + seg_count;
        let body_len: usize = seg_table.iter().map(|&s| usize::from(s)).sum();
        if body_off + body_len > data.len() {
            return Err(format!("truncated page body at offset {pos}"));
        }
        let body = &data[body_off..body_off + body_len];

        let mut seg_pos = 0usize;
        for &s in seg_table {
            let slen = usize::from(s);
            pending.extend_from_slice(&body[seg_pos..seg_pos + slen]);
            seg_pos += slen;
            if s < 255 {
                packets.push(std::mem::take(&mut pending));
            }
        }

        if granule != u64::MAX {
            final_granule = granule;
        }
        pos = body_off + body_len;
    }

    if pos != data.len() {
        return Err(format!("trailing unparsed bytes at EOF: {}", data.len() - pos));
    }
    if !pending.is_empty() {
        return Err(format!(
            "truncated Ogg packet at EOF ({} pending bytes)",
            pending.len()
        ));
    }
    if packets.len() < 3 {
        return Err(format!(
            "stream holds only {} packets (expected OpusHead, OpusTags, >=1 audio packet)",
            packets.len()
        ));
    }

    let head = &packets[0];
    if head.len() < 19 || !head.starts_with(b"OpusHead") {
        return Err(format!(
            "first packet is not a valid OpusHead (len={})",
            head.len()
        ));
    }
    if head[9] != CHANNELS_MONO as u8 {
        return Err(format!(
            "expected mono Opus stream (1 channel), got {}",
            head[9]
        ));
    }
    let pre_skip = u16::from_le_bytes([head[10], head[11]]);

    let tags = &packets[1];
    if !tags.starts_with(b"OpusTags") {
        return Err("second packet is not OpusTags".to_string());
    }

    packets.drain(0..2);
    Ok(OggStream {
        packets,
        pre_skip,
        final_granule,
    })
}

/// Wraps an unwrapped mono 48 kHz Opus stream in a Wwise OPUS_WEM (`0x3041`) RIFF/WAVE container.
pub fn build_wem(st: &OggStream) -> Result<Vec<u8>, String> {
    if st.packets.is_empty() {
        return Err("no Opus packets to encode".to_string());
    }

    let total_data_len: usize = st.packets.iter().map(Vec::len).sum();
    let mut data = Vec::with_capacity(total_data_len);
    let mut seek = Vec::with_capacity(st.packets.len() * 2);
    for (i, p) in st.packets.iter().enumerate() {
        if p.is_empty() {
            return Err(format!("packet {i} is empty"));
        }
        if p.len() > 0xFFFF {
            return Err(format!(
                "packet {i} of {} bytes does not fit uint16 seek table",
                p.len()
            ));
        }
        seek.extend_from_slice(&(p.len() as u16).to_le_bytes());
        data.extend_from_slice(p);
    }

    let samples: u32 = if st.final_granule > u64::from(st.pre_skip) {
        (st.final_granule - u64::from(st.pre_skip)) as u32
    } else {
        0
    };
    if samples == 0 {
        return Err("stream decodes to 0 samples".to_string());
    }

    let avg_bytes_per_sec =
        (((data.len() as u64) * u64::from(SAMPLE_RATE)) / u64::from(samples)) as u32;

    let mut fmt_chunk = Vec::with_capacity(36);
    fmt_chunk.extend_from_slice(&FORMAT_OPUS_WEM.to_le_bytes());
    fmt_chunk.extend_from_slice(&CHANNELS_MONO.to_le_bytes());
    fmt_chunk.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    fmt_chunk.extend_from_slice(&avg_bytes_per_sec.to_le_bytes());
    fmt_chunk.extend_from_slice(&0u16.to_le_bytes()); // nBlockAlign
    fmt_chunk.extend_from_slice(&0u16.to_le_bytes()); // wBitsPerSample
    fmt_chunk.extend_from_slice(&18u16.to_le_bytes());
    // 18 bytes of Wwise-specific Opus extra data
    fmt_chunk.extend_from_slice(&FRAME_SAMPLES.to_le_bytes());
    fmt_chunk.push(0x01);
    fmt_chunk.push(0x41);
    fmt_chunk.extend_from_slice(&0u16.to_le_bytes());
    fmt_chunk.extend_from_slice(&samples.to_le_bytes());
    fmt_chunk.extend_from_slice(&(st.packets.len() as u32).to_le_bytes());
    fmt_chunk.extend_from_slice(&st.pre_skip.to_le_bytes());
    fmt_chunk.extend_from_slice(&1u16.to_le_bytes());

    let mut body = Vec::with_capacity(4 + 44 + 24 + 8 + seek.len() + 8 + data.len() + 2);
    body.extend_from_slice(b"WAVE");
    write_riff_chunk(&mut body, b"fmt ", &fmt_chunk);
    write_riff_chunk(&mut body, b"hash", &[0u8; 16]);
    write_riff_chunk(&mut body, b"seek", &seek);
    write_riff_chunk(&mut body, b"data", &data);

    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

fn write_riff_chunk(w: &mut Vec<u8>, id: &[u8; 4], payload: &[u8]) {
    w.extend_from_slice(id);
    w.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    w.extend_from_slice(payload);
    if payload.len() % 2 == 1 {
        w.push(0);
    }
}

/// Checks structural invariants of a Wwise OPUS_WEM file.
pub fn validate_wem(wem: &[u8]) -> Result<WemInfo, String> {
    if wem.len() < 12 || &wem[0..4] != b"RIFF" || &wem[8..12] != b"WAVE" {
        return Err("not a RIFF/WAVE container".to_string());
    }
    let riff_size = u32::from_le_bytes(wem[4..8].try_into().unwrap()) as usize;
    if riff_size + 8 != wem.len() {
        return Err(format!(
            "RIFF size mismatch: header={} actual={}",
            riff_size + 8,
            wem.len()
        ));
    }

    let mut info = WemInfo::default();
    let (mut has_fmt, mut has_seek, mut has_data) = (false, false, false);
    let mut seek_payload: &[u8] = &[];
    let mut data_payload: &[u8] = &[];

    let mut pos = 12usize;
    while pos + 8 <= wem.len() {
        let id = &wem[pos..pos + 4];
        let size = u32::from_le_bytes(wem[pos + 4..pos + 8].try_into().unwrap()) as usize;
        pos += 8;
        if pos + size > wem.len() {
            return Err(format!(
                "chunk {:?} truncated at offset {}",
                String::from_utf8_lossy(id),
                pos - 8
            ));
        }
        let payload = &wem[pos..pos + size];
        pos += size;
        if size % 2 == 1 && pos < wem.len() {
            pos += 1;
        }

        match id {
            b"fmt " => {
                has_fmt = true;
                if payload.len() != 36 {
                    return Err(format!("fmt chunk length = {}, want 36", payload.len()));
                }
                info.format_tag = u16::from_le_bytes([payload[0], payload[1]]);
                info.channels = u16::from_le_bytes([payload[2], payload[3]]);
                info.sample_rate = u32::from_le_bytes(payload[4..8].try_into().unwrap());
                let extra_size = u16::from_le_bytes([payload[16], payload[17]]);
                if extra_size != 18 {
                    return Err(format!("fmt extra size = {extra_size}, want 18"));
                }
                info.frame_size = u16::from_le_bytes([payload[18], payload[19]]);
                info.samples = u32::from_le_bytes(payload[24..28].try_into().unwrap());
                info.packet_count = u32::from_le_bytes(payload[28..32].try_into().unwrap());
                info.pre_skip = u16::from_le_bytes([payload[32], payload[33]]);
            }
            b"seek" => {
                has_seek = true;
                seek_payload = payload;
                info.seek_bytes = payload.len();
            }
            b"data" => {
                has_data = true;
                data_payload = payload;
                info.data_bytes = payload.len();
            }
            _ => {}
        }
    }

    if !has_fmt || !has_seek || !has_data {
        return Err(format!(
            "missing required chunks (fmt={has_fmt} seek={has_seek} data={has_data})"
        ));
    }
    if info.format_tag != FORMAT_OPUS_WEM {
        return Err(format!(
            "fmt tag = 0x{:04X}, want 0x{:04X}",
            info.format_tag, FORMAT_OPUS_WEM
        ));
    }
    if info.channels != CHANNELS_MONO {
        return Err(format!(
            "channels = {}, want {}",
            info.channels, CHANNELS_MONO
        ));
    }
    if info.sample_rate != SAMPLE_RATE {
        return Err(format!(
            "sample rate = {}, want {}",
            info.sample_rate, SAMPLE_RATE
        ));
    }
    if info.frame_size != FRAME_SAMPLES {
        return Err(format!(
            "frame size = {}, want {}",
            info.frame_size, FRAME_SAMPLES
        ));
    }
    if info.samples == 0 {
        return Err("samples must be > 0".to_string());
    }
    if seek_payload.len() % 2 != 0 {
        return Err(format!("seek table length {} is not even", seek_payload.len()));
    }
    if (seek_payload.len() / 2) as u32 != info.packet_count {
        return Err(format!(
            "seek packet count = {}, fmt packet count = {}",
            seek_payload.len() / 2,
            info.packet_count
        ));
    }

    let sum: usize = seek_payload
        .chunks_exact(2)
        .map(|c| usize::from(u16::from_le_bytes([c[0], c[1]])))
        .sum();
    if sum != data_payload.len() {
        return Err(format!(
            "sum(seek) = {sum} != len(data) = {}",
            data_payload.len()
        ));
    }
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    fn make_ogg_page(granule: u64, packet: &[u8], continued: bool) -> Vec<u8> {
        let mut segs = Vec::new();
        let mut rem = packet.len();
        while rem >= 255 {
            segs.push(255u8);
            rem -= 255;
        }
        if !continued || rem > 0 {
            segs.push(rem as u8);
        }

        let mut buf = Vec::new();
        buf.extend_from_slice(b"OggS");
        buf.push(0);
        buf.push(0);
        buf.extend_from_slice(&granule.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.push(segs.len() as u8);
        buf.extend_from_slice(&segs);
        buf.extend_from_slice(packet);
        buf
    }

    fn make_opus_head(channels: u8, pre_skip: u16) -> Vec<u8> {
        let mut head = vec![0u8; 19];
        head[0..8].copy_from_slice(b"OpusHead");
        head[8] = 1;
        head[9] = channels;
        head[10..12].copy_from_slice(&pre_skip.to_le_bytes());
        head[12..16].copy_from_slice(&SAMPLE_RATE.to_le_bytes());
        head
    }

    #[test]
    fn test_parse_ogg_opus_hardenings() {
        let head = make_opus_head(1, 312);
        let tags = b"OpusTags\x00\x00\x00\x00\x00\x00\x00\x00";
        let audio = [0xFCu8, 0x01, 0x02, 0x03];

        let mut good = Vec::new();
        good.extend_from_slice(&make_ogg_page(0, &head, false));
        good.extend_from_slice(&make_ogg_page(0, tags, false));
        good.extend_from_slice(&make_ogg_page(1272, &audio, false));
        good.extend_from_slice(&make_ogg_page(u64::MAX, &audio, false));

        let st = parse_ogg_opus(&good).unwrap();
        assert_eq!(st.pre_skip, 312);
        assert_eq!(st.final_granule, 1272);
        assert_eq!(st.packets.len(), 2);

        let wem = build_wem(&st).unwrap();
        let info = validate_wem(&wem).unwrap();
        assert_eq!(info.samples, 960);
        assert_eq!(info.packet_count, 2);
        assert_eq!(info.data_bytes, audio.len() * 2);

        let mut stereo = Vec::new();
        stereo.extend_from_slice(&make_ogg_page(0, &make_opus_head(2, 312), false));
        stereo.extend_from_slice(&make_ogg_page(0, tags, false));
        stereo.extend_from_slice(&make_ogg_page(1272, &audio, false));
        assert!(parse_ogg_opus(&stereo).unwrap_err().contains("mono"));

        let mut bad_tags = Vec::new();
        bad_tags.extend_from_slice(&make_ogg_page(0, &head, false));
        bad_tags.extend_from_slice(&make_ogg_page(0, b"NotTags!", false));
        bad_tags.extend_from_slice(&make_ogg_page(1272, &audio, false));
        assert!(parse_ogg_opus(&bad_tags).unwrap_err().contains("OpusTags"));

        let mut trunc = Vec::new();
        trunc.extend_from_slice(&make_ogg_page(0, &head, false));
        trunc.extend_from_slice(&make_ogg_page(0, tags, false));
        trunc.extend_from_slice(&make_ogg_page(1272, &[0xAAu8; 255], true));
        assert!(parse_ogg_opus(&trunc).unwrap_err().contains("pending"));
    }

    #[test]
    fn test_ffmpeg_streaming_encode_end_to_end() {
        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..");
        let Ok(ffmpeg_path) = find_ffmpeg(&repo_root) else {
            return;
        };

        let gen_out = Command::new(&ffmpeg_path)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
                "-ac",
                "1",
                "-ar",
                "44100",
                "-b:a",
                "64k",
                "-f",
                "mp3",
                "pipe:1",
            ])
            .output()
            .unwrap();
        assert!(gen_out.status.success());

        let enc = FFmpegEncoder::new(ffmpeg_path, "96k", "-4.6").unwrap();
        let wem_bytes = enc.encode_bytes(&gen_out.stdout).unwrap();
        let info = validate_wem(&wem_bytes).unwrap();
        assert_eq!(info.format_tag, FORMAT_OPUS_WEM);
        assert_eq!(info.channels, 1);
        assert_eq!(info.sample_rate, 48000);
        assert!((45000..=52000).contains(&info.samples));
        assert!((48..=55).contains(&info.packet_count));

        let tmp = tempfile::tempdir().unwrap();
        let tmp_mp3 = tmp.path().join("test.mp3");
        std::fs::write(&tmp_mp3, &gen_out.stdout).unwrap();
        let wem_file_bytes = enc.encode_file(&tmp_mp3).unwrap();
        validate_wem(&wem_file_bytes).unwrap();
    }

    fn make_sine_wav(freq_hz: f32, duration_secs: f32, sample_rate: u32) -> Vec<u8> {
        let num_samples = (duration_secs * (sample_rate as f32)) as usize;
        let data_bytes = (num_samples * 2) as u32;
        let mut buf = Vec::with_capacity(44 + data_bytes as usize);
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        buf.extend_from_slice(b"WAVE");
        buf.extend_from_slice(b"fmt ");
        buf.extend_from_slice(&16u32.to_le_bytes()); // PCM fmt chunk size
        buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
        buf.extend_from_slice(&1u16.to_le_bytes()); // mono
        buf.extend_from_slice(&sample_rate.to_le_bytes());
        buf.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // byte rate
        buf.extend_from_slice(&2u16.to_le_bytes()); // block align
        buf.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&data_bytes.to_le_bytes());
        for i in 0..num_samples {
            let t = (i as f32) / (sample_rate as f32);
            let sample = ((2.0 * std::f32::consts::PI * freq_hz * t).sin() * 16000.0) as i16;
            buf.extend_from_slice(&sample.to_le_bytes());
        }
        buf
    }

    #[test]
    fn test_libav_in_process_encoder() {
        if !cfg!(windows) {
            return;
        }
        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..");
        let wav_bytes = make_sine_wav(440.0, 1.0, 44100);

        let enc = LibavEncoder::new(&repo_root, "96k", "-4.6", 3).unwrap();
        let wem_bytes = enc.encode_bytes(&wav_bytes).unwrap();
        let info = validate_wem(&wem_bytes).unwrap();
        assert!((45000..=52000).contains(&info.samples));
        assert!((48..=55).contains(&info.packet_count));

        let tmp = tempfile::tempdir().unwrap();
        let tmp_wav = tmp.path().join("test.wav");
        std::fs::write(&tmp_wav, &wav_bytes).unwrap();
        let wem_file_bytes = enc.encode_file(&tmp_wav).unwrap();
        assert_eq!(wem_bytes, wem_file_bytes);
        validate_wem(&wem_file_bytes).unwrap();
    }
}
