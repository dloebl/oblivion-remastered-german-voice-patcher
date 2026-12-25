//! Pure Safe-Rust polyphase Kaiser-windowed sinc resampler & linear gain processor.

use std::f64::consts::PI;
use std::sync::OnceLock;

const HALF_TAPS: usize = 16;
const TAPS: usize = HALF_TAPS * 2; // 32 taps per phase
const KAISER_BETA: f64 = 6.0;

struct PolyphaseTable {
    up: usize,
    down: usize,
    /// `phases[p][k]` for phase `p in 0..up`, tap `k in 0..TAPS`.
    phases: Vec<[f32; TAPS]>,
}

fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

/// Zeroth-order modified Bessel function of the first kind I0(x).
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0f64;
    let mut term = 1.0f64;
    let half_x = x * 0.5;
    for k in 1..25 {
        let r = half_x / f64::from(k);
        term *= r * r;
        sum += term;
        if term < 1e-15 * sum {
            break;
        }
    }
    sum
}

fn build_polyphase_table(in_rate: u32, out_rate: u32) -> PolyphaseTable {
    let g = gcd(in_rate as usize, out_rate as usize);
    let up = (out_rate as usize) / g;
    let down = (in_rate as usize) / g;

    let cutoff = 0.94 * (f64::from(out_rate) / f64::from(in_rate)).min(1.0);
    let inv_i0 = 1.0 / bessel_i0(KAISER_BETA);
    let half_w = HALF_TAPS as f64;

    let mut phases = vec![[0.0f32; TAPS]; up];
    for (p, coeffs) in phases.iter_mut().enumerate() {
        let frac = (p as f64) / (up as f64);
        let mut sum = 0.0f64;
        let mut raw = [0.0f64; TAPS];
        for (k, r) in raw.iter_mut().enumerate() {
            let x = (k as f64) - (HALF_TAPS as f64 - 1.0) - frac;
            let sinc = if x.abs() < 1e-12 {
                cutoff
            } else {
                let px = PI * cutoff * x;
                cutoff * (px.sin() / px)
            };
            let norm = x / half_w;
            let win = if norm.abs() < 1.0 {
                bessel_i0(KAISER_BETA * (1.0 - norm * norm).sqrt()) * inv_i0
            } else {
                0.0
            };
            let v = sinc * win;
            *r = v;
            sum += v;
        }
        let inv_sum = if sum.abs() > 1e-12 { 1.0 / sum } else { 1.0 };
        for (c, &r) in coeffs.iter_mut().zip(raw.iter()) {
            *c = (r * inv_sum) as f32;
        }
    }

    PolyphaseTable { up, down, phases }
}

static TABLE_44100_TO_48000: OnceLock<PolyphaseTable> = OnceLock::new();

fn get_44100_to_48000() -> &'static PolyphaseTable {
    TABLE_44100_TO_48000.get_or_init(|| build_polyphase_table(44100, 48000))
}

/// Resamples mono `f32` audio from `in_rate` to `out_rate` and applies linear `gain_lin`
/// with hard clipping to `[-1.0, 1.0]`.
pub fn resample_and_gain(input: &[f32], in_rate: u32, out_rate: u32, gain_lin: f32) -> Vec<f32> {
    if input.is_empty() {
        return Vec::new();
    }
    if in_rate == out_rate {
        if (gain_lin - 1.0).abs() < 1e-7 {
            return input.iter().map(|&s| s.clamp(-1.0, 1.0)).collect();
        }
        return input
            .iter()
            .map(|&s| (s * gain_lin).clamp(-1.0, 1.0))
            .collect();
    }

    let owned_table;
    let table = if in_rate == 44100 && out_rate == 48000 {
        get_44100_to_48000()
    } else {
        owned_table = build_polyphase_table(in_rate, out_rate);
        &owned_table
    };

    let out_len = (((input.len() as u64) * u64::from(out_rate) + u64::from(in_rate) / 2)
        / u64::from(in_rate)) as usize;
    let mut out = Vec::with_capacity(out_len);

    let in_len = input.len() as isize;
    let up = table.up;
    let down = table.down;

    let mut base_in = 0isize;
    let mut phase = 0usize;
    for _ in 0..out_len {
        let coeffs = &table.phases[phase];
        let start = base_in - (HALF_TAPS as isize - 1);
        let mut acc = 0.0f32;

        if start >= 0 && start + (TAPS as isize) <= in_len {
            let s: &[f32; TAPS] = input[start as usize..start as usize + TAPS]
                .try_into()
                .unwrap();
            let mut a0 = s[0] * coeffs[0];
            let mut a1 = s[1] * coeffs[1];
            let mut a2 = s[2] * coeffs[2];
            let mut a3 = s[3] * coeffs[3];
            let mut a4 = s[4] * coeffs[4];
            let mut a5 = s[5] * coeffs[5];
            let mut a6 = s[6] * coeffs[6];
            let mut a7 = s[7] * coeffs[7];
            for g in 1..4 {
                let b = g * 8;
                a0 += s[b] * coeffs[b];
                a1 += s[b + 1] * coeffs[b + 1];
                a2 += s[b + 2] * coeffs[b + 2];
                a3 += s[b + 3] * coeffs[b + 3];
                a4 += s[b + 4] * coeffs[b + 4];
                a5 += s[b + 5] * coeffs[b + 5];
                a6 += s[b + 6] * coeffs[b + 6];
                a7 += s[b + 7] * coeffs[b + 7];
            }
            acc = ((a0 + a1) + (a2 + a3)) + ((a4 + a5) + (a6 + a7));
        } else {
            for (k, &c) in coeffs.iter().enumerate() {
                let idx = start + (k as isize);
                if idx >= 0 && idx < in_len {
                    acc += input[idx as usize] * c;
                }
            }
        }

        out.push((acc * gain_lin).clamp(-1.0, 1.0));

        phase += down;
        while phase >= up {
            phase -= up;
            base_in += 1;
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resample_dc_and_gain() {
        let input = vec![0.5f32; 4410];
        let out = resample_and_gain(&input, 44100, 48000, 1.0);
        assert_eq!(out.len(), 4800);
        // Check interior samples away from boundary transients
        for &s in &out[64..out.len() - 64] {
            assert!((s - 0.5).abs() < 1e-4, "DC drift: {s}");
        }

        let gain = 10.0f64.powf(-4.6 / 20.0) as f32;
        let out_g = resample_and_gain(&input, 44100, 48000, gain);
        let want = 0.5 * gain;
        for &s in &out_g[64..out_g.len() - 64] {
            assert!((s - want).abs() < 1e-4, "gain mismatch: {s} vs {want}");
        }
    }

    #[test]
    fn test_resample_sine_440hz() {
        let sr_in = 44100u32;
        let sr_out = 48000u32;
        let input: Vec<f32> = (0..sr_in as usize)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / (sr_in as f32)).sin() * 0.5)
            .collect();
        let out = resample_and_gain(&input, sr_in, sr_out, 1.0);
        assert_eq!(out.len(), sr_out as usize);

        // Compare interior samples against analytical 440 Hz sine at 48 kHz
        let mut err_sq = 0.0f64;
        let n = out.len() - 128;
        for i in 64..out.len() - 64 {
            let expected =
                (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / (sr_out as f32)).sin() * 0.5;
            let diff = f64::from(out[i] - expected);
            err_sq += diff * diff;
        }
        let rmse = (err_sq / (n as f64)).sqrt();
        assert!(rmse < 1e-3, "sine resample RMSE too high: {rmse}");
    }
}
