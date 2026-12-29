//! Pure Safe-Rust Bink Video v1 (`BIKi`) audio demuxer & Bink Audio (RDFT / DCT) decoder.

use std::f64::consts::PI;

use super::DecodedAudio;

const CRITICAL_FREQS: [u32; 25] = [
    100, 200, 300, 400, 510, 630, 770, 920, 1080, 1270, 1480, 1720, 2000, 2320, 2700, 3150, 3700,
    4400, 5300, 6400, 7700, 9500, 12000, 15500, 24500,
];

const RLE_LENGTH_TAB: [usize; 16] = [
    2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15, 16, 32, 64,
];

struct LsbBitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> LsbBitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit_pos: 0 }
    }

    #[inline]
    fn bits_left(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.bit_pos)
    }

    #[inline]
    fn get_bits(&mut self, n: usize) -> u32 {
        if n == 0 || self.bits_left() < n {
            self.bit_pos = (self.bit_pos + n).min(self.data.len() * 8);
            return 0;
        }
        let mut val = 0u32;
        for i in 0..n {
            let byte_idx = self.bit_pos >> 3;
            let bit_idx = self.bit_pos & 7;
            let b = (u32::from(self.data[byte_idx]) >> bit_idx) & 1;
            val |= b << i;
            self.bit_pos += 1;
        }
        val
    }

    #[inline]
    fn get_bit(&mut self) -> u32 {
        self.get_bits(1)
    }

    fn get_float(&mut self) -> f32 {
        let power = self.get_bits(5) as i32;
        let mantissa = self.get_bits(23) as f64;
        let sign = self.get_bit();
        let mut f = mantissa * 2.0f64.powi(power - 23);
        if sign != 0 {
            f = -f;
        }
        f as f32
    }

    fn align_32(&mut self) {
        let rem = self.bit_pos & 31;
        if rem != 0 {
            self.bit_pos += 32 - rem;
        }
    }
}

/// Radix-2 Cooley-Tukey complex FFT (inverse = true computes sum X[k] * exp(+i*2*pi*k*n/N)).
fn fft_radix2(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    debug_assert!(n.is_power_of_two());

    // Bit-reversal permutation
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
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

    let sign = if inverse { 1.0 } else { -1.0 };
    let mut len = 2usize;
    while len <= n {
        let half = len >> 1;
        let ang = sign * 2.0 * PI / (len as f64);
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        let mut i = 0usize;
        while i < n {
            let mut w_re = 1.0f64;
            let mut w_im = 0.0f64;
            for k in 0..half {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + half] * w_re - im[i + k + half] * w_im;
                let v_im = re[i + k + half] * w_im + im[i + k + half] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + half] = u_re - v_re;
                im[i + k + half] = u_im - v_im;
                let next_w_re = w_re * wlen_re - w_im * wlen_im;
                let next_w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_w_re;
                w_im = next_w_im;
            }
            i += len;
        }
        len <<= 1;
    }
}

/// Inverse RDFT matching FFmpeg's `av_tx` / `ff_rdft_calc` (IDFT_C2R, unnormalized):
/// Input `coeffs` of length `n` (power of 2):
///   `coeffs[0]` = DC (Re[0]), `coeffs[1]` = Nyquist (Re[n/2]),
///   `coeffs[2k], coeffs[2k+1]` = Re[k], Im[k] for k = 1..n/2.
/// Output: `out[t] = (1/2) * (Re[0] + (-1)^t Re[n/2] + 2 * sum_{k=1}^{n/2-1} (Re[k] cos(2pi k t/n) - Im[k] sin(2pi k t/n)))`
/// Wait: FFmpeg's `DFT_C2R` / `IDFT_C2R` uses `cos(2pi k t/n) + Im[k] sin(...)` or `- Im[k] sin(...)`?
/// In FFmpeg `binkaudio.c` (IDFT_C2R): `x[t] = sum_{k=0}^{N-1} X[k] * exp(+i 2pi k t / N)` with conjugate symmetry `X[N-k] = conj(X[k])`,
/// so `Re(X[k] e^{+i theta}) = Re[k] cos(theta) - Im[k] sin(theta)`!
/// And FFmpeg's `IDFT_C2R` scales by `0.5` (because it uses an N/2-point complex FFT with post-processing).
fn inverse_rdft(coeffs: &[f32], out: &mut [f32]) {
    let n = coeffs.len();
    let half = n / 2;
    let mut re = vec![0.0f64; n];
    let mut im = vec![0.0f64; n];

    re[0] = f64::from(coeffs[0]);
    re[half] = f64::from(coeffs[1]);
    for k in 1..half {
        let r = f64::from(coeffs[2 * k]);
        let i = f64::from(coeffs[2 * k + 1]);
        re[k] = r;
        im[k] = i;
        re[n - k] = r;
        im[n - k] = -i;
    }

    fft_radix2(&mut re, &mut im, true);

    // FFmpeg's IDFT_C2R has a factor of 0.5 relative to unnormalized N-point IDFT.
    for t in 0..n {
        out[t] = (re[t] * 0.5) as f32;
    }
}

/// Inverse DCT-III (matching FFmpeg's `DCT_III` used by Bink Audio DCT).
fn inverse_dct(coeffs: &[f32], out: &mut [f32]) {
    let n = coeffs.len();
    let mut re = vec![0.0f64; 2 * n];
    let mut im = vec![0.0f64; 2 * n];
    // DCT-III via 2N-point IFFT:
    // X[k] = coeffs[k] * exp(i * pi * k / (2N)) for k = 0..N-1
    // x[t] = Re(sum_{k=0}^{N-1} c_k * cos(pi * (t + 0.5) * k / N))
    // With coeffs[0] halved in standard DCT-III:
    re[0] = f64::from(coeffs[0]) * 0.5;
    for k in 1..n {
        let ang = PI * (k as f64) / ((2 * n) as f64);
        let c = f64::from(coeffs[k]);
        re[k] = c * ang.cos();
        im[k] = c * ang.sin();
        re[2 * n - k] = re[k];
        im[2 * n - k] = -im[k];
    }
    fft_radix2(&mut re, &mut im, true);
    for t in 0..n {
        out[t] = (re[t] * 0.25) as f32;
    }
}

struct BinkAudioDecoder {
    channels: usize,
    use_dct: bool,
    frame_len: usize,      // transform size (for RDFT stereo: 2 * frame_len_per_ch)
    overlap_len: usize,    // overlap samples (total interleaved for RDFT, per-ch for DCT)
    block_size: usize,     // output samples per block (total across channels)
    bands: Vec<usize>,
    quant_table: [f32; 96],
    previous: Vec<f32>,
    first: bool,
}

impl BinkAudioDecoder {
    fn new(mut sample_rate: u32, channels: usize, use_dct: bool) -> Self {
        let frame_len_bits = if sample_rate < 22050 {
            9
        } else if sample_rate < 44100 {
            10
        } else {
            11
        };
        let mut frame_len = 1usize << frame_len_bits;
        let mut overlap_len = frame_len / 16;
        let block_size = (frame_len - overlap_len) * channels;

        if !use_dct {
            sample_rate *= channels as u32;
            frame_len *= channels;
            overlap_len *= channels;
        }

        let sample_rate_half = (sample_rate + 1) / 2;
        let mut num_bands = 1usize;
        while num_bands < 25 && sample_rate_half > CRITICAL_FREQS[num_bands - 1] {
            num_bands += 1;
        }
        let mut bands = Vec::with_capacity(num_bands + 1);
        bands.push(1);
        for i in 1..num_bands {
            let b = ((CRITICAL_FREQS[i - 1] as u64) * ((frame_len / 2) as u64)
                / u64::from(sample_rate_half)) as usize;
            bands.push(b.min(frame_len / 2));
        }
        bands.push(frame_len / 2);

        let root = if use_dct {
            2.0f64 / (frame_len as f64).sqrt()
        } else {
            2.0f64 / (frame_len as f64).sqrt()
        };
        // Scale from int16 range ([-32768, 32767]) directly into f32 [-1.0, 1.0].
        let norm_root = root / 32768.0;
        let mut quant_table = [0.0f32; 96];
        for (i, q) in quant_table.iter_mut().enumerate() {
            *q = ((i as f64 * 0.152_891_647_872_219_538_23).exp() * norm_root) as f32;
        }

        let prev_len = if use_dct {
            overlap_len * channels
        } else {
            overlap_len
        };

        Self {
            channels,
            use_dct,
            frame_len,
            overlap_len,
            block_size,
            bands,
            quant_table,
            previous: vec![0.0f32; prev_len],
            first: true,
        }
    }

    fn decode_block(&mut self, br: &mut LsbBitReader<'_>, out_samples: &mut Vec<f32>) -> bool {
        if br.bits_left() < 64 {
            return false;
        }
        if self.use_dct {
            br.get_bits(2);
        }
        let num_bands = self.bands.len() - 1;
        let transform_channels = if self.use_dct { self.channels } else { 1 };
        let mut ch_out = vec![vec![0.0f32; self.frame_len]; transform_channels];

        for ch in 0..transform_channels {
            let mut coeffs = vec![0.0f32; self.frame_len];
            let scale = (2.0f64 / (self.frame_len as f64).sqrt() / 32768.0) as f32;
            coeffs[0] = br.get_float() * scale;
            coeffs[1] = br.get_float() * scale;

            let mut quant = vec![0.0f32; num_bands];
            for q in &mut quant {
                let v = (br.get_bits(8) as usize).min(95);
                *q = self.quant_table[v];
            }

            let mut i = 2usize;
            let mut k = 0usize;
            let mut q = quant[0];
            while i < self.frame_len {
                let mut j = if br.get_bit() != 0 {
                    let v = br.get_bits(4) as usize;
                    i + RLE_LENGTH_TAB[v] * 8
                } else {
                    i + 8
                };
                if j > self.frame_len {
                    j = self.frame_len;
                }
                let width = br.get_bits(4) as usize;
                if width == 0 {
                    i = j;
                    while k < num_bands && self.bands[k] * 2 <= i {
                        q = quant[k];
                        k += 1;
                    }
                } else {
                    while i < j {
                        if k < num_bands && self.bands[k] * 2 == i {
                            q = quant[k];
                            k += 1;
                        }
                        let coeff = br.get_bits(width);
                        if coeff != 0 {
                            let v = (coeff as f32) * q;
                            coeffs[i] = if br.get_bit() != 0 { -v } else { v };
                        }
                        i += 1;
                    }
                }
            }

            if self.use_dct {
                coeffs[0] /= 0.5;
                inverse_dct(&coeffs, &mut ch_out[ch]);
            } else {
                inverse_rdft(&coeffs, &mut ch_out[ch]);
            }
        }

        if self.use_dct {
            let step = self.frame_len - self.overlap_len;
            if !self.first {
                for ch in 0..self.channels {
                    let prev_base = ch * self.overlap_len;
                    for j in 0..self.overlap_len {
                        let w1 = (self.overlap_len - j) as f32;
                        let w2 = j as f32;
                        ch_out[ch][j] = (self.previous[prev_base + j] * w1 + ch_out[ch][j] * w2)
                            / (self.overlap_len as f32);
                    }
                }
            }
            for t in 0..step {
                for ch in 0..self.channels {
                    out_samples.push(ch_out[ch][t].clamp(-1.0, 1.0));
                }
            }
            for ch in 0..self.channels {
                let prev_base = ch * self.overlap_len;
                self.previous[prev_base..prev_base + self.overlap_len]
                    .copy_from_slice(&ch_out[ch][step..step + self.overlap_len]);
            }
        } else {
            // RDFT: ch_out[0] holds interleaved samples when stereo!
            // Note: in Bink Audio RDFT stereo, the transform output is interleaved [L0, R0, L1, R1, ...].
            let samples = &mut ch_out[0];
            if !self.first {
                let ov_per_ch = self.overlap_len / self.channels;
                for j in 0..ov_per_ch {
                    let w1 = (ov_per_ch - j) as f32;
                    let w2 = j as f32;
                    let inv = 1.0 / (ov_per_ch as f32);
                    for c in 0..self.channels {
                        let idx = j * self.channels + c;
                        samples[idx] = (self.previous[idx] * w1 + samples[idx] * w2) * inv;
                    }
                }
            }
            for &s in &samples[..self.block_size] {
                out_samples.push(s.clamp(-1.0, 1.0));
            }
            self.previous
                .copy_from_slice(&samples[self.block_size..self.block_size + self.overlap_len]);
        }

        self.first = false;
        br.align_32();
        true
    }
}

/// Decodes the first audio track of a Bink Video v1 (`BIKi` / `BIK*`) file into `DecodedAudio`.
pub fn decode_bink_audio(data: &[u8]) -> Result<DecodedAudio, String> {
    if data.len() < 44 || &data[0..3] != b"BIK" {
        return Err("not a Bink v1 (BIK) file".to_string());
    }
    let num_frames = u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
    let num_audio_tracks = u32::from_le_bytes(data[40..44].try_into().unwrap()) as usize;
    if num_audio_tracks == 0 {
        return Err("BIK file contains no audio tracks".to_string());
    }

    let mut pos = 44usize;
    let track_hdr_bytes = num_audio_tracks * 12;
    if pos + track_hdr_bytes > data.len() {
        return Err("truncated BIK audio track header".to_string());
    }
    // Skip max_audio_packet_size[num_audio_tracks]
    pos += num_audio_tracks * 4;

    // Read track 0 sample_rate & flags
    let sample_rate = u32::from(u16::from_le_bytes([data[pos], data[pos + 1]]));
    let flags = u16::from_le_bytes([data[pos + 2], data[pos + 3]]);
    let channels = if (flags & 0x2000) != 0 { 2usize } else { 1usize };
    let use_dct = (flags & 0x1000) != 0;
    pos += num_audio_tracks * 4;
    // Skip track_id[num_audio_tracks]
    pos += num_audio_tracks * 4;

    // Frame offset table: num_frames + 1 uint32 entries
    let table_bytes = (num_frames + 1) * 4;
    if pos + table_bytes > data.len() {
        return Err("truncated BIK frame index table".to_string());
    }
    let mut offsets = Vec::with_capacity(num_frames + 1);
    for i in 0..=num_frames {
        let raw = u32::from_le_bytes(data[pos + i * 4..pos + i * 4 + 4].try_into().unwrap());
        offsets.push((raw & !1) as usize);
    }

    let mut dec = BinkAudioDecoder::new(sample_rate, channels, use_dct);
    let mut samples = Vec::new();

    for f in 0..num_frames {
        let start = offsets[f];
        let end = offsets[f + 1];
        if start >= end || end > data.len() {
            continue;
        }
        let mut fpos = start;
        for track in 0..num_audio_tracks {
            if fpos + 4 > end {
                break;
            }
            let pkt_len = u32::from_le_bytes(data[fpos..fpos + 4].try_into().unwrap()) as usize;
            fpos += 4;
            if fpos + pkt_len > end {
                break;
            }
            if track == 0 && pkt_len > 4 {
                let reported_bytes =
                    u32::from_le_bytes(data[fpos..fpos + 4].try_into().unwrap()) as usize;
                let expected_samples = reported_bytes / 2; // 16-bit PCM samples across all channels
                let mut br = LsbBitReader::new(&data[fpos + 4..fpos + pkt_len]);
                let start_len = samples.len();
                while samples.len() - start_len < expected_samples {
                    if !dec.decode_block(&mut br, &mut samples) {
                        break;
                    }
                }
                if samples.len() - start_len > expected_samples {
                    samples.truncate(start_len + expected_samples);
                }
            }
            fpos += pkt_len;
        }
    }

    if samples.is_empty() {
        return Err("no Bink audio samples decoded".to_string());
    }

    Ok(DecodedAudio {
        sample_rate,
        channels: channels as u16,
        samples,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    #[ignore]
    fn test_decode_real_oblivion_biks() {
        for name in ["OblivionIntro.bik", "OblivionOutro.bik"] {
            let p = PathBuf::from(r"D:\SteamLibrary\steamapps\common\Oblivion\Data\Video").join(name);
            let data = std::fs::read(&p).unwrap();
            let dec = decode_bink_audio(&data).unwrap();
            let mono = dec.to_mono();
            let dur_s = (mono.len() as f64) / f64::from(dec.sample_rate);
            let rms = (mono.iter().map(|&s| f64::from(s) * f64::from(s)).sum::<f64>()
                / (mono.len() as f64))
                .sqrt();
            println!(
                "Decoded {name}: sr={} ch={} mono_samples={} dur={dur_s:.2}s rms={rms:.5}",
                dec.sample_rate,
                dec.channels,
                mono.len()
            );
            assert!(dec.sample_rate == 44100 && dec.channels == 2);
            assert!(mono.iter().all(|s| s.is_finite()));
            assert!(rms > 0.01 && rms < 0.5, "unexpected RMS {rms} for {name}");
        }
    }
}
