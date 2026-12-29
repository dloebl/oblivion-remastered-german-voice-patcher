//! RFC 6716 §4.3.2 (Coarse/Fine/Final Energy Quantization) and §4.3.3 (`clt_compute_allocation`).

use super::range::{ec_laplace_encode, EcEnc};
use super::tables::{
    ALLOC_VECTORS, ALPHA_INTER_LM3, BETA_INTER_LM3, BETA_INTRA, BITRES, CACHE_CAPS50_LM3_MONO,
    EBAND5MS, E_MEANS, E_PROB_MODEL_LM3, FINE_OFFSET, LM, LOG_N, MAX_FINE_BITS, NB_EBANDS,
    SMALL_ENERGY_ICDF,
};

const ALLOC_STEPS: i32 = 6;

/// Computes exact `cap[i]` for `LM = 3`, mono (`C = 1`) matching `init_caps` in `modes.c`/`rate.c`.
pub fn init_caps_lm3_mono() -> [i32; NB_EBANDS] {
    let mut cap = [0i32; NB_EBANDS];
    for i in 0..NB_EBANDS {
        let w = (EBAND5MS[i + 1] - EBAND5MS[i]) as i32;
        cap[i] = ((i32::from(CACHE_CAPS50_LM3_MONO[i]) + 64) * w) << LM >> 2;
    }
    cap
}

pub struct AllocationResult {
    pub pulses: [i32; NB_EBANDS],
    pub fine_quant: [i32; NB_EBANDS],
    pub fine_priority: [i32; NB_EBANDS],
    pub coded_bands: usize,
    pub balance: i32,
}

/// Quantizes coarse band energies (`log2` energy minus `E_MEANS[i]`) using RFC 6716 §4.3.2.1.
pub fn quant_coarse_energy(
    band_e: &[f32; NB_EBANDS],
    old_band_e: &mut [f32; NB_EBANDS],
    error: &mut [f32; NB_EBANDS],
    end: usize,
    intra: bool,
    budget_bits: i32,
    enc: &mut EcEnc,
) {
    let (alpha, beta) = if intra {
        (0.0f32, BETA_INTRA)
    } else {
        (ALPHA_INTER_LM3, BETA_INTER_LM3)
    };
    let prob_model = &E_PROB_MODEL_LM3[usize::from(intra)];

    let mut prev = 0.0f32;
    for i in 0..end {
        let x = band_e[i];
        let old_e = old_band_e[i].max(-9.0);
        let f = x - alpha * old_e - prev;
        let mut qi = (f + 0.5).floor() as i32;

        let tell = enc.tell();
        let bits_left = budget_bits - tell - 3 * ((end - i) as i32);
        if i != 0 && bits_left < 30 {
            if bits_left < 24 {
                qi = qi.min(1);
            }
            if bits_left < 16 {
                qi = qi.max(-1);
            }
        }

        if budget_bits - tell >= 15 {
            let p0 = u32::from(prob_model[2 * i]) << 7;
            let decay = u32::from(prob_model[2 * i + 1]) << 6;
            ec_laplace_encode(enc, &mut qi, p0, decay);
        } else if budget_bits - tell >= 2 {
            qi = qi.clamp(-1, 1);
            let sym = (2 * qi) ^ (if qi < 0 { -1 } else { 0 });
            enc.enc_icdf(sym as usize, &SMALL_ENERGY_ICDF, 2);
        } else if budget_bits - tell >= 1 {
            qi = qi.min(0);
            enc.enc_bit_logp(-qi, 1);
        } else {
            qi = -1;
        }

        let q = qi as f32;
        error[i] = f - q;
        old_band_e[i] = alpha * old_e + prev + q;
        prev += q - beta * q;
    }
}

/// Encodes `fine_quant[i]` raw bits per band (RFC 6716 §4.3.2.2).
pub fn quant_fine_energy(
    old_band_e: &mut [f32; NB_EBANDS],
    error: &mut [f32; NB_EBANDS],
    fine_quant: &[i32; NB_EBANDS],
    end: usize,
    enc: &mut EcEnc,
) {
    let max_bits = (enc.storage() as i32) * 8;
    for i in 0..end {
        let fq = fine_quant[i];
        if fq <= 0 {
            continue;
        }
        if enc.tell() + fq > max_bits {
            continue;
        }
        let extra = 1i32 << (fq as u32);
        let mut q2 = ((error[i] + 0.5) * (extra as f32)).floor() as i32;
        q2 = q2.clamp(0, extra - 1);
        enc.enc_bits(q2 as u32, fq as u32);

        let offset = ((q2 as f32) + 0.5) / (extra as f32) - 0.5;
        old_band_e[i] += offset;
        error[i] -= offset;
    }
}

/// Encodes 1 extra fine-energy bit per band with remaining budget (RFC 6716 §4.3.2.3).
pub fn quant_energy_finalise(
    old_band_e: &mut [f32; NB_EBANDS],
    error: &mut [f32; NB_EBANDS],
    fine_quant: &[i32; NB_EBANDS],
    fine_priority: &[i32; NB_EBANDS],
    end: usize,
    mut bits_left: i32,
    enc: &mut EcEnc,
) {
    for prio in 0..2 {
        for i in 0..end {
            if bits_left < 1 {
                break;
            }
            if fine_quant[i] >= MAX_FINE_BITS || fine_priority[i] != prio {
                continue;
            }
            let q2 = if error[i] < 0.0 { 0u32 } else { 1u32 };
            enc.enc_bits(q2, 1);
            let offset = ((q2 as f32) - 0.5) / ((1u32 << ((fine_quant[i] + 1) as u32)) as f32);
            old_band_e[i] += offset;
            error[i] -= offset;
            bits_left -= 1;
        }
    }
}

/// Bit-exact port of RFC 6716 `clt_compute_allocation` + `interp_bits2pulses`
/// for `LM = 3`, mono (`C = 1`), `start = 0`, `end` (19 for SWB, 21 for FB), `offsets = 0`.
pub fn compute_allocation(
    mut total: i32,
    cap: &[i32; NB_EBANDS],
    end: usize,
    alloc_trim: i32,
    enc: &mut EcEnc,
) -> AllocationResult {
    let c = 1i32;
    let start = 0usize;
    let lm = LM as i32;
    let alloc_floor = c << BITRES;

    total = total.max(0);
    let skip_start = start;
    let skip_rsv = if total >= (1 << BITRES) { 1 << BITRES } else { 0 };
    total -= skip_rsv;

    let mut thresh = [0i32; NB_EBANDS];
    let mut trim_offset = [0i32; NB_EBANDS];
    for j in start..end {
        let w = (EBAND5MS[j + 1] - EBAND5MS[j]) as i32;
        thresh[j] = (c << BITRES).max((3 * w << lm << BITRES) >> 4);
        trim_offset[j] =
            (c * w * (alloc_trim - 5 - lm) * ((end - j - 1) as i32) * (1 << (lm + BITRES))) >> 6;
        if (w << lm) == 1 {
            trim_offset[j] -= c << BITRES;
        }
    }

    let mut lo = 1i32;
    let mut hi = (ALLOC_VECTORS.len() as i32) - 1;
    while lo <= hi {
        let mut done = false;
        let mut psum = 0i32;
        let mid = (lo + hi) >> 1;
        for j in (start..end).rev() {
            let w = (EBAND5MS[j + 1] - EBAND5MS[j]) as i32;
            let mut bitsj = (c * w * i32::from(ALLOC_VECTORS[mid as usize][j])) << lm >> 2;
            if bitsj > 0 {
                bitsj = (bitsj + trim_offset[j]).max(0);
            }
            if bitsj >= thresh[j] || done {
                done = true;
                psum += bitsj.min(cap[j]);
            } else if bitsj >= alloc_floor {
                psum += alloc_floor;
            }
        }
        if psum > total {
            hi = mid - 1;
        } else {
            lo = mid + 1;
        }
    }
    hi = lo;
    lo -= 1;

    let mut bits1 = [0i32; NB_EBANDS];
    let mut bits2 = [0i32; NB_EBANDS];
    for j in start..end {
        let w = (EBAND5MS[j + 1] - EBAND5MS[j]) as i32;
        let mut b1 = (c * w * i32::from(ALLOC_VECTORS[lo as usize][j])) << lm >> 2;
        let mut b2 = if (hi as usize) >= ALLOC_VECTORS.len() {
            cap[j]
        } else {
            (c * w * i32::from(ALLOC_VECTORS[hi as usize][j])) << lm >> 2
        };
        if b1 > 0 {
            b1 = (b1 + trim_offset[j]).max(0);
        }
        if b2 > 0 {
            b2 = (b2 + trim_offset[j]).max(0);
        }
        b2 = (b2 - b1).max(0);
        bits1[j] = b1;
        bits2[j] = b2;
    }

    // `interp_bits2pulses`: 6-step bisection
    let mut ilo = 0i32;
    let mut ihi = 1i32 << ALLOC_STEPS;
    for _ in 0..ALLOC_STEPS {
        let mid = (ilo + ihi) >> 1;
        let mut psum = 0i32;
        let mut done = false;
        for j in (start..end).rev() {
            let tmp = bits1[j] + ((mid * bits2[j]) >> ALLOC_STEPS);
            if tmp >= thresh[j] || done {
                done = true;
                psum += tmp.min(cap[j]);
            } else if tmp >= alloc_floor {
                psum += alloc_floor;
            }
        }
        if psum > total {
            ihi = mid;
        } else {
            ilo = mid;
        }
    }

    let mut bits = [0i32; NB_EBANDS];
    let mut psum = 0i32;
    let mut done = false;
    for j in (start..end).rev() {
        let mut tmp = bits1[j] + ((ilo * bits2[j]) >> ALLOC_STEPS);
        if tmp < thresh[j] && !done {
            if tmp >= alloc_floor {
                tmp = alloc_floor;
            } else {
                tmp = 0;
            }
        } else {
            done = true;
        }
        tmp = tmp.min(cap[j]);
        bits[j] = tmp;
        psum += tmp;
    }

    // Decide which bands to skip, working backwards from `end`.
    let mut coded_bands = end;
    loop {
        let j = coded_bands - 1;
        if j <= skip_start {
            total += skip_rsv;
            break;
        }
        let mut left = total - psum;
        let span = (EBAND5MS[coded_bands] - EBAND5MS[start]) as i32;
        let percoeff = left / span;
        left -= span * percoeff;
        let rem = (left - ((EBAND5MS[j] - EBAND5MS[start]) as i32)).max(0);
        let band_width = (EBAND5MS[coded_bands] - EBAND5MS[j]) as i32;
        let mut band_bits = bits[j] + percoeff * band_width + rem;

        if band_bits >= thresh[j].max(alloc_floor + (1 << BITRES)) {
            // Stop skipping immediately (keep all bands with sufficient bits)
            enc.enc_bit_logp(1, 1);
            break;
        }
        // Force-skipped band: reclaim its bits
        psum -= bits[j];
        if band_bits >= alloc_floor {
            psum += alloc_floor;
            bits[j] = alloc_floor;
        } else {
            bits[j] = 0;
        }
        band_bits -= 1 << BITRES;
        let _ = band_bits;
        coded_bands -= 1;
    }

    // Allocate remaining bits across `start..coded_bands`
    let mut left = total - psum;
    let span = (EBAND5MS[coded_bands] - EBAND5MS[start]) as i32;
    let percoeff = left / span;
    left -= span * percoeff;
    for j in start..coded_bands {
        bits[j] += percoeff * ((EBAND5MS[j + 1] - EBAND5MS[j]) as i32);
    }
    for j in start..coded_bands {
        let tmp = left.min((EBAND5MS[j + 1] - EBAND5MS[j]) as i32);
        bits[j] += tmp;
        left -= tmp;
    }

    // Split into `ebits` (fine energy), `fine_priority`, and `pulses` (PVQ shape)
    let log_m = lm << BITRES;
    let mut ebits = [0i32; NB_EBANDS];
    let mut fine_priority = [0i32; NB_EBANDS];
    let mut balance = 0i32;

    for j in start..coded_bands {
        let n0 = (EBAND5MS[j + 1] - EBAND5MS[j]) as i32;
        let n = n0 << lm;
        let bit = bits[j] + balance;
        let mut excess;

        if n > 1 {
            excess = (bit - cap[j]).max(0);
            bits[j] = bit - excess;

            let den = c * n;
            let nc_log_n = den * (LOG_N[j] + log_m);
            let mut offset = (nc_log_n >> 1) - den * FINE_OFFSET;
            if n == 2 {
                offset += den << BITRES >> 2;
            }
            if bits[j] + offset < (den * 2 << BITRES) {
                offset += nc_log_n >> 2;
            } else if bits[j] + offset < (den * 3 << BITRES) {
                offset += nc_log_n >> 3;
            }

            let num = (bits[j] + offset + (den << (BITRES - 1))).max(0);
            ebits[j] = (num / den) >> BITRES;
            if c * ebits[j] > (bits[j] >> BITRES) {
                ebits[j] = bits[j] >> BITRES;
            }
            ebits[j] = ebits[j].min(MAX_FINE_BITS);
            fine_priority[j] = i32::from(ebits[j] * (den << BITRES) >= bits[j] + offset);
            bits[j] -= (c * ebits[j]) << BITRES;
        } else {
            excess = (bit - (c << BITRES)).max(0);
            bits[j] = bit - excess;
            ebits[j] = 0;
            fine_priority[j] = 1;
        }

        if excess > 0 {
            let extra_fine = (excess >> BITRES).min(MAX_FINE_BITS - ebits[j]);
            ebits[j] += extra_fine;
            let extra_bits = (extra_fine * c) << BITRES;
            fine_priority[j] = i32::from(extra_bits >= excess - balance);
            excess -= extra_bits;
        }
        balance = excess;
    }

    for j in coded_bands..end {
        ebits[j] = bits[j] >> BITRES;
        bits[j] = 0;
        fine_priority[j] = i32::from(ebits[j] < 1);
    }

    AllocationResult {
        pulses: bits,
        fine_quant: ebits,
        fine_priority,
        coded_bands,
        balance,
    }
}

/// Computes log2 band energies (`band_e[0..end]`) and normalizes `mdct` per band.
pub fn compute_band_energies_and_normalize(
    mdct: &mut [f32; 960],
    band_e: &mut [f32; NB_EBANDS],
    end: usize,
) -> bool {
    let mut total_energy = 0.0f32;
    for i in 0..end {
        let start = EBAND5MS[i] << LM;
        let end = EBAND5MS[i + 1] << LM;
        let mut sum = 1e-15f32;
        for &v in &mdct[start..end] {
            sum += v * v;
        }
        total_energy += sum;
        let amp = sum.sqrt();
        band_e[i] = (amp.log2() - E_MEANS[i]).max(-28.0);
        let inv = 1.0 / amp;
        for v in &mut mdct[start..end] {
            *v *= inv;
        }
    }
    total_energy < 1e-6
}
