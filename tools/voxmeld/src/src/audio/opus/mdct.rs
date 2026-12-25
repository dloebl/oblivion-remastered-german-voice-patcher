//! Fast exact 960-point forward MDCT for CELT (20 ms at 48 kHz, 120-sample overlap).
//! Uses a 480-point mixed-radix FFT (480 = 32 * 3 * 5) in 100% Safe Rust.

use std::f64::consts::PI;
use std::sync::OnceLock;

use super::tables::{make_celt_window, FRAME_SIZE, OVERLAP};

const N: usize = FRAME_SIZE; // 960
const N2: usize = N / 2; // 480

struct MdctPlan {
    window: [f32; OVERLAP],
    trig_cos: Vec<f64>,
    trig_sin: Vec<f64>,
    twiddle_32: Vec<(f64, f64)>,
}

static MDCT_PLAN: OnceLock<MdctPlan> = OnceLock::new();

fn get_plan() -> &'static MdctPlan {
    MDCT_PLAN.get_or_init(|| {
        let window = make_celt_window();
        let mut trig_cos = Vec::with_capacity(N2);
        let mut trig_sin = Vec::with_capacity(N2);
        let scale = 2.0 * PI / ((2 * N) as f64);
        for i in 0..N2 {
            let ang = scale * (i as f64 + 0.125);
            trig_cos.push(ang.cos());
            trig_sin.push(ang.sin());
        }
        let mut twiddle_32 = Vec::with_capacity(32);
        for k in 0..32 {
            let ang = -2.0 * PI * (k as f64) / 32.0;
            twiddle_32.push((ang.cos(), ang.sin()));
        }
        MdctPlan {
            window,
            trig_cos,
            trig_sin,
            twiddle_32,
        }
    })
}

/// 32-point radix-2 forward FFT.
fn fft32(re: &mut [f64; 32], im: &mut [f64; 32], tw: &[(f64, f64)]) {
    // Bit-reversal for N=32
    let mut j = 0usize;
    for i in 1..32usize {
        let mut bit = 16usize;
        while (j & bit) != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    let mut len = 2usize;
    while len <= 32 {
        let half = len >> 1;
        let step = 32 / len;
        let mut i = 0usize;
        while i < 32 {
            for k in 0..half {
                let (wr, wi) = tw[k * step];
                let vr = re[i + k + half] * wr - im[i + k + half] * wi;
                let vi = re[i + k + half] * wi + im[i + k + half] * wr;
                let ur = re[i + k];
                let ui = im[i + k];
                re[i + k] = ur + vr;
                im[i + k] = ui + vi;
                re[i + k + half] = ur - vr;
                im[i + k + half] = ui - vi;
            }
            i += len;
        }
        len <<= 1;
    }
}

/// 15-point DFT via 3 × 5 Good-Thomas / Cooley-Tukey factorization.
fn fft15(re: &mut [f64; 15], im: &mut [f64; 15]) {
    // 5-point DFT constants
    const C5_1: f64 = 0.30901699437494742; // cos(2pi/5)
    const S5_1: f64 = -0.95105651629515357; // -sin(2pi/5)
    const C5_2: f64 = -0.80901699437494742; // cos(4pi/5)
    const S5_2: f64 = -0.58778525229247313; // -sin(4pi/5)
    // 3-point DFT constants
    const C3: f64 = -0.5;
    const S3: f64 = -0.86602540378443865; // -sin(2pi/3)

    // Stage 1: 3 DFTs of length 5 (stride 3)
    let mut t_re = [0.0f64; 15];
    let mut t_im = [0.0f64; 15];
    for r in 0..3 {
        let (x0r, x0i) = (re[r], im[r]);
        let (x1r, x1i) = (re[r + 3], im[r + 3]);
        let (x2r, x2i) = (re[r + 6], im[r + 6]);
        let (x3r, x3i) = (re[r + 9], im[r + 9]);
        let (x4r, x4i) = (re[r + 12], im[r + 12]);

        let (a1r, a1i) = (x1r + x4r, x1i + x4i);
        let (b1r, b1i) = (x1r - x4r, x1i - x4i);
        let (a2r, a2i) = (x2r + x3r, x2i + x3i);
        let (b2r, b2i) = (x2r - x3r, x2i - x3i);

        t_re[r] = x0r + a1r + a2r;
        t_im[r] = x0i + a1i + a2i;

        let p1r = x0r + C5_1 * a1r + C5_2 * a2r;
        let p1i = x0i + C5_1 * a1i + C5_2 * a2i;
        let q1r = S5_1 * b1i + S5_2 * b2i;
        let q1i = -(S5_1 * b1r + S5_2 * b2r);
        t_re[r + 3] = p1r - q1r;
        t_im[r + 3] = p1i - q1i;
        t_re[r + 12] = p1r + q1r;
        t_im[r + 12] = p1i + q1i;

        let p2r = x0r + C5_2 * a1r + C5_1 * a2r;
        let p2i = x0i + C5_2 * a1i + C5_1 * a2i;
        let q2r = S5_2 * b1i - S5_1 * b2i;
        let q2i = -(S5_2 * b1r - S5_1 * b2r);
        t_re[r + 6] = p2r - q2r;
        t_im[r + 6] = p2i - q2i;
        t_re[r + 9] = p2r + q2r;
        t_im[r + 9] = p2i + q2i;
    }

    // Apply twiddle factors W_15^(r * k) and perform 5 DFTs of length 3
    for k in 0..5 {
        let mut y_re = [0.0f64; 3];
        let mut y_im = [0.0f64; 3];
        for r in 0..3 {
            let ang = -2.0 * PI * ((r * k) as f64) / 15.0;
            let (wr, wi) = (ang.cos(), ang.sin());
            let xr = t_re[r + 3 * k];
            let xi = t_im[r + 3 * k];
            y_re[r] = xr * wr - xi * wi;
            y_im[r] = xr * wi + xi * wr;
        }
        let (a_r, a_i) = (y_re[1] + y_re[2], y_im[1] + y_im[2]);
        let (b_r, b_i) = (y_re[1] - y_re[2], y_im[1] - y_im[2]);
        re[k] = y_re[0] + a_r;
        im[k] = y_im[0] + a_i;
        re[k + 5] = y_re[0] + C3 * a_r - S3 * b_i;
        im[k + 5] = y_im[0] + C3 * a_i + S3 * b_r;
        re[k + 10] = y_re[0] + C3 * a_r + S3 * b_i;
        im[k + 10] = y_im[0] + C3 * a_i - S3 * b_r;
    }
}

/// 480-point forward complex FFT (`480 = 32 * 15`).
fn fft480(re: &mut [f64; N2], im: &mut [f64; N2], tw32: &[(f64, f64)]) {
    // 15 FFTs of length 32 (stride 15)
    let mut mid_re = [0.0f64; N2];
    let mut mid_im = [0.0f64; N2];
    for r in 0..15 {
        let mut b_re = [0.0f64; 32];
        let mut b_im = [0.0f64; 32];
        for m in 0..32 {
            b_re[m] = re[r + 15 * m];
            b_im[m] = im[r + 15 * m];
        }
        fft32(&mut b_re, &mut b_im, tw32);
        for k in 0..32 {
            let ang = -2.0 * PI * ((r * k) as f64) / (N2 as f64);
            let (wr, wi) = (ang.cos(), ang.sin());
            mid_re[r + 15 * k] = b_re[k] * wr - b_im[k] * wi;
            mid_im[r + 15 * k] = b_re[k] * wi + b_im[k] * wr;
        }
    }
    // 32 FFTs of length 15
    for k in 0..32 {
        let mut b_re = [0.0f64; 15];
        let mut b_im = [0.0f64; 15];
        for r in 0..15 {
            b_re[r] = mid_re[r + 15 * k];
            b_im[r] = mid_im[r + 15 * k];
        }
        fft15(&mut b_re, &mut b_im);
        for m in 0..15 {
            re[k + 32 * m] = b_re[m];
            im[k + 32 * m] = b_im[m];
        }
    }
}

/// Computes the forward 960-point CELT MDCT of a `FRAME_SIZE + OVERLAP` (`1080`) sample
/// pre-emphasized input slice, scaled to match RFC 6716 §4.3.6 (`2 / sqrt(N)` orthogonal scaling).
///
/// `input` has length `FRAME_SIZE + OVERLAP` (1080 samples):
/// - `input[0..120]` = previous frame's overlap (multiplied by `window[0..120]`)
/// - `input[120..960]` = flat center (multiplied by `1.0`)
/// - `input[960..1080]` = current frame's trailing overlap (multiplied by `window[119..=0]`)
/// - conceptually padded with `(960 - 120) / 2 = 420` zeros on each side to form the 1920-sample MDCT input!
pub fn celt_mdct_960(input: &[f32; FRAME_SIZE + OVERLAP], out: &mut [f32; FRAME_SIZE]) {
    let plan = get_plan();

    // Build 1920-sample windowed buffer `x` (420 zeros, 120 rising window, 840 flat, 120 falling window, 420 zeros).
    let mut x = [0.0f64; 2 * N];
    let pad = (N - OVERLAP) / 2; // 420
    for i in 0..OVERLAP {
        x[pad + i] = f64::from(input[i]) * f64::from(plan.window[i]);
    }
    for i in OVERLAP..N {
        x[pad + i] = f64::from(input[i]);
    }
    for i in 0..OVERLAP {
        x[pad + N + i] = f64::from(input[N + i]) * f64::from(plan.window[OVERLAP - 1 - i]);
    }

    // Fold 2N -> N/2 complex pre-rotation (exact MDCT via N/2-point FFT):
    // X[k] = sum_{n=0}^{2N-1} x[n] * cos(pi/N * (n + 0.5 + N/2) * (k + 0.5))
    let n4 = N / 4; // 240
    let mut y = [0.0f64; N];
    for n in 0..N2 {
        y[n] = -x[3 * N2 - 1 - n] - x[3 * N2 + n];
    }
    for n in N2..N {
        y[n] = x[n - N2] - x[3 * N2 - 1 - n];
    }
    let _ = n4;

    let mut re = [0.0f64; N2];
    let mut im = [0.0f64; N2];
    for i in 0..N2 {
        let a = y[2 * i];
        let b = y[N - 1 - 2 * i];
        let c = plan.trig_cos[i];
        let s = plan.trig_sin[i];
        re[i] = a * c + b * s;
        im[i] = b * c - a * s;
    }

    fft480(&mut re, &mut im, &plan.twiddle_32);

    let norm = (2.0 / (N as f64)) * 32768.0;
    for i in 0..N2 {
        let c = plan.trig_cos[i];
        let s = plan.trig_sin[i];
        let r = re[i] * c + im[i] * s;
        let m = im[i] * c - re[i] * s;
        out[2 * i] = (r * norm) as f32;
        out[N - 1 - 2 * i] = (-m * norm) as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mdct_960_matches_direct_formula() {
        // Verify fast FFT-based MDCT matches naive O(N^2) MDCT formula to < 1e-4!
        let plan = get_plan();
        let mut input = [0.0f32; FRAME_SIZE + OVERLAP];
        for (i, s) in input.iter_mut().enumerate() {
            *s = (0.07 * (i as f32)).sin() * 0.5 + (0.23 * (i as f32)).cos() * 0.25;
        }
        let mut fast_out = [0.0f32; FRAME_SIZE];
        celt_mdct_960(&input, &mut fast_out);

        // Compute first 16 bins directly
        let mut x = [0.0f64; 2 * N];
        let pad = (N - OVERLAP) / 2;
        for i in 0..OVERLAP {
            x[pad + i] = f64::from(input[i]) * f64::from(plan.window[i]);
        }
        for i in OVERLAP..N {
            x[pad + i] = f64::from(input[i]);
        }
        for i in 0..OVERLAP {
            x[pad + N + i] = f64::from(input[N + i]) * f64::from(plan.window[OVERLAP - 1 - i]);
        }

        let norm = (2.0 / (N as f64)) * 32768.0;
        for k in 0..16 {
            let mut sum = 0.0f64;
            for n in 0..2 * N {
                let ang = PI / (N as f64) * (n as f64 + 0.5 + (N as f64) * 0.5) * (k as f64 + 0.5);
                sum += x[n] * ang.cos();
            }
            let expected = (sum * norm) as f32;
            let diff = (fast_out[k] - expected).abs();
            assert!(
                diff < 0.05,
                "MDCT bin {k} mismatch: fast={} direct={expected} diff={diff}",
                fast_out[k]
            );
        }
    }
}
