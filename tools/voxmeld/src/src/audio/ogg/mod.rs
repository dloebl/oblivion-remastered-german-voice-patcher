//! Pure Safe-Rust Ogg container demuxer & Vorbis I audio decoder.
//!
//! Reference: Xiph.Org Vorbis I specification (https://xiph.org/vorbis/doc/Vorbis_I_spec.html).

use std::f64::consts::PI;

use super::DecodedAudio;

/// Vorbis I `FLOOR1_fromdB_LOOKUP` table (256 entries, dB index 0..=255 -> linear amplitude).
#[rustfmt::skip]
const FLOOR1_FROM_DB_LOOKUP: [f32; 256] = [
    1.0649863e-07, 1.1341951e-07, 1.2079015e-07, 1.2863978e-07,
    1.3699951e-07, 1.4590251e-07, 1.5538408e-07, 1.6548181e-07,
    1.7623575e-07, 1.8768855e-07, 1.9988561e-07, 2.1287530e-07,
    2.2670913e-07, 2.4144197e-07, 2.5713223e-07, 2.7384213e-07,
    2.9163793e-07, 3.1059021e-07, 3.3077411e-07, 3.5226968e-07,
    3.7516214e-07, 3.9954229e-07, 4.2550680e-07, 4.5315863e-07,
    4.8260743e-07, 5.1396998e-07, 5.4737065e-07, 5.8294187e-07,
    6.2082472e-07, 6.6116941e-07, 7.0413592e-07, 7.4989464e-07,
    7.9862701e-07, 8.5052630e-07, 9.0579828e-07, 9.6466216e-07,
    1.0273513e-06, 1.0941144e-06, 1.1652161e-06, 1.2409384e-06,
    1.3215816e-06, 1.4074654e-06, 1.4989305e-06, 1.5963394e-06,
    1.7000785e-06, 1.8105592e-06, 1.9282195e-06, 2.0535261e-06,
    2.1869758e-06, 2.3290978e-06, 2.4804557e-06, 2.6416497e-06,
    2.8133190e-06, 2.9961443e-06, 3.1908506e-06, 3.3982101e-06,
    3.6190449e-06, 3.8542308e-06, 4.1047004e-06, 4.3714470e-06,
    4.6555282e-06, 4.9580707e-06, 5.2802740e-06, 5.6234160e-06,
    5.9888572e-06, 6.3780469e-06, 6.7925283e-06, 7.2339451e-06,
    7.7040476e-06, 8.2047000e-06, 8.7378876e-06, 9.3057248e-06,
    9.9104632e-06, 1.0554501e-05, 1.1240392e-05, 1.1970856e-05,
    1.2748789e-05, 1.3577278e-05, 1.4459606e-05, 1.5399272e-05,
    1.6400004e-05, 1.7465768e-05, 1.8600792e-05, 1.9809576e-05,
    2.1096914e-05, 2.2467911e-05, 2.3928002e-05, 2.5482978e-05,
    2.7139006e-05, 2.8902651e-05, 3.0780908e-05, 3.2781225e-05,
    3.4911534e-05, 3.7180282e-05, 3.9596466e-05, 4.2169667e-05,
    4.4910090e-05, 4.7828601e-05, 5.0936773e-05, 5.4246931e-05,
    5.7772202e-05, 6.1526565e-05, 6.5524908e-05, 6.9783085e-05,
    7.4317983e-05, 7.9147585e-05, 8.4291040e-05, 8.9768747e-05,
    9.5602426e-05, 0.00010181521, 0.00010843174, 0.00011547824,
    0.00012298267, 0.00013097477, 0.00013948625, 0.00014855085,
    0.00015820453, 0.00016848555, 0.00017943469, 0.00019109536,
    0.00020351382, 0.00021673929, 0.00023082423, 0.00024582449,
    0.00026179955, 0.00027881276, 0.00029693158, 0.00031622787,
    0.00033677814, 0.00035866388, 0.00038197188, 0.00040679456,
    0.00043323036, 0.00046138411, 0.00049136745, 0.00052329927,
    0.00055730621, 0.00059352311, 0.00063209358, 0.00067317058,
    0.00071691700, 0.00076350630, 0.00081312324, 0.00086596457,
    0.00092223983, 0.00098217216, 0.0010459992,  0.0011139742,
    0.0011863665,  0.0012634633,  0.0013455702,  0.0014330129,
    0.0015261382,  0.0016253153,  0.0017309374,  0.0018434235,
    0.0019632195,  0.0020908006,  0.0022266726,  0.0023713743,
    0.0025254795,  0.0026895994,  0.0028643847,  0.0030505286,
    0.0032487691,  0.0034598925,  0.0036847358,  0.0039241906,
    0.0041792066,  0.0044507950,  0.0047400328,  0.0050480668,
    0.0053761186,  0.0057254891,  0.0060975636,  0.0064938176,
    0.0069158225,  0.0073652516,  0.0078438871,  0.0083536271,
    0.0088964928,  0.009474637,   0.010090352,   0.010746080,
    0.011444421,   0.012188144,   0.012980198,   0.013823725,
    0.014722068,   0.015678791,   0.016697687,   0.017782797,
    0.018938423,   0.020169149,   0.021479854,   0.022875735,
    0.024362330,   0.025945531,   0.027631618,   0.029427276,
    0.031339626,   0.033376252,   0.035545228,   0.037855157,
    0.040315199,   0.042935108,   0.045725273,   0.048696758,
    0.051861348,   0.055231591,   0.058820850,   0.062643361,
    0.066714279,   0.071049749,   0.075666962,   0.080584227,
    0.085821044,   0.091398179,   0.097337747,   0.10366330,
    0.11039993,    0.11757434,    0.12521498,    0.13335215,
    0.14201813,    0.15124727,    0.16107617,    0.17154380,
    0.18269168,    0.19456402,    0.20720788,    0.22067342,
    0.23501402,    0.25028656,    0.26655159,    0.28387361,
    0.30232132,    0.32196786,    0.34289114,    0.36517414,
    0.38890521,    0.41417847,    0.44109412,    0.46975890,
    0.50028648,    0.53279791,    0.56742212,    0.60429640,
    0.64356699,    0.68538959,    0.72993007,    0.77736504,
    0.82788260,    0.88168307,    0.9389798,     1.0,
];

/// Decodes an Ogg Vorbis (`OggS` + `vorbis`) buffer into interleaved PCM `f32`.
pub fn decode_ogg(data: &[u8]) -> Result<DecodedAudio, String> {
    let packets = demux_ogg_packets(data)?;
    if packets.len() < 3 {
        return Err(format!(
            "Ogg stream has only {} packets (need at least 3 Vorbis headers)",
            packets.len()
        ));
    }

    let ident = parse_ident_header(&packets[0].data)?;
    parse_comment_header(&packets[1].data)?;
    let setup = parse_setup_header(&packets[2].data, ident.channels)?;

    let mut decoder = VorbisDecoder::new(ident, setup);
    let mut output: Vec<f32> = Vec::new();
    let mut last_granule: i64 = 0;

    for pkt in &packets[3..] {
        if pkt.data.is_empty() {
            continue;
        }
        let produced = decoder.decode_packet(&pkt.data)?;
        if let Some(frames) = produced {
            output.extend_from_slice(&frames);
        }
        if pkt.granule_pos >= 0 {
            last_granule = pkt.granule_pos;
        }
    }

    let ch = usize::from(decoder.ident.channels);
    if last_granule > 0 {
        let max_samples = (last_granule as usize).saturating_mul(ch);
        if output.len() > max_samples {
            output.truncate(max_samples);
        }
    }

    Ok(DecodedAudio {
        sample_rate: decoder.ident.sample_rate,
        channels: decoder.ident.channels,
        samples: output,
    })
}

// ---------------------------------------------------------------------------
// Ogg Page Demuxer
// ---------------------------------------------------------------------------

struct OggPacket {
    data: Vec<u8>,
    granule_pos: i64,
}

fn demux_ogg_packets(data: &[u8]) -> Result<Vec<OggPacket>, String> {
    if data.len() < 27 || &data[0..4] != b"OggS" {
        return Err("not an Ogg stream (missing OggS magic)".to_string());
    }

    let mut pos = 0usize;
    let mut target_serial: Option<u32> = None;
    let mut packets = Vec::new();
    let mut cur_pkt = Vec::new();

    while pos + 27 <= data.len() {
        if &data[pos..pos + 4] != b"OggS" {
            // Try resyncing to next OggS
            if let Some(rel) = data[pos + 1..].windows(4).position(|w| w == b"OggS") {
                pos += 1 + rel;
                continue;
            }
            break;
        }
        let version = data[pos + 4];
        if version != 0 {
            return Err(format!("unsupported Ogg page version {version}"));
        }
        let header_type = data[pos + 5];
        let granule_pos = i64::from_le_bytes(data[pos + 6..pos + 14].try_into().unwrap());
        let serial_no = u32::from_le_bytes(data[pos + 14..pos + 18].try_into().unwrap());
        let page_segments = usize::from(data[pos + 26]);

        let seg_table_start = pos + 27;
        let seg_table_end = seg_table_start + page_segments;
        if seg_table_end > data.len() {
            break;
        }
        let seg_table = &data[seg_table_start..seg_table_end];
        let body_len: usize = seg_table.iter().map(|&b| usize::from(b)).sum();
        let body_start = seg_table_end;
        let body_end = body_start + body_len;
        if body_end > data.len() {
            break;
        }
        let body = &data[body_start..body_end];
        pos = body_end;

        let chosen = *target_serial.get_or_insert(serial_no);
        if serial_no != chosen {
            continue;
        }

        // If not a continuation page, discard any partial packet left over.
        if (header_type & 0x01) == 0 && !cur_pkt.is_empty() {
            cur_pkt.clear();
        }

        let mut bpos = 0usize;
        for (idx, &lace) in seg_table.iter().enumerate() {
            let n = usize::from(lace);
            cur_pkt.extend_from_slice(&body[bpos..bpos + n]);
            bpos += n;
            if lace < 255 {
                let is_last_on_page = idx + 1 == seg_table.len()
                    || seg_table[idx + 1..].iter().all(|&l| l == 255);
                let gpos = if is_last_on_page { granule_pos } else { -1 };
                packets.push(OggPacket {
                    data: std::mem::take(&mut cur_pkt),
                    granule_pos: gpos,
                });
            }
        }

        // EOS flag
        if (header_type & 0x04) != 0 {
            break;
        }
    }

    Ok(packets)
}

// ---------------------------------------------------------------------------
// LSB Bitstream Reader
// ---------------------------------------------------------------------------

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_pos: u8,
    eof: bool,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            bit_pos: 0,
            eof: false,
        }
    }

    #[inline]
    fn read_bit(&mut self) -> u32 {
        if self.byte_pos >= self.data.len() {
            self.eof = true;
            return 0;
        }
        let b = (u32::from(self.data[self.byte_pos]) >> self.bit_pos) & 1;
        self.bit_pos += 1;
        if self.bit_pos == 8 {
            self.bit_pos = 0;
            self.byte_pos += 1;
        }
        b
    }

    #[inline]
    fn read_bool(&mut self) -> bool {
        self.read_bit() != 0
    }

    #[inline]
    fn read_bits(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let mut val = 0u32;
        let mut remaining = n;
        let mut shift = 0u32;
        while remaining > 0 {
            if self.byte_pos >= self.data.len() {
                self.eof = true;
                return val;
            }
            let avail = 8 - u32::from(self.bit_pos);
            let take = remaining.min(avail);
            let mask = (1u32 << take) - 1;
            let bits = (u32::from(self.data[self.byte_pos]) >> self.bit_pos) & mask;
            val |= bits << shift;
            shift += take;
            remaining -= take;
            self.bit_pos += take as u8;
            if self.bit_pos == 8 {
                self.bit_pos = 0;
                self.byte_pos += 1;
            }
        }
        val
    }
}

#[inline]
fn ilog(v: i32) -> u32 {
    if v <= 0 {
        return 0;
    }
    32 - (v as u32).leading_zeros()
}

fn float32_unpack(val: u32) -> f32 {
    let mant = (val & 0x1F_FFFF) as i32;
    let sign = val & 0x8000_0000;
    let exp = ((val & 0x7FE0_0000) >> 21) as i32;
    let mant = if sign != 0 { -mant } else { mant };
    (mant as f64 * 2.0f64.powi(exp - 788)) as f32
}

fn lookup1_values(entries: usize, dimensions: usize) -> usize {
    if entries == 0 || dimensions == 0 {
        return 0;
    }
    let mut r = ((entries as f64).ln() / (dimensions as f64)).exp().floor() as usize;
    while r.checked_pow(dimensions as u32).is_some_and(|p| p <= entries) {
        r += 1;
    }
    r.saturating_sub(1)
}

// ---------------------------------------------------------------------------
// Headers & Codebooks
// ---------------------------------------------------------------------------

struct IdentHeader {
    channels: u16,
    sample_rate: u32,
    blocksize_0: usize,
    blocksize_1: usize,
}

fn parse_ident_header(pkt: &[u8]) -> Result<IdentHeader, String> {
    if pkt.len() < 30 || pkt[0] != 1 || &pkt[1..7] != b"vorbis" {
        return Err("invalid Vorbis identification header".to_string());
    }
    let version = u32::from_le_bytes(pkt[7..11].try_into().unwrap());
    if version != 0 {
        return Err(format!("unsupported Vorbis version {version}"));
    }
    let channels = u16::from(pkt[11]);
    let sample_rate = u32::from_le_bytes(pkt[12..16].try_into().unwrap());
    let bs = pkt[28];
    let bs0 = 1usize << (bs & 0x0F);
    let bs1 = 1usize << (bs >> 4);
    if channels == 0 || sample_rate == 0 {
        return Err("Vorbis header has zero channels or sample rate".to_string());
    }
    if !(64..=8192).contains(&bs0) || !(64..=8192).contains(&bs1) || bs0 > bs1 {
        return Err(format!("invalid Vorbis blocksizes {bs0}/{bs1}"));
    }
    if (pkt[29] & 1) == 0 {
        return Err("Vorbis identification header framing bit is 0".to_string());
    }
    Ok(IdentHeader {
        channels,
        sample_rate,
        blocksize_0: bs0,
        blocksize_1: bs1,
    })
}

fn parse_comment_header(pkt: &[u8]) -> Result<(), String> {
    if pkt.len() < 7 || pkt[0] != 3 || &pkt[1..7] != b"vorbis" {
        return Err("invalid Vorbis comment header".to_string());
    }
    Ok(())
}

/// Binary Huffman tree node for fast, unambiguous LSB-first Vorbis decoding.
/// Internal nodes have `left`/`right` indices; leaves have `sym >= 0`.
struct HuffNode {
    left: i32,
    right: i32,
    sym: i32,
}

struct Codebook {
    dimensions: usize,
    tree: Vec<HuffNode>,
    vq: Vec<f32>, // flattened [entries * dimensions] when lookup_type > 0
}

impl Codebook {
    fn parse(br: &mut BitReader<'_>) -> Result<Self, String> {
        let sync = br.read_bits(24);
        if sync != 0x564342 {
            return Err(format!("invalid codebook sync pattern 0x{sync:06X}"));
        }
        let dimensions = br.read_bits(16) as usize;
        let entries = br.read_bits(24) as usize;
        let ordered = br.read_bool();

        let mut lengths = vec![0u8; entries];
        if !ordered {
            let sparse = br.read_bool();
            for len in &mut lengths {
                if sparse {
                    let flag = br.read_bool();
                    if flag {
                        *len = (br.read_bits(5) + 1) as u8;
                    } else {
                        *len = 0;
                    }
                } else {
                    *len = (br.read_bits(5) + 1) as u8;
                }
            }
        } else {
            let mut cur_entry = 0usize;
            let mut cur_len = (br.read_bits(5) + 1) as u8;
            while cur_entry < entries {
                let rem = (entries - cur_entry) as i32;
                let number = br.read_bits(ilog(rem)) as usize;
                let end = (cur_entry + number).min(entries);
                for len in &mut lengths[cur_entry..end] {
                    *len = cur_len;
                }
                cur_entry = end;
                cur_len = cur_len.saturating_add(1);
            }
        }

        let tree = build_huff_tree(&lengths)?;

        let lookup_type = br.read_bits(4);
        let vq = if lookup_type == 0 {
            Vec::new()
        } else if lookup_type == 1 || lookup_type == 2 {
            let min_val = float32_unpack(br.read_bits(32));
            let delta_val = float32_unpack(br.read_bits(32));
            let value_bits = br.read_bits(4) + 1;
            let sequence_p = br.read_bool();
            let lookup_values = if lookup_type == 1 {
                lookup1_values(entries, dimensions)
            } else {
                entries * dimensions
            };
            let mut multiplicands = Vec::with_capacity(lookup_values);
            for _ in 0..lookup_values {
                multiplicands.push(br.read_bits(value_bits) as f32);
            }

            let mut out = vec![0.0f32; entries * dimensions];
            if lookup_type == 1 {
                for i in 0..entries {
                    let mut last = 0.0f32;
                    let mut index_divisor = 1usize;
                    for j in 0..dimensions {
                        let off = (i / index_divisor) % lookup_values;
                        let val = multiplicands[off] * delta_val + min_val + last;
                        out[i * dimensions + j] = val;
                        if sequence_p {
                            last = val;
                        }
                        index_divisor = index_divisor.saturating_mul(lookup_values);
                    }
                }
            } else {
                for i in 0..entries {
                    let mut last = 0.0f32;
                    let mut off = i * dimensions;
                    for j in 0..dimensions {
                        let val = multiplicands[off] * delta_val + min_val + last;
                        out[i * dimensions + j] = val;
                        if sequence_p {
                            last = val;
                        }
                        off += 1;
                    }
                }
            }
            out
        } else {
            return Err(format!("invalid codebook lookup type {lookup_type}"));
        };

        Ok(Self {
            dimensions,
            tree,
            vq,
        })
    }

    #[inline]
    fn decode_scalar(&self, br: &mut BitReader<'_>) -> Option<usize> {
        if self.tree.is_empty() {
            return None;
        }
        let mut node = 0usize;
        loop {
            let n = &self.tree[node];
            if n.sym >= 0 {
                return Some(n.sym as usize);
            }
            if br.eof {
                return None;
            }
            let bit = br.read_bit();
            let next = if bit == 0 { n.left } else { n.right };
            if next < 0 {
                return None;
            }
            node = next as usize;
        }
    }

    #[inline]
    fn decode_vector(&self, br: &mut BitReader<'_>) -> Option<&[f32]> {
        let idx = self.decode_scalar(br)?;
        if self.vq.is_empty() {
            return None;
        }
        let start = idx * self.dimensions;
        let end = start + self.dimensions;
        self.vq.get(start..end)
    }
}

/// Builds a Vorbis canonical Huffman tree (assigned in entry order from shortest/leftmost slot).
fn build_huff_tree(lengths: &[u8]) -> Result<Vec<HuffNode>, String> {
    let mut used_count = 0usize;
    let mut last_used = 0usize;
    for (sym, &len_u8) in lengths.iter().enumerate() {
        let len = usize::from(len_u8);
        if len == 0 {
            continue;
        }
        if len > 32 {
            return Err(format!("invalid Huffman codeword length {len}"));
        }
        used_count += 1;
        last_used = sym;
    }

    let mut tree = vec![HuffNode {
        left: -1,
        right: -1,
        sym: -1,
    }];

    if used_count == 0 {
        return Ok(tree);
    }
    if used_count == 1 {
        let sym = last_used as i32;
        let len = usize::from(lengths[last_used]);
        let mut node = 0usize;
        for _ in 0..len {
            let child = tree.len() as i32;
            tree.push(HuffNode {
                left: -1,
                right: -1,
                sym: -1,
            });
            tree[node].left = child;
            node = child as usize;
        }
        tree[node].sym = sym;
        return Ok(tree);
    }

    let mut markers = [0u32; 33];
    for (sym, &len_u8) in lengths.iter().enumerate() {
        let len = usize::from(len_u8);
        if len == 0 {
            continue;
        }
        let entry = markers[len];
        if len < 32 && (entry >> len) != 0 {
            return Err("overspecified Huffman tree".to_string());
        }
        // Update markers per libvorbis `_make_words`
        for i in (1..=len).rev() {
            if (markers[i] & 1) != 0 {
                if i == 1 {
                    markers[1] += 1;
                } else {
                    markers[i] = markers[i - 1] << 1;
                }
                break;
            }
            markers[i] += 1;
        }
        let mut prev_entry = entry;
        for i in (len + 1)..33 {
            if (markers[i] >> 1) == prev_entry {
                prev_entry = markers[i];
                markers[i] = markers[i - 1] << 1;
            } else {
                break;
            }
        }

        // Insert codeword LSB-first (bit len-1 down to 0 in standard MSB order -> reversed in Vorbis!)
        // In Vorbis bitstreams, bits are read in order from LSB (first bit read) matching MSB of codeword.
        let mut node = 0usize;
        for bit_idx in (0..len).rev() {
            let bit = (entry >> bit_idx) & 1;
            let next = if bit == 0 {
                tree[node].left
            } else {
                tree[node].right
            };
            if next < 0 {
                let child = tree.len() as i32;
                tree.push(HuffNode {
                    left: -1,
                    right: -1,
                    sym: -1,
                });
                if bit == 0 {
                    tree[node].left = child;
                } else {
                    tree[node].right = child;
                }
                node = child as usize;
            } else {
                node = next as usize;
            }
        }
        tree[node].sym = sym as i32;
    }

    Ok(tree)
}

// ---------------------------------------------------------------------------
// Floors, Residues, Mappings, Modes
// ---------------------------------------------------------------------------

struct Floor1 {
    multiplier: i32,
    range: i32,
    partition_class_list: Vec<usize>,
    class_dimensions: Vec<usize>,
    class_subclasses: Vec<usize>,
    class_masterbooks: Vec<usize>,
    subclass_books: Vec<Vec<i32>>,
    x_list: Vec<i32>,
    sort_index: Vec<usize>,
    low_neighbors: Vec<usize>,
    high_neighbors: Vec<usize>,
}

struct Floor0 {
    order: usize,
    rate: u32,
    bark_map_size: usize,
    amp_bits: u32,
    amp_offset: u32,
    books: Vec<usize>,
}

enum Floor {
    Type0(Floor0),
    Type1(Floor1),
}

struct Residue {
    res_type: u16,
    begin: usize,
    end: usize,
    partition_size: usize,
    classifications: usize,
    classbook: usize,
    cascade: Vec<u8>,
    books: Vec<[i32; 8]>,
}

struct Mapping {
    submaps: usize,
    mux: Vec<usize>,
    submap_floor: Vec<usize>,
    submap_residue: Vec<usize>,
    coupling_mag: Vec<usize>,
    coupling_ang: Vec<usize>,
}

struct Mode {
    blockflag: bool,
    mapping: usize,
}

struct Setup {
    codebooks: Vec<Codebook>,
    floors: Vec<Floor>,
    residues: Vec<Residue>,
    mappings: Vec<Mapping>,
    modes: Vec<Mode>,
}

fn low_neighbor(v: &[i32], x: usize) -> usize {
    let mut best = 0usize;
    let mut best_val = -1i32;
    for (i, &val) in v.iter().enumerate().take(x) {
        if val < v[x] && val > best_val {
            best_val = val;
            best = i;
        }
    }
    best
}

fn high_neighbor(v: &[i32], x: usize) -> usize {
    let mut best = 0usize;
    let mut best_val = i32::MAX;
    for (i, &val) in v.iter().enumerate().take(x) {
        if val > v[x] && val < best_val {
            best_val = val;
            best = i;
        }
    }
    best
}

fn render_point(x0: i32, y0: i32, x1: i32, y1: i32, x: i32) -> i32 {
    let dy = y1 - y0;
    let adx = x1 - x0;
    if adx == 0 {
        return y0;
    }
    let ady = dy.abs();
    let err = ady * (x - x0);
    let off = err / adx;
    if dy < 0 {
        y0 - off
    } else {
        y0 + off
    }
}

fn render_line(x0: i32, y0: i32, x1: i32, y1: i32, out: &mut [f32]) {
    let dy = y1 - y0;
    let adx = x1 - x0;
    if adx <= 0 {
        return;
    }
    let ady = dy.abs();
    let base = dy / adx;
    let sy = if dy < 0 { base - 1 } else { base + 1 };
    let ady = ady - base.abs() * adx;
    let mut err = 0i32;
    let mut y = y0;
    if x0 >= 0 && (x0 as usize) < out.len() {
        out[x0 as usize] *= FLOOR1_FROM_DB_LOOKUP[y.clamp(0, 255) as usize];
    }
    for x in (x0 + 1)..x1 {
        if (x as usize) >= out.len() {
            break;
        }
        err += ady;
        if err >= adx {
            err -= adx;
            y += sy;
        } else {
            y += base;
        }
        if x >= 0 {
            out[x as usize] *= FLOOR1_FROM_DB_LOOKUP[y.clamp(0, 255) as usize];
        }
    }
}

fn parse_setup_header(pkt: &[u8], channels: u16) -> Result<Setup, String> {
    if pkt.len() < 8 || pkt[0] != 5 || &pkt[1..7] != b"vorbis" {
        return Err("invalid Vorbis setup header".to_string());
    }
    let mut br = BitReader::new(&pkt[7..]);

    // Codebooks
    let cb_count = br.read_bits(8) as usize + 1;
    let mut codebooks = Vec::with_capacity(cb_count);
    for i in 0..cb_count {
        codebooks.push(
            Codebook::parse(&mut br).map_err(|e| format!("codebook {i}: {e}"))?,
        );
    }

    // Time domain transforms (placeholders)
    let time_count = br.read_bits(6) as usize + 1;
    for _ in 0..time_count {
        if br.read_bits(16) != 0 {
            return Err("non-zero Vorbis time domain transform".to_string());
        }
    }

    // Floors
    let floor_count = br.read_bits(6) as usize + 1;
    let mut floors = Vec::with_capacity(floor_count);
    for i in 0..floor_count {
        let floor_type = br.read_bits(16);
        match floor_type {
            0 => {
                let order = br.read_bits(8) as usize;
                let rate = br.read_bits(16);
                let bark_map_size = br.read_bits(16) as usize;
                let amp_bits = br.read_bits(6);
                let amp_offset = br.read_bits(8);
                let num_books = br.read_bits(4) as usize + 1;
                let mut books = Vec::with_capacity(num_books);
                for _ in 0..num_books {
                    let b = br.read_bits(8) as usize;
                    if b >= codebooks.len() {
                        return Err(format!("floor0 {i}: book {b} out of range"));
                    }
                    books.push(b);
                }
                floors.push(Floor::Type0(Floor0 {
                    order,
                    rate,
                    bark_map_size,
                    amp_bits,
                    amp_offset,
                    books,
                }));
            }
            1 => {
                let partitions = br.read_bits(5) as usize;
                let mut partition_class_list = Vec::with_capacity(partitions);
                let mut max_class: isize = -1;
                for _ in 0..partitions {
                    let c = br.read_bits(4) as usize;
                    if (c as isize) > max_class {
                        max_class = c as isize;
                    }
                    partition_class_list.push(c);
                }
                let class_count = (max_class + 1) as usize;
                let mut class_dimensions = vec![0usize; class_count];
                let mut class_subclasses = vec![0usize; class_count];
                let mut class_masterbooks = vec![0usize; class_count];
                let mut subclass_books = vec![Vec::new(); class_count];
                for c in 0..class_count {
                    class_dimensions[c] = br.read_bits(3) as usize + 1;
                    class_subclasses[c] = br.read_bits(2) as usize;
                    if class_subclasses[c] != 0 {
                        class_masterbooks[c] = br.read_bits(8) as usize;
                    }
                    let num_sub = 1usize << class_subclasses[c];
                    let mut sbooks = Vec::with_capacity(num_sub);
                    for _ in 0..num_sub {
                        sbooks.push(br.read_bits(8) as i32 - 1);
                    }
                    subclass_books[c] = sbooks;
                }
                let mult = br.read_bits(2) as i32 + 1;
                let rangebits = br.read_bits(4);
                let mut x_list = vec![0i32, 1i32 << rangebits];
                for &cls in &partition_class_list {
                    for _ in 0..class_dimensions[cls] {
                        x_list.push(br.read_bits(rangebits) as i32);
                    }
                }
                let range = match mult {
                    1 => 256,
                    2 => 128,
                    3 => 86,
                    _ => 64,
                };
                let mut sort_index: Vec<usize> = (0..x_list.len()).collect();
                sort_index.sort_by_key(|&idx| x_list[idx]);
                let mut low_neighbors = vec![0usize; x_list.len()];
                let mut high_neighbors = vec![0usize; x_list.len()];
                for x in 2..x_list.len() {
                    low_neighbors[x] = low_neighbor(&x_list, x);
                    high_neighbors[x] = high_neighbor(&x_list, x);
                }
                floors.push(Floor::Type1(Floor1 {
                    multiplier: mult,
                    range,
                    partition_class_list,
                    class_dimensions,
                    class_subclasses,
                    class_masterbooks,
                    subclass_books,
                    x_list,
                    sort_index,
                    low_neighbors,
                    high_neighbors,
                }));
            }
            _ => return Err(format!("invalid Vorbis floor type {floor_type}")),
        }
    }

    // Residues
    let res_count = br.read_bits(6) as usize + 1;
    let mut residues = Vec::with_capacity(res_count);
    for _ in 0..res_count {
        let res_type = br.read_bits(16) as u16;
        if res_type > 2 {
            return Err(format!("invalid Vorbis residue type {res_type}"));
        }
        let begin = br.read_bits(24) as usize;
        let end = br.read_bits(24) as usize;
        let partition_size = br.read_bits(24) as usize + 1;
        let classifications = br.read_bits(6) as usize + 1;
        let classbook = br.read_bits(8) as usize;
        let mut cascade = Vec::with_capacity(classifications);
        for _ in 0..classifications {
            let low = br.read_bits(3) as u8;
            let high = if br.read_bool() {
                br.read_bits(5) as u8
            } else {
                0
            };
            cascade.push((high << 3) | low);
        }
        let mut books = vec![[-1i32; 8]; classifications];
        for i in 0..classifications {
            for j in 0..8 {
                if (cascade[i] & (1u8 << j)) != 0 {
                    books[i][j] = br.read_bits(8) as i32;
                }
            }
        }
        residues.push(Residue {
            res_type,
            begin,
            end,
            partition_size,
            classifications,
            classbook,
            cascade,
            books,
        });
    }

    // Mappings
    let map_count = br.read_bits(6) as usize + 1;
    let mut mappings = Vec::with_capacity(map_count);
    let ch = usize::from(channels);
    for _ in 0..map_count {
        let map_type = br.read_bits(16);
        if map_type != 0 {
            return Err(format!("invalid Vorbis mapping type {map_type}"));
        }
        let submaps = if br.read_bool() {
            br.read_bits(4) as usize + 1
        } else {
            1
        };
        let mut coupling_mag = Vec::new();
        let mut coupling_ang = Vec::new();
        if br.read_bool() {
            let coupling_steps = br.read_bits(8) as usize + 1;
            let ch_bits = ilog(ch as i32 - 1);
            for _ in 0..coupling_steps {
                let mag = br.read_bits(ch_bits) as usize;
                let ang = br.read_bits(ch_bits) as usize;
                coupling_mag.push(mag);
                coupling_ang.push(ang);
            }
        }
        if br.read_bits(2) != 0 {
            return Err("invalid Vorbis mapping reserved field".to_string());
        }
        let mut mux = vec![0usize; ch];
        if submaps > 1 {
            for m in &mut mux {
                *m = br.read_bits(4) as usize;
            }
        }
        let mut submap_floor = Vec::with_capacity(submaps);
        let mut submap_residue = Vec::with_capacity(submaps);
        for _ in 0..submaps {
            let _ = br.read_bits(8); // time configuration placeholder
            submap_floor.push(br.read_bits(8) as usize);
            submap_residue.push(br.read_bits(8) as usize);
        }
        mappings.push(Mapping {
            submaps,
            mux,
            submap_floor,
            submap_residue,
            coupling_mag,
            coupling_ang,
        });
    }

    // Modes
    let mode_count = br.read_bits(6) as usize + 1;
    let mut modes = Vec::with_capacity(mode_count);
    for _ in 0..mode_count {
        let blockflag = br.read_bool();
        let windowtype = br.read_bits(16);
        let transformtype = br.read_bits(16);
        let mapping = br.read_bits(8) as usize;
        if windowtype != 0 || transformtype != 0 {
            return Err("unsupported Vorbis mode window/transform type".to_string());
        }
        if mapping >= mappings.len() {
            return Err("Vorbis mode mapping out of range".to_string());
        }
        modes.push(Mode { blockflag, mapping });
    }

    if !br.read_bool() {
        return Err("Vorbis setup header framing bit is 0".to_string());
    }

    Ok(Setup {
        codebooks,
        floors,
        residues,
        mappings,
        modes,
    })
}

// ---------------------------------------------------------------------------
// IMDCT (via radix-2 complex FFT of length N/4) & Vorbis Window
// ---------------------------------------------------------------------------

fn vorbis_window(n: usize) -> Vec<f32> {
    let half = n / 2;
    let mut w = Vec::with_capacity(half);
    for i in 0..half {
        let x = (i as f64 + 0.5) / (half as f64) * (PI * 0.5);
        let s = x.sin();
        w.push((PI * 0.5 * s * s).sin() as f32);
    }
    w
}

struct ImdctPlan {
    n: usize,
    n2: usize,
    n4: usize,
    twiddle_re: Vec<f64>,
    twiddle_im: Vec<f64>,
    post_re: Vec<f64>,
    post_im: Vec<f64>,
}

impl ImdctPlan {
    fn new(n: usize) -> Self {
        let n2 = n / 2;
        let n4 = n / 4;
        let mut twiddle_re = Vec::with_capacity(n4);
        let mut twiddle_im = Vec::with_capacity(n4);
        let mut post_re = Vec::with_capacity(n4);
        let mut post_im = Vec::with_capacity(n4);
        for k in 0..n4 {
            let a = 2.0 * PI * (k as f64 + 0.125) / (n as f64);
            twiddle_re.push(a.cos());
            twiddle_im.push(-a.sin());
            let b = 2.0 * PI * (k as f64 + 0.125) / (n as f64);
            post_re.push(b.cos());
            post_im.push(-b.sin());
        }
        Self {
            n,
            n2,
            n4,
            twiddle_re,
            twiddle_im,
            post_re,
            post_im,
        }
    }

    /// Exact Vorbis IMDCT of length `n` from `n/2` spectral coefficients into `n` time samples.
    fn inverse(&self, spec: &[f32], out: &mut [f32]) {
        let n = self.n;
        let n2 = self.n2;
        let n4 = self.n4;
        let n34 = n2 + n4;

        let mut re = vec![0.0f64; n4];
        let mut im = vec![0.0f64; n4];

        // Pre-rotation into length N/4 complex buffer
        for k in 0..n4 {
            let xr = f64::from(spec[2 * k]);
            let xi = f64::from(spec[n2 - 1 - 2 * k]);
            let c = self.twiddle_re[k];
            let s = self.twiddle_im[k];
            re[k] = xr * c - xi * s;
            im[k] = xr * s + xi * c;
        }

        fft_radix2(&mut re, &mut im, false);

        // Post-rotation & unfold into full N samples
        let mut u = vec![0.0f64; n2];
        for k in 0..n4 {
            let c = self.post_re[k];
            let s = self.post_im[k];
            let rr = re[k] * c - im[k] * s;
            let ii = re[k] * s + im[k] * c;
            // Factor 2 * 2 / 4 = 1.0 scaled to match Xiph IMDCT definition:
            // y[n] = sum_{k=0}^{N/2-1} X[k] * cos(pi/(2N) * (2n + 1 + N/2) * (2k + 1))
            let a = rr;
            let b = ii;
            u[2 * k] = a;
            u[n2 - 1 - 2 * k] = -b;
        }

        // Fill output with exact Vorbis symmetry
        for i in 0..n4 {
            out[i] = u[n4 + i] as f32;
            out[n4 + i] = u[n4 - 1 - i] as f32;
            out[n2 + i] = -u[i] as f32;
            out[n34 + i] = -u[n2 - 1 - i] as f32;
        }
        // Negate first half to match exact sign convention of Vorbis I IMDCT
        for i in 0..n4 {
            out[i] = -out[i];
        }
        let _ = n;
    }
}

fn fft_radix2(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    debug_assert!(n.is_power_of_two());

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
            let mut wr = 1.0f64;
            let mut wi = 0.0f64;
            for k in 0..half {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + half] * wr - im[i + k + half] * wi;
                let v_im = re[i + k + half] * wi + im[i + k + half] * wr;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + half] = u_re - v_re;
                im[i + k + half] = u_im - v_im;
                let nwr = wr * wlen_re - wi * wlen_im;
                wi = wr * wlen_im + wi * wlen_re;
                wr = nwr;
            }
            i += len;
        }
        len <<= 1;
    }
}

// ---------------------------------------------------------------------------
// Decoder State
// ---------------------------------------------------------------------------

struct VorbisDecoder {
    ident: IdentHeader,
    setup: Setup,
    mode_bits: u32,
    win_short: Vec<f32>,
    win_long: Vec<f32>,
    imdct_short: ImdctPlan,
    imdct_long: ImdctPlan,
    prev_pcm: Vec<Vec<f32>>, // right half of previous frame per channel
    prev_blocksize: usize,
    has_prev: bool,
}

impl VorbisDecoder {
    fn new(ident: IdentHeader, setup: Setup) -> Self {
        let ch = usize::from(ident.channels);
        let mode_bits = ilog(setup.modes.len() as i32 - 1);
        let win_short = vorbis_window(ident.blocksize_0);
        let win_long = vorbis_window(ident.blocksize_1);
        let imdct_short = ImdctPlan::new(ident.blocksize_0);
        let imdct_long = ImdctPlan::new(ident.blocksize_1);
        Self {
            ident,
            setup,
            mode_bits,
            win_short,
            win_long,
            imdct_short,
            imdct_long,
            prev_pcm: vec![Vec::new(); ch],
            prev_blocksize: 0,
            has_prev: false,
        }
    }

    fn decode_packet(&mut self, pkt: &[u8]) -> Result<Option<Vec<f32>>, String> {
        let mut br = BitReader::new(pkt);
        if br.read_bool() {
            // Non-audio packet (packet type bit == 1), skip.
            return Ok(None);
        }
        let mode_idx = br.read_bits(self.mode_bits) as usize;
        if mode_idx >= self.setup.modes.len() {
            return Err(format!("Vorbis mode index {mode_idx} out of range"));
        }
        let mode = &self.setup.modes[mode_idx];
        let n = if mode.blockflag {
            self.ident.blocksize_1
        } else {
            self.ident.blocksize_0
        };
        let n2 = n / 2;

        let (prev_win_flag, next_win_flag) = if mode.blockflag {
            (br.read_bool(), br.read_bool())
        } else {
            (false, false)
        };

        let mapping = &self.setup.mappings[mode.mapping];
        let ch = usize::from(self.ident.channels);

        // 1. Decode floors
        let mut no_residue = vec![false; ch];
        let mut floor_curves: Vec<Option<Vec<i32>>> = vec![None; ch];
        let mut floor0_params: Vec<Option<(f32, Vec<f32>)>> = vec![None; ch];
        for c in 0..ch {
            let submap = mapping.mux[c];
            let floor_idx = mapping.submap_floor[submap];
            match &self.setup.floors[floor_idx] {
                Floor::Type1(f1) => {
                    match decode_floor1(&mut br, f1, &self.setup.codebooks) {
                        Some(ys) => floor_curves[c] = Some(ys),
                        None => no_residue[c] = true,
                    }
                }
                Floor::Type0(f0) => {
                    match decode_floor0(&mut br, f0, &self.setup.codebooks) {
                        Some(p) => floor0_params[c] = Some(p),
                        None => no_residue[c] = true,
                    }
                }
            }
        }

        // 2. Propagate nonzero flags across coupled channel pairs
        for s in 0..mapping.coupling_mag.len() {
            let m = mapping.coupling_mag[s];
            let a = mapping.coupling_ang[s];
            if !no_residue[m] || !no_residue[a] {
                no_residue[m] = false;
                no_residue[a] = false;
            }
        }

        // 3. Decode residues per submap
        let mut spectrum = vec![vec![0.0f32; n2]; ch];
        for submap in 0..mapping.submaps {
            let mut bundle_ch = Vec::with_capacity(ch);
            let mut do_not_decode = Vec::with_capacity(ch);
            for c in 0..ch {
                if mapping.mux[c] == submap {
                    do_not_decode.push(no_residue[c]);
                    bundle_ch.push(c);
                }
            }
            if bundle_ch.is_empty() {
                continue;
            }
            let res_idx = mapping.submap_residue[submap];
            let res = &self.setup.residues[res_idx];
            decode_residue(
                &mut br,
                res,
                &self.setup.codebooks,
                n2,
                &bundle_ch,
                &do_not_decode,
                &mut spectrum,
            );
        }

        // 4. Inverse channel coupling
        for s in (0..mapping.coupling_mag.len()).rev() {
            let m_ch = mapping.coupling_mag[s];
            let a_ch = mapping.coupling_ang[s];
            for i in 0..n2 {
                let m = spectrum[m_ch][i];
                let a = spectrum[a_ch][i];
                let (nm, na) = if m > 0.0 {
                    if a > 0.0 {
                        (m, m - a)
                    } else {
                        (m + a, m)
                    }
                } else if a > 0.0 {
                    (m, m + a)
                } else {
                    (m - a, m)
                };
                spectrum[m_ch][i] = nm;
                spectrum[a_ch][i] = na;
            }
        }

        // 5. Dot product with floor curve
        for c in 0..ch {
            if no_residue[c] {
                spectrum[c].fill(0.0);
                continue;
            }
            let submap = mapping.mux[c];
            let floor_idx = mapping.submap_floor[submap];
            match &self.setup.floors[floor_idx] {
                Floor::Type1(f1) => {
                    if let Some(ys) = &floor_curves[c] {
                        apply_floor1(f1, ys, &mut spectrum[c]);
                    } else {
                        spectrum[c].fill(0.0);
                    }
                }
                Floor::Type0(f0) => {
                    if let Some((amp, lsp)) = &floor0_params[c] {
                        apply_floor0(f0, *amp, lsp, &mut spectrum[c]);
                    } else {
                        spectrum[c].fill(0.0);
                    }
                }
            }
        }

        // 6. IMDCT + windowing + overlap-add
        let plan = if mode.blockflag {
            &self.imdct_long
        } else {
            &self.imdct_short
        };
        let bs0 = self.ident.blocksize_0;
        let bs1 = self.ident.blocksize_1;
        let left_short = mode.blockflag && !prev_win_flag;
        let right_short = mode.blockflag && !next_win_flag;

        let mut cur_pcm = vec![vec![0.0f32; n]; ch];
        for c in 0..ch {
            plan.inverse(&spectrum[c], &mut cur_pcm[c]);

            // Left half window
            if left_short {
                let start = n / 4 - bs0 / 4;
                for i in 0..start {
                    cur_pcm[c][i] = 0.0;
                }
                for i in 0..(bs0 / 2) {
                    cur_pcm[c][start + i] *= self.win_short[i];
                }
            } else {
                let w = if mode.blockflag {
                    &self.win_long
                } else {
                    &self.win_short
                };
                for i in 0..n2 {
                    cur_pcm[c][i] *= w[i];
                }
            }

            // Right half window
            if right_short {
                let start = n2 + n / 4 - bs0 / 4;
                for i in 0..(bs0 / 2) {
                    cur_pcm[c][start + i] *= self.win_short[bs0 / 2 - 1 - i];
                }
                for i in (start + bs0 / 2)..n {
                    cur_pcm[c][i] = 0.0;
                }
            } else {
                let w = if mode.blockflag {
                    &self.win_long
                } else {
                    &self.win_short
                };
                for i in 0..n2 {
                    cur_pcm[c][n2 + i] *= w[n2 - 1 - i];
                }
            }
        }

        // Overlap-add output with previous frame's right half
        let out_frames = if self.has_prev {
            let prev_n = self.prev_blocksize;
            let overlap_len = (prev_n / 4) + (n / 4);
            let mut out = vec![0.0f32; overlap_len * ch];
            let prev_start = if prev_n == bs1 && n == bs0 {
                bs1 / 4 - bs0 / 4
            } else {
                0
            };
            let cur_offset = if n == bs1 && prev_n == bs0 {
                bs1 / 4 - bs0 / 4
            } else {
                0
            };
            let overlap_core = if prev_n != n { bs0 / 2 } else { n / 2 };

            for c in 0..ch {
                let prev_r = &self.prev_pcm[c];
                // Leading samples from previous long block when transitioning long -> short.
                for i in 0..prev_start {
                    out[i * ch + c] = prev_r[i];
                }
                // Core overlap-add region.
                for i in 0..overlap_core {
                    let p_idx = prev_start + i;
                    let c_idx = cur_offset + i;
                    let s = prev_r.get(p_idx).copied().unwrap_or(0.0)
                        + cur_pcm[c].get(c_idx).copied().unwrap_or(0.0);
                    out[(prev_start + i) * ch + c] = s;
                }
                // Trailing samples from current long block when transitioning short -> long.
                if cur_offset > 0 {
                    for i in 0..cur_offset {
                        let dst_i = overlap_core + i;
                        let c_idx = cur_offset + overlap_core + i;
                        if dst_i < overlap_len && c_idx < n2 {
                            out[dst_i * ch + c] = cur_pcm[c][c_idx];
                        }
                    }
                }
            }
            Some(out)
        } else {
            None
        };

        for c in 0..ch {
            self.prev_pcm[c] = cur_pcm[c][n2..n].to_vec();
        }
        self.prev_blocksize = n;
        self.has_prev = true;

        Ok(out_frames)
    }
}

// ---------------------------------------------------------------------------
// Floor 1 & Floor 0 Decode / Render
// ---------------------------------------------------------------------------

fn decode_floor1(
    br: &mut BitReader<'_>,
    f: &Floor1,
    codebooks: &[Codebook],
) -> Option<Vec<i32>> {
    if !br.read_bool() {
        return None;
    }
    let range_bits = ilog(f.range - 1);
    let mut y = vec![0i32; f.x_list.len()];
    y[0] = br.read_bits(range_bits) as i32;
    y[1] = br.read_bits(range_bits) as i32;

    let mut offset = 2usize;
    for &cls in &f.partition_class_list {
        let cdim = f.class_dimensions[cls];
        let cbits = f.class_subclasses[cls];
        let csub = (1u32 << cbits) - 1;
        let mut cval = 0u32;
        if cbits > 0 {
            let mbook = f.class_masterbooks[cls];
            cval = codebooks.get(mbook)?.decode_scalar(br)? as u32;
        }
        for _ in 0..cdim {
            let book_idx = f.subclass_books[cls][(cval & csub) as usize];
            cval >>= cbits;
            if book_idx >= 0 {
                let sym = codebooks.get(book_idx as usize)?.decode_scalar(br)? as i32;
                y[offset] = sym;
            } else {
                y[offset] = 0;
            }
            offset += 1;
        }
    }

    // Amplitude reconstruction (prediction + wrap)
    let mut final_y = vec![0i32; f.x_list.len()];
    let mut step2_flag = vec![false; f.x_list.len()];
    step2_flag[0] = true;
    step2_flag[1] = true;
    final_y[0] = y[0];
    final_y[1] = y[1];

    for i in 2..f.x_list.len() {
        let low = f.low_neighbors[i];
        let high = f.high_neighbors[i];
        let predicted = render_point(
            f.x_list[low],
            final_y[low],
            f.x_list[high],
            final_y[high],
            f.x_list[i],
        );
        let val = y[i];
        let highroom = f.range - predicted;
        let lowroom = predicted;
        let room = highroom.min(lowroom) * 2;
        if val != 0 {
            step2_flag[low] = true;
            step2_flag[high] = true;
            step2_flag[i] = true;
            let delta = if val >= room {
                if highroom > lowroom {
                    val - lowroom
                } else {
                    -(val - highroom) - 1
                }
            } else if (val & 1) != 0 {
                -((val + 1) >> 1)
            } else {
                val >> 1
            };
            final_y[i] = (delta + predicted).clamp(0, f.range - 1);
        } else {
            step2_flag[i] = false;
            final_y[i] = predicted;
        }
    }

    // Mark unused entries as -1 so apply_floor1 skips them
    for i in 0..f.x_list.len() {
        if !step2_flag[i] {
            final_y[i] = -1;
        }
    }
    Some(final_y)
}

fn apply_floor1(f: &Floor1, final_y: &[i32], out: &mut [f32]) {
    let mult = f.multiplier;
    let first = f.sort_index[0];
    let mut hx = 0i32;
    let mut hy = final_y[first].max(0) * mult;

    for &idx in &f.sort_index[1..] {
        if final_y[idx] < 0 {
            continue;
        }
        let lx = hx;
        let ly = hy;
        hx = f.x_list[idx];
        hy = final_y[idx] * mult;
        render_line(lx, ly, hx, hy, out);
    }
    let last_amp = FLOOR1_FROM_DB_LOOKUP[hy.clamp(0, 255) as usize];
    for x in (hx.max(0) as usize)..out.len() {
        out[x] *= last_amp;
    }
}

fn decode_floor0(
    br: &mut BitReader<'_>,
    f: &Floor0,
    codebooks: &[Codebook],
) -> Option<(f32, Vec<f32>)> {
    let amp = br.read_bits(f.amp_bits);
    if amp == 0 {
        return None;
    }
    let book_bits = ilog(f.books.len() as i32);
    let book_num = br.read_bits(book_bits) as usize;
    if book_num >= f.books.len() {
        return None;
    }
    let cb = codebooks.get(f.books[book_num])?;
    let mut coefs = Vec::with_capacity(f.order);
    let mut last = 0.0f32;
    while coefs.len() < f.order {
        let vec = cb.decode_vector(br)?;
        for &v in vec {
            if coefs.len() >= f.order {
                break;
            }
            coefs.push(v + last);
        }
        if let Some(&l) = coefs.last() {
            last = l;
        }
    }
    let max_amp = ((1u64 << f.amp_bits) - 1) as f32;
    let amp_norm = (amp as f32) / max_amp * (f.amp_offset as f32);
    Some((amp_norm, coefs))
}

fn apply_floor0(f: &Floor0, amp: f32, lsp: &[f32], out: &mut [f32]) {
    let n = out.len();
    let bark = |freq: f64| -> f64 {
        13.1 * (0.00074 * freq).atan() + 2.24 * (0.0000000185 * freq * freq).atan() + 0.0001 * freq
    };
    let rate = f64::from(f.rate);
    let ln_size = f.bark_map_size as f64;
    let bark_scale = ln_size / bark(rate * 0.5);
    let order = lsp.len();
    let amp_off = f.amp_offset as f32;

    for (i, sample) in out.iter_mut().enumerate().take(n) {
        let freq = rate * (i as f64) / (2.0 * n as f64);
        let mapped = (bark(freq) * bark_scale).floor().min(ln_size - 1.0);
        let w = PI * mapped / ln_size;
        let cos_w = w.cos();
        let mut p = 1.0f64;
        let mut q = 1.0f64;
        for j in (0..order).step_by(2) {
            if j + 1 < order {
                let d1 = f64::from(lsp[j]).cos() - cos_w;
                let d2 = f64::from(lsp[j + 1]).cos() - cos_w;
                q *= 4.0 * d1 * d1;
                p *= 4.0 * d2 * d2;
            }
        }
        let cos2 = cos_w * cos_w;
        if (order & 1) == 0 {
            p *= 1.0 - cos2;
            q *= 1.0 + cos2;
        } else {
            // odd order
            p *= 1.0 - cos2;
        }
        let denom = (p + q).sqrt();
        if denom > 0.0 {
            let db = (amp as f64) / denom - f64::from(amp_off);
            *sample *= (db * 0.11512925).exp() as f32;
        } else {
            *sample = 0.0;
        }
    }
}

// ---------------------------------------------------------------------------
// Residue 0, 1, 2 Decode
// ---------------------------------------------------------------------------

fn decode_residue(
    br: &mut BitReader<'_>,
    r: &Residue,
    codebooks: &[Codebook],
    n: usize,
    bundle_ch: &[usize],
    do_not_decode: &[bool],
    spectrum: &mut [Vec<f32>],
) {
    let ch = bundle_ch.len();
    if ch == 0 || r.partition_size == 0 || r.classifications == 0 {
        return;
    }
    let Some(classbook) = codebooks.get(r.classbook) else {
        return;
    };
    let classwords_per_codeword = classbook.dimensions;
    if classwords_per_codeword == 0 {
        return;
    }

    let max_n = if r.res_type == 2 { n * ch } else { n };
    let begin = r.begin.min(max_n);
    let end = r.end.min(max_n);
    if end <= begin {
        return;
    }
    let n_to_read = end - begin;
    let part_read = n_to_read / r.partition_size;

    if r.res_type == 2 {
        // Type 2: interleaved across all channels in the bundle.
        if do_not_decode.iter().all(|&d| d) {
            return;
        }
        let mut classifications = vec![0usize; part_read + classwords_per_codeword];
        for stage in 0..8 {
            let mut i = 0usize;
            let mut l = 0usize;
            while i < part_read {
                if stage == 0 {
                    let Some(mut temp) = classbook.decode_scalar(br) else {
                        return;
                    };
                    for c in (0..classwords_per_codeword).rev() {
                        classifications[l + c] = temp % r.classifications;
                        temp /= r.classifications;
                    }
                }
                for _ in 0..classwords_per_codeword {
                    if i >= part_read {
                        break;
                    }
                    let cls = classifications[i];
                    if (r.cascade[cls] & (1u8 << stage)) != 0 {
                        let book_idx = r.books[cls][stage];
                        if book_idx >= 0 {
                            if let Some(cb) = codebooks.get(book_idx as usize) {
                                let dim = cb.dimensions;
                                let offset = begin + i * r.partition_size;
                                let mut j = 0usize;
                                while j < r.partition_size {
                                    let Some(vec) = cb.decode_vector(br) else {
                                        return;
                                    };
                                    for &v in vec {
                                        let idx = offset + j;
                                        let ch_idx = bundle_ch[idx % ch];
                                        let bin_idx = idx / ch;
                                        if bin_idx < n {
                                            spectrum[ch_idx][bin_idx] += v;
                                        }
                                        j += 1;
                                        if j >= r.partition_size {
                                            break;
                                        }
                                    }
                                    if dim == 0 {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    i += 1;
                }
                l += classwords_per_codeword;
            }
        }
        return;
    }

    // Types 0 and 1
    let mut classifications = vec![vec![0usize; part_read + classwords_per_codeword]; ch];
    for stage in 0..8 {
        let mut i = 0usize;
        let mut l = 0usize;
        while i < part_read {
            if stage == 0 {
                for j in 0..ch {
                    if do_not_decode[j] {
                        continue;
                    }
                    let Some(mut temp) = classbook.decode_scalar(br) else {
                        return;
                    };
                    for c in (0..classwords_per_codeword).rev() {
                        classifications[j][l + c] = temp % r.classifications;
                        temp /= r.classifications;
                    }
                }
            }
            for _ in 0..classwords_per_codeword {
                if i >= part_read {
                    break;
                }
                for j in 0..ch {
                    if do_not_decode[j] {
                        continue;
                    }
                    let cls = classifications[j][i];
                    if (r.cascade[cls] & (1u8 << stage)) != 0 {
                        let book_idx = r.books[cls][stage];
                        if book_idx >= 0 {
                            if let Some(cb) = codebooks.get(book_idx as usize) {
                                let dim = cb.dimensions;
                                if dim == 0 {
                                    continue;
                                }
                                let dst_ch = bundle_ch[j];
                                let offset = begin + i * r.partition_size;
                                if r.res_type == 0 {
                                    let step = r.partition_size / dim;
                                    for k in 0..step {
                                        let Some(vec) = cb.decode_vector(br) else {
                                            return;
                                        };
                                        for (d, &v) in vec.iter().enumerate() {
                                            let idx = offset + k + d * step;
                                            if idx < n {
                                                spectrum[dst_ch][idx] += v;
                                            }
                                        }
                                    }
                                } else {
                                    // Type 1
                                    let mut k = 0usize;
                                    while k < r.partition_size {
                                        let Some(vec) = cb.decode_vector(br) else {
                                            return;
                                        };
                                        for &v in vec {
                                            let idx = offset + k;
                                            if idx < n {
                                                spectrum[dst_ch][idx] += v;
                                            }
                                            k += 1;
                                            if k >= r.partition_size {
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                i += 1;
            }
            l += classwords_per_codeword;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn test_demux_rejects_invalid_magic() {
        assert!(decode_ogg(b"not an ogg file").is_err());
    }

    #[test]
    fn test_real_fallout_bsa_ogg_decode() {
        let archives = [
            r"C:\Program Files (x86)\GOG Galaxy\Games\Fallout 3\Data\Fallout - Voices.bsa",
            r"C:\Program Files (x86)\GOG Galaxy\Games\Fallout 3\Data\Fallout - MenuVoices.bsa",
            r"C:\Program Files (x86)\GOG Galaxy\Games\Fallout 3\Data\BrokenSteel - Main.bsa",
            r"C:\Program Files (x86)\GOG Galaxy\Games\Fallout New Vegas\Data\Fallout - Voices1.bsa",
            r"C:\Program Files (x86)\GOG Galaxy\Games\Fallout New Vegas\Data\DeadMoney - Main.bsa",
            r"C:\Program Files (x86)\GOG Galaxy\Games\Fallout New Vegas\Data\OldWorldBlues - Main.bsa",
        ];

        let mut tested = 0usize;
        for path_str in archives {
            let p = Path::new(path_str);
            if !p.exists() {
                continue;
            }
            let reader = crate::bsa::Reader::open(p)
                .unwrap_or_else(|e| panic!("open BSA {}: {e}", p.display()));
            assert_eq!(reader.header.version, crate::bsa::VERSION_FO3);

            // Pick up to 5 .ogg entries from each archive and decode them.
            let mut count = 0usize;
            for fld in &reader.folders {
                for entry in &fld.entries {
                    if !entry.path.ends_with(".ogg") {
                        continue;
                    }
                    let raw = reader
                        .read_entry(entry)
                        .unwrap_or_else(|e| panic!("read {}: {e}", entry.path));
                    let decoded = decode_ogg(&raw)
                        .unwrap_or_else(|e| panic!("decode {} in {}: {e}", entry.path, p.display()));
                    assert!(decoded.sample_rate > 0, "zero sample rate in {}", entry.path);
                    assert!(decoded.channels >= 1, "zero channels in {}", entry.path);
                    assert!(!decoded.samples.is_empty(), "empty PCM in {}", entry.path);

                    let mut max_abs = 0.0f32;
                    let mut sum_sq = 0.0f64;
                    for &s in &decoded.samples {
                        assert!(s.is_finite(), "non-finite sample in {}", entry.path);
                        let a = s.abs();
                        if a > max_abs {
                            max_abs = a;
                        }
                        sum_sq += f64::from(s) * f64::from(s);
                    }
                    let rms = (sum_sq / decoded.samples.len() as f64).sqrt();
                    eprintln!(
                        "OK {} | {} ({} Hz, {} ch, {} samples, peak={:.4}, rms={:.4})",
                        p.file_name().unwrap().to_string_lossy(),
                        entry.path,
                        decoded.sample_rate,
                        decoded.channels,
                        decoded.samples.len(),
                        max_abs,
                        rms
                    );
                    assert!(max_abs > 1e-4, "near-silent decoded output for {}", entry.path);
                    assert!(max_abs < 10.0, "exploding amplitude {:.3} for {}", max_abs, entry.path);

                    count += 1;
                    tested += 1;
                    if count >= 5 {
                        break;
                    }
                }
                if count >= 5 {
                    break;
                }
            }
            assert!(count > 0, "no .ogg entries found in {}", p.display());
        }
        eprintln!("Total real Fallout .ogg files decoded and verified: {tested}");
    }
}
