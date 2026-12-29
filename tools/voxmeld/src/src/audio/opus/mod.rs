//! Pure Safe-Rust RFC 6716 CELT-only Opus encoder (48 kHz mono, 20 ms = 960 samples/frame).

pub mod cwrs;
pub mod mdct;
pub mod quant_bands;
pub mod range;
pub mod tables;

use crate::wem::{build_wem, validate_wem, OggStream};

use cwrs::quant_partition_mono;
use mdct::celt_mdct_960;
use quant_bands::{
    compute_allocation, compute_band_energies_and_normalize, init_caps_lm3_mono,
    quant_coarse_energy, quant_energy_finalise, quant_fine_energy,
};
use range::EcEnc;
use tables::{
    BITRES, CELT_PREEMPH, EBAND5MS, FRAME_SIZE, LM, NB_EBANDS, OVERLAP, SPREAD_ICDF, TRIM_ICDF,
};

/// CELT-only Superwideband (0-12 kHz, 19 bands) 20 ms Mono TOC byte: config 27 (`11011`), s=0, c=0 -> `0xD8`.
pub const OPUS_TOC_CELT_SWB_20MS_MONO: u8 = 0xD8;
/// CELT-only Fullband (0-20 kHz, 21 bands) 20 ms Mono TOC byte: config 31 (`11111`), s=0, c=0 -> `0xF8`.
pub const OPUS_TOC_CELT_FB_20MS_MONO: u8 = 0xF8;

/// Number of CELT bark bands in Superwideband (0-12 kHz).
pub const NB_EBANDS_SWB: usize = 19;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CeltBandwidth {
    /// 0-12 kHz (19 bands, TOC `0xD8`) - concentrates all bits below 12 kHz (ideal for 64k MP3 voice sources).
    Superwideband,
    /// 0-20 kHz (21 bands, TOC `0xF8`).
    Fullband,
}

impl CeltBandwidth {
    #[inline]
    pub fn end_band(self) -> usize {
        match self {
            Self::Superwideband => NB_EBANDS_SWB,
            Self::Fullband => NB_EBANDS,
        }
    }

    #[inline]
    pub fn toc_byte(self) -> u8 {
        match self {
            Self::Superwideband => OPUS_TOC_CELT_SWB_20MS_MONO,
            Self::Fullband => OPUS_TOC_CELT_FB_20MS_MONO,
        }
    }
}

pub struct CeltEncoder {
    bandwidth: CeltBandwidth,
    preemph_mem: f32,
    overlap_buf: [f32; OVERLAP],
    old_band_e: [f32; NB_EBANDS],
    frame_count: u64,
}

impl Default for CeltEncoder {
    fn default() -> Self {
        Self::new()
    }
}

impl CeltEncoder {
    pub fn new() -> Self {
        Self::with_bandwidth(CeltBandwidth::Superwideband)
    }

    pub fn with_bandwidth(bandwidth: CeltBandwidth) -> Self {
        Self {
            bandwidth,
            preemph_mem: 0.0,
            overlap_buf: [0.0; OVERLAP],
            old_band_e: [0.0; NB_EBANDS],
            frame_count: 0,
        }
    }

    /// Encodes one 960-sample (20 ms at 48 kHz) mono `f32` frame into a raw RFC 6716 Opus packet
    /// using short silence packets (4 bytes) and band-adaptive VBR around `target_bytes`.
    pub fn encode_frame(&mut self, pcm_960: &[f32; FRAME_SIZE], target_bytes: usize) -> Vec<u8> {
        let end = self.bandwidth.end_band();
        let toc = self.bandwidth.toc_byte();

        // 1. Pre-emphasis filter + frame RMS (used for true-silence detection below -58 dBFS)
        let mut mdct_in = [0.0f32; FRAME_SIZE + OVERLAP];
        mdct_in[..OVERLAP].copy_from_slice(&self.overlap_buf);
        let mut mem = self.preemph_mem;
        let mut sum_sq = 0.0f32;
        for i in 0..FRAME_SIZE {
            let x = pcm_960[i];
            sum_sq += x * x;
            mdct_in[OVERLAP + i] = x - CELT_PREEMPH * mem;
            mem = x;
        }
        self.preemph_mem = mem;
        self.overlap_buf
            .copy_from_slice(&mdct_in[FRAME_SIZE..FRAME_SIZE + OVERLAP]);
        let frame_rms = (sum_sq / (FRAME_SIZE as f32)).sqrt();

        // 2. Forward 960-point CELT MDCT
        let mut mdct_out = [0.0f32; FRAME_SIZE];
        celt_mdct_960(&mdct_in, &mut mdct_out);

        // Compute low (0-4 kHz) vs high (4-12 kHz) spectral energy before normalization for VBR.
        let mut low_e = 0.0f32;
        let mut high_e = 0.0f32;
        let high_start = 13.min(end);
        for b in 0..end {
            let s = EBAND5MS[b] << LM;
            let e = EBAND5MS[b + 1] << LM;
            let mut bsum = 0.0f32;
            for &v in &mdct_out[s..e] {
                bsum += v * v;
            }
            if b < high_start {
                low_e += bsum;
            } else {
                high_e += bsum;
            }
        }
        let hf_ratio = high_e / (low_e + high_e + 1e-12);

        // 3. Band energies & per-band unit normalization
        let mut band_e = [0.0f32; NB_EBANDS];
        let is_silence =
            frame_rms < 1.2e-3 || compute_band_energies_and_normalize(&mut mdct_out, &mut band_e, end);

        // 4. Short silence packet (4 bytes: 1B TOC + 3B range-coded silence flag)
        if is_silence {
            let mut enc = EcEnc::new(3);
            enc.enc_bit_logp(1, 15);
            self.old_band_e.fill(-9.0);
            self.frame_count += 1;
            let mut pkt = [0u8; 4];
            pkt[0] = toc;
            enc.done_into(&mut pkt[1..]);
            return pkt.to_vec();
        }

        // RMS & spectral-complexity adaptive VBR:
        // quiet decay frames and pure low-frequency vowels use fewer bytes;
        // bright sibilants/consonants (high 4-12 kHz energy) get up to 110% of target_bytes.
        let frame_bytes = compute_vbr_frame_bytes(frame_rms, hf_ratio, target_bytes);
        let payload_bytes = frame_bytes.max(16) - 1;
        let mut enc = EcEnc::new(payload_bytes);
        let total_bits = (payload_bytes as i32) * 8;
        enc.enc_bit_logp(0, 15);

        // 5. Postfilter flag (disabled = 0, logp = 1) - only coded if total_bits - tell >= 16
        if total_bits - enc.tell() >= 16 {
            enc.enc_bit_logp(0, 1);
        }

        // 6. Transient flag (long block = 0, logp = 3) - only coded if LM > 0 && total_bits - tell >= 3
        if total_bits - enc.tell() >= 3 {
            enc.enc_bit_logp(0, 3);
        }

        // 7. Intra energy flag (force intra on first frame, inter thereafter)
        let intra = self.frame_count == 0;
        if total_bits - enc.tell() >= 3 {
            enc.enc_bit_logp(i32::from(intra), 3);
        }

        // 8. Coarse energy quantization
        let mut error = [0.0f32; NB_EBANDS];
        quant_coarse_energy(
            &band_e,
            &mut self.old_band_e,
            &mut error,
            end,
            intra,
            total_bits,
            &mut enc,
        );

        // 9. Time-frequency resolution (`tf_encode`, RFC 6716 §4.3.1): all 0 (no TF change)
        let mut tf_budget = total_bits;
        let tf_select_rsv = i32::from(enc.tell() + 4 + 1 <= tf_budget);
        tf_budget -= tf_select_rsv;
        let mut logp = 4u32;
        for _ in 0..end {
            if enc.tell() + (logp as i32) <= tf_budget {
                enc.enc_bit_logp(0, logp);
            }
            logp = 5;
        }

        // 10. Spread decision (SPREAD_NONE = 0 so exp_rotation is a no-op)
        if enc.tell() + 4 <= total_bits {
            enc.enc_icdf(0, &SPREAD_ICDF, 5);
        }

        // 11. Dynalloc (RFC 6716 §4.3.1): 1 bit logp=6 (0 = no dynalloc boost) per band
        let cap = init_caps_lm3_mono();
        let dynalloc_logp = 6u32;
        let total_bits_q3 = total_bits << BITRES;
        for _ in 0..end {
            let tell_q3 = enc.tell_frac();
            if tell_q3 + ((dynalloc_logp as i32) << BITRES) < total_bits_q3 {
                enc.enc_bit_logp(0, dynalloc_logp);
            }
        }

        // 12. Allocation trim (neutral = 5, ICDF ftb = 7)
        let trim = 5i32;
        if enc.tell_frac() + (6 << BITRES) <= total_bits_q3 {
            enc.enc_icdf(trim as usize, &TRIM_ICDF, 7);
        }

        // 13. Bit allocation (RFC 6716 §4.3.3, bit-exact with `clt_compute_allocation`)
        let remaining_q3 = total_bits_q3 - enc.tell_frac() - 1;
        let alloc = compute_allocation(remaining_q3, &cap, end, trim, &mut enc);

        // 14. Fine energy quantization
        quant_fine_energy(&mut self.old_band_e, &mut error, &alloc.fine_quant, end, &mut enc);

        // 15. PVQ shape coding across `0..end` bands
        let mut balance = alloc.balance;
        for i in 0..end {
            let start = EBAND5MS[i] << LM;
            let band_end = EBAND5MS[i + 1] << LM;
            let tell = enc.tell_frac();
            if i != 0 {
                balance -= tell;
            }
            let mut remaining_bits = total_bits_q3 - tell - 1;
            let b = if i < alloc.coded_bands {
                let curr_balance = balance / ((alloc.coded_bands - i).min(3) as i32);
                (alloc.pulses[i] + curr_balance)
                    .min(remaining_bits + 1)
                    .clamp(0, 16383)
            } else {
                0
            };
            quant_partition_mono(
                &mut mdct_out[start..band_end],
                i,
                LM as i32,
                b,
                &mut remaining_bits,
                &mut enc,
            );
            balance += alloc.pulses[i] + tell;
        }

        // 16. Final energy bits (using any leftover bits)
        let bits_left = total_bits - enc.tell();
        if bits_left > 0 {
            quant_energy_finalise(
                &mut self.old_band_e,
                &mut error,
                &alloc.fine_quant,
                &alloc.fine_priority,
                end,
                bits_left,
                &mut enc,
            );
        }

        self.frame_count += 1;
        let mut pkt = vec![0u8; 1 + payload_bytes];
        pkt[0] = toc;
        enc.done_into(&mut pkt[1..]);
        pkt
    }

    /// Encodes a complete 48 kHz mono `f32` PCM buffer into a validated Wwise OPUS_WEM (`0x3041`).
    pub fn encode_pcm_to_wem(samples_48k_mono: &[f32], bitrate_bps: u32) -> Result<Vec<u8>, String> {
        Self::encode_pcm_to_wem_with_bandwidth(
            samples_48k_mono,
            bitrate_bps,
            CeltBandwidth::Superwideband,
        )
    }

    /// Encodes PCM into Wwise OPUS_WEM using an explicit `CeltBandwidth` (`Superwideband` or `Fullband`).
    pub fn encode_pcm_to_wem_with_bandwidth(
        samples_48k_mono: &[f32],
        bitrate_bps: u32,
        bandwidth: CeltBandwidth,
    ) -> Result<Vec<u8>, String> {
        if samples_48k_mono.is_empty() {
            return Err("empty PCM input".to_string());
        }
        // Bytes per 20 ms frame = bitrate / 50 / 8 (e.g. 64000 -> 160 bytes/frame)
        let target_bytes = ((bitrate_bps / 50) / 8).clamp(32, 1275) as usize;
        let mut enc = Self::with_bandwidth(bandwidth);

        // Feed all 960-sample frames plus trailing overlap flush
        let total_in = samples_48k_mono.len();
        let total_padded = total_in + OVERLAP;
        let num_frames = (total_padded + FRAME_SIZE - 1) / FRAME_SIZE;
        let mut packets = Vec::with_capacity(num_frames);

        for f in 0..num_frames {
            let mut frame = [0.0f32; FRAME_SIZE];
            let start = f * FRAME_SIZE;
            if start < total_in {
                let avail = (total_in - start).min(FRAME_SIZE);
                frame[..avail].copy_from_slice(&samples_48k_mono[start..start + avail]);
            }
            packets.push(enc.encode_frame(&frame, target_bytes));
        }

        let st = OggStream {
            packets,
            pre_skip: OVERLAP as u16,
            final_granule: (total_in as u64) + (OVERLAP as u64),
        };
        let wem = build_wem(&st)?;
        validate_wem(&wem)?;
        Ok(wem)
    }
}

/// Computes a perceptually calibrated VBR frame byte budget around `target_bytes` from
/// frame RMS (`frame_rms`) and high-frequency energy ratio (`hf_ratio` = 4-12 kHz / 0-12 kHz).
/// - Quiet decay/breath (`rms < 0.01`, < -40 dBFS): ~52% of `target_bytes` (floor 48 B).
/// - Pure low-frequency vowels (`hf_ratio < 0.08`): ~68% of `target_bytes`.
/// - Mixed speech (`hf_ratio 0.08..0.45`): smoothly scales 68%..95%.
/// - Bright sibilants/consonants (`hf_ratio > 0.45`): boosts up to 110% of `target_bytes`.
fn compute_vbr_frame_bytes(frame_rms: f32, hf_ratio: f32, target_bytes: usize) -> usize {
    let mut scale = if hf_ratio < 0.08 {
        0.68
    } else if hf_ratio < 0.45 {
        0.68 + ((hf_ratio - 0.08) / 0.37) * 0.27
    } else {
        0.95 + (((hf_ratio - 0.45) / 0.55).min(1.0)) * 0.15
    };

    // Gently scale down very quiet frames (-58 dBFS .. -40 dBFS)
    if frame_rms < 0.01 {
        let t = ((frame_rms - 1.2e-3) / (0.01 - 1.2e-3)).clamp(0.0, 1.0);
        scale *= 0.65 + 0.35 * t;
    }

    let min_b = (target_bytes / 2).max(48);
    let max_b = ((target_bytes * 112) / 100).clamp(min_b, 1275);
    ((target_bytes as f32) * scale).round().clamp(min_b as f32, max_b as f32) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_celt_encode_sine_produces_valid_wem() {
        let sr = 48000usize;
        let pcm: Vec<f32> = (0..sr)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / (sr as f32)).sin() * 0.5)
            .collect();
        for bw in [CeltBandwidth::Superwideband, CeltBandwidth::Fullband] {
            let wem = CeltEncoder::encode_pcm_to_wem_with_bandwidth(&pcm, 64_000, bw).unwrap();
            let info = validate_wem(&wem).unwrap();
            assert_eq!(info.samples, sr as u32);
            assert_eq!(info.pre_skip, 120);
            assert_eq!(info.packet_count, 51);
        }
    }
}
