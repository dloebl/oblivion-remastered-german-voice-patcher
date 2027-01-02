use std::path::Path;

pub const CODEC_OPUS: [u8; 4] = [0x01, 0x00, 0x14, 0x00];
pub const CODEC_PCM: [u8; 4] = [0x01, 0x00, 0x01, 0x00];
pub const CODEC_VORBIS: [u8; 4] = [0x01, 0x00, 0x04, 0x00];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub base_name: String,
    pub primary_path: String,
    pub fallback_path: String,
    pub is_video: bool,
}

/// Produces all BNK lookup candidates for a flattened audio name such as
/// `argonian_m_hello_0001_1.mp3` or `scripted_intro_play.bik`.
pub fn expand_targets(audio_name: &str) -> Vec<Candidate> {
    let file_name = Path::new(audio_name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(audio_name);
    let base = match file_name.rfind('.') {
        Some(dot) => &file_name[..dot],
        None => file_name,
    };

    let comps: Vec<&str> = base.split('_').collect();
    if comps.len() < 3 {
        return Vec::new();
    }

    if comps[0] == "scripted" {
        return vec![Candidate {
            base_name: base.to_string(),
            primary_path: format!("Content/WwiseAudio/Event/{base}.bnk"),
            fallback_path: String::new(),
            is_video: true,
        }];
    }

    let mut race_comb = comps[0].to_string();
    let mut variant_comp = comps[1];
    let mut rest_start = 2usize;

    if comps[1] != "f" && comps[1] != "m" {
        if comps.len() < 4 {
            return Vec::new();
        }
        race_comb.push('_');
        race_comb.push_str(comps[1]);
        variant_comp = comps[2];
        rest_start = 3;
    }
    let rest_comp = comps[rest_start..].join("_");

    let mut races: Vec<&str> = vec![race_comb.as_str()];
    match race_comb.as_str() {
        "argonian" => races.push("khajiit"),
        "high_elf" => races.extend_from_slice(&["dark_elf", "wood_elf"]),
        "imperial" => races.push("breton"),
        "nord" => races.push("orc"),
        _ => {}
    }

    let variants = ["", "altvoice", "beggar"];
    let mut out = Vec::with_capacity(races.len() * variants.len());
    for race in races {
        for v in variants {
            let mut name = format!("{race}_{variant_comp}_");
            if !v.is_empty() {
                name.push_str(v);
                name.push('_');
            }
            name.push_str(&rest_comp);
            out.push(Candidate {
                primary_path: format!("Content/WwiseAudio/Event/English(US)/Play_{name}.bnk"),
                fallback_path: format!("Content/WwiseAudio/Event/English(US)/Play_{name}_sid.bnk"),
                base_name: name,
                is_video: false,
            });
        }
    }
    out
}

/// Returns the relative PAK path for a media `.wem` file.
pub fn media_out_path(media_id: u32, is_video: bool) -> String {
    if is_video {
        format!("Content/WwiseAudio/Media/{media_id}.wem")
    } else {
        format!("Content/WwiseAudio/Media/English(US)/{media_id}.wem")
    }
}

/// Updates a BNK buffer in memory: sets codec to OPUS (`01 00 14 00`)
/// and updates the referenced media file size to `wem_size`.
pub fn patch(bnk: &[u8], wem_size: u32) -> Result<(Vec<u8>, u32), String> {
    let pos = find_codec_offset(bnk).ok_or_else(|| "codec pattern not found in BNK".to_string())?;
    if pos + 13 > bnk.len() {
        return Err("BNK truncated at media size field".to_string());
    }

    let mut out = bnk.to_vec();
    let media_id = u32::from_le_bytes(out[pos + 5..pos + 9].try_into().unwrap());
    out[pos..pos + 4].copy_from_slice(&CODEC_OPUS);
    out[pos + 9..pos + 13].copy_from_slice(&wem_size.to_le_bytes());
    Ok((out, media_id))
}

/// Redirects a BNK buffer in memory to reference `target_media_id` with `target_wem_size`,
/// setting codec to OPUS (`01 00 14 00`).
pub fn redirect(bnk: &[u8], target_media_id: u32, target_wem_size: u32) -> Result<Vec<u8>, String> {
    let pos = find_codec_offset(bnk).ok_or_else(|| "codec pattern not found in BNK".to_string())?;
    if pos + 13 > bnk.len() {
        return Err("BNK truncated at media size field".to_string());
    }

    let mut out = bnk.to_vec();
    out[pos..pos + 4].copy_from_slice(&CODEC_OPUS);
    out[pos + 5..pos + 9].copy_from_slice(&target_media_id.to_le_bytes());
    out[pos + 9..pos + 13].copy_from_slice(&target_wem_size.to_le_bytes());
    Ok(out)
}

/// Reads `(codec, media_id, file_size)` from a BNK buffer.
pub fn read_reference(bnk: &[u8]) -> Result<([u8; 4], u32, u32), String> {
    let pos = find_codec_offset(bnk).ok_or_else(|| "codec pattern not found in BNK".to_string())?;
    if pos + 13 > bnk.len() {
        return Err("BNK truncated at media size field".to_string());
    }
    let codec: [u8; 4] = bnk[pos..pos + 4].try_into().unwrap();
    let media_id = u32::from_le_bytes(bnk[pos + 5..pos + 9].try_into().unwrap());
    let file_size = u32::from_le_bytes(bnk[pos + 9..pos + 13].try_into().unwrap());
    Ok((codec, media_id, file_size))
}

fn find_codec_offset(bnk: &[u8]) -> Option<usize> {
    for pat in [&CODEC_OPUS, &CODEC_PCM, &CODEC_VORBIS] {
        if let Some(pos) = bnk.windows(4).position(|w| w == pat) {
            return Some(pos);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_fake_bnk(codec: &[u8; 4], media_id: u32, file_size: u32) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"BKHDxxxxDIDXyyyy");
        buf.extend_from_slice(codec);
        buf.push(0x00);
        buf.extend_from_slice(&media_id.to_le_bytes());
        buf.extend_from_slice(&file_size.to_le_bytes());
        buf.extend_from_slice(b"DATAzzzz");
        buf
    }

    #[test]
    fn test_patch_preserves_opus_and_updates_size() {
        let orig = make_fake_bnk(&CODEC_VORBIS, 12345678, 999);
        let (patched, media_id) = patch(&orig, 42424).unwrap();
        assert_eq!(media_id, 12345678);
        assert!(orig.windows(4).any(|w| w == CODEC_VORBIS));

        let (codec, got_id, got_size) = read_reference(&patched).unwrap();
        assert_eq!(codec, CODEC_OPUS);
        assert_eq!(got_id, 12345678);
        assert_eq!(got_size, 42424);

        let redirected = redirect(&orig, 98765432, 11111).unwrap();
        let (rc, rid, rsz) = read_reference(&redirected).unwrap();
        assert_eq!(rc, CODEC_OPUS);
        assert_eq!(rid, 98765432);
        assert_eq!(rsz, 11111);
    }

    #[test]
    fn test_patch_accepts_pcm_and_opus() {
        for codec in [CODEC_OPUS, CODEC_PCM, CODEC_VORBIS] {
            let input = make_fake_bnk(&codec, 42, 10);
            let (out, id) = patch(&input, 2048).unwrap();
            assert_eq!(id, 42);
            let (c, _, sz) = read_reference(&out).unwrap();
            assert_eq!(c, CODEC_OPUS);
            assert_eq!(sz, 2048);
        }
    }

    #[test]
    fn test_expand_targets_fanout() {
        let arg = expand_targets("argonian_m_hello_0001_1.mp3");
        assert_eq!(arg.len(), 6);
        assert_eq!(
            arg[0].primary_path,
            "Content/WwiseAudio/Event/English(US)/Play_argonian_m_hello_0001_1.bnk"
        );
        assert_eq!(
            arg[5].primary_path,
            "Content/WwiseAudio/Event/English(US)/Play_khajiit_m_beggar_hello_0001_1.bnk"
        );
        assert_eq!(
            arg[5].fallback_path,
            "Content/WwiseAudio/Event/English(US)/Play_khajiit_m_beggar_hello_0001_1_sid.bnk"
        );

        let he = expand_targets("high_elf_f_greet_0002_1.wem");
        assert_eq!(he.len(), 9);

        let vid = expand_targets("scripted_intro_play.bik");
        assert_eq!(vid.len(), 1);
        assert!(vid[0].is_video);
        assert_eq!(vid[0].primary_path, "Content/WwiseAudio/Event/scripted_intro_play.bnk");

        assert_eq!(
            media_out_path(12345, false),
            "Content/WwiseAudio/Media/English(US)/12345.wem"
        );
        assert_eq!(media_out_path(12345, true), "Content/WwiseAudio/Media/12345.wem");
    }
}
