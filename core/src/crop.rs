//! Crop plans and the three export modes.
//!
//! Lossless mode is a libjpeg-turbo coefficient crop (`TJXOPT_CROP` via
//! `turbojpeg::Transform`). The top-left corner has to sit on the MCU grid, so
//! x and y are rounded down. The right and bottom edges stay where the caller
//! put them. Markers (EXIF, ICC, the rest of the APPn segments) are copied.

use turbojpeg::{Transform, TransformCrop, Transformer};

use crate::image::{decode_rgb, RgbImage};
use crate::jpeg_encode::encode_matching_jpeg;
use crate::{err, Error, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportMode {
    /// Coefficient crop. Exact only when the top-left is already on the MCU grid.
    Lossless,
    /// Crop exact pixels and re-encode with the source quantization tables and subsampling.
    ExactJpeg,
    /// Decode, crop to the exact rectangle, write PNG.
    Png,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JpegGeometry {
    pub width: u32,
    pub height: u32,
    pub mcu_width: u32,
    pub mcu_height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CropPlan {
    pub requested: Rect,
    pub used: Rect,
    /// Backdrop columns kept on the left so `used.x` is on the MCU grid.
    pub pad_left: u32,
    /// Backdrop rows kept on the top so `used.y` is on the MCU grid.
    pub pad_top: u32,
    pub mcu_width: u32,
    pub mcu_height: u32,
    pub lossless: bool,
}

pub fn geometry(jpeg: &[u8]) -> Result<JpegGeometry, Error> {
    let mut decompressor = turbojpeg::Decompressor::new()?;
    let header = decompressor.read_header(jpeg)?;
    let mcu_width = header.subsamp.mcu_width();
    let mcu_height = header.subsamp.mcu_height();
    if mcu_width == 0 || mcu_height == 0 {
        return Err(err("JPEG subsampling has no MCU size"));
    }
    Ok(JpegGeometry {
        width: header.width as u32,
        height: header.height as u32,
        mcu_width: mcu_width as u32,
        mcu_height: mcu_height as u32,
    })
}

pub fn plan_crop(
    geom: &JpegGeometry,
    requested: Rect,
    mode: ExportMode,
) -> Result<CropPlan, Error> {
    if !requested.contains_origin(geom.width, geom.height) {
        return Err(err(format!(
            "crop {}x{}+{},{} falls outside {}x{}",
            requested.width, requested.height, requested.x, requested.y, geom.width, geom.height
        )));
    }
    match mode {
        ExportMode::Lossless => {
            let x = requested.x - requested.x % geom.mcu_width;
            let y = requested.y - requested.y % geom.mcu_height;
            let right = requested.right().min(geom.width);
            let bottom = requested.bottom().min(geom.height);
            if right <= x || bottom <= y {
                return Err(err("lossless crop collapsed after MCU alignment"));
            }
            Ok(CropPlan {
                requested,
                used: Rect {
                    x,
                    y,
                    width: right - x,
                    height: bottom - y,
                },
                pad_left: requested.x - x,
                pad_top: requested.y - y,
                mcu_width: geom.mcu_width,
                mcu_height: geom.mcu_height,
                lossless: true,
            })
        }
        ExportMode::ExactJpeg | ExportMode::Png => Ok(CropPlan {
            requested,
            used: requested,
            pad_left: 0,
            pad_top: 0,
            mcu_width: geom.mcu_width,
            mcu_height: geom.mcu_height,
            lossless: false,
        }),
    }
}

pub fn export(jpeg: &[u8], requested: Rect, mode: ExportMode) -> Result<Vec<u8>, Error> {
    let geom = geometry(jpeg)?;
    let plan = plan_crop(&geom, requested, mode)?;
    match mode {
        ExportMode::Lossless => lossless_crop(jpeg, plan.used),
        ExportMode::ExactJpeg => {
            let image = decode_rgb(jpeg)?;
            let cropped = crop_rgb(&image, plan.used)?;
            encode_matching_jpeg(jpeg, &cropped)
        }
        ExportMode::Png => {
            let image = decode_rgb(jpeg)?;
            let cropped = crop_rgb(&image, plan.used)?;
            encode_png(&cropped)
        }
    }
}

fn lossless_crop(jpeg: &[u8], used: Rect) -> Result<Vec<u8>, Error> {
    let mut transform = Transform::default();
    // copy_none defaults to false, which keeps APPn markers (EXIF, ICC, …).
    transform.copy_none = false;
    transform.crop = Some(TransformCrop {
        x: used.x as usize,
        y: used.y as usize,
        width: Some(used.width as usize),
        height: Some(used.height as usize),
    });
    let mut transformer = Transformer::new()?;
    Ok(transformer.transform_to_vec(&transform, jpeg)?)
}

fn crop_rgb(image: &RgbImage, rect: Rect) -> Result<RgbImage, Error> {
    if !rect.contains_origin(image.width, image.height) {
        return Err(err("exact crop falls outside the image"));
    }
    let mut data = Vec::with_capacity((rect.width * rect.height * 3) as usize);
    for y in rect.y..rect.bottom() {
        let start = ((y * image.width + rect.x) * 3) as usize;
        let end = start + (rect.width as usize) * 3;
        data.extend_from_slice(&image.data[start..end]);
    }
    Ok(RgbImage {
        width: rect.width,
        height: rect.height,
        data,
    })
}

fn encode_png(image: &RgbImage) -> Result<Vec<u8>, Error> {
    let mut buffer = Vec::new();
    let mut encoder = png::Encoder::new(&mut buffer, image.width, image.height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|error| err(error.to_string()))?;
    writer
        .write_image_data(&image.data)
        .map_err(|error| err(error.to_string()))?;
    drop(writer);
    Ok(buffer)
}
