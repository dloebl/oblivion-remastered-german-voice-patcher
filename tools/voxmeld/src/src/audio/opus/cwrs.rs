//! RFC 6716 §4.3.4 Combinatorial Pyramid Vector Quantization (PVQ / CWRS)
//! and bit-exact recursive band splitting (`quant_partition`).

use std::sync::OnceLock;

use super::range::EcEnc;
use super::tables::{
    bits2pulses, cache_max_bits, get_pulses, pulses2bits, BITRES, LOG_N, QTHETA_OFFSET,
};

const PVQ_U_ROWS: usize = 15;
const PVQ_U_COLS: usize = 178;

static PVQ_U_TABLE: OnceLock<Box<[[u32; PVQ_U_COLS]; PVQ_U_ROWS]>> = OnceLock::new();

#[inline]
fn get_pvq_u_table() -> &'static [[u32; PVQ_U_COLS]; PVQ_U_ROWS] {
    PVQ_U_TABLE.get_or_init(|| {
        let mut t = Box::new([[0u32; PVQ_U_COLS]; PVQ_U_ROWS]);
        t[0][0] = 1;
        for k in 1..PVQ_U_COLS {
            t[1][k] = 1;
        }
        for n in 2..PVQ_U_ROWS {
            for k in 1..PVQ_U_COLS {
                t[n][k] = t[n - 1][k]
                    .wrapping_add(t[n][k - 1])
                    .wrapping_add(t[n - 1][k - 1]);
            }
        }
        t
    })
}

#[inline(always)]
fn pvq_u(table: &[[u32; PVQ_U_COLS]; PVQ_U_ROWS], n: usize, k: usize) -> u32 {
    if n <= k {
        table[n][k]
    } else {
        table[k][n]
    }
}

#[inline]
fn unext(u: &mut [u32], len: usize, mut ui0: u32) {
    for j in 1..len {
        let ui1 = u[j].wrapping_add(u[j - 1]).wrapping_add(ui0);
        u[j - 1] = ui0;
        ui0 = ui1;
    }
    u[len - 1] = ui0;
}

/// Encodes a signed pulse vector `iy[0..n]` with L1-norm `k` into `(index, total)`
/// matching RFC 6716 §4.3.4.2 (`cwrs.c:icwrs`) bit-for-bit in O(N) using the
/// precomputed `U(n, k)` table (zero heap allocations).
pub fn icwrs(iy: &[i32]) -> (u32, u32) {
    let n = iy.len();
    let total_k: usize = iy.iter().map(|&v| v.unsigned_abs() as usize).sum();
    if total_k == 0 {
        return (0, 1);
    }
    if n == 1 {
        return (u32::from(iy[0] < 0), 2);
    }
    if n.min(total_k + 1) < PVQ_U_ROWS && n.max(total_k + 1) < PVQ_U_COLS {
        let table = get_pvq_u_table();
        let mut k = iy[n - 1].unsigned_abs() as usize;
        let mut i = u32::from(iy[n - 1] < 0);
        let mut m = 2usize;
        for j in (0..n - 1).rev() {
            i = i.wrapping_add(pvq_u(table, m, k));
            let yj = iy[j];
            k += yj.unsigned_abs() as usize;
            if yj < 0 {
                i = i.wrapping_add(pvq_u(table, m, k + 1));
            }
            m += 1;
        }
        let total = pvq_u(table, n, k).wrapping_add(pvq_u(table, n, k + 1));
        return (i, total);
    }
    icwrs_unext(iy, total_k)
}

fn icwrs_unext(iy: &[i32], total_k: usize) -> (u32, u32) {
    let n = iy.len();
    let mut u = vec![0u32; total_k + 2];
    u[0] = 0;
    for k in 1..=total_k + 1 {
        u[k] = ((k as u32) << 1) - 1;
    }
    let mut k = iy[n - 1].unsigned_abs() as usize;
    let mut i = u32::from(iy[n - 1] < 0);
    let mut j = n - 2;
    i = i.wrapping_add(u[k]);
    k += iy[j].unsigned_abs() as usize;
    if iy[j] < 0 {
        i = i.wrapping_add(u[k + 1]);
    }
    while j > 0 {
        j -= 1;
        unext(&mut u, total_k + 2, 0);
        i = i.wrapping_add(u[k]);
        k += iy[j].unsigned_abs() as usize;
        if iy[j] < 0 {
            i = i.wrapping_add(u[k + 1]);
        }
    }
    let total = u[k].wrapping_add(u[k + 1]);
    (i, total)
}

/// Encodes pulse vector `iy` of L1-norm `k` into `enc` via `ec_enc_uint`.
pub fn encode_pulses(iy: &[i32], enc: &mut EcEnc) {
    let (idx, total) = icwrs(iy);
    if total > 1 {
        enc.enc_uint(idx, total);
    }
}

/// Greedy PVQ search (`alg_quant`, RFC 6716 §4.3.4.1, `spread = SPREAD_NONE`)
/// with zero heap allocations and pre-scaled float `2*iy + 1` array.
pub fn alg_quant(x: &mut [f32], k: usize, enc: &mut EcEnc) {
    let n = x.len();
    if k == 0 || n == 0 {
        return;
    }
    debug_assert!(n <= 176);
    let mut iy_buf = [0i32; 176];
    let mut abs_buf = [0.0f32; 176];
    let mut iy_2p1_buf = [1.0f32; 176];
    let iy = &mut iy_buf[..n];
    let abs_x = &mut abs_buf[..n];
    let iy_2p1 = &mut iy_2p1_buf[..n];

    let mut l1 = 0.0f32;
    for i in 0..n {
        let a = x[i].abs();
        abs_x[i] = a;
        l1 += a;
    }

    let mut xy = 0.0f32;
    let mut yy = 0.0f32;
    let mut pulses_left = k;

    if k > n / 2 && l1 > 1e-12 {
        let scale = ((k as f32) - 0.5) / l1;
        for i in 0..n {
            let p = (abs_x[i] * scale) as i32;
            if p > 0 {
                iy[i] = p;
                iy_2p1[i] = (2 * p + 1) as f32;
                xy += abs_x[i] * (p as f32);
                yy += (p * p) as f32;
                pulses_left -= p as usize;
            }
        }
    }

    for _ in 0..pulses_left {
        let mut best_id = 0usize;
        let mut best_num = -1.0f32;
        let mut best_den = 1.0f32;
        for j in 0..n {
            let rxy = xy + abs_x[j];
            let ryy = yy + iy_2p1[j];
            let num = rxy * rxy;
            if num * best_den > best_num * ryy {
                best_num = num;
                best_den = ryy;
                best_id = j;
            }
        }
        xy += abs_x[best_id];
        yy += iy_2p1[best_id];
        iy[best_id] += 1;
        iy_2p1[best_id] += 2.0;
    }

    for i in 0..n {
        if x[i] < 0.0 {
            iy[i] = -iy[i];
        }
    }

    encode_pulses(iy, enc);
}

/// RFC 6716 exact `bitexact_cos` (Q15 cosine for `x` in `0..=16384`, matches `bands.c:67`).
#[inline]
pub fn bitexact_cos(x: i32) -> i32 {
    let tmp = (4096 + x * x) >> 13;
    let mut x2 = tmp;
    x2 = (32767 - x2) + frac_mul16(x2, -7651 + frac_mul16(x2, 8277 + frac_mul16(-626, x2)));
    1 + x2
}

/// RFC 6716 exact `bitexact_log2tan` (Q11 log2(tan(theta))).
#[inline]
pub fn bitexact_log2tan(mut isin: i32, mut icos: i32) -> i32 {
    let lc = (32 - (icos as u32).leading_zeros()) as i32;
    let ls = (32 - (isin as u32).leading_zeros()) as i32;
    if lc <= 15 {
        icos <<= (15 - lc) as u32;
    } else {
        icos >>= (lc - 15) as u32;
    }
    if ls <= 15 {
        isin <<= (15 - ls) as u32;
    } else {
        isin >>= (ls - 15) as u32;
    }
    ((ls - lc) * (1 << 11))
        + frac_mul16(isin, frac_mul16(isin, -2597) + 7932)
        - frac_mul16(icos, frac_mul16(icos, -2597) + 7932)
}

/// RFC 6716 exact `compute_qn` (for mono, `stereo = 0`).
#[inline]
fn compute_qn(n: i32, b: i32, offset: i32, pulse_cap: i32) -> i32 {
    const EXP2_TABLE8: [i32; 8] = [16384, 17866, 19483, 21247, 23170, 25267, 27554, 30048];
    let n2 = 2 * n - 1;
    let mut qb = (b + n2 * offset) / n2;
    qb = qb.min(b - pulse_cap - (4 << BITRES));
    qb = qb.min(8 << BITRES);

    if qb < (1 << BITRES >> 1) {
        1
    } else {
        let qn = EXP2_TABLE8[(qb & 0x7) as usize] >> (14 - (qb >> BITRES));
        ((qn + 1) >> 1) << 1
    }
}

/// RFC 6716 exact `FRAC_MUL16(a, b)` = `(a * b + 16384) >> 15`.
#[inline]
fn frac_mul16(a: i32, b: i32) -> i32 {
    (a * b + 16384) >> 15
}

/// Bit-exact RFC 6716 `quant_partition` for mono, `B = 1`, `spread = SPREAD_NONE`.
pub fn quant_partition_mono(
    x: &mut [f32],
    band: usize,
    lm: i32,
    mut b: i32,
    remaining_bits: &mut i32,
    enc: &mut EcEnc,
) {
    let n = x.len();
    if n == 1 {
        if *remaining_bits >= (1 << BITRES) {
            let sign = u32::from(x[0] < 0.0);
            enc.enc_bits(sign, 1);
            *remaining_bits -= 1 << BITRES;
        }
        return;
    }

    if lm != -1 && b > cache_max_bits(band, lm) + 12 && n > 2 {
        let half = n >> 1;
        let next_lm = lm - 1;
        let (xl, xr) = x.split_at_mut(half);

        // `compute_theta` (mono, B0 == 1 -> triangular PDF)
        let pulse_cap = LOG_N[band] + next_lm * (1 << BITRES);
        let offset = (pulse_cap >> 1) - QTHETA_OFFSET;
        let qn = compute_qn(half as i32, b, offset, pulse_cap);

        let mut itheta = 0i32;
        let tell = enc.tell_frac();
        if qn != 1 {
            let el: f32 = xl.iter().map(|v| v * v).sum::<f32>().sqrt();
            let er: f32 = xr.iter().map(|v| v * v).sum::<f32>().sqrt();
            // `itheta` in [0, 16384] corresponding to atan2(er, el) / (pi/2)
            let itheta_raw = ((er.atan2(el) / std::f32::consts::FRAC_PI_2) * 16384.0)
                .round()
                .clamp(0.0, 16384.0) as i32;
            itheta = (itheta_raw * qn + 8192) >> 14;
            itheta = itheta.clamp(0, qn);

            // Triangular PDF (B0 == 1 && !stereo)
            let ft = ((qn >> 1) + 1) * ((qn >> 1) + 1);
            let fs = if itheta <= (qn >> 1) {
                itheta + 1
            } else {
                qn + 1 - itheta
            };
            let fl = if itheta <= (qn >> 1) {
                (itheta * (itheta + 1)) >> 1
            } else {
                ft - (((qn + 1 - itheta) * (qn + 2 - itheta)) >> 1)
            };
            enc.encode(fl as u32, (fl + fs) as u32, ft as u32);
            itheta = (itheta * 16384) / qn;
        }
        let qalloc = enc.tell_frac() - tell;
        b -= qalloc;
        *remaining_bits -= qalloc;

        let delta = if itheta == 0 {
            -16384
        } else if itheta == 16384 {
            16384
        } else {
            let imid = bitexact_cos(itheta);
            let iside = bitexact_cos(16384 - itheta);
            frac_mul16(((half as i32) - 1) << 7, bitexact_log2tan(iside, imid))
        };

        let mut mbits = ((b - delta) / 2).clamp(0, b);
        let mut sbits = b - mbits;

        // Normalize halves before quantizing (note: alg_quant is scale-invariant, but safe if zero)
        let el: f32 = xl.iter().map(|v| v * v).sum::<f32>().sqrt();
        if el > 1e-12 {
            let inv = 1.0 / el;
            for v in xl.iter_mut() {
                *v *= inv;
            }
        }
        let er: f32 = xr.iter().map(|v| v * v).sum::<f32>().sqrt();
        if er > 1e-12 {
            let inv = 1.0 / er;
            for v in xr.iter_mut() {
                *v *= inv;
            }
        }

        let mut rebalance = *remaining_bits;
        if mbits >= sbits {
            quant_partition_mono(xl, band, next_lm, mbits, remaining_bits, enc);
            rebalance = mbits - (rebalance - *remaining_bits);
            if rebalance > (3 << BITRES) && itheta != 0 {
                sbits += rebalance - (3 << BITRES);
            }
            quant_partition_mono(xr, band, next_lm, sbits, remaining_bits, enc);
        } else {
            quant_partition_mono(xr, band, next_lm, sbits, remaining_bits, enc);
            rebalance = sbits - (rebalance - *remaining_bits);
            if rebalance > (3 << BITRES) && itheta != 16384 {
                mbits += rebalance - (3 << BITRES);
            }
            quant_partition_mono(xl, band, next_lm, mbits, remaining_bits, enc);
        }
    } else {
        let mut q = bits2pulses(band, lm, b);
        let mut curr_bits = pulses2bits(band, lm, q);
        *remaining_bits -= curr_bits;

        while *remaining_bits < 0 && q > 0 {
            *remaining_bits += curr_bits;
            q -= 1;
            curr_bits = pulses2bits(band, lm, q);
            *remaining_bits -= curr_bits;
        }

        if q != 0 {
            let k = get_pulses(q);
            alg_quant(x, k, enc);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_icwrs_uniqueness() {
        let mut seen = std::collections::HashSet::new();
        for a in -2..=2i32 {
            for b in -2..=2i32 {
                for c in -2..=2i32 {
                    if a.abs() + b.abs() + c.abs() == 2 {
                        let (idx, total) = icwrs(&[a, b, c]);
                        assert_eq!(total, 18);
                        assert!(idx < total);
                        assert!(seen.insert(idx), "duplicate index {idx} for [{a},{b},{c}]");
                    }
                }
            }
        }
        assert_eq!(seen.len(), 18);
    }

    #[test]
    fn test_icwrs_table_matches_unext() {
        let cases: &[&[i32]] = &[
            &[1, -2, 0, 3, -1, 0, 2, -1],
            &[-4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3],
            &[0, 1, -1, 2, -2, 1, 0, -1, 0, 0, 1, -1],
            &[5, -3],
            &[0, 0, 0, 1, -1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1],
        ];
        for &vec in cases {
            let k: usize = vec.iter().map(|v| v.unsigned_abs() as usize).sum();
            assert_eq!(icwrs(vec), icwrs_unext(vec, k), "mismatch for {vec:?}");
        }
    }
}
