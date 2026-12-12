use crate::{err, Error};

/// 8-bit packed RGB, row-major, with no padding.
#[derive(Debug, Clone)]
pub struct RgbImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl RgbImage {
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * self.width + x) * 3) as usize;
        [self.data[i], self.data[i + 1], self.data[i + 2]]
    }
}

/// Decode a JPEG to RGB. Used for detection and exact exports.
pub fn decode_rgb(jpeg: &[u8]) -> Result<RgbImage, Error> {
    decode_rgb_inner(jpeg, true)
}

/// Decode without fancy chroma upsampling. Coefficient crops only match the
/// source pixels at MCU edges when both sides use this.
pub fn decode_rgb_fast(jpeg: &[u8]) -> Result<RgbImage, Error> {
    decode_rgb_inner(jpeg, false)
}

fn decode_rgb_inner(jpeg: &[u8], fancy: bool) -> Result<RgbImage, Error> {
    let mut decompressor = mozjpeg::Decompress::new_mem(jpeg).map_err(|error| err(error.to_string()))?;
    let width = decompressor.width();
    let height = decompressor.height();
    if width == 0 || height == 0 {
        return Err(err("JPEG has no pixels"));
    }
    decompressor.do_fancy_upsampling(fancy);
    let mut started = decompressor.rgb().map_err(|error| err(error.to_string()))?;
    let data = started.read_scanlines::<u8>().map_err(|error| err(error.to_string()))?;
    let _ = started.finish();
    if data.len() != width * height * 3 {
        return Err(err("JPEG decode returned an unexpected size"));
    }
    Ok(RgbImage {
        width: width as u32,
        height: height as u32,
        data,
    })
}

pub(crate) fn sampling_factors(jpeg: &[u8]) -> Result<(usize, usize), Error> {
    let decompressor = mozjpeg::Decompress::new_mem(jpeg).map_err(|error| err(error.to_string()))?;
    let mut max_h = 1usize;
    let mut max_v = 1usize;
    for component in decompressor.components() {
        max_h = max_h.max(component.h_samp_factor as usize);
        max_v = max_v.max(component.v_samp_factor as usize);
    }
    Ok((max_h.max(1), max_v.max(1)))
}
