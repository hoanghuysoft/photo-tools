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

/// Decode a JPEG to RGB. TurboJPEG upsamples chroma; this is for analysis and exact exports.
pub fn decode_rgb(jpeg: &[u8]) -> Result<RgbImage, Error> {
    let mut decompressor = turbojpeg::Decompressor::new()?;
    let header = decompressor.read_header(jpeg)?;
    let width = header.width;
    let height = header.height;
    if width == 0 || height == 0 {
        return Err(err("JPEG has no pixels"));
    }
    let mut pixels = vec![0u8; width * height * 3];
    let image = turbojpeg::Image {
        pixels: pixels.as_mut_slice(),
        width,
        pitch: width * 3,
        height,
        format: turbojpeg::PixelFormat::RGB,
    };
    decompressor.decompress(jpeg, image)?;
    Ok(RgbImage {
        width: width as u32,
        height: height as u32,
        data: pixels,
    })
}

impl From<turbojpeg::Error> for Error {
    fn from(value: turbojpeg::Error) -> Self {
        err(value.to_string())
    }
}
