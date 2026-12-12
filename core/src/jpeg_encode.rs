//! Re-encode a cropped RGB image with the source JPEG's quantization tables,
//! chroma subsampling, and APP segments (EXIF, ICC).

use turbojpeg::Subsamp;

use crate::image::RgbImage;
use crate::jpeg::{app_segments, quant_tables};
use crate::{err, Error};

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27,
    20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58,
    59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

const DC_LUMA_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const DC_LUMA_VAL: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const DC_CHROMA_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const DC_CHROMA_VAL: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const AC_LUMA_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
const AC_LUMA_VAL: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];
const AC_CHROMA_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
const AC_CHROMA_VAL: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71,
    0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0,
    0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26,
    0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
    0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
    0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87,
    0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5,
    0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3,
    0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda,
    0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

struct Huff {
    code: Vec<u16>,
    len: Vec<u8>,
}

impl Huff {
    fn build(bits: &[u8; 16], values: &[u8]) -> Self {
        let mut code = vec![0u16; 256];
        let mut len = vec![0u8; 256];
        let mut bits_code = 0u16;
        let mut k = 0usize;
        for length in 1..=16 {
            for _ in 0..bits[length - 1] {
                let symbol = values[k] as usize;
                code[symbol] = bits_code;
                len[symbol] = length as u8;
                bits_code = bits_code.saturating_add(1);
                k += 1;
            }
            bits_code <<= 1;
        }
        Self { code, len }
    }
}

struct BitWriter {
    data: Vec<u8>,
    acc: u64,
    n: u8,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            data: Vec::new(),
            acc: 0,
            n: 0,
        }
    }

    fn write(&mut self, code: u32, len: u8) {
        if len == 0 {
            return;
        }
        self.acc = (self.acc << len) | u64::from(code);
        self.n += len;
        while self.n >= 8 {
            self.n -= 8;
            let byte = ((self.acc >> self.n) & 0xff) as u8;
            self.push(byte);
        }
    }

    fn push(&mut self, byte: u8) {
        self.data.push(byte);
        if byte == 0xff {
            self.data.push(0x00);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            let pad = 8 - self.n;
            self.acc = (self.acc << pad) | ((1u64 << pad) - 1);
            let byte = (self.acc & 0xff) as u8;
            self.push(byte);
        }
        self.data
    }
}

pub(crate) fn encode_matching_jpeg(source: &[u8], image: &RgbImage) -> Result<Vec<u8>, Error> {
    let mut decompressor = turbojpeg::Decompressor::new()?;
    let header = decompressor.read_header(source)?;
    let (h_samp, v_samp) = sampling(header.subsamp)?;
    let (luma_q, chroma_q) = load_quant_tables(source)?;
    let width = image.width as usize;
    let height = image.height as usize;
    let (y, cb, cr) = rgb_to_ycbcr(image);
    let mcu_w = 8 * h_samp;
    let mcu_h = 8 * v_samp;
    let mcus_x = width.div_ceil(mcu_w);
    let mcus_y = height.div_ceil(mcu_h);
    let chroma_w = mcus_x * 8;
    let chroma_h = mcus_y * 8;
    let cb_s = subsample(&cb, width, height, chroma_w, chroma_h, h_samp, v_samp);
    let cr_s = subsample(&cr, width, height, chroma_w, chroma_h, h_samp, v_samp);

    let dc_luma = Huff::build(&DC_LUMA_BITS, &DC_LUMA_VAL);
    let dc_chroma = Huff::build(&DC_CHROMA_BITS, &DC_CHROMA_VAL);
    let ac_luma = Huff::build(&AC_LUMA_BITS, &AC_LUMA_VAL);
    let ac_chroma = Huff::build(&AC_CHROMA_BITS, &AC_CHROMA_VAL);

    let mut bits = BitWriter::new();
    let mut dc_y = 0i32;
    let mut dc_cb = 0i32;
    let mut dc_cr = 0i32;
    for my in 0..mcus_y {
        for mx in 0..mcus_x {
            for vy in 0..v_samp {
                for hx in 0..h_samp {
                    let block = block_from(&y, width, height, mx * mcu_w + hx * 8, my * mcu_h + vy * 8);
                    let zz = quantize(&block, &luma_q);
                    dc_y = encode_block(&mut bits, &zz, dc_y, &dc_luma, &ac_luma);
                }
            }
            let cb_block = block_from(&cb_s, chroma_w, chroma_h, mx * 8, my * 8);
            let cr_block = block_from(&cr_s, chroma_w, chroma_h, mx * 8, my * 8);
            dc_cb = encode_block(&mut bits, &quantize(&cb_block, &chroma_q), dc_cb, &dc_chroma, &ac_chroma);
            dc_cr = encode_block(&mut bits, &quantize(&cr_block, &chroma_q), dc_cr, &dc_chroma, &ac_chroma);
        }
    }
    let scan = bits.finish();

    let mut out = Vec::with_capacity(scan.len() + 1024);
    out.extend_from_slice(&[0xff, 0xd8]);
    let apps = copied_app_segments(source);
    if apps.is_empty() {
        // Minimal JFIF so a file with no metadata still opens.
        out.extend_from_slice(&[
            0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0,
        ]);
    } else {
        for segment in apps {
            out.extend_from_slice(&segment);
        }
    }
    write_dqt(&mut out, 0, &luma_q);
    write_dqt(&mut out, 1, &chroma_q);
    write_sof(&mut out, width as u16, height as u16, h_samp as u8, v_samp as u8);
    write_dht(&mut out, 0, 0, &DC_LUMA_BITS, &DC_LUMA_VAL);
    write_dht(&mut out, 1, 0, &AC_LUMA_BITS, &AC_LUMA_VAL);
    write_dht(&mut out, 0, 1, &DC_CHROMA_BITS, &DC_CHROMA_VAL);
    write_dht(&mut out, 1, 1, &AC_CHROMA_BITS, &AC_CHROMA_VAL);
    // SOS
    out.extend_from_slice(&[
        0xff, 0xda, 0x00, 0x0c, 0x03, 0x01, 0x00, 0x02, 0x11, 0x03, 0x11, 0x00, 0x3f, 0x00,
    ]);
    out.extend_from_slice(&scan);
    out.extend_from_slice(&[0xff, 0xd9]);
    Ok(out)
}

fn sampling(subsamp: Subsamp) -> Result<(usize, usize), Error> {
    match subsamp {
        Subsamp::Sub2x2 => Ok((2, 2)),
        Subsamp::Sub2x1 => Ok((2, 1)),
        Subsamp::Sub1x2 => Ok((1, 2)),
        Subsamp::None | Subsamp::Gray | Subsamp::Sub4x1 | Subsamp::Unknown | _ => Ok((1, 1)),
    }
}

fn load_quant_tables(source: &[u8]) -> Result<([u8; 64], [u8; 64]), Error> {
    let mut luma = None;
    let mut chroma = None;
    for payload in quant_tables(source) {
        let mut i = 0;
        while i + 65 <= payload.len() {
            let info = payload[i];
            let precision = info >> 4;
            let id = info & 0x0f;
            if precision != 0 {
                return Err(err("16-bit JPEG quantization tables are not supported"));
            }
            let mut table = [1u8; 64];
            table.copy_from_slice(&payload[i + 1..i + 65]);
            if id == 0 {
                luma = Some(table);
            } else {
                chroma = Some(table);
            }
            i += 65;
        }
    }
    let luma = luma.ok_or_else(|| err("JPEG has no luminance quantization table"))?;
    Ok((luma, chroma.unwrap_or(luma)))
}

fn copied_app_segments(source: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for (marker, payload) in app_segments(source) {
        let mut segment = Vec::with_capacity(payload.len() + 4);
        segment.push(0xff);
        segment.push(marker);
        let len = (payload.len() + 2) as u16;
        segment.extend_from_slice(&len.to_be_bytes());
        segment.extend_from_slice(&payload);
        out.push(segment);
    }
    out
}

fn rgb_to_ycbcr(image: &RgbImage) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    let n = (image.width * image.height) as usize;
    let mut y = vec![0f32; n];
    let mut cb = vec![0f32; n];
    let mut cr = vec![0f32; n];
    for i in 0..n {
        let r = image.data[i * 3] as f32;
        let g = image.data[i * 3 + 1] as f32;
        let b = image.data[i * 3 + 2] as f32;
        y[i] = 0.299 * r + 0.587 * g + 0.114 * b;
        cb[i] = -0.168736 * r - 0.331264 * g + 0.5 * b + 128.0;
        cr[i] = 0.5 * r - 0.418688 * g - 0.081312 * b + 128.0;
    }
    (y, cb, cr)
}

fn subsample(
    plane: &[f32],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
    h: usize,
    v: usize,
) -> Vec<f32> {
    let mut out = vec![0f32; dst_w * dst_h];
    for oy in 0..dst_h {
        for ox in 0..dst_w {
            let mut sum = 0f32;
            let mut count = 0f32;
            for dy in 0..v {
                for dx in 0..h {
                    let x = (ox * h + dx).min(src_w.saturating_sub(1));
                    let y = (oy * v + dy).min(src_h.saturating_sub(1));
                    if src_w == 0 || src_h == 0 {
                        continue;
                    }
                    sum += plane[y * src_w + x];
                    count += 1.0;
                }
            }
            out[oy * dst_w + ox] = if count > 0.0 { sum / count } else { 0.0 };
        }
    }
    out
}

fn block_from(plane: &[f32], width: usize, height: usize, x0: usize, y0: usize) -> [f32; 64] {
    let mut block = [0f32; 64];
    for y in 0..8 {
        for x in 0..8 {
            let sx = (x0 + x).min(width.saturating_sub(1));
            let sy = (y0 + y).min(height.saturating_sub(1));
            let sample = if width == 0 || height == 0 {
                0.0
            } else {
                plane[sy * width + sx]
            };
            block[y * 8 + x] = sample - 128.0;
        }
    }
    block
}

fn quantize(block: &[f32; 64], quant: &[u8; 64]) -> [i32; 64] {
    let mut freq = [0f32; 64];
    for v in 0..8 {
        for u in 0..8 {
            let cu = if u == 0 { 0.70710678118 } else { 1.0 };
            let cv = if v == 0 { 0.70710678118 } else { 1.0 };
            let mut sum = 0f32;
            for y in 0..8 {
                for x in 0..8 {
                    let cos_x = ((2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0).cos();
                    let cos_y = ((2 * y + 1) as f32 * v as f32 * std::f32::consts::PI / 16.0).cos();
                    sum += block[y * 8 + x] * cos_x * cos_y;
                }
            }
            freq[v * 8 + u] = 0.25 * cu * cv * sum;
        }
    }
    let mut zz = [0i32; 64];
    for k in 0..64 {
        let q = quant[k].max(1) as f32;
        zz[k] = (freq[ZIGZAG[k]] / q).round() as i32;
    }
    zz
}

fn encode_block(bits: &mut BitWriter, zz: &[i32; 64], prev_dc: i32, dc: &Huff, ac: &Huff) -> i32 {
    let diff = zz[0] - prev_dc;
    let (cat, mag) = magnitude_bits(diff);
    bits.write(u32::from(dc.code[cat as usize]), dc.len[cat as usize]);
    bits.write(mag, cat);
    let mut zeros = 0u32;
    for value in zz.iter().skip(1) {
        if *value == 0 {
            zeros += 1;
            continue;
        }
        while zeros >= 16 {
            bits.write(u32::from(ac.code[0xf0]), ac.len[0xf0]);
            zeros -= 16;
        }
        let (cat, mag) = magnitude_bits(*value);
        let symbol = ((zeros << 4) | u32::from(cat)) as usize;
        bits.write(u32::from(ac.code[symbol]), ac.len[symbol]);
        bits.write(mag, cat);
        zeros = 0;
    }
    if zeros > 0 {
        bits.write(u32::from(ac.code[0x00]), ac.len[0x00]);
    }
    zz[0]
}

fn magnitude_bits(value: i32) -> (u8, u32) {
    if value == 0 {
        return (0, 0);
    }
    let abs = value.unsigned_abs();
    let mut cat = 0u8;
    let mut probe = abs;
    while probe > 0 {
        cat += 1;
        probe >>= 1;
    }
    let mask = (1u32 << cat) - 1;
    let mag = if value > 0 { abs } else { (!abs) & mask };
    (cat, mag)
}

fn write_dqt(out: &mut Vec<u8>, id: u8, table: &[u8; 64]) {
    out.extend_from_slice(&[0xff, 0xdb, 0x00, 0x43, id]);
    out.extend_from_slice(table);
}

fn write_sof(out: &mut Vec<u8>, width: u16, height: u16, h: u8, v: u8) {
    out.extend_from_slice(&[0xff, 0xc0, 0x00, 0x11, 8]);
    out.extend_from_slice(&height.to_be_bytes());
    out.extend_from_slice(&width.to_be_bytes());
    out.push(3);
    out.extend_from_slice(&[1, (h << 4) | v, 0]);
    out.extend_from_slice(&[2, 0x11, 1]);
    out.extend_from_slice(&[3, 0x11, 1]);
}

fn write_dht(out: &mut Vec<u8>, ac: u8, id: u8, bits: &[u8], values: &[u8]) {
    let len = (2 + 1 + 16 + values.len()) as u16;
    out.extend_from_slice(&[0xff, 0xc4]);
    out.extend_from_slice(&len.to_be_bytes());
    out.push((ac << 4) | id);
    out.extend_from_slice(bits);
    out.extend_from_slice(values);
}
