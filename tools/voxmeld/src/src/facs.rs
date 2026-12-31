//! Maps Original Oblivion FaceGen `.lip` tracks (33 channels @ 30 FPS) to
//! Unreal Engine 5 MetaHuman FACS `CTRL_expressions_*` curves for `SKEL_HumanoidHeadRig`.

use crate::lip::{LipData, LIP_FPS};

/// Ordered list of MetaHuman FACS curves driven by the `.lip` mapper.
/// All names are verified against Oblivion Remastered's `SKEL_HumanoidHeadRig`.
pub const FACS_CURVE_NAMES: &[&str] = &[
    "CTRL_expressions_browRaiseInL",         //  0
    "CTRL_expressions_browRaiseInR",         //  1
    "CTRL_expressions_browRaiseOuterL",      //  2
    "CTRL_expressions_browRaiseOuterR",      //  3
    "CTRL_expressions_jawOpen",              //  4
    "CTRL_expressions_mouthCornerDepressL",  //  5
    "CTRL_expressions_mouthCornerDepressR",  //  6
    "CTRL_expressions_mouthCornerPullL",     //  7
    "CTRL_expressions_mouthCornerPullR",     //  8
    "CTRL_expressions_mouthFunnelDL",        //  9
    "CTRL_expressions_mouthFunnelDR",        // 10
    "CTRL_expressions_mouthFunnelUL",        // 11
    "CTRL_expressions_mouthFunnelUR",        // 12
    "CTRL_expressions_mouthLipsPullDL",      // 13
    "CTRL_expressions_mouthLipsPullDR",      // 14
    "CTRL_expressions_mouthLipsPurseDL",     // 15
    "CTRL_expressions_mouthLipsPurseDR",     // 16
    "CTRL_expressions_mouthLipsPurseUL",     // 17
    "CTRL_expressions_mouthLipsPurseUR",     // 18
    "CTRL_expressions_mouthLipsTightenDL",   // 19
    "CTRL_expressions_mouthLipsTightenDR",   // 20
    "CTRL_expressions_mouthLipsTogetherDL",  // 21
    "CTRL_expressions_mouthLipsTogetherDR",  // 22
    "CTRL_expressions_mouthLipsTogetherUL",  // 23
    "CTRL_expressions_mouthLipsTogetherUR",  // 24
    "CTRL_expressions_mouthLowerLipBiteL",   // 25
    "CTRL_expressions_mouthLowerLipBiteR",   // 26
    "CTRL_expressions_mouthLowerLipDepressL",// 27
    "CTRL_expressions_mouthLowerLipDepressR",// 28
    "CTRL_expressions_mouthLowerLipRollInL", // 29
    "CTRL_expressions_mouthLowerLipRollInR", // 30
    "CTRL_expressions_mouthPressDL",         // 31
    "CTRL_expressions_mouthPressDR",         // 32
    "CTRL_expressions_mouthStretchL",        // 33
    "CTRL_expressions_mouthStretchR",        // 34
    "CTRL_expressions_mouthUpperLipRaiseL",  // 35
    "CTRL_expressions_mouthUpperLipRaiseR",  // 36
    "CTRL_expressions_tongueOut",            // 37
    "CTRL_expressions_tongueTipUp",          // 38
    "CTRL_expressions_tongueUp",             // 39
];

pub const NUM_FACS_CURVES: usize = FACS_CURVE_NAMES.len();

/// Linear fade-out tail appended after the final `.lip` frame (6 frames = 0.20s at 30 FPS).
const LIP_FADEOUT_FRAMES: usize = 6;
const LIP_FADEOUT_SECS: f32 = (LIP_FADEOUT_FRAMES as f32) / LIP_FPS;

// Curve indices matching `FACS_CURVE_NAMES`:
const BROW_RAISE_IN_L: usize = 0;
const BROW_RAISE_IN_R: usize = 1;
const BROW_RAISE_OUTER_L: usize = 2;
const BROW_RAISE_OUTER_R: usize = 3;
const JAW_OPEN: usize = 4;
const CORNER_DEPRESS_L: usize = 5;
const CORNER_DEPRESS_R: usize = 6;
const CORNER_PULL_L: usize = 7;
const CORNER_PULL_R: usize = 8;
const FUNNEL_DL: usize = 9;
const FUNNEL_DR: usize = 10;
const FUNNEL_UL: usize = 11;
const FUNNEL_UR: usize = 12;
const LIPS_PULL_DL: usize = 13;
const LIPS_PULL_DR: usize = 14;
const PURSE_DL: usize = 15;
const PURSE_DR: usize = 16;
const PURSE_UL: usize = 17;
const PURSE_UR: usize = 18;
const TIGHTEN_DL: usize = 19;
const TIGHTEN_DR: usize = 20;
const TOGETHER_DL: usize = 21;
const TOGETHER_DR: usize = 22;
const TOGETHER_UL: usize = 23;
const TOGETHER_UR: usize = 24;
const LOWER_BITE_L: usize = 25;
const LOWER_BITE_R: usize = 26;
const LOWER_DEPRESS_L: usize = 27;
const LOWER_DEPRESS_R: usize = 28;
const LOWER_ROLL_IN_L: usize = 29;
const LOWER_ROLL_IN_R: usize = 30;
const PRESS_DL: usize = 31;
const PRESS_DR: usize = 32;
const STRETCH_L: usize = 33;
const STRETCH_R: usize = 34;
const UPPER_RAISE_L: usize = 35;
const UPPER_RAISE_R: usize = 36;
const TONGUE_OUT: usize = 37;
const TONGUE_TIP_UP: usize = 38;
const TONGUE_UP: usize = 39;

/// A single reduced curve ready for UE5 `FAnimCurveCompressionCodec_CompressedRichCurve`.
#[derive(Debug, Clone)]
pub enum FacsCurve {
    /// Constant curve (typically 0.0 -> 0 bytes of key data).
    Constant(f32),
    /// Linearly interpolated keyframes: `(time_secs, value)`.
    Linear { times: Vec<f32>, values: Vec<f32> },
}

/// Complete FACS animation converted from a `.lip` track.
#[derive(Debug, Clone)]
pub struct FacsAnimation {
    pub sequence_length: f32,
    pub num_frames: usize,
    pub curves: Vec<FacsCurve>,
}

/// Converts decoded `LipData` into reduced MetaHuman FACS curves.
///
/// - Mouth visemes (channels 0..16) and eyebrow raises (channels 22..23) are mapped
///   directly to `CTRL_expressions_*`.
/// - Eye gaze (24..27) and blinks (16..17) are intentionally left at 0.0 so Oblivion
///   Remastered's native look-at and idle-blink AnimBP layers remain undisturbed.
pub fn map_lip_to_facs(lip: &LipData) -> FacsAnimation {
    let raw_frames = &lip.frames;
    if raw_frames.is_empty() {
        return FacsAnimation {
            sequence_length: 1.0 / LIP_FPS,
            num_frames: 1,
            curves: vec![FacsCurve::Constant(0.0); NUM_FACS_CURVES],
        };
    }

    // Start frame 0 at t = 0.0 (matching audio start) without shifting by `frame_offset`,
    // then append a 0.20s linear fade-out to neutral after the final `.lip` frame so
    // animations close smoothly without attenuating the final syllable.
    let n = raw_frames.len();
    let mut times = Vec::with_capacity(n + 1);
    let mut sampled: Vec<[f32; NUM_FACS_CURVES]> = Vec::with_capacity(n);

    for (i, ch) in raw_frames.iter().enumerate() {
        times.push((i as f32) / LIP_FPS);
        sampled.push(map_single_frame(ch));
    }

    let t_end = ((n - 1) as f32) / LIP_FPS + LIP_FADEOUT_SECS;
    times.push(t_end);
    let seq_len = t_end.max(1.0 / LIP_FPS);

    // Light 3-tap temporal smoothing (0.2 / 0.6 / 0.2) per curve to eliminate frame jitter
    // while preserving crisp bilabial/plosive closures.
    let mut curves = Vec::with_capacity(NUM_FACS_CURVES);
    let mut col = vec![0.0f32; n];
    let mut smooth = vec![0.0f32; n + 1];

    for c in 0..NUM_FACS_CURVES {
        let mut max_v = 0.0f32;
        for f in 0..n {
            let v = sampled[f][c];
            col[f] = v;
            if v > max_v {
                max_v = v;
            }
        }

        if max_v < 0.002 {
            curves.push(FacsCurve::Constant(0.0));
            continue;
        }

        if n >= 3 {
            smooth[0] = col[0];
            for f in 1..n - 1 {
                smooth[f] = 0.2 * col[f - 1] + 0.6 * col[f] + 0.2 * col[f + 1];
            }
            smooth[n - 1] = col[n - 1];
        } else {
            smooth[..n].copy_from_slice(&col);
        }
        // Final fade-out keyframe at t_end returns the pose cleanly to 0.0.
        smooth[n] = 0.0;

        // Reduce keyframes via Ramer-Douglas-Peucker with tolerance epsilon = 0.006.
        let (rt, rv) = reduce_linear_curve(&times, &smooth, 0.006);
        if rt.len() <= 1 || rv.iter().all(|&v| v < 0.002) {
            curves.push(FacsCurve::Constant(0.0));
        } else {
            curves.push(FacsCurve::Linear {
                times: rt,
                values: rv,
            });
        }
    }

    FacsAnimation {
        sequence_length: seq_len,
        num_frames: n + LIP_FADEOUT_FRAMES,
        curves,
    }
}

#[inline]
fn add_lr(out: &mut [f32; NUM_FACS_CURVES], l: usize, r: usize, v: f32) {
    out[l] += v;
    out[r] += v;
}

#[inline]
fn add_quad(
    out: &mut [f32; NUM_FACS_CURVES],
    dl: usize,
    dr: usize,
    ul: usize,
    ur: usize,
    v: f32,
) {
    out[dl] += v;
    out[dr] += v;
    out[ul] += v;
    out[ur] += v;
}

fn map_single_frame(ch: &[f32; 33]) -> [f32; NUM_FACS_CURVES] {
    let mut o = [0.0f32; NUM_FACS_CURVES];

    // FaceGen 16 mouth visemes (clamped to [0, 1.2] since some .lip peaks exceed 1.0 slightly)
    let aah = ch[0].clamp(0.0, 1.2);
    let big_aah = ch[1].clamp(0.0, 1.2);
    let bmp = ch[2].clamp(0.0, 1.2);
    let chjsh = ch[3].clamp(0.0, 1.2);
    let dst = ch[4].clamp(0.0, 1.2);
    let eee = ch[5].clamp(0.0, 1.2);
    let eh = ch[6].clamp(0.0, 1.2);
    let fv = ch[7].clamp(0.0, 1.2);
    let i_vis = ch[8].clamp(0.0, 1.2);
    let k_vis = ch[9].clamp(0.0, 1.2);
    let n_vis = ch[10].clamp(0.0, 1.2);
    let oh = ch[11].clamp(0.0, 1.2);
    let ooh_q = ch[12].clamp(0.0, 1.2);
    let r_vis = ch[13].clamp(0.0, 1.2);
    let th = ch[14].clamp(0.0, 1.2);
    let w_vis = ch[15].clamp(0.0, 1.2);

    // 0: Aah (open vowel)
    o[JAW_OPEN] = o[JAW_OPEN].max(aah * 0.52);
    add_lr(&mut o, LOWER_DEPRESS_L, LOWER_DEPRESS_R, aah * 0.38);
    add_lr(&mut o, UPPER_RAISE_L, UPPER_RAISE_R, aah * 0.18);

    // 1: BigAah (wide open vowel)
    o[JAW_OPEN] = o[JAW_OPEN].max(big_aah * 0.62);
    add_lr(&mut o, LOWER_DEPRESS_L, LOWER_DEPRESS_R, big_aah * 0.48);
    add_lr(&mut o, UPPER_RAISE_L, UPPER_RAISE_R, big_aah * 0.24);

    // 2: BMP (bilabial closure: B, M, P)
    // Keep closure gentle without lower-lip roll-in to prevent lower-lip/upper-lip clipping
    // on MetaHuman rigs (especially Argonians and Redguards).
    add_quad(&mut o, TOGETHER_DL, TOGETHER_DR, TOGETHER_UL, TOGETHER_UR, bmp * 0.50);
    add_lr(&mut o, PRESS_DL, PRESS_DR, bmp * 0.18);

    // 3: ChJSh (post-alveolar: Ch, J, Sh)
    o[JAW_OPEN] = o[JAW_OPEN].max(chjsh * 0.20);
    add_quad(&mut o, FUNNEL_DL, FUNNEL_DR, FUNNEL_UL, FUNNEL_UR, chjsh * 0.48);
    add_lr(&mut o, UPPER_RAISE_L, UPPER_RAISE_R, chjsh * 0.20);

    // 4: DST (alveolar: D, S, T)
    o[JAW_OPEN] = o[JAW_OPEN].max(dst * 0.16);
    add_lr(&mut o, STRETCH_L, STRETCH_R, dst * 0.30);
    add_lr(&mut o, LOWER_DEPRESS_L, LOWER_DEPRESS_R, dst * 0.22);
    o[TONGUE_TIP_UP] += dst * 0.45;

    // 5: Eee (spread high front vowel)
    o[JAW_OPEN] = o[JAW_OPEN].max(eee * 0.18);
    add_lr(&mut o, CORNER_PULL_L, CORNER_PULL_R, eee * 0.48);
    add_lr(&mut o, STRETCH_L, STRETCH_R, eee * 0.45);
    add_lr(&mut o, LIPS_PULL_DL, LIPS_PULL_DR, eee * 0.28);

    // 6: Eh (mid front vowel)
    o[JAW_OPEN] = o[JAW_OPEN].max(eh * 0.38);
    add_lr(&mut o, CORNER_PULL_L, CORNER_PULL_R, eh * 0.25);
    add_lr(&mut o, LOWER_DEPRESS_L, LOWER_DEPRESS_R, eh * 0.28);

    // 7: FV (labiodental: F, V)
    // Subtle lower-lip tuck only — high LowerLipBite/RollIn pushes the lower lip through
    // the upper teeth/lip on MetaHuman rigs.
    o[JAW_OPEN] = o[JAW_OPEN].max(fv * 0.11);
    add_lr(&mut o, LOWER_BITE_L, LOWER_BITE_R, fv * 0.15);
    add_lr(&mut o, LOWER_ROLL_IN_L, LOWER_ROLL_IN_R, fv * 0.08);
    add_lr(&mut o, UPPER_RAISE_L, UPPER_RAISE_R, fv * 0.18);

    // 8: I (short I)
    o[JAW_OPEN] = o[JAW_OPEN].max(i_vis * 0.24);
    add_lr(&mut o, CORNER_PULL_L, CORNER_PULL_R, i_vis * 0.28);
    add_lr(&mut o, STRETCH_L, STRETCH_R, i_vis * 0.26);

    // 9: K (velar: K, G)
    o[JAW_OPEN] = o[JAW_OPEN].max(k_vis * 0.28);
    add_lr(&mut o, LOWER_DEPRESS_L, LOWER_DEPRESS_R, k_vis * 0.22);
    o[TONGUE_UP] += k_vis * 0.50;

    // 10: N (alveolar nasal: N, L)
    o[JAW_OPEN] = o[JAW_OPEN].max(n_vis * 0.20);
    o[TONGUE_TIP_UP] += n_vis * 0.58;
    add_lr(&mut o, LIPS_PULL_DL, LIPS_PULL_DR, n_vis * 0.12);

    // 11: Oh (rounded mid-back vowel)
    o[JAW_OPEN] = o[JAW_OPEN].max(oh * 0.44);
    add_quad(&mut o, FUNNEL_DL, FUNNEL_DR, FUNNEL_UL, FUNNEL_UR, oh * 0.52);
    add_quad(&mut o, PURSE_DL, PURSE_DR, PURSE_UL, PURSE_UR, oh * 0.28);

    // 12: OohQ (tight rounded vowel)
    o[JAW_OPEN] = o[JAW_OPEN].max(ooh_q * 0.20);
    add_quad(&mut o, PURSE_DL, PURSE_DR, PURSE_UL, PURSE_UR, ooh_q * 0.60);
    add_quad(&mut o, FUNNEL_DL, FUNNEL_DR, FUNNEL_UL, FUNNEL_UR, ooh_q * 0.40);

    // 13: R (rhotic)
    o[JAW_OPEN] = o[JAW_OPEN].max(r_vis * 0.22);
    add_quad(&mut o, FUNNEL_DL, FUNNEL_DR, FUNNEL_UL, FUNNEL_UR, r_vis * 0.32);
    o[TONGUE_UP] += r_vis * 0.38;

    // 14: Th (dental fricative)
    o[JAW_OPEN] = o[JAW_OPEN].max(th * 0.20);
    o[TONGUE_OUT] += th * 0.38;
    add_lr(&mut o, LOWER_DEPRESS_L, LOWER_DEPRESS_R, th * 0.13);

    // 15: W (labial-velar glide)
    o[JAW_OPEN] = o[JAW_OPEN].max(w_vis * 0.16);
    add_quad(&mut o, PURSE_DL, PURSE_DR, PURSE_UL, PURSE_UR, w_vis * 0.58);
    add_lr(&mut o, TIGHTEN_DL, TIGHTEN_DR, w_vis * 0.28);

    // Suppress jaw opening when bilabial closure (BMP) is strong
    if bmp > 0.2 {
        o[JAW_OPEN] *= (1.0 - bmp * 0.70).max(0.0);
    }

    // Cap jawOpen to match vanilla speech opening while avoiding nutcracker gaping on wide-mouth rigs.
    o[JAW_OPEN] = o[JAW_OPEN].min(0.58);

    // Subtle corner depress on wide jaw opening for natural speech shape
    if o[JAW_OPEN] > 0.28 {
        let extra = (o[JAW_OPEN] - 0.28) * 0.22;
        add_lr(&mut o, CORNER_DEPRESS_L, CORNER_DEPRESS_R, extra);
    }

    // Channels 22..23: BrowUpL / BrowUpR (present in ~93.5% of original .lip files)
    let brow_l = ch[22].clamp(0.0, 1.0);
    let brow_r = ch[23].clamp(0.0, 1.0);
    o[BROW_RAISE_IN_L] += brow_l * 0.55;
    o[BROW_RAISE_OUTER_L] += brow_l * 0.45;
    o[BROW_RAISE_IN_R] += brow_r * 0.55;
    o[BROW_RAISE_OUTER_R] += brow_r * 0.45;

    // Clamp all controls to valid MetaHuman [0.0, 1.0] range
    for v in &mut o {
        *v = v.clamp(0.0, 1.0);
    }
    o
}

/// Ramer-Douglas-Peucker simplification for 1D time-series curves.
fn reduce_linear_curve(times: &[f32], values: &[f32], eps: f32) -> (Vec<f32>, Vec<f32>) {
    let n = times.len();
    if n <= 2 {
        return (times.to_vec(), values.to_vec());
    }
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;

    let mut stack = vec![(0usize, n - 1)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let ta = times[a];
        let tb = times[b];
        let va = values[a];
        let vb = values[b];
        let dt = (tb - ta).max(1e-6);

        let mut max_err = 0.0f32;
        let mut best_idx = a;
        for i in (a + 1)..b {
            let alpha = (times[i] - ta) / dt;
            let interp = va + (vb - va) * alpha;
            let err = (values[i] - interp).abs();
            if err > max_err {
                max_err = err;
                best_idx = i;
            }
        }
        if max_err > eps {
            keep[best_idx] = true;
            stack.push((a, best_idx));
            stack.push((best_idx, b));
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
    (out_t, out_v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_map_lip_to_facs_basic() {
        let mut frames = vec![[0.0f32; 33]; 15];
        frames[5][0] = 0.9; // Aah
        frames[6][0] = 0.9;
        frames[10][2] = 0.9; // BMP
        frames[10][22] = 0.7; // BrowUpL
        let lip = LipData {
            frame_offset: -2,
            frames,
        };
        let anim = map_lip_to_facs(&lip);
        assert_eq!(anim.curves.len(), NUM_FACS_CURVES);
        assert!(anim.sequence_length > 0.3);
        // jawOpen should be linear (active), tongueOut should be constant 0
        assert!(matches!(anim.curves[JAW_OPEN], FacsCurve::Linear { .. }));
        assert!(matches!(anim.curves[TONGUE_OUT], FacsCurve::Constant(v) if v == 0.0));
        assert!(matches!(anim.curves[BROW_RAISE_IN_L], FacsCurve::Linear { .. }));
    }

    #[test]
    fn test_positive_frame_offset_and_fadeout_tail() {
        let mut frames = vec![[0.0f32; 33]; 10];
        frames[0][0] = 0.8; // Aah at start
        frames[9][0] = 0.8; // Aah on final syllable
        let lip = LipData {
            frame_offset: 5,
            frames,
        };
        let anim = map_lip_to_facs(&lip);
        let expected_len = (9.0 / LIP_FPS) + LIP_FADEOUT_SECS;
        assert!((anim.sequence_length - expected_len).abs() < 1e-5);
        assert_eq!(anim.num_frames, 10 + LIP_FADEOUT_FRAMES);

        match &anim.curves[JAW_OPEN] {
            FacsCurve::Linear { times, values } => {
                // Positive frame_offset must not delay frame 0.
                assert!((times[0] - 0.0).abs() < 1e-5);
                assert!(values[0] > 0.3);
                // Final syllable stays open at t_last = 9/30 and fades to 0.0 at t_end.
                let last_idx = times.len() - 1;
                assert!((times[last_idx] - expected_len).abs() < 1e-5);
                assert!((values[last_idx] - 0.0).abs() < 1e-5);
                assert!((times[last_idx - 1] - (9.0 / LIP_FPS)).abs() < 1e-5);
                assert!(values[last_idx - 1] > 0.3);
            }
            _ => panic!("expected linear jawOpen curve"),
        }
    }
}
