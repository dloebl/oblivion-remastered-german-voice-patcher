//! Pure-Rust Unreal Engine 5.3 Zen package serializer for curve-only `UAnimSequence`
//! facial animations targeting `/Game/Art/Character/Humanoid/SKEL_HumanoidHeadRig`.
//!
//! Clones the live vanilla `UAnimSequence` import/dependency schema and `SkeletonGuid`
//! from a single reference asset extracted from `OblivionRemastered-Windows.utoc/.ucas`,
//! then emits `FAnimCurveCompressionCodec_CompressedRichCurve` (`RCCF_Linear` / `RCCF_Constant`)
//! streams for each localized dialogue line.

use std::collections::HashSet;

use crate::cityhash::{ue_name_hash, ue_package_id};
use crate::facs::{FacsAnimation, FacsCurve, FACS_CURVE_NAMES, NUM_FACS_CURVES};

const CURVE_CODEC_PATH: &[u8] =
    b"/Engine/Animation/DefaultAnimCurveCompressionSettings.DefaultAnimCurveCompressionSettings:CurveCompressionCodec\0";
const NAME_HASH_VERSION: u64 = 0xC164_0000;
const PACKAGE_FILE_TAG: u32 = 0x9E2A_83C1;

/// Pre-parsed live vanilla `UAnimSequence` Zen package schema extracted from the game install.
#[derive(Debug, Clone)]
pub struct ZenAnimTemplate {
    pub package_flags: u32,
    pub imp_pub: Vec<u8>,
    pub imp_map: Vec<u8>,
    pub exp_outer: u64,
    pub exp_class: u64,
    pub exp_super: u64,
    pub exp_template: u64,
    pub exp_flags: u32,
    pub exp_filter_flags: u8,
    pub exp_bundle: Vec<u8>,
    pub dep_hdr: Vec<u8>,
    pub dep_ent: Vec<u8>,
    pub imp_pkg: Vec<u8>,
    pub imported_package_ids: Vec<u64>,
    /// Vanilla `UAnimSequence` export prefix up to (not including) `CompressedRawDataSize`.
    pub payload_prefix: Vec<u8>,
    /// Byte offset of `SequenceLength: f32` inside `payload_prefix`.
    pub seq_len_offset: usize,
}

/// Pre-encoded `CompressedCurveByteStream` for one unique German `.lip` file
/// (optionally merged with time-scaled vanilla upper-face expression curves),
/// reusable across multiple Remaster race/gender/altvoice `.uasset` targets.
#[derive(Debug, Clone)]
pub struct EncodedCurveStream {
    pub sequence_length: f32,
    pub compressed_raw_data_size: u32,
    pub curve_names: Vec<String>,
    pub curve_name_hashes: Vec<u64>,
    pub stream_bytes: Vec<u8>,
}

fn read_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}
fn read_i32(b: &[u8], off: usize) -> i32 {
    i32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}
fn read_f32(b: &[u8], off: usize) -> f32 {
    f32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}
fn read_u64(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}

/// Returns true for vanilla upper-face expression curves (eyes, brows, cheeks, nose, neck)
/// and upper-face wrinkle maps that should be preserved and time-scaled onto German dialogue.
pub fn is_vanilla_upper_face_curve(name: &str) -> bool {
    if name.starts_with("CTRL_expressions_") {
        return !name.contains("jaw")
            && !name.contains("mouth")
            && !name.contains("tongue")
            && !name.contains("teeth");
    }
    if name.starts_with("FRM_WMmultipliers_") {
        let is_upper = name.contains("blink")
            || name.contains("brow")
            || name.contains("forehead")
            || name.contains("squint")
            || name.contains("eye")
            || name.contains("nose");
        let is_lower = name.contains("lips")
            || name.contains("mouth")
            || name.contains("purse")
            || name.contains("chin")
            || name.contains("jaw");
        return is_upper && !is_lower;
    }
    false
}

fn parse_namemap(uasset: &[u8], hdr_size: usize) -> Result<Vec<String>, String> {
    let hv = NAME_HASH_VERSION.to_le_bytes();
    let hv_pos = uasset[..hdr_size]
        .windows(8)
        .position(|w| w == hv)
        .ok_or_else(|| "NameMap hash version not found in vanilla uasset".to_string())?;
    if hv_pos < 8 {
        return Err("invalid NameMap offset".to_string());
    }
    let start = hv_pos - 8;
    let count = read_u32(uasset, start) as usize;
    let hdrs_start = start + 16 + count * 8;
    let strs_start = hdrs_start + count * 2;
    if strs_start > hdr_size {
        return Err("truncated NameMap headers in vanilla uasset".to_string());
    }
    let mut pos = strs_start;
    let mut names = Vec::with_capacity(count);
    for i in 0..count {
        let hi = uasset[hdrs_start + i * 2] as usize;
        let lo = uasset[hdrs_start + i * 2 + 1] as usize;
        let is_wide = (hi & 0x80) != 0;
        let len = ((hi & 0x7F) << 8) | lo;
        if is_wide {
            let bytes = len * 2;
            if pos + bytes > hdr_size {
                return Err("truncated wide NameMap entry".to_string());
            }
            let mut u16s = Vec::with_capacity(len);
            for k in 0..len {
                u16s.push(u16::from_le_bytes([uasset[pos + k * 2], uasset[pos + k * 2 + 1]]));
            }
            pos += bytes;
            names.push(String::from_utf16_lossy(&u16s));
        } else {
            if pos + len > hdr_size {
                return Err("truncated UTF-8 NameMap entry".to_string());
            }
            names.push(String::from_utf8_lossy(&uasset[pos..pos + len]).to_string());
            pos += len;
        }
    }
    Ok(names)
}

impl ZenAnimTemplate {
    /// Extracts the live UE 5.3 Zen `UAnimSequence` schema from a vanilla Oblivion Remastered
    /// facial animation `.uasset` chunk.
    pub fn from_vanilla_uasset(uasset: &[u8]) -> Result<Self, String> {
        if uasset.len() < 128 {
            return Err("vanilla reference .uasset is too small".to_string());
        }
        let has_ver = read_u32(uasset, 0);
        if has_ver != 0 {
            return Err(format!("unexpected Zen bHasVersioningInfo={has_ver}"));
        }
        let hdr_size = read_u32(uasset, 4) as usize;
        let package_flags = read_u32(uasset, 16);
        let imp_pub_off = read_i32(uasset, 24) as usize;
        let imp_map_off = read_i32(uasset, 28) as usize;
        let exp_map_off = read_i32(uasset, 32) as usize;
        let exp_bundle_off = read_i32(uasset, 36) as usize;
        let dep_hdr_off = read_i32(uasset, 40) as usize;
        let dep_ent_off = read_i32(uasset, 44) as usize;
        let imp_pkg_off = read_i32(uasset, 48) as usize;

        if hdr_size >= uasset.len() || imp_pkg_off >= hdr_size || exp_map_off + 72 > exp_bundle_off {
            return Err("invalid Zen package section offsets in vanilla reference".to_string());
        }

        let imp_pub = uasset[imp_pub_off..imp_map_off].to_vec();
        let imp_map = uasset[imp_map_off..exp_map_off].to_vec();
        let exp_outer = read_u64(uasset, exp_map_off + 24);
        let exp_class = read_u64(uasset, exp_map_off + 32);
        let exp_super = read_u64(uasset, exp_map_off + 40);
        let exp_template = read_u64(uasset, exp_map_off + 48);
        let exp_flags = read_u32(uasset, exp_map_off + 64);
        let exp_filter_flags = uasset[exp_map_off + 68];

        let exp_bundle = uasset[exp_bundle_off..dep_hdr_off].to_vec();
        let dep_hdr = uasset[dep_hdr_off..dep_ent_off].to_vec();
        let dep_ent = uasset[dep_ent_off..imp_pkg_off].to_vec();
        let imp_pkg = uasset[imp_pkg_off..hdr_size].to_vec();

        let imported_package_ids = parse_imported_package_ids(&imp_pkg)?;

        let payload = &uasset[hdr_size..];
        // Locate `F6 FF FF FF 00 00 00 00` right after SequenceLength: f32.
        let marker = [0xF6u8, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00];
        let marker_pos = payload
            .windows(marker.len())
            .take(96)
            .position(|w| w == marker)
            .ok_or_else(|| "could not locate SequenceLength marker in vanilla payload".to_string())?;
        if marker_pos < 4 || marker_pos + 34 > payload.len() {
            return Err("invalid SequenceLength marker position in vanilla payload".to_string());
        }
        let seq_len_offset = marker_pos - 4;
        // Layout after marker: 8B marker + 16B SkeletonGuid + 6B flags (01 00 01 00 00 00) = 30B
        // Then 4B CompressedRawDataSize, 4B CompressedTrackToSkeletonMapTable.Num() (=0), 4B NumCurves.
        let prefix_end = marker_pos + 30;
        let payload_prefix = payload[..prefix_end].to_vec();

        Ok(Self {
            package_flags,
            imp_pub,
            imp_map,
            exp_outer,
            exp_class,
            exp_super,
            exp_template,
            exp_flags,
            exp_filter_flags,
            exp_bundle,
            dep_hdr,
            dep_ent,
            imp_pkg,
            imported_package_ids,
            payload_prefix,
            seq_len_offset,
        })
    }

    /// Extracts upper-face expression curves and upper-face wrinkle maps from a vanilla
    /// Oblivion Remastered `.uasset` and time-scales them to `target_len` seconds.
    pub fn extract_vanilla_upper_curves(
        uasset: &[u8],
        target_len: f32,
    ) -> Result<Vec<(String, FacsCurve)>, String> {
        if uasset.len() < 128 {
            return Err("vanilla uasset too small".to_string());
        }
        let hdr_size = read_u32(uasset, 4) as usize;
        if hdr_size >= uasset.len() {
            return Err("invalid Zen hdr_size".to_string());
        }
        let names = parse_namemap(uasset, hdr_size)?;
        let payload = &uasset[hdr_size..];

        let marker = [0xF6u8, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00];
        let marker_pos = payload
            .windows(8)
            .take(128)
            .position(|w| w == marker)
            .ok_or_else(|| "SequenceLength marker not found".to_string())?;
        if marker_pos < 4 || marker_pos + 42 > payload.len() {
            return Err("invalid marker position".to_string());
        }
        let en_len = read_f32(payload, marker_pos - 4);
        let prefix_end = marker_pos + 30;
        let num_curves = read_u32(payload, prefix_end + 8) as usize;
        let names_off = prefix_end + 12;
        if names_off + num_curves * 8 > payload.len() {
            return Err("truncated CompressedCurveNames".to_string());
        }

        let codec_needle = b"CurveCompressionCodec\0";
        let codec_pos = payload[names_off + num_curves * 8..]
            .windows(codec_needle.len())
            .position(|w| w == codec_needle)
            .map(|p| names_off + num_curves * 8 + p)
            .ok_or_else(|| "CurveCompressionCodec not found".to_string())?;
        let stream_len_off = codec_pos + codec_needle.len();
        if stream_len_off + 4 > payload.len() {
            return Err("truncated stream length".to_string());
        }
        let stream_len = read_u32(payload, stream_len_off) as usize;
        let stream_start = stream_len_off + 4;
        if stream_start + stream_len > payload.len() {
            return Err("truncated CompressedCurveByteStream".to_string());
        }
        let stream = &payload[stream_start..stream_start + stream_len];

        let scale = if en_len > 1e-4 {
            target_len / en_len
        } else {
            1.0
        };
        let mut out = Vec::new();

        for i in 0..num_curves {
            let name_idx = read_u32(payload, names_off + i * 8) as usize;
            let Some(name) = names.get(name_idx) else {
                continue;
            };
            if !is_vanilla_upper_face_curve(name) {
                continue;
            }
            let desc_off = i * 12;
            if desc_off + 12 > stream.len() {
                break;
            }
            let cf = stream[desc_off];
            let kf = stream[desc_off + 1];
            match cf {
                1 => {
                    // RCCF_Constant
                    let v = read_f32(stream, desc_off + 4);
                    if v.abs() >= 0.002 {
                        out.push((name.clone(), FacsCurve::Constant(v)));
                    }
                }
                2 | 3 => {
                    // RCCF_Linear (stride 4B/key) or RCCF_Cubic (stride 12B/key: value, arrive, leave)
                    let nkeys = read_i32(stream, desc_off + 4);
                    if nkeys <= 0 {
                        continue;
                    }
                    let n = nkeys as usize;
                    let data_off = read_u32(stream, desc_off + 8) as usize;
                    let time_bytes = if kf == 0 { n * 2 } else { n * 4 };
                    let val_stride = if cf == 2 { 4 } else { 12 };
                    let vals_off = data_off + time_bytes;
                    if vals_off + n * val_stride > stream.len() {
                        continue;
                    }

                    let mut times = Vec::with_capacity(n);
                    let mut values = Vec::with_capacity(n);
                    let mut max_abs = 0.0f32;
                    for k in 0..n {
                        let t_raw = if kf == 0 {
                            let u = u16::from_le_bytes([
                                stream[data_off + k * 2],
                                stream[data_off + k * 2 + 1],
                            ]);
                            (u as f32 / 65535.0) * en_len
                        } else {
                            read_f32(stream, data_off + k * 4)
                        };
                        let v = read_f32(stream, vals_off + k * val_stride);
                        if v.abs() > max_abs {
                            max_abs = v.abs();
                        }
                        times.push((t_raw * scale).clamp(0.0, target_len));
                        values.push(v);
                    }
                    if max_abs >= 0.002 {
                        out.push((name.clone(), FacsCurve::Linear { times, values }));
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    }

    /// Encodes an arbitrary list of named curves into UE 5.3
    /// `FAnimCurveCompressionCodec_CompressedRichCurve`.
    pub fn encode_named_curves(
        sequence_length: f32,
        num_frames: usize,
        curves: &[(String, FacsCurve)],
    ) -> EncodedCurveStream {
        let num_curves = curves.len();
        let desc_table_size = num_curves * 12;

        let mut key_data_bytes = 0usize;
        for (_, c) in curves {
            if let FacsCurve::Linear { times, .. } = c {
                key_data_bytes += times.len() * 8;
            }
        }

        let mut stream = Vec::with_capacity(desc_table_size + key_data_bytes);
        let mut data_off = desc_table_size as u32;

        for (_, c) in curves {
            match c {
                FacsCurve::Constant(v) => {
                    stream.push(0x01); // RCCF_Constant
                    stream.push(0x01); // RCKTCF_float32
                    stream.push(0x04); // RCCE_Constant
                    stream.push(0x04); // RCCE_Constant
                    stream.extend_from_slice(&v.to_le_bytes());
                    stream.extend_from_slice(&data_off.to_le_bytes());
                }
                FacsCurve::Linear { times, .. } => {
                    let n = times.len() as i32;
                    stream.push(0x02); // RCCF_Linear
                    stream.push(0x01); // RCKTCF_float32
                    stream.push(0x04); // RCCE_Constant
                    stream.push(0x04); // RCCE_Constant
                    stream.extend_from_slice(&n.to_le_bytes());
                    stream.extend_from_slice(&data_off.to_le_bytes());
                    data_off += (times.len() as u32) * 8;
                }
            }
        }

        for (_, c) in curves {
            if let FacsCurve::Linear { times, values } = c {
                for &t in times {
                    stream.extend_from_slice(&t.to_le_bytes());
                }
                for &v in values {
                    stream.extend_from_slice(&v.to_le_bytes());
                }
            }
        }

        let curve_names: Vec<String> = curves.iter().map(|(n, _)| n.clone()).collect();
        let curve_name_hashes: Vec<u64> = curve_names.iter().map(|n| ue_name_hash(n)).collect();
        let compressed_raw_data_size =
            (num_curves as u32) * (192 + (num_frames as u32) * 28);

        EncodedCurveStream {
            sequence_length,
            compressed_raw_data_size,
            curve_names,
            curve_name_hashes,
            stream_bytes: stream,
        }
    }

    /// Encodes a `FacsAnimation` (40 `.lip`-driven curves) into UE 5.3
    /// `FAnimCurveCompressionCodec_CompressedRichCurve`.
    pub fn encode_curves(anim: &FacsAnimation) -> EncodedCurveStream {
        assert_eq!(anim.curves.len(), NUM_FACS_CURVES);
        let named: Vec<(String, FacsCurve)> = FACS_CURVE_NAMES
            .iter()
            .zip(anim.curves.iter())
            .map(|(&n, c)| (n.to_string(), c.clone()))
            .collect();
        Self::encode_named_curves(anim.sequence_length, anim.num_frames, &named)
    }

    /// Combines German `.lip`-driven lower-face curves (`jaw*`, `mouth*`, `tongue*`) with
    /// time-scaled vanilla upper-face expression curves & upper-face wrinkle maps.
    pub fn encode_hybrid_curves(
        anim: &FacsAnimation,
        vanilla_upper: Vec<(String, FacsCurve)>,
    ) -> EncodedCurveStream {
        assert_eq!(anim.curves.len(), NUM_FACS_CURVES);
        let has_vanilla_brows = vanilla_upper
            .iter()
            .any(|(n, _)| n.starts_with("CTRL_expressions_brow"));

        let mut merged: Vec<(String, FacsCurve)> =
            Vec::with_capacity(NUM_FACS_CURVES + vanilla_upper.len());
        let mut seen: HashSet<String> = HashSet::with_capacity(NUM_FACS_CURVES + vanilla_upper.len());

        // 1. German .lip curves (skip .lip browRaise 0..4 when vanilla provides real brow curves).
        let start_idx = if has_vanilla_brows { 4 } else { 0 };
        for i in start_idx..NUM_FACS_CURVES {
            let name = FACS_CURVE_NAMES[i].to_string();
            if seen.insert(name.clone()) {
                merged.push((name, anim.curves[i].clone()));
            }
        }

        // 2. Time-scaled vanilla upper-face expression & wrinkle-map curves.
        for (name, curve) in vanilla_upper {
            if seen.insert(name.clone()) {
                merged.push((name, curve));
            }
        }

        Self::encode_named_curves(anim.sequence_length, anim.num_frames, &merged)
    }

    /// Serializes a complete UE 5.3 Zen `.uasset` package for the given target package path,
    /// asset name, and pre-encoded curve stream.
    pub fn build_uasset(
        &self,
        package_path: &str,
        asset_name: &str,
        curves: &EncodedCurveStream,
    ) -> Vec<u8> {
        let (asset_base, asset_num) = split_fname_number(asset_name);
        let (pkg_base, pkg_num) = split_fname_number(package_path);

        let num_curves = curves.curve_names.len();
        let asset_name_idx = num_curves as u32;
        let pkg_name_idx = (num_curves + 1) as u32;
        let num_names = num_curves + 2;

        // 1. Build NameMap (batch format: count, str_bytes, hash_ver, hashes[], headers[], strings[]).
        let mut str_bytes = 0usize;
        for n in &curves.curve_names {
            str_bytes += n.len();
        }
        str_bytes += asset_base.len() + pkg_base.len();

        let mut name_map = Vec::with_capacity(16 + num_names * 10 + str_bytes);
        name_map.extend_from_slice(&(num_names as u32).to_le_bytes());
        name_map.extend_from_slice(&(str_bytes as u32).to_le_bytes());
        name_map.extend_from_slice(&NAME_HASH_VERSION.to_le_bytes());

        for &h in &curves.curve_name_hashes {
            name_map.extend_from_slice(&h.to_le_bytes());
        }
        name_map.extend_from_slice(&ue_name_hash(asset_base).to_le_bytes());
        name_map.extend_from_slice(&ue_name_hash(pkg_base).to_le_bytes());

        // 2-byte big-endian length headers (bit 15 = 0 for UTF-8/ASCII).
        for n in &curves.curve_names {
            let l = n.len() as u16;
            name_map.push((l >> 8) as u8);
            name_map.push((l & 0xFF) as u8);
        }
        for s in [asset_base, pkg_base] {
            let l = s.len() as u16;
            name_map.push((l >> 8) as u8);
            name_map.push((l & 0xFF) as u8);
        }
        for n in &curves.curve_names {
            name_map.extend_from_slice(n.as_bytes());
        }
        name_map.extend_from_slice(asset_base.as_bytes());
        name_map.extend_from_slice(pkg_base.as_bytes());

        // UE 5.3 Zen header has 8 zero bytes (BulkDataMap / Pad) between NameMap and ImportedPublicExportHashes.
        let pad_after_names = 8usize;

        let summary_size = 52usize;
        let imp_pub_off = summary_size + name_map.len() + pad_after_names;
        let imp_map_off = imp_pub_off + self.imp_pub.len();
        let exp_map_off = imp_map_off + self.imp_map.len();
        let exp_bundle_off = exp_map_off + 72;
        let dep_hdr_off = exp_bundle_off + self.exp_bundle.len();
        let dep_ent_off = dep_hdr_off + self.dep_hdr.len();
        let imp_pkg_off = dep_ent_off + self.dep_ent.len();
        let hdr_size = imp_pkg_off + self.imp_pkg.len();

        // 2. Build Export[0] payload (UAnimSequence).
        let payload_len = self.payload_prefix.len()
            + 4 // CompressedRawDataSize
            + 4 // CompressedTrackToSkeletonMapTable.Num() = 0
            + 4 // CompressedCurveNames.Num()
            + num_curves * 8
            + 12 // empty bone codec / byte stream (3 x u32 = 0)
            + 4 + CURVE_CODEC_PATH.len()
            + 4 + curves.stream_bytes.len()
            + 4 // trailing flag (1)
            + 4; // PACKAGE_FILE_TAG

        // CookedSerialSize in ExportMap excludes the final 4-byte PACKAGE_FILE_TAG.
        let cooked_serial_size = (payload_len - 4) as u64;
        // CookedHeaderSize in ZenSummary is an informational legacy offset; hdr_size + 680 matches vanilla.
        let cooked_header_size = (hdr_size + 680) as u32;

        let mut out = Vec::with_capacity(hdr_size + payload_len);

        // FZenPackageSummary (52 bytes)
        out.extend_from_slice(&0u32.to_le_bytes()); // bHasVersioningInfo = 0
        out.extend_from_slice(&(hdr_size as u32).to_le_bytes());
        out.extend_from_slice(&pkg_name_idx.to_le_bytes()); // FMappedName.Index
        out.extend_from_slice(&pkg_num.to_le_bytes()); // FMappedName.Number
        out.extend_from_slice(&self.package_flags.to_le_bytes());
        out.extend_from_slice(&cooked_header_size.to_le_bytes());
        out.extend_from_slice(&(imp_pub_off as i32).to_le_bytes());
        out.extend_from_slice(&(imp_map_off as i32).to_le_bytes());
        out.extend_from_slice(&(exp_map_off as i32).to_le_bytes());
        out.extend_from_slice(&(exp_bundle_off as i32).to_le_bytes());
        out.extend_from_slice(&(dep_hdr_off as i32).to_le_bytes());
        out.extend_from_slice(&(dep_ent_off as i32).to_le_bytes());
        out.extend_from_slice(&(imp_pkg_off as i32).to_le_bytes());

        // NameMap + 8-byte pad
        out.extend_from_slice(&name_map);
        out.extend_from_slice(&[0u8; 8]);

        // ImportedPublicExportHashes + ImportMap
        out.extend_from_slice(&self.imp_pub);
        out.extend_from_slice(&self.imp_map);

        // ExportMap[0] (72 bytes)
        let pub_hash = ue_package_id(asset_name);
        out.extend_from_slice(&0u64.to_le_bytes()); // CookedSerialOffset = 0
        out.extend_from_slice(&cooked_serial_size.to_le_bytes());
        out.extend_from_slice(&asset_name_idx.to_le_bytes()); // ObjectName.Index
        out.extend_from_slice(&asset_num.to_le_bytes()); // ObjectName.Number
        out.extend_from_slice(&self.exp_outer.to_le_bytes());
        out.extend_from_slice(&self.exp_class.to_le_bytes());
        out.extend_from_slice(&self.exp_super.to_le_bytes());
        out.extend_from_slice(&self.exp_template.to_le_bytes());
        out.extend_from_slice(&pub_hash.to_le_bytes());
        out.extend_from_slice(&self.exp_flags.to_le_bytes());
        out.push(self.exp_filter_flags);
        out.extend_from_slice(&[0u8; 3]); // pad

        // ExportBundleEntries + DependencyBundleHeaders + DependencyBundleEntries + ImportedPackageNames
        out.extend_from_slice(&self.exp_bundle);
        out.extend_from_slice(&self.dep_hdr);
        out.extend_from_slice(&self.dep_ent);
        out.extend_from_slice(&self.imp_pkg);
        debug_assert_eq!(out.len(), hdr_size);

        // Export[0] Payload (UAnimSequence)
        let payload_start = out.len();
        out.extend_from_slice(&self.payload_prefix);
        out[payload_start + self.seq_len_offset..payload_start + self.seq_len_offset + 4]
            .copy_from_slice(&curves.sequence_length.to_le_bytes());

        out.extend_from_slice(&curves.compressed_raw_data_size.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // 0 bone tracks
        out.extend_from_slice(&(num_curves as u32).to_le_bytes());
        for i in 0..num_curves as u32 {
            out.extend_from_slice(&i.to_le_bytes()); // FName Index
            out.extend_from_slice(&0u32.to_le_bytes()); // FName Number = 0
        }
        // Empty bone compression codec & byte stream (3 x u32 = 0)
        out.extend_from_slice(&[0u8; 12]);
        // Curve compression codec FString
        out.extend_from_slice(&(CURVE_CODEC_PATH.len() as i32).to_le_bytes());
        out.extend_from_slice(CURVE_CODEC_PATH);
        // CompressedCurveByteStream
        out.extend_from_slice(&(curves.stream_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&curves.stream_bytes);
        // Trailing flag + PACKAGE_FILE_TAG
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&PACKAGE_FILE_TAG.to_le_bytes());

        out
    }
}

/// Splits a UE5 `FName` string into `(base, number)` following UE5's `_N` numbering convention:
/// `"A_foo_1"` -> `("A_foo", 2)`, `"A_foo_0"` -> `("A_foo", 1)`, `"A_foo"` -> `("A_foo", 0)`.
/// Leading zeros like `"A_foo_01"` are NOT split (kept as `("A_foo_01", 0)`).
pub fn split_fname_number(s: &str) -> (&str, u32) {
    if let Some(pos) = s.rfind('_') {
        let suffix = &s[pos + 1..];
        if !suffix.is_empty()
            && suffix.bytes().all(|b| b.is_ascii_digit())
            && (suffix.len() == 1 || !suffix.starts_with('0'))
        {
            if let Ok(n) = suffix.parse::<u32>() {
                if let Some(num) = n.checked_add(1) {
                    return (&s[..pos], num);
                }
            }
        }
    }
    (s, 0)
}

/// Parses the `ImportedPackageNames` NameBatch section of a Zen header and returns
/// the `FPackageId` for each imported package.
fn parse_imported_package_ids(imp_pkg: &[u8]) -> Result<Vec<u64>, String> {
    if imp_pkg.len() < 16 {
        return Err("ImportedPackageNames section too small".to_string());
    }
    let count = read_u32(imp_pkg, 0) as usize;
    let headers_off = 16 + count * 8;
    let strs_off = headers_off + count * 2;
    if strs_off > imp_pkg.len() {
        return Err("truncated ImportedPackageNames headers".to_string());
    }
    let mut cur = strs_off;
    let mut ids = Vec::with_capacity(count);
    for i in 0..count {
        let b0 = imp_pkg[headers_off + i * 2];
        let b1 = imp_pkg[headers_off + i * 2 + 1];
        let len = (((b0 & 0x7F) as usize) << 8) | (b1 as usize);
        if cur + len > imp_pkg.len() {
            return Err("truncated ImportedPackageNames string".to_string());
        }
        let s = std::str::from_utf8(&imp_pkg[cur..cur + len])
            .map_err(|_| "non-UTF8 imported package name".to_string())?;
        cur += len;
        ids.push(ue_package_id(s));
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_split_fname_number() {
        assert_eq!(
            split_fname_number("A_generic_hello_0003aaa9_1"),
            ("A_generic_hello_0003aaa9", 2)
        );
        assert_eq!(split_fname_number("A_test_0"), ("A_test", 1));
        assert_eq!(split_fname_number("A_test_01"), ("A_test_01", 0));
        assert_eq!(split_fname_number("A_test"), ("A_test", 0));
        assert_eq!(
            split_fname_number("/Game/Art/A_generic_hello_0003aaa9_12"),
            ("/Game/Art/A_generic_hello_0003aaa9", 13)
        );
    }

    #[test]
    fn test_encode_curves_layout() {
        let mut curves = vec![FacsCurve::Constant(0.0); NUM_FACS_CURVES];
        curves[4] = FacsCurve::Linear {
            times: vec![0.0, 0.1, 0.2],
            values: vec![0.0, 0.8, 0.0],
        };
        let anim = FacsAnimation {
            sequence_length: 0.2,
            num_frames: 7,
            curves,
        };
        let enc = ZenAnimTemplate::encode_curves(&anim);
        // 40 * 12 = 480 bytes descriptor table + 3 * 8 = 24 bytes linear key data
        assert_eq!(enc.stream_bytes.len(), NUM_FACS_CURVES * 12 + 24);
        assert_eq!(enc.stream_bytes[4 * 12], 0x02); // RCCF_Linear
        assert_eq!(enc.stream_bytes[0], 0x01); // RCCF_Constant
    }
}
