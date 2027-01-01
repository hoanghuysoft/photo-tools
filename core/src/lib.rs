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

pub use crop::{export, export_oriented, geometry, plan_crop, CropPlan, ExportMode, JpegGeometry};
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

/// A possibly rotated rectangle in source pixel coordinates.
///
/// `angle_deg` is the orientation of the top/bottom edges relative to `+x`
/// (positive is clockwise in screen coordinates where `y` increases downward).
/// Local coordinates `(lx, ly)` map to source pixels as:
/// `x = cx + lx * cos(a) - ly * sin(a)`
/// `y = cy + lx * sin(a) + ly * cos(a)`
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrientedRect {
    pub cx: f64,
    pub cy: f64,
    pub width: f64,
    pub height: f64,
    pub angle_deg: f64,
}

impl OrientedRect {
    pub const ROTATION_EPS_DEG: f64 = 0.15;

    pub fn from_rect(rect: Rect) -> Self {
        Self {
            cx: rect.x as f64 + rect.width as f64 * 0.5,
            cy: rect.y as f64 + rect.height as f64 * 0.5,
            width: rect.width as f64,
            height: rect.height as f64,
            angle_deg: 0.0,
        }
    }

    pub fn is_rotated(&self) -> bool {
        self.angle_deg.abs() > Self::ROTATION_EPS_DEG
    }

    /// Map local rectangle coordinates `(lx, ly)` to source pixel coordinates `(x, y)`.
    pub fn local_to_source(&self, lx: f64, ly: f64) -> (f64, f64) {
        let rad = self.angle_deg.to_radians();
        let (s, c) = rad.sin_cos();
        (self.cx + lx * c - ly * s, self.cy + lx * s + ly * c)
    }

    /// Corners `[TL, TR, BR, BL]` in source pixel coordinates.
    pub fn corners(&self) -> [(f64, f64); 4] {
        let hw = self.width * 0.5;
        let hh = self.height * 0.5;
        [
            self.local_to_source(-hw, -hh),
            self.local_to_source(hw, -hh),
            self.local_to_source(hw, hh),
            self.local_to_source(-hw, hh),
        ]
    }

    /// Axis-aligned bounding rectangle clamped to the image bounds.
    pub fn bounding_rect(&self, image_w: u32, image_h: u32) -> Rect {
        let corners = self.corners();
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for (x, y) in corners {
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        let x0 = min_x.floor().clamp(0.0, image_w.saturating_sub(1) as f64) as u32;
        let y0 = min_y.floor().clamp(0.0, image_h.saturating_sub(1) as f64) as u32;
        let x1 = max_x.ceil().clamp((x0 + 1) as f64, image_w as f64) as u32;
        let y1 = max_y.ceil().clamp((y0 + 1) as f64, image_h as f64) as u32;
        Rect {
            x: x0,
            y: y0,
            width: x1.saturating_sub(x0),
            height: y1.saturating_sub(y0),
        }
    }
}
