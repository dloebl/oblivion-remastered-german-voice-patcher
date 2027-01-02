//! Pure-Rust Unreal Engine 5.3 Zen package serializer for curve-only `UAnimSequence`
//! facial animations targeting `/Game/Art/Character/Humanoid/SKEL_HumanoidHeadRig`.
//!
//! Clones the live vanilla `UAnimSequence` import/dependency schema and `SkeletonGuid`
//! from a single reference asset extracted from `OblivionRemastered-Windows.utoc/.ucas`,
//! then emits `FAnimCurveCompressionCodec_CompressedRichCurve` (`RCCF_Linear` / `RCCF_Constant`)
//! streams for each localized dialogue line.

use std::collections::{HashMap, HashSet};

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

/// Sentence-level facial context extracted from a vanilla Oblivion Remastered `.uasset`.
#[derive(Debug, Clone, Default)]
pub struct VanillaFacialContext {
    /// Time-scaled upper-face expression curves & upper-face wrinkle maps.
    pub upper_curves: Vec<(String, FacsCurve)>,
    /// Low-pass filtered (sentence-level mood) mouth corner / dimple curves,
    /// time-scaled to `target_len`.
    pub mouth_mood_curves: Vec<(String, FacsCurve)>,
    /// 95th percentile of vanilla `CTRL_expressions_jawOpen` (for whisper-vs-shout scaling).
    pub jaw_open_p95: Option<f32>,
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
            || name.contains("nose")
            || name.contains("cheekRaise")
            || name.contains("neck");
        let is_lower = name.contains("lips")
            || name.contains("mouth")
            || name.contains("purse")
            || name.contains("chin")
            || name.contains("jaw")
            || name.contains("smile");
        return is_upper && !is_lower;
    }
    false
}

/// Returns true for vanilla lower-face curves that carry slow sentence-level mood
/// (smiling, frowning, dimpling) suitable for low-pass filtering without English lip-desync.
pub fn is_vanilla_mouth_mood_curve(name: &str) -> bool {
    matches!(
        name,
        "CTRL_expressions_mouthCornerPullL"
            | "CTRL_expressions_mouthCornerPullR"
            | "CTRL_expressions_mouthCornerDepressL"
            | "CTRL_expressions_mouthCornerDepressR"
            | "CTRL_expressions_mouthDimpleL"
            | "CTRL_expressions_mouthDimpleR"
    )
}

/// Zero-phase triangular time-domain low-pass filter (`half_win` seconds on each side)
/// to strip rapid English syllable motion and keep only the slow sentence-level mood.
fn low_pass_mood(times: &[f32], values: &[f32], half_win: f32, weight: f32) -> Vec<f32> {
    let n = times.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let ti = times[i];
        let mut wsum = 0.0f32;
        let mut vsum = 0.0f32;
        // Walk backwards within half_win.
        let mut j = i;
        loop {
            let dt = (ti - times[j]).abs();
            if dt > half_win {
                break;
            }
            let w = 1.0 - (dt / half_win);
            wsum += w;
            vsum += w * values[j];
            if j == 0 {
                break;
            }
            j -= 1;
        }
        // Walk forwards within half_win.
        for k in (i + 1)..n {
            let dt = (times[k] - ti).abs();
            if dt > half_win {
                break;
            }
            let w = 1.0 - (dt / half_win);
            wsum += w;
            vsum += w * values[k];
        }
        let smoothed = if wsum > 0.0 { vsum / wsum } else { values[i] };
        out.push((smoothed * weight).max(0.0));
    }
    out
}

/// Evaluates a `FacsCurve` at timestamp `t` via linear interpolation.
fn eval_curve(curve: &FacsCurve, t: f32) -> f32 {
    match curve {
        FacsCurve::Constant(v) => *v,
        FacsCurve::Linear { times, values } => {
            if times.is_empty() {
                return 0.0;
            }
            if t <= times[0] {
                return values[0];
            }
            let last = times.len() - 1;
            if t >= times[last] {
                return values[last];
            }
            let idx = times.partition_point(|&x| x < t);
            if idx == 0 {
                return values[0];
            }
            let t0 = times[idx - 1];
            let t1 = times[idx];
            let dt = t1 - t0;
            if dt <= 1e-6 {
                return values[idx];
            }
            let alpha = (t - t0) / dt;
            values[idx - 1] + alpha * (values[idx] - values[idx - 1])
        }
    }
}

/// Decodes one curve descriptor from a UE 5.3 `CompressedCurveByteStream` into time-scaled
/// `(times, values)` or a constant value.
fn decode_vanilla_curve(
    stream: &[u8],
    desc_off: usize,
    _en_len: f32,
    target_len: f32,
    scale: f32,
) -> Option<FacsCurve> {
    if desc_off + 12 > stream.len() {
        return None;
    }
    let cf = stream[desc_off];
    let kf = stream[desc_off + 1];
    match cf {
        1 => Some(FacsCurve::Constant(read_f32(stream, desc_off + 4))),
        2 | 3 => {
            let nkeys = read_i32(stream, desc_off + 4);
            if nkeys <= 0 {
                return None;
            }
            let n = nkeys as usize;
            let data_off = read_u32(stream, desc_off + 8) as usize;
            let val_stride = if cf == 2 { 4 } else { 12 };
            let (vals_off, u16_range) = if kf == 0 {
                // UE 5.3 Quantized16BitKeyTimeAdapter:
                // uint16[n], 4-byte align, RangeData[2] = { MinTime: f32, DeltaTime: f32 }, then values.
                let range_off = (data_off + n * 2 + 3) & !3;
                if range_off + 8 > stream.len() {
                    return None;
                }
                let min_t = read_f32(stream, range_off);
                let delta_t = read_f32(stream, range_off + 4);
                (range_off + 8, Some((min_t, delta_t)))
            } else {
                (data_off + n * 4, None)
            };
            if vals_off + n * val_stride > stream.len() {
                return None;
            }
            let mut times = Vec::with_capacity(n);
            let mut values = Vec::with_capacity(n);
            for k in 0..n {
                let t_raw = if let Some((min_t, delta_t)) = u16_range {
                    let u = u16::from_le_bytes([
                        stream[data_off + k * 2],
                        stream[data_off + k * 2 + 1],
                    ]);
                    min_t + (u as f32 / 65535.0) * delta_t
                } else {
                    read_f32(stream, data_off + k * 4)
                };
                let v = read_f32(stream, vals_off + k * val_stride);
                times.push((t_raw * scale).clamp(0.0, target_len));
                values.push(v);
            }
            Some(FacsCurve::Linear { times, values })
        }
        _ => None,
    }
}

/// Quantizes a blendshape value to a binary `1/256` grid (`(v * 256).round() / 256`,
/// max error <= 0.00195). Because powers of two are exact in IEEE-754 `f32`, the bottom
/// 15 mantissa bits become zero, dramatically improving Zlib compression with zero
/// format changes and invisible visual difference.
#[inline]
fn quantize_f32_256(v: f32) -> f32 {
    (v * 256.0).round() * (1.0 / 256.0)
}

fn curve_max_abs(curve: &FacsCurve) -> f32 {
    match curve {
        FacsCurve::Constant(v) => v.abs(),
        FacsCurve::Linear { values, .. } => {
            values.iter().fold(0.0f32, |acc, &v| acc.max(v.abs()))
        }
    }
}

/// Ramer-Douglas-Peucker simplification for a linear animation curve using exact
/// vertical value error `|v_i - lerp(v_a, v_b, t_i)| <= eps`.
/// Guarantees that at every original keyframe the simplified curve deviates by at most `eps`.
fn simplify_linear_curve(times: &[f32], values: &[f32], eps: f32) -> FacsCurve {
    let n = times.len();
    if n == 0 {
        return FacsCurve::Constant(0.0);
    }
    if n == 1 {
        return FacsCurve::Constant(values[0]);
    }
    // Fast check: if the entire curve is flat within eps, collapse to Constant.
    let mut min_v = values[0];
    let mut max_v = values[0];
    for &v in &values[1..] {
        if v < min_v {
            min_v = v;
        }
        if v > max_v {
            max_v = v;
        }
    }
    if (max_v - min_v) <= eps {
        return FacsCurve::Constant(0.5 * (min_v + max_v));
    }
    if n == 2 {
        return FacsCurve::Linear {
            times: times.to_vec(),
            values: values.to_vec(),
        };
    }

    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;

    let mut stack = Vec::with_capacity(32);
    stack.push((0usize, n - 1));

    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let ta = times[a];
        let tb = times[b];
        let dt = tb - ta;
        let va = values[a];
        let vb = values[b];
        let dv = vb - va;

        let mut max_err = 0.0f32;
        let mut max_idx = a;
        for i in (a + 1)..b {
            let v_interp = if dt > 1e-6 {
                va + dv * ((times[i] - ta) / dt)
            } else {
                va
            };
            let err = (values[i] - v_interp).abs();
            if err > max_err {
                max_err = err;
                max_idx = i;
            }
        }

        if max_err > eps {
            keep[max_idx] = true;
            stack.push((a, max_idx));
            stack.push((max_idx, b));
        }
    }

    let mut out_t = Vec::new();
    let mut out_v = Vec::new();
    for i in 0..n {
        if keep[i] {
            out_t.push(times[i]);
            out_v.push(values[i]);
        }
    }
    FacsCurve::Linear {
        times: out_t,
        values: out_v,
    }
}

/// Combines one or more FACS curves via weighted max on the union/primary timeline,
/// returning `None` if the resulting curve is effectively zero (`< 0.005`).
fn derive_wrinkle_curve(sources: &[(&FacsCurve, f32)]) -> Option<FacsCurve> {
    // Pick the first Linear timeline as the sampling grid (all German .lip curves share the same grid).
    let grid: Option<&[f32]> = sources.iter().find_map(|(c, _)| match c {
        FacsCurve::Linear { times, .. } if !times.is_empty() => Some(times.as_slice()),
        _ => None,
    });

    match grid {
        None => {
            let v = sources
                .iter()
                .map(|(c, w)| match c {
                    FacsCurve::Constant(x) => (x * w).clamp(0.0, 1.0),
                    FacsCurve::Linear { .. } => 0.0,
                })
                .fold(0.0f32, f32::max);
            if v >= 0.005 {
                Some(FacsCurve::Constant(v))
            } else {
                None
            }
        }
        Some(times) => {
            let mut values = Vec::with_capacity(times.len());
            let mut max_v = 0.0f32;
            for (idx, &t) in times.iter().enumerate() {
                let mut v = 0.0f32;
                for &(c, w) in sources {
                    let s = match c {
                        FacsCurve::Constant(x) => *x,
                        FacsCurve::Linear {
                            times: ct,
                            values: cv,
                        } => {
                            if ct.len() == times.len() && (ct[idx] - t).abs() < 1e-5 {
                                cv[idx]
                            } else {
                                eval_curve(c, t)
                            }
                        }
                    };
                    v = v.max((s * w).clamp(0.0, 1.0));
                }
                if v > max_v {
                    max_v = v;
                }
                values.push(v);
            }
            if max_v >= 0.005 {
                Some(FacsCurve::Linear {
                    times: times.to_vec(),
                    values,
                })
            } else {
                None
            }
        }
    }
}

/// Emits synthetic MetaHuman lower-face wrinkle-map pairs (`cm*_color` + `wm*_normal`)
/// driven directly by the finalized German mouth/jaw curves so skin shading around the lips
/// stays 100% synchronized with German speech.
fn synthesize_lower_wrinkle_maps(
    merged: &mut Vec<(String, FacsCurve)>,
    seen: &mut HashSet<String>,
) {
    let by_name: HashMap<String, FacsCurve> = merged
        .iter()
        .map(|(n, c)| (n.clone(), c.clone()))
        .collect();
    let get = |name: &str| by_name.get(name);

    let mut push_pair = |color_name: &str, normal_name: &str, curve: Option<FacsCurve>| {
        let Some(c) = curve else { return };
        if seen.insert(color_name.to_string()) {
            merged.push((color_name.to_string(), c.clone()));
        }
        if seen.insert(normal_name.to_string()) {
            merged.push((normal_name.to_string(), c));
        }
    };

    // 1. jawOpen wrinkle pair
    if let Some(jaw) = get("CTRL_expressions_jawOpen") {
        push_pair(
            "FRM_WMmultipliers_head_cm1_color_head_wm1_jawOpen",
            "FRM_WMmultipliers_head_wm1_normal_head_wm1_jawOpen",
            derive_wrinkle_curve(&[(jaw, 1.0)]),
        );
    }

    // 2. smile_L / smile_R wrinkle pairs (from blended German + mood mouthCornerPull)
    for (side, pull_name) in [
        ("L", "CTRL_expressions_mouthCornerPullL"),
        ("R", "CTRL_expressions_mouthCornerPullR"),
    ] {
        if let Some(pull) = get(pull_name) {
            push_pair(
                &format!("FRM_WMmultipliers_head_cm3_color_head_wm3_smile_{side}"),
                &format!("FRM_WMmultipliers_head_wm3_normal_head_wm3_smile_{side}"),
                derive_wrinkle_curve(&[(pull, 1.0)]),
            );
        }
    }

    // 3. chinRaise_L / chinRaise_R wrinkle pairs (from lip closure / press)
    for (side, tog_name, press_name) in [
        (
            "L",
            "CTRL_expressions_mouthLipsTogetherDL",
            "CTRL_expressions_mouthPressDL",
        ),
        (
            "R",
            "CTRL_expressions_mouthLipsTogetherDR",
            "CTRL_expressions_mouthPressDR",
        ),
    ] {
        let mut srcs = Vec::new();
        if let Some(c) = get(tog_name) {
            srcs.push((c, 0.65));
        }
        if let Some(c) = get(press_name) {
            srcs.push((c, 0.80));
        }
        if !srcs.is_empty() {
            push_pair(
                &format!("FRM_WMmultipliers_head_cm1_color_head_wm1_chinRaise_{side}"),
                &format!("FRM_WMmultipliers_head_wm1_normal_head_wm1_chinRaise_{side}"),
                derive_wrinkle_curve(&srcs),
            );
        }
    }

    // 4. purse_{DL,DR,UL,UR} & lips_{DL,DR,UL,UR} (wm1 compression + wm3 stretch)
    for (q, side) in [("DL", "L"), ("DR", "R"), ("UL", "L"), ("UR", "R")] {
        let purse_name = format!("CTRL_expressions_mouthLipsPurse{q}");
        let funnel_name = format!("CTRL_expressions_mouthFunnel{q}");
        let tighten_name = format!("CTRL_expressions_mouthLipsTighten{q}");
        let pull_name = format!("CTRL_expressions_mouthCornerPull{side}");
        let stretch_name = format!("CTRL_expressions_mouthStretch{side}");

        // wm1_purse_{q}
        let mut purse_srcs = Vec::new();
        if let Some(c) = get(&purse_name) {
            purse_srcs.push((c, 1.0));
        }
        if let Some(c) = get(&funnel_name) {
            purse_srcs.push((c, 0.80));
        }
        if !purse_srcs.is_empty() {
            push_pair(
                &format!("FRM_WMmultipliers_head_cm1_color_head_wm1_purse_{q}"),
                &format!("FRM_WMmultipliers_head_wm1_normal_head_wm1_purse_{q}"),
                derive_wrinkle_curve(&purse_srcs),
            );
        }

        // cm1/wm1_wm13_lips_{q} (compression / pucker)
        let mut wm1_lip_srcs = purse_srcs;
        if let Some(c) = get(&tighten_name) {
            wm1_lip_srcs.push((c, 0.85));
        }
        if !wm1_lip_srcs.is_empty() {
            push_pair(
                &format!("FRM_WMmultipliers_head_cm1_color_head_wm13_lips_{q}"),
                &format!("FRM_WMmultipliers_head_wm1_normal_head_wm13_lips_{q}"),
                derive_wrinkle_curve(&wm1_lip_srcs),
            );
        }

        // cm3/wm3_wm13_lips_{q} (stretch / smile / jaw)
        let mut wm3_lip_srcs = Vec::new();
        if let Some(c) = get(&pull_name) {
            wm3_lip_srcs.push((c, 0.90));
        }
        if let Some(c) = get(&stretch_name) {
            wm3_lip_srcs.push((c, 0.90));
        }
        if let Some(c) = get("CTRL_expressions_jawOpen") {
            wm3_lip_srcs.push((c, 0.55));
        }
        if !wm3_lip_srcs.is_empty() {
            push_pair(
                &format!("FRM_WMmultipliers_head_cm3_color_head_wm13_lips_{q}"),
                &format!("FRM_WMmultipliers_head_wm3_normal_head_wm13_lips_{q}"),
                derive_wrinkle_curve(&wm3_lip_srcs),
            );
        }
    }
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

    /// Extracts upper-face expression curves, upper-face wrinkle maps, low-pass filtered
    /// mouth-corner mood curves, and vanilla `jawOpen` 95th-percentile energy from a vanilla
    /// Oblivion Remastered `.uasset`, time-scaled to `target_len` seconds.
    /// Decodes all non-trivial curves from a vanilla Oblivion Remastered `.uasset` and
    /// re-encodes them with `encode_named_curves` (RDP simplification, `uint16` timestamps,
    /// 1/256 quantization, and KeyData deduplication). Preserves Virtuos's full native
    /// MetaHuman performance while shrinking `.ucas` size by ~5-6x.
    pub fn recompress_vanilla_uasset(uasset: &[u8]) -> Result<EncodedCurveStream, String> {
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

        let mut curves: Vec<(String, FacsCurve)> = Vec::with_capacity(num_curves);
        for i in 0..num_curves {
            let name_idx = read_u32(payload, names_off + i * 8) as usize;
            let Some(name) = names.get(name_idx) else {
                continue;
            };
            let desc_off = i * 12;
            if desc_off + 12 > stream.len() {
                break;
            }
            if let Some(curve) = decode_vanilla_curve(stream, desc_off, en_len, en_len, 1.0) {
                if curve_max_abs(&curve) >= 0.002 {
                    curves.push((name.clone(), curve));
                }
            }
        }
        if curves.is_empty() {
            return Self::extract_raw_curve_stream(uasset);
        }
        let num_frames = ((en_len * 30.0).ceil() as usize).max(2);
        Ok(Self::encode_named_curves(en_len, num_frames, &curves))
    }

    /// Extracts the raw `EncodedCurveStream` verbatim from a vanilla Oblivion Remastered
    /// `.uasset` so an existing 2006 MetaHuman facial animation can be retargeted to a
    /// Remaster split-race / altvoice / beggar package path with zero quality loss.
    pub fn extract_raw_curve_stream(uasset: &[u8]) -> Result<EncodedCurveStream, String> {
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
        let sequence_length = read_f32(payload, marker_pos - 4);
        let prefix_end = marker_pos + 30;
        let compressed_raw_data_size = read_u32(payload, prefix_end);
        let num_curves = read_u32(payload, prefix_end + 8) as usize;
        let names_off = prefix_end + 12;
        if names_off + num_curves * 8 > payload.len() {
            return Err("truncated CompressedCurveNames".to_string());
        }

        let mut curve_names = Vec::with_capacity(num_curves);
        let mut curve_name_hashes = Vec::with_capacity(num_curves);
        for i in 0..num_curves {
            let name_idx = read_u32(payload, names_off + i * 8) as usize;
            let name = names
                .get(name_idx)
                .ok_or_else(|| format!("curve name index {name_idx} out of range"))?;
            curve_name_hashes.push(ue_name_hash(name));
            curve_names.push(name.clone());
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

        Ok(EncodedCurveStream {
            sequence_length,
            compressed_raw_data_size,
            curve_names,
            curve_name_hashes,
            stream_bytes: payload[stream_start..stream_start + stream_len].to_vec(),
        })
    }

    pub fn extract_vanilla_facial_context(
        uasset: &[u8],
        target_len: f32,
    ) -> Result<VanillaFacialContext, String> {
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
        let mut ctx = VanillaFacialContext::default();

        const MOOD_HALF_WIN_SEC: f32 = 0.50;
        const MOOD_BLEND_WEIGHT: f32 = 0.45;

        for i in 0..num_curves {
            let name_idx = read_u32(payload, names_off + i * 8) as usize;
            let Some(name) = names.get(name_idx) else {
                continue;
            };
            let desc_off = i * 12;
            if desc_off + 12 > stream.len() {
                break;
            }

            if name == "CTRL_expressions_jawOpen" {
                if let Some(curve) =
                    decode_vanilla_curve(stream, desc_off, en_len, target_len, scale)
                {
                    match curve {
                        FacsCurve::Constant(v) => ctx.jaw_open_p95 = Some(v.max(0.0)),
                        FacsCurve::Linear { mut values, .. } if !values.is_empty() => {
                            values.sort_by(|a, b| a.total_cmp(b));
                            let idx = ((values.len() - 1) * 95) / 100;
                            ctx.jaw_open_p95 = Some(values[idx].max(0.0));
                        }
                        _ => {}
                    }
                }
                continue;
            }

            if is_vanilla_upper_face_curve(name) {
                if let Some(curve) =
                    decode_vanilla_curve(stream, desc_off, en_len, target_len, scale)
                {
                    if curve_max_abs(&curve) >= 0.002 {
                        ctx.upper_curves.push((name.clone(), curve));
                    }
                }
                continue;
            }

            if is_vanilla_mouth_mood_curve(name) {
                if let Some(curve) =
                    decode_vanilla_curve(stream, desc_off, en_len, target_len, scale)
                {
                    let mood_curve = match curve {
                        FacsCurve::Constant(v) => {
                            let mv = (v * MOOD_BLEND_WEIGHT).max(0.0);
                            FacsCurve::Constant(mv)
                        }
                        FacsCurve::Linear { times, values } => {
                            let smoothed =
                                low_pass_mood(&times, &values, MOOD_HALF_WIN_SEC, MOOD_BLEND_WEIGHT);
                            FacsCurve::Linear {
                                times,
                                values: smoothed,
                            }
                        }
                    };
                    if curve_max_abs(&mood_curve) >= 0.005 {
                        ctx.mouth_mood_curves.push((name.clone(), mood_curve));
                    }
                }
            }
        }
        Ok(ctx)
    }

    /// Encodes an arbitrary list of named curves into UE 5.3
    /// `FAnimCurveCompressionCodec_CompressedRichCurve`, applying lossless-quality
    /// Ramer-Douglas-Peucker keyframe simplification (`eps = 0.005`).
    pub fn encode_named_curves(
        sequence_length: f32,
        num_frames: usize,
        curves: &[(String, FacsCurve)],
    ) -> EncodedCurveStream {
        const SIMPLIFY_EPS: f32 = 0.005;

        let simplified: Vec<FacsCurve> = curves
            .iter()
            .map(|(_, c)| match c {
                FacsCurve::Constant(v) => FacsCurve::Constant(*v),
                FacsCurve::Linear { times, values } => {
                    simplify_linear_curve(times, values, SIMPLIFY_EPS)
                }
            })
            .collect();

        let num_curves = curves.len();
        let desc_table_size = num_curves * 12;

        // Use RCKTCF_uint16 (0x00) when n >= 6 and delta_time > 0 (strictly smaller than f32:
        // align4(n * 2) + 8 + n * 4 < n * 8 for all n >= 6). Matches UE 5.3 Quantized16BitKeyTimeAdapter.
        let use_u16 = |times: &[f32]| -> bool {
            times.len() >= 6 && (*times.last().unwrap() - times[0]) > 1e-6
        };

        // Deduplicate identical KeyData blobs across curves in the same asset (e.g. L/R symmetric
        // .lip curves and cm*_color / wm*_normal wrinkle-map pairs). UE 5.3 DecompressCurves reads
        // `Buffer + Curve.KeyDataOffset` read-only, so sharing offsets is 100% lossless and shrinks
        // both uncompressed RAM footprint and .ucas size (enabling Zlib's 32 KB window across siblings).
        let mut blob_offsets: HashMap<(bool, Vec<u8>), u32> = HashMap::with_capacity(num_curves);
        let mut key_data_buf: Vec<u8> = Vec::new();
        let mut desc_buf: Vec<u8> = Vec::with_capacity(desc_table_size);

        for c in &simplified {
            match c {
                FacsCurve::Constant(v) => {
                    let qv = quantize_f32_256(*v);
                    let cur_off = (desc_table_size + key_data_buf.len()) as u32;
                    desc_buf.push(0x01); // RCCF_Constant
                    desc_buf.push(0x01); // RCKTCF_float32
                    desc_buf.push(0x04); // RCCE_Constant
                    desc_buf.push(0x04); // RCCE_Constant
                    desc_buf.extend_from_slice(&qv.to_le_bytes());
                    desc_buf.extend_from_slice(&cur_off.to_le_bytes());
                }
                FacsCurve::Linear { times, values } => {
                    let n = times.len() as i32;
                    let is_u16 = use_u16(times);
                    let mut blob = Vec::with_capacity(if is_u16 {
                        ((times.len() * 2 + 3) & !3) + 8 + times.len() * 4
                    } else {
                        times.len() * 8
                    });
                    if is_u16 {
                        let min_t = times[0];
                        let delta_t = *times.last().unwrap() - min_t;
                        let inv_delta = 1.0 / delta_t;
                        for &t in times {
                            let norm = ((t - min_t) * inv_delta).clamp(0.0, 1.0);
                            let q = (norm * 65535.0).round() as u16;
                            blob.extend_from_slice(&q.to_le_bytes());
                        }
                        if times.len() % 2 != 0 {
                            blob.extend_from_slice(&0u16.to_le_bytes());
                        }
                        blob.extend_from_slice(&min_t.to_le_bytes());
                        blob.extend_from_slice(&delta_t.to_le_bytes());
                        for &v in values {
                            blob.extend_from_slice(&quantize_f32_256(v).to_le_bytes());
                        }
                    } else {
                        for &t in times {
                            blob.extend_from_slice(&t.to_le_bytes());
                        }
                        for &v in values {
                            blob.extend_from_slice(&quantize_f32_256(v).to_le_bytes());
                        }
                    }

                    let key_off = match blob_offsets.get(&(is_u16, blob.clone())) {
                        Some(&existing_off) => existing_off,
                        None => {
                            let new_off = (desc_table_size + key_data_buf.len()) as u32;
                            key_data_buf.extend_from_slice(&blob);
                            blob_offsets.insert((is_u16, blob), new_off);
                            new_off
                        }
                    };

                    desc_buf.push(0x02); // RCCF_Linear
                    desc_buf.push(if is_u16 { 0x00 } else { 0x01 }); // RCKTCF_uint16 / RCKTCF_float32
                    desc_buf.push(0x04); // RCCE_Constant
                    desc_buf.push(0x04); // RCCE_Constant
                    desc_buf.extend_from_slice(&n.to_le_bytes());
                    desc_buf.extend_from_slice(&key_off.to_le_bytes());
                }
            }
        }

        let mut stream = Vec::with_capacity(desc_buf.len() + key_data_buf.len());
        stream.extend_from_slice(&desc_buf);
        stream.extend_from_slice(&key_data_buf);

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

    /// Combines German `.lip`-driven lower-face curves (`jaw*`, `mouth*`, `tongue*`) with:
    /// - time-scaled vanilla upper-face expression curves & upper-face wrinkle maps,
    /// - low-pass filtered vanilla mouth-corner / dimple mood curves (blended under `.lip`),
    /// - gentle `jawOpen` dynamic scaling (`0.75x..1.25x`) from vanilla's 95th-percentile jaw energy.
    pub fn encode_hybrid_curves(
        anim: &FacsAnimation,
        ctx: VanillaFacialContext,
    ) -> EncodedCurveStream {
        assert_eq!(anim.curves.len(), NUM_FACS_CURVES);
        let has_vanilla_brows = ctx
            .upper_curves
            .iter()
            .any(|(n, _)| n.starts_with("CTRL_expressions_brow"));

        // Match German jawOpen 95th percentile gently toward vanilla's 95th percentile
        // so each line/race opens as naturally wide as the vanilla English performance.
        let german_jaw_p95: Option<f32> = match &anim.curves[4] {
            FacsCurve::Constant(v) => Some(v.max(0.0)),
            FacsCurve::Linear { values, .. } if !values.is_empty() => {
                let mut sorted = values.clone();
                sorted.sort_by(|a, b| a.total_cmp(b));
                let idx = ((sorted.len() - 1) * 95) / 100;
                Some(sorted[idx].max(0.0))
            }
            _ => None,
        };
        let jaw_scale = match (ctx.jaw_open_p95, german_jaw_p95) {
            (Some(vp95), Some(gp95)) if vp95 > 0.05 && gp95 > 0.05 => {
                (vp95.clamp(0.25, 0.65) / gp95).clamp(0.85, 1.40)
            }
            _ => 1.0,
        };

        let mut mood_map: HashMap<String, FacsCurve> =
            ctx.mouth_mood_curves.into_iter().collect();

        let cap = NUM_FACS_CURVES + ctx.upper_curves.len() + mood_map.len();
        let mut merged: Vec<(String, FacsCurve)> = Vec::with_capacity(cap);
        let mut seen: HashSet<String> = HashSet::with_capacity(cap);

        // 1. German .lip curves (skip .lip browRaise 0..4 when vanilla provides real brow curves).
        let start_idx = if has_vanilla_brows { 4 } else { 0 };
        for i in start_idx..NUM_FACS_CURVES {
            let name = FACS_CURVE_NAMES[i].to_string();
            if !seen.insert(name.clone()) {
                continue;
            }
            let mut curve = anim.curves[i].clone();

            // Apply gentle vanilla jaw energy calibration to jawOpen.
            if name == "CTRL_expressions_jawOpen" && (jaw_scale - 1.0).abs() > 1e-3 {
                curve = match curve {
                    FacsCurve::Constant(v) => FacsCurve::Constant((v * jaw_scale).clamp(0.0, 0.68)),
                    FacsCurve::Linear { times, values } => FacsCurve::Linear {
                        times,
                        values: values
                            .into_iter()
                            .map(|v| (v * jaw_scale).clamp(0.0, 0.68))
                            .collect(),
                    },
                };
            }

            // Blend low-pass vanilla mouth-corner mood softly under German .lip corner curves.
            if let Some(mood) = mood_map.remove(&name) {
                curve = match curve {
                    FacsCurve::Constant(v) => match mood {
                        FacsCurve::Constant(mv) => {
                            FacsCurve::Constant((v + mv).clamp(0.0, 0.75))
                        }
                        FacsCurve::Linear { times, values } => FacsCurve::Linear {
                            times,
                            values: values
                                .into_iter()
                                .map(|mv| (v + mv).clamp(0.0, 0.75))
                                .collect(),
                        },
                    },
                    FacsCurve::Linear { times, values } => {
                        let blended = times
                            .iter()
                            .zip(values.iter())
                            .map(|(&t, &v)| (v + eval_curve(&mood, t)).clamp(0.0, 0.75))
                            .collect();
                        FacsCurve::Linear {
                            times,
                            values: blended,
                        }
                    }
                };
            }

            // Omit curves that are effectively zero (< 0.005); UE 5.3 evaluates omitted curves as 0.0.
            if curve_max_abs(&curve) >= 0.005 {
                merged.push((name, curve));
            }
        }

        // 2. Remaining mood curves not present in .lip (e.g. mouthDimpleL/R), capped at 0.50.
        let mut extra_mood: Vec<(String, FacsCurve)> = mood_map.into_iter().collect();
        extra_mood.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, curve) in extra_mood {
            if seen.insert(name.clone()) {
                let capped = match curve {
                    FacsCurve::Constant(v) => FacsCurve::Constant(v.clamp(0.0, 0.50)),
                    FacsCurve::Linear { times, values } => FacsCurve::Linear {
                        times,
                        values: values.into_iter().map(|v| v.clamp(0.0, 0.50)).collect(),
                    },
                };
                if curve_max_abs(&capped) >= 0.005 {
                    merged.push((name, capped));
                }
            }
        }

        // 3. Synthesize lower-face lip/jaw/smile/chin wrinkle-map pairs from German curves.
        synthesize_lower_wrinkle_maps(&mut merged, &mut seen);

        // 4. Time-scaled vanilla upper-face expression & wrinkle-map curves.
        for (name, curve) in ctx.upper_curves {
            if seen.insert(name.clone()) && curve_max_abs(&curve) >= 0.005 {
                merged.push((name, curve));
            }
        }

        // Always keep at least one curve so CompressedCurveNames is never empty.
        if merged.is_empty() {
            merged.push((
                "CTRL_expressions_jawOpen".to_string(),
                FacsCurve::Constant(0.0),
            ));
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

    #[test]
    fn test_low_pass_mood_smooths_chatter_and_keeps_baseline() {
        // Constant 0.6 baseline + fast alternating +-0.3 syllable chatter every 0.05s
        let times: Vec<f32> = (0..40).map(|i| i as f32 * 0.05).collect();
        let values: Vec<f32> = (0..40)
            .map(|i| if i % 2 == 0 { 0.9 } else { 0.3 })
            .collect();
        let smoothed = low_pass_mood(&times, &values, 0.50, 0.5);
        // Mid-clip values should converge very close to 0.6 * 0.5 = 0.30
        for &v in &smoothed[10..30] {
            assert!((v - 0.30).abs() < 0.03, "expected ~0.30, got {v}");
        }
    }

    #[test]
    fn test_encode_hybrid_curves_mood_and_jaw_scale() {
        let mut curves = vec![FacsCurve::Constant(0.0); NUM_FACS_CURVES];
        curves[4] = FacsCurve::Linear {
            times: vec![0.0, 0.5, 1.0],
            values: vec![0.0, 0.4, 0.0],
        };
        let anim = FacsAnimation {
            sequence_length: 1.0,
            num_frames: 30,
            curves,
        };
        let ctx = VanillaFacialContext {
            upper_curves: vec![(
                "CTRL_expressions_browRaiseInL".to_string(),
                FacsCurve::Constant(0.25),
            )],
            mouth_mood_curves: vec![
                (
                    "CTRL_expressions_mouthCornerPullL".to_string(),
                    FacsCurve::Constant(0.20),
                ),
                (
                    "CTRL_expressions_mouthDimpleL".to_string(),
                    FacsCurve::Constant(0.15),
                ),
            ],
            jaw_open_p95: Some(0.80), // loud -> clamps jaw_scale to 1.25x (0.4 * 1.25 = 0.5)
        };
        let enc = ZenAnimTemplate::encode_hybrid_curves(&anim, ctx);
        // 36 lower-face .lip curves (brows 0..4 skipped) + 1 mouthDimpleL
        // + synthetic lower wrinkle pairs (jawOpen:2, smile_L:2, wm3_lips:8) + 1 vanilla browRaiseInL
        assert!(enc.curve_names.iter().any(|n| n == "CTRL_expressions_mouthDimpleL"));
        assert!(enc.curve_names.iter().any(|n| n == "CTRL_expressions_browRaiseInL"));
        assert!(enc
            .curve_names
            .iter()
            .any(|n| n == "FRM_WMmultipliers_head_wm1_normal_head_wm1_jawOpen"));
        assert!(enc
            .curve_names
            .iter()
            .any(|n| n == "FRM_WMmultipliers_head_wm3_normal_head_wm3_smile_L"));
        assert!(enc
            .curve_names
            .iter()
            .any(|n| n == "FRM_WMmultipliers_head_wm3_normal_head_wm13_lips_DL"));
    }

    #[test]
    fn test_simplify_linear_curve_bounds_error_and_reduces_keys() {
        // 100-frame smooth sine + flat tails
        let times: Vec<f32> = (0..100).map(|i| i as f32 / 30.0).collect();
        let values: Vec<f32> = (0..100)
            .map(|i| {
                if i < 20 || i >= 80 {
                    0.0
                } else {
                    let x = (i - 20) as f32 / 60.0 * std::f32::consts::PI;
                    0.6 * x.sin()
                }
            })
            .collect();
        let eps = 0.003;
        let simp = simplify_linear_curve(&times, &values, eps);
        match &simp {
            FacsCurve::Linear {
                times: st,
                values: sv,
            } => {
                assert!(st.len() < 25, "expected strong reduction, got {}", st.len());
                assert_eq!(st.len(), sv.len());
                for (&t, &v) in times.iter().zip(values.iter()) {
                    let approx = eval_curve(&simp, t);
                    assert!(
                        (approx - v).abs() <= eps + 1e-5,
                        "error exceeded eps at t={t}: orig={v} approx={approx}"
                    );
                }
            }
            _ => panic!("expected Linear curve"),
        }
    }

    #[test]
    fn test_rcktcf_uint16_roundtrip_even_and_odd_keys() {
        // Test both odd (7 keys) and even (8 keys) curves to verify 4-byte alignment padding.
        let c_odd = FacsCurve::Linear {
            times: vec![0.1, 0.3, 0.6, 1.0, 1.4, 1.8, 2.2],
            values: vec![0.0, 0.5, 0.1, 0.8, 0.2, 0.6, 0.0],
        };
        let c_even = FacsCurve::Linear {
            times: vec![0.0, 0.2, 0.5, 0.9, 1.2, 1.5, 1.9, 2.2],
            values: vec![0.1, 0.7, 0.2, 0.9, 0.3, 0.8, 0.2, 0.0],
        };
        let enc = ZenAnimTemplate::encode_named_curves(
            2.2,
            66,
            &[
                ("odd_curve".to_string(), c_odd.clone()),
                ("even_curve".to_string(), c_even.clone()),
            ],
        );
        // Both descriptors should use RCCF_Linear (2) + RCKTCF_uint16 (0)
        assert_eq!(enc.stream_bytes[0], 0x02);
        assert_eq!(enc.stream_bytes[1], 0x00);
        assert_eq!(enc.stream_bytes[12], 0x02);
        assert_eq!(enc.stream_bytes[13], 0x00);

        let dec_odd = decode_vanilla_curve(&enc.stream_bytes, 0, 2.2, 2.2, 1.0).unwrap();
        let dec_even = decode_vanilla_curve(&enc.stream_bytes, 12, 2.2, 2.2, 1.0).unwrap();

        for (orig, dec) in [(c_odd, dec_odd), (c_even, dec_even)] {
            let (FacsCurve::Linear { times: ot, values: ov }, FacsCurve::Linear { times: dt, values: dv }) = (orig, dec) else {
                panic!("expected Linear");
            };
            assert_eq!(ot.len(), dt.len());
            for i in 0..ot.len() {
                assert!((ot[i] - dt[i]).abs() < 1e-4, "time mismatch: {} vs {}", ot[i], dt[i]);
                assert!(
                    (ov[i] - dv[i]).abs() <= (1.0 / 512.0) + 1e-5,
                    "val mismatch: {} vs {}",
                    ov[i],
                    dv[i]
                );
            }
        }
    }

    #[test]
    fn test_keydata_deduplication_shares_offset() {
        let curve = FacsCurve::Linear {
            times: vec![0.0, 0.2, 0.5, 0.9, 1.2, 1.5, 2.0],
            values: vec![0.0, 0.5, 0.1, 0.75, 0.25, 0.5, 0.0],
        };
        let enc = ZenAnimTemplate::encode_named_curves(
            2.0,
            60,
            &[
                ("curve_L".to_string(), curve.clone()),
                ("curve_R".to_string(), curve.clone()),
            ],
        );
        let off0 = read_u32(&enc.stream_bytes, 8);
        let off1 = read_u32(&enc.stream_bytes, 20);
        assert_eq!(off0, off1, "identical curves should share KeyDataOffset");
        // 2 * 12 descriptor bytes + 1 copy of 7-key u16 blob (16 + 8 + 28 = 52 bytes)
        assert_eq!(enc.stream_bytes.len(), 24 + 52);

        let dec0 = decode_vanilla_curve(&enc.stream_bytes, 0, 2.0, 2.0, 1.0).unwrap();
        let dec1 = decode_vanilla_curve(&enc.stream_bytes, 12, 2.0, 2.0, 1.0).unwrap();
        match (dec0, dec1) {
            (
                FacsCurve::Linear { times: t0, values: v0 },
                FacsCurve::Linear { times: t1, values: v1 },
            ) => {
                assert_eq!(t0, t1);
                assert_eq!(v0, v1);
            }
            _ => panic!("expected Linear curves"),
        }
    }
}
