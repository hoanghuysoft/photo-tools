//! Crop plans and the three export modes.
//!
//! Lossless mode is a coefficient crop (`TJXOPT_CROP` via MozJPEG's turbojpeg
//! API, the same transform libjpeg-turbo provides). The top-left corner has to
//! sit on the MCU grid, so x and y are rounded down. The right and bottom
//! edges stay where the caller put them. Markers (EXIF, ICC, the rest of the
//! APPn segments) are copied.

use std::os::raw::{c_char, c_int, c_ulong, c_void};

use crate::image::{decode_rgb, sampling_factors, RgbImage};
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
    let decompressor = mozjpeg::Decompress::new_mem(jpeg).map_err(|error| err(error.to_string()))?;
    let (h_samp, v_samp) = sampling_factors(jpeg)?;
    if h_samp == 0 || v_samp == 0 {
        return Err(err("JPEG subsampling has no MCU size"));
    }
    Ok(JpegGeometry {
        width: decompressor.width() as u32,
        height: decompressor.height() as u32,
        mcu_width: (8 * h_samp) as u32,
        mcu_height: (8 * v_samp) as u32,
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
    // TJXOPT_CROP, and not TJXOPT_COPYNONE, so EXIF and ICC stay.
    lossless_crop_mozjpeg(jpeg, used.x as c_int, used.y as c_int, used.width as c_int, used.height as c_int)
}

const TJXOPT_CROP: c_int = 4;

#[repr(C)]
struct TjRegion {
    x: c_int,
    y: c_int,
    w: c_int,
    h: c_int,
}

#[repr(C)]
struct TjTransform {
    r: TjRegion,
    op: c_int,
    options: c_int,
    data: *mut c_void,
    custom_filter: *mut c_void,
}

unsafe extern "C" {
    fn tjInitTransform() -> *mut c_void;
    fn tjDestroy(handle: *mut c_void) -> c_int;
    fn tjFree(buffer: *mut u8);
    fn tjGetErrorStr2(handle: *mut c_void) -> *const c_char;
    fn tjTransform(
        handle: *mut c_void,
        jpeg_buf: *const u8,
        jpeg_size: c_ulong,
        n: c_int,
        dst_bufs: *mut *mut u8,
        dst_sizes: *mut c_ulong,
        transforms: *mut TjTransform,
        flags: c_int,
    ) -> c_int;
}

fn lossless_crop_mozjpeg(jpeg: &[u8], x: c_int, y: c_int, w: c_int, h: c_int) -> Result<Vec<u8>, Error> {
    unsafe {
        let handle = tjInitTransform();
        if handle.is_null() {
            return Err(err("MozJPEG could not start a lossless transform"));
        }
        let mut dst: *mut u8 = std::ptr::null_mut();
        let mut dst_size: c_ulong = 0;
        let mut transform = TjTransform {
            r: TjRegion { x, y, w, h },
            op: 0,
            options: TJXOPT_CROP,
            data: std::ptr::null_mut(),
            custom_filter: std::ptr::null_mut(),
        };
        let status = tjTransform(
            handle,
            jpeg.as_ptr(),
            jpeg.len() as c_ulong,
            1,
            &mut dst,
            &mut dst_size,
            &mut transform,
            0,
        );
        if status != 0 {
            let message = c_string(tjGetErrorStr2(handle));
            tjDestroy(handle);
            return Err(err(message));
        }
        let cropped = std::slice::from_raw_parts(dst, dst_size as usize).to_vec();
        tjFree(dst);
        tjDestroy(handle);
        Ok(cropped)
    }
}

unsafe fn c_string(text: *const c_char) -> String {
    if text.is_null() {
        return "lossless crop failed".into();
    }
    std::ffi::CStr::from_ptr(text).to_string_lossy().into_owned()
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
