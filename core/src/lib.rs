//! Photo cutout core.
//!
//! [`detect_rgb`] finds the sharp rectangle inside a blurred story frame.
//! [`export`] writes that rectangle as a lossless JPEG crop, a quality-100
//! JPEG, or a PNG. There is no plugin loader; later tools can call this API.

mod crop;
mod detect;
mod image;
mod jpeg;
mod jpeg_encode;
mod optimise;
mod ratio;

pub use crop::{export, geometry, plan_crop, CropPlan, ExportMode, JpegGeometry};
pub use detect::{border_is_clean, detect_jpeg, detect_rgb, is_low_confidence, Detection, Edge, LOW_CONFIDENCE};
pub use image::{decode_rgb, decode_rgb_fast, RgbImage};
pub use jpeg::{app_segments, huffman_tables, quant_tables};
pub use optimise::{
    apply_orientation, choose_output, compare_ssim, optimise_image, optimise_image_reporting, parse_request,
    search_quality, ssim, with_avif_hook, Candidate, Fidelity, OptimiseRequest, OptimiseResult, OutputFormat,
    Probe,
};
pub use ratio::{closest_ratio, AspectRatio, RATIOS};

/// Failure from decoding, planning, or encoding. The message is safe to show in the UI.
#[derive(Debug)]
pub struct Error {
    pub message: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

pub(crate) fn err(message: impl Into<String>) -> Error {
    Error {
        message: message.into(),
    }
}

/// Inclusive origin and size, in source pixels. `x + width` and `y + height` are exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn right(self) -> u32 {
        self.x.saturating_add(self.width)
    }

    pub fn bottom(self) -> u32 {
        self.y.saturating_add(self.height)
    }

    pub fn contains_origin(self, image_width: u32, image_height: u32) -> bool {
        self.width > 0
            && self.height > 0
            && self.right() <= image_width
            && self.bottom() <= image_height
    }
}
