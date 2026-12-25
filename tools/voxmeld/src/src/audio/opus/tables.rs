//! RFC 6716 §4.3 CELT constants for 48 kHz Fullband, 20 ms (`LM = 3`, `N = 960`, mono).

pub const SAMPLE_RATE: usize = 48_000;
pub const FRAME_SIZE: usize = 960; // 20 ms at 48 kHz
pub const OVERLAP: usize = 120; // 2.5 ms at 48 kHz
pub const LM: usize = 3; // log2(960 / 120) = 3
pub const NB_EBANDS: usize = 21;
pub const BITRES: i32 = 3; // 1/8-bit resolution
pub const MAX_PSEUDO: usize = 40;
pub const LOG_MAX_PSEUDO: usize = 6;
pub const MAX_FINE_BITS: i32 = 8;
pub const FINE_OFFSET: i32 = 21;
pub const QTHETA_OFFSET: i32 = 4;
pub const CELT_PREEMPH: f32 = 0.85;

/// Band boundaries in units of 2.5 ms bins (multiply by `1 << LM = 8` for 20 ms).
/// Total coded bins = `100 * 8 = 800` (0..20 kHz at 48 kHz sample rate).
pub const EBAND5MS: [usize; NB_EBANDS + 1] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 14, 16, 20, 24, 28, 34, 40, 48, 60, 78, 100,
];

/// Mean band energies (in log2 units, RFC 6716 §4.3.2, `eMeans[i]` in float).
pub const E_MEANS: [f32; NB_EBANDS] = [
    6.437500, 6.250000, 5.750000, 5.312500, 5.062500, 4.812500, 4.500000, 4.375000, 4.875000,
    4.687500, 4.562500, 4.437500, 4.875000, 4.625000, 4.312500, 4.500000, 4.375000, 4.625000,
    4.750000, 4.437500, 3.750000,
];

/// Coarse energy prediction coefficients for `LM = 3` (RFC 6716 `quant_bands.c`):
/// `pred_coef[3] = 16384 / 32768 = 0.5` (inter), `0.0` (intra).
/// `beta_coef[3] = 6554 / 32768` (inter), `beta_intra = 4915 / 32768` (intra).
pub const ALPHA_INTER_LM3: f32 = 16384.0 / 32768.0;
pub const BETA_INTER_LM3: f32 = 6554.0 / 32768.0;
pub const BETA_INTRA: f32 = 4915.0 / 32768.0;

/// RFC 6716 `e_prob_model[3]` (960-sample frames): `[intra (0=inter, 1=intra)][band*2 + 0=p0, 1=decay]`.
pub const E_PROB_MODEL_LM3: [[u8; 42]; 2] = [
    // Inter (LM = 3)
    [
        42, 121, 96, 66, 108, 43, 111, 40, 117, 44, 123, 32, 120, 36, 119, 33, 127, 33, 134, 34,
        139, 21, 147, 23, 152, 20, 158, 25, 154, 26, 166, 21, 173, 16, 184, 13, 184, 10, 150, 13,
        139, 15,
    ],
    // Intra (LM = 3)
    [
        22, 178, 63, 114, 74, 82, 84, 83, 92, 82, 103, 62, 96, 72, 96, 67, 101, 73, 107, 72, 113,
        55, 118, 52, 125, 52, 118, 52, 117, 55, 135, 49, 137, 39, 157, 32, 145, 29, 97, 33, 77, 40,
    ],
];

/// `logN[i]` = Q3 log2 of band width at 2.5 ms (`EBAND5MS[i+1] - EBAND5MS[i]`).
pub const LOG_N: [i32; NB_EBANDS] = [
    0, 0, 0, 0, 0, 0, 0, 0, 8, 8, 8, 8, 16, 16, 16, 21, 21, 24, 29, 34, 36,
];

/// RFC 6716 `band_allocation` (11 quality rows × 21 bands, units = 1/32 bit/sample).
pub const ALLOC_VECTORS: [[u8; NB_EBANDS]; 11] = [
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [90, 80, 75, 69, 63, 56, 49, 40, 34, 29, 20, 18, 10, 0, 0, 0, 0, 0, 0, 0, 0],
    [110, 100, 90, 84, 78, 71, 65, 58, 51, 45, 39, 32, 26, 20, 12, 0, 0, 0, 0, 0, 0],
    [118, 110, 103, 93, 86, 80, 75, 70, 65, 59, 53, 47, 40, 31, 23, 15, 4, 0, 0, 0, 0],
    [126, 119, 112, 104, 95, 89, 83, 78, 72, 66, 60, 54, 47, 39, 32, 25, 17, 12, 1, 0, 0],
    [134, 127, 120, 114, 103, 97, 91, 85, 78, 72, 66, 60, 54, 47, 41, 35, 29, 23, 16, 10, 1],
    [144, 137, 130, 124, 113, 107, 101, 95, 88, 82, 76, 70, 64, 57, 51, 45, 39, 33, 26, 15, 1],
    [152, 145, 138, 132, 123, 117, 111, 105, 98, 92, 86, 80, 74, 67, 61, 55, 49, 43, 36, 20, 1],
    [162, 155, 148, 142, 133, 127, 121, 115, 108, 102, 96, 90, 84, 77, 71, 65, 59, 53, 46, 30, 1],
    [172, 165, 158, 152, 143, 137, 131, 125, 118, 112, 106, 100, 94, 87, 81, 75, 69, 63, 56, 45, 20],
    [200, 200, 200, 200, 200, 200, 200, 200, 198, 193, 188, 183, 178, 173, 168, 163, 158, 153, 148, 129, 104],
];

/// RFC 6716 `cache_index50` (5 LM levels `-1..=3` × 21 bands = 105 entries).
pub const CACHE_INDEX50: [i16; 105] = [
    -1, -1, -1, -1, -1, -1, -1, -1, 0, 0, 0, 0, 41, 41, 41, 82, 82, 123, 164, 200, 222, 0, 0, 0, 0,
    0, 0, 0, 0, 41, 41, 41, 41, 123, 123, 123, 164, 164, 240, 266, 283, 295, 41, 41, 41, 41, 41,
    41, 41, 41, 123, 123, 123, 123, 240, 240, 240, 266, 266, 305, 318, 328, 336, 123, 123, 123,
    123, 123, 123, 123, 123, 240, 240, 240, 240, 305, 305, 305, 318, 318, 343, 351, 358, 364, 240,
    240, 240, 240, 240, 240, 240, 240, 305, 305, 305, 305, 343, 343, 343, 351, 351, 370, 376, 382,
    387,
];

/// RFC 6716 `cache_bits50` (exact PVQ pulse-to-bits lookup table).
pub const CACHE_BITS50: [u8; 392] = [
    40, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7,
    7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 40, 15, 23, 28, 31, 34, 36, 38, 39, 41, 42, 43, 44, 45, 46, 47,
    47, 49, 50, 51, 52, 53, 54, 55, 55, 57, 58, 59, 60, 61, 62, 63, 63, 65, 66, 67, 68, 69, 70, 71,
    71, 40, 20, 33, 41, 48, 53, 57, 61, 64, 66, 69, 71, 73, 75, 76, 78, 80, 82, 85, 87, 89, 91, 92,
    94, 96, 98, 101, 103, 105, 107, 108, 110, 112, 114, 117, 119, 121, 123, 124, 126, 128, 40, 23,
    39, 51, 60, 67, 73, 79, 83, 87, 91, 94, 97, 100, 102, 105, 107, 111, 115, 118, 121, 124, 126,
    129, 131, 135, 139, 142, 145, 148, 150, 153, 155, 159, 163, 166, 169, 172, 174, 177, 179, 35,
    28, 49, 65, 78, 89, 99, 107, 114, 120, 126, 132, 136, 141, 145, 149, 153, 159, 165, 171, 176,
    180, 185, 189, 192, 199, 205, 211, 216, 220, 225, 229, 232, 239, 245, 251, 21, 33, 58, 79, 97,
    112, 125, 137, 148, 157, 166, 174, 182, 189, 195, 201, 207, 217, 227, 235, 243, 251, 17, 35,
    63, 86, 106, 123, 139, 152, 165, 177, 187, 197, 206, 214, 222, 230, 237, 250, 25, 31, 55, 75,
    91, 105, 117, 128, 138, 146, 154, 161, 168, 174, 180, 185, 190, 200, 208, 215, 222, 229, 235,
    240, 245, 255, 16, 36, 65, 89, 110, 128, 144, 159, 173, 185, 196, 207, 217, 226, 234, 242, 250,
    11, 41, 74, 103, 128, 151, 172, 191, 209, 225, 241, 255, 9, 43, 79, 110, 138, 163, 186, 207,
    227, 246, 12, 39, 71, 99, 123, 144, 164, 182, 198, 214, 228, 241, 253, 9, 44, 81, 113, 142,
    168, 192, 214, 235, 255, 7, 49, 90, 127, 160, 191, 220, 247, 6, 51, 95, 134, 170, 203, 234, 7,
    47, 87, 123, 155, 184, 212, 237, 6, 52, 97, 137, 174, 208, 240, 5, 57, 106, 151, 192, 231, 5,
    59, 111, 158, 202, 243, 5, 55, 103, 147, 187, 224, 5, 60, 113, 161, 206, 248, 4, 65, 122, 175,
    224, 4, 67, 127, 182, 234,
];

/// RFC 6716 `cache_caps50` slice for `LM = 3`, mono (`C = 1`): indices `126..147`.
pub const CACHE_CAPS50_LM3_MONO: [u8; NB_EBANDS] = [
    193, 193, 193, 193, 193, 193, 193, 193, 193, 193, 193, 193, 194, 194, 194, 184, 184, 173, 139,
    65, 39,
];

/// Exact RFC 6716 `bits2pulses` using `CACHE_INDEX50` and `CACHE_BITS50`.
#[inline]
pub fn bits2pulses(band: usize, lm: i32, bits: i32) -> usize {
    let idx = CACHE_INDEX50[((lm + 1) as usize) * NB_EBANDS + band] as usize;
    let cache = &CACHE_BITS50[idx..];
    let mut lo = 0usize;
    let mut hi = usize::from(cache[0]);
    let target = bits - 1;
    for _ in 0..LOG_MAX_PSEUDO {
        let mid = (lo + hi + 1) >> 1;
        if i32::from(cache[mid]) >= target {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let lo_bits = if lo == 0 { -1 } else { i32::from(cache[lo]) };
    if target - lo_bits <= i32::from(cache[hi]) - target {
        lo
    } else {
        hi
    }
}

/// Exact RFC 6716 `pulses2bits` using `CACHE_INDEX50` and `CACHE_BITS50`.
#[inline]
pub fn pulses2bits(band: usize, lm: i32, pulses: usize) -> i32 {
    if pulses == 0 {
        return 0;
    }
    let idx = CACHE_INDEX50[((lm + 1) as usize) * NB_EBANDS + band] as usize;
    i32::from(CACHE_BITS50[idx + pulses]) + 1
}

/// Returns `cache[cache[0]]` for `(band, lm)` (used in `quant_partition` split check).
#[inline]
pub fn cache_max_bits(band: usize, lm: i32) -> i32 {
    let idx = CACHE_INDEX50[((lm + 1) as usize) * NB_EBANDS + band] as usize;
    let max_q = usize::from(CACHE_BITS50[idx]);
    i32::from(CACHE_BITS50[idx + max_q])
}

/// RFC 6716 `get_pulses(i)` mapping pseudo-index `0..=40` to pulse count `K`.
#[inline]
pub fn get_pulses(i: usize) -> usize {
    if i < 8 {
        i
    } else {
        (8 + (i & 7)) << ((i >> 3) - 1)
    }
}

/// `alloc_trim` ICDF (RFC 6716 §4.3.1, ftb = 7).
pub const TRIM_ICDF: [u8; 11] = [126, 124, 119, 109, 87, 41, 19, 9, 4, 2, 0];

/// `spread` ICDF (RFC 6716 §4.3.1, ftb = 5).
pub const SPREAD_ICDF: [u8; 4] = [25, 23, 2, 0];

/// `small_energy_icdf` (RFC 6716 `quant_bands.c`, ftb = 2).
pub const SMALL_ENERGY_ICDF: [u8; 3] = [2, 1, 0];

/// Generates the 120-sample CELT overlap window `sin(pi/2 * sin^2(pi*(i+0.5)/(2*120)))`.
pub fn make_celt_window() -> [f32; OVERLAP] {
    let mut w = [0.0f32; OVERLAP];
    for (i, slot) in w.iter_mut().enumerate() {
        let s = (std::f64::consts::FRAC_PI_2 * (i as f64 + 0.5) / (OVERLAP as f64)).sin();
        *slot = (std::f64::consts::FRAC_PI_2 * s * s).sin() as f32;
    }
    w
}
