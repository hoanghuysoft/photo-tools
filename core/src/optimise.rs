//! Smallest file that still looks like the original.
//!
//! The search encodes at a few qualities and keeps the lowest one whose
//! grayscale SSIM, measured on a 480-px-wide copy, stays above the chosen bar.
//! Auto tries JPEG (MozJPEG), WebP, and AVIF and keeps the smaller success. A
//! result that is not smaller than the input is discarded and the original
//! bytes are returned.
//!
//! MozJPEG is the only JPEG library in the app. It is a libjpeg-turbo fork, so
//! the same build does trellis encoding here and `tjTransform` crops for Story
//! Cutout. Linking both C libraries fails: they export the same `jpeg_*` symbols.

use std::cell::RefCell;
use std::io::Cursor;

use image_webp::{ColorType, EncoderParams, WebPEncoder};

use crate::image::RgbImage;
use crate::jpeg::app_segments;
use crate::{err, Error};

pub const COMPARE_WIDTH: u32 = 480;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Auto,
    Jpeg,
    Webp,
    Avif,
}

/// rav1e speed. 1 is slowest and smallest; 10 is fastest. 6 is the middle of
/// the usable phone range: much faster than libaom at a similar speed setting,
/// and still small enough that the SSIM search is worth running.
pub const AVIF_SPEED: u8 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fidelity {
    Identical,
    Close,
    Smaller,
}

impl Fidelity {
    pub fn bar(self) -> f64 {
        match self {
            Fidelity::Identical => 0.995,
            Fidelity::Close => 0.985,
            Fidelity::Smaller => 0.97,
        }
    }

    pub fn parse(name: &str) -> Self {
        match name {
            "close" => Fidelity::Close,
            "smaller" => Fidelity::Smaller,
            _ => Fidelity::Identical,
        }
    }
}

#[derive(Debug, Clone)]
pub struct OptimiseRequest {
    pub format: OutputFormat,
    pub fidelity: Fidelity,
    /// Fixed encoder quality, 1–100. `None` runs the search.
    pub quality: Option<u8>,
    pub strip_metadata: bool,
}

impl Default for OptimiseRequest {
    fn default() -> Self {
        Self {
            format: OutputFormat::Auto,
            fidelity: Fidelity::Identical,
            quality: None,
            strip_metadata: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct OptimiseResult {
    pub bytes: Vec<u8>,
    pub format: String,
    pub extension: String,
    pub mime: String,
    pub quality: Option<u8>,
    pub score: f64,
    pub attempts: u32,
    pub reached_target: bool,
    pub kept_original: bool,
    pub width: u32,
    pub height: u32,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub format: String,
    pub extension: String,
    pub mime: String,
    pub bytes: Vec<u8>,
    pub quality: u8,
    pub score: f64,
    pub attempts: u32,
    pub reached: bool,
}

/// Index of the candidate to keep, or `None` when every candidate is at least
/// as large as the input. Reached attempts win over ones that missed the bar.
pub fn choose_output(input_len: usize, candidates: &[Candidate]) -> Option<usize> {
    let mut best_reached: Option<usize> = None;
    let mut best_any: Option<usize> = None;
    for (index, candidate) in candidates.iter().enumerate() {
        if candidate.bytes.len() >= input_len || candidate.bytes.is_empty() {
            continue;
        }
        let smaller = |current: Option<usize>| match current {
            Some(prev) => candidate.bytes.len() < candidates[prev].bytes.len(),
            None => true,
        };
        if candidate.reached && smaller(best_reached) {
            best_reached = Some(index);
        }
        if smaller(best_any) {
            best_any = Some(index);
        }
    }
    best_reached.or(best_any)
}

#[derive(Debug, Clone, Copy)]
pub struct Probe {
    pub quality: u8,
    pub size: usize,
    pub score: f64,
}

/// Lowest quality at or above `bar`. Checks 96 first, then halves the 20–96 range.
pub fn search_quality(bar: f64, mut measure: impl FnMut(u8) -> (usize, f64)) -> (Probe, bool, u32) {
    let (size, score) = measure(96);
    let ceiling = Probe {
        quality: 96,
        size,
        score,
    };
    if score < bar {
        return (ceiling, false, 1);
    }
    let mut low = 20u8;
    let mut high = 96u8;
    let mut best = ceiling;
    let mut attempts = 1u32;
    for _ in 0..6 {
        if high.saturating_sub(low) <= 2 {
            break;
        }
        let middle = ((u16::from(low) + u16::from(high) + 1) / 2) as u8;
        if middle == best.quality {
            break;
        }
        let (size, score) = measure(middle);
        attempts += 1;
        if score >= bar {
            best = Probe {
                quality: middle,
                size,
                score,
            };
            high = middle;
        } else {
            low = middle;
        }
    }
    (best, true, attempts)
}

#[derive(Clone, Copy)]
struct HookPtr {
    data: *mut (),
    vtable: *mut (),
}

thread_local! {
    static AVIF_HOOK: RefCell<Option<HookPtr>> = const { RefCell::new(None) };
}

/// Decode AVIF with `hook` for the duration of `body`. Android uses this to
/// call `BitmapFactory`, which understands AVIF from API 31 on.
pub fn with_avif_hook<T>(
    hook: &mut dyn FnMut(&[u8]) -> Result<RgbImage, String>,
    body: impl FnOnce() -> T,
) -> T {
    let fat: *mut dyn FnMut(&[u8]) -> Result<RgbImage, String> = hook;
    let (data, vtable): (*mut (), *mut ()) = unsafe { std::mem::transmute(fat) };
    AVIF_HOOK.with(|slot| *slot.borrow_mut() = Some(HookPtr { data, vtable }));
    let result = body();
    AVIF_HOOK.with(|slot| *slot.borrow_mut() = None);
    result
}

pub fn optimise_image(input: &[u8], request: &OptimiseRequest) -> Result<OptimiseResult, Error> {
    optimise_image_reporting(input, request, &mut |_| true)
}

/// `progress` is called before each encode. Returning `false` cancels.
pub fn optimise_image_reporting(
    input: &[u8],
    request: &OptimiseRequest,
    progress: &mut dyn FnMut(&str) -> bool,
) -> Result<OptimiseResult, Error> {
    let decoded = decode_any(input)?;
    let orientation = if is_jpeg(input) { jpeg_orientation(input) } else { 1 };
    let image = apply_orientation(decoded, orientation);
    let formats = match request.format {
        OutputFormat::Auto => vec![OutputFormat::Jpeg, OutputFormat::Webp, OutputFormat::Avif],
        other => vec![other],
    };
    let mut candidates = Vec::new();
    for format in formats {
        let label = match format {
            OutputFormat::Jpeg => "JPEG",
            OutputFormat::Webp => "WebP",
            OutputFormat::Avif => "AVIF",
            OutputFormat::Auto => continue,
        };
        if !progress(&format!("Trying {label}…")) {
            return Err(err("Cancelled"));
        }
        if let Some(candidate) = encode_format(&image, input, format, request, orientation, progress)? {
            candidates.push(candidate);
        }
    }
    let width = image.width;
    let height = image.height;
    match choose_output(input.len(), &candidates) {
        Some(index) => {
            let chosen = &candidates[index];
            let percent = (chosen.score * 1000.0).round() / 10.0;
            let message = if chosen.reached {
                format!(
                    "Quality {}, {percent}% identical, {} attempts",
                    chosen.quality, chosen.attempts
                )
            } else {
                format!(
                    "Could not reach that bar. Smallest attempt is quality {} ({percent}% identical).",
                    chosen.quality
                )
            };
            Ok(OptimiseResult {
                bytes: chosen.bytes.clone(),
                format: chosen.format.clone(),
                extension: chosen.extension.clone(),
                mime: chosen.mime.clone(),
                quality: Some(chosen.quality),
                score: chosen.score,
                attempts: chosen.attempts,
                reached_target: chosen.reached,
                kept_original: false,
                width,
                height,
                message,
            })
        }
        None => Ok(OptimiseResult {
            bytes: input.to_vec(),
            format: "original".into(),
            extension: sniff_extension(input).into(),
            mime: sniff_mime(input).into(),
            quality: None,
            score: candidates.iter().map(|c| c.score).fold(0.0, f64::max),
            attempts: candidates.iter().map(|c| c.attempts).sum(),
            reached_target: candidates.iter().any(|c| c.reached),
            kept_original: true,
            width,
            height,
            message: "Kept the original. Nothing smaller stayed within the quality bar.".into(),
        }),
    }
}

fn encode_format(
    image: &RgbImage,
    input: &[u8],
    format: OutputFormat,
    request: &OptimiseRequest,
    orientation: u16,
    progress: &mut dyn FnMut(&str) -> bool,
) -> Result<Option<Candidate>, Error> {
    let (label, extension, mime, encode): (_, _, _, fn(&RgbImage, u8) -> Result<Vec<u8>, Error>) =
        match format {
            OutputFormat::Jpeg => ("jpeg", "jpg", "image/jpeg", encode_jpeg),
            OutputFormat::Webp => ("webp", "webp", "image/webp", encode_webp),
            OutputFormat::Avif => ("avif", "avif", "image/avif", encode_avif),
            OutputFormat::Auto => return Ok(None),
        };
    let bar = request.fidelity.bar();
    let mut cancelled = false;
    let mut cached: Option<(u8, Vec<u8>, f64)> = None;
    let (quality, attempts, reached, mut bytes, mut score) = if let Some(fixed) = request.quality {
        let quality = fixed.clamp(1, 100);
        if !progress(&format!("Trying {label} quality {quality}…")) {
            return Err(err("Cancelled"));
        }
        let encoded = encode(image, quality)?;
        let scored = score_against(image, &encoded).unwrap_or(0.0);
        (quality, 1, scored >= bar, encoded, scored)
    } else {
        let (probe, reached, attempts) = search_quality(bar, |quality| {
            if cancelled {
                return (usize::MAX, 0.0);
            }
            if !progress(&format!("Trying {label} quality {quality}…")) {
                cancelled = true;
                return (usize::MAX, 0.0);
            }
            let encoded = match encode(image, quality) {
                Ok(encoded) if !encoded.is_empty() => encoded,
                _ => return (usize::MAX, 0.0),
            };
            let scored = score_against(image, &encoded).unwrap_or(0.0);
            cached = Some((quality, encoded, scored));
            (cached.as_ref().map(|(_, bytes, _)| bytes.len()).unwrap_or(usize::MAX), scored)
        });
        if cancelled {
            return Err(err("Cancelled"));
        }
        if probe.size == usize::MAX {
            return Ok(None);
        }
        let (encoded, scored) = match cached.take() {
            Some((quality, encoded, scored)) if quality == probe.quality => (encoded, scored),
            _ => {
                let encoded = encode(image, probe.quality)?;
                let scored = score_against(image, &encoded).unwrap_or(0.0);
                (encoded, scored)
            }
        };
        (probe.quality, attempts, reached && scored >= bar, encoded, scored)
    };
    if !request.strip_metadata && is_jpeg(input) && extension == "jpg" {
        bytes = keep_metadata(input, &bytes, orientation);
        score = score_against(image, &bytes).unwrap_or(score);
    }
    Ok(Some(Candidate {
        format: label.into(),
        extension: extension.into(),
        mime: mime.into(),
        bytes,
        quality,
        score,
        attempts,
        reached,
    }))
}

fn score_against(original: &RgbImage, encoded: &[u8]) -> Result<f64, Error> {
    let decoded = decode_any(encoded)?;
    Ok(compare_ssim(original, &decoded))
}

pub fn compare_ssim(original: &RgbImage, encoded: &RgbImage) -> f64 {
    let left = fit_width(original, COMPARE_WIDTH);
    let right = fit_width(encoded, COMPARE_WIDTH);
    if left.width != right.width || left.height != right.height || left.width == 0 {
        return 0.0;
    }
    ssim(&luma(&left), &luma(&right), left.width, left.height)
}

/// Mean SSIM over non-overlapping 8×8 windows. `1` when the windows match.
pub fn ssim(a: &[f64], b: &[f64], width: u32, height: u32) -> f64 {
    let win = 8u32;
    if a.len() != b.len() || width == 0 || height == 0 {
        return 0.0;
    }
    let c1 = (0.01 * 255.0_f64).powi(2);
    let c2 = (0.03 * 255.0_f64).powi(2);
    let mut total = 0.0;
    let mut windows = 0u32;
    let mut y = 0u32;
    while y + win <= height {
        let mut x = 0u32;
        while x + win <= width {
            let mut sum_a = 0.0;
            let mut sum_b = 0.0;
            for row in 0..win {
                for col in 0..win {
                    let index = ((y + row) * width + (x + col)) as usize;
                    sum_a += a[index];
                    sum_b += b[index];
                }
            }
            let n = (win * win) as f64;
            let mean_a = sum_a / n;
            let mean_b = sum_b / n;
            let mut var_a = 0.0;
            let mut var_b = 0.0;
            let mut cov = 0.0;
            for row in 0..win {
                for col in 0..win {
                    let index = ((y + row) * width + (x + col)) as usize;
                    let da = a[index] - mean_a;
                    let db = b[index] - mean_b;
                    var_a += da * da;
                    var_b += db * db;
                    cov += da * db;
                }
            }
            let denom = n - 1.0;
            var_a /= denom;
            var_b /= denom;
            cov /= denom;
            total += ((2.0 * mean_a * mean_b + c1) * (2.0 * cov + c2))
                / ((mean_a * mean_a + mean_b * mean_b + c1) * (var_a + var_b + c2));
            windows += 1;
            x += win;
        }
        y += win;
    }
    if windows == 0 {
        1.0
    } else {
        total / f64::from(windows)
    }
}

fn luma(image: &RgbImage) -> Vec<f64> {
    image
        .data
        .chunks_exact(3)
        .map(|pixel| 0.299 * f64::from(pixel[0]) + 0.587 * f64::from(pixel[1]) + 0.114 * f64::from(pixel[2]))
        .collect()
}

fn fit_width(image: &RgbImage, target: u32) -> RgbImage {
    if image.width <= target || image.width == 0 || image.height == 0 {
        return image.clone();
    }
    let width = target;
    let height = ((u64::from(image.height) * u64::from(width)) / u64::from(image.width)).max(1) as u32;
    let mut data = vec![0u8; (width * height * 3) as usize];
    for y in 0..height {
        let src_y0 = (u64::from(y) * u64::from(image.height) / u64::from(height)) as u32;
        let src_y1 = ((u64::from(y + 1) * u64::from(image.height) / u64::from(height)) as u32).max(src_y0 + 1);
        for x in 0..width {
            let src_x0 = (u64::from(x) * u64::from(image.width) / u64::from(width)) as u32;
            let src_x1 = ((u64::from(x + 1) * u64::from(image.width) / u64::from(width)) as u32).max(src_x0 + 1);
            let mut sum = [0u64; 3];
            let mut count = 0u64;
            for sy in src_y0..src_y1.min(image.height) {
                for sx in src_x0..src_x1.min(image.width) {
                    let index = ((sy * image.width + sx) * 3) as usize;
                    sum[0] += u64::from(image.data[index]);
                    sum[1] += u64::from(image.data[index + 1]);
                    sum[2] += u64::from(image.data[index + 2]);
                    count += 1;
                }
            }
            let dest = ((y * width + x) * 3) as usize;
            if count > 0 {
                data[dest] = (sum[0] / count) as u8;
                data[dest + 1] = (sum[1] / count) as u8;
                data[dest + 2] = (sum[2] / count) as u8;
            }
        }
    }
    RgbImage { width, height, data }
}

fn encode_jpeg(image: &RgbImage, quality: u8) -> Result<Vec<u8>, Error> {
    let mut compressor = mozjpeg::Compress::new(mozjpeg::ColorSpace::JCS_RGB);
    compressor.set_size(image.width as usize, image.height as usize);
    compressor.set_quality(f32::from(quality));
    compressor.set_optimize_coding(true);
    compressor.set_use_scans_in_trellis(true);
    // 4:2:0. Luma keeps a sample factor of 2 so at least one factor stays 1.
    compressor.set_chroma_sampling_pixel_sizes((2, 2), (2, 2));
    let mut started = compressor.start_compress(Vec::new()).map_err(|error| err(error.to_string()))?;
    started.write_scanlines(&image.data).map_err(|error| err(error.to_string()))?;
    started.finish().map_err(|error| err(error.to_string()))
}

fn encode_avif(image: &RgbImage, quality: u8) -> Result<Vec<u8>, Error> {
    let pixels = rgb_pixels(&image.data);
    let threads = std::thread::available_parallelism().map(|count| count.get()).unwrap_or(1);
    let encoder = ravif::Encoder::new()
        .with_quality(f32::from(quality.clamp(1, 100)))
        .with_speed(AVIF_SPEED)
        .with_bit_depth(ravif::BitDepth::Eight)
        .with_num_threads(Some(threads.max(1)));
    let encoded = encoder
        .encode_rgb(ravif::Img::new(pixels, image.width as usize, image.height as usize))
        .map_err(|error| err(error.to_string()))?;
    Ok(encoded.avif_file)
}

/// `RGB8` is a packed 3-byte pixel, the same layout as `RgbImage::data`.
fn rgb_pixels(data: &[u8]) -> &[ravif::RGB8] {
    let count = data.len() / 3;
    unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<ravif::RGB8>(), count) }
}

fn encode_webp(image: &RgbImage, quality: u8) -> Result<Vec<u8>, Error> {
    let mut buffer = Cursor::new(Vec::new());
    let mut encoder = WebPEncoder::new(&mut buffer);
    let mut params = EncoderParams::default();
    params.use_lossy = true;
    params.lossy_quality = quality;
    encoder.set_params(params);
    encoder
        .encode(&image.data, image.width, image.height, ColorType::Rgb8)
        .map_err(|error| err(error.to_string()))?;
    Ok(buffer.into_inner())
}

fn decode_any(bytes: &[u8]) -> Result<RgbImage, Error> {
    if is_jpeg(bytes) {
        return crate::decode_rgb(bytes);
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return decode_png(bytes);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return decode_webp(bytes);
    }
    if is_avif(bytes) {
        return decode_avif(bytes);
    }
    Err(err("use a JPEG, PNG, WebP, or AVIF image"))
}

fn is_avif(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[4..8] == b"ftyp" && bytes[..32.min(bytes.len())].windows(4).any(|brand| brand == b"avif")
}

fn decode_png(bytes: &[u8]) -> Result<RgbImage, Error> {
    let decoder = png::Decoder::new(Cursor::new(bytes));
    let mut reader = decoder.read_info().map_err(|error| err(error.to_string()))?;
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buffer).map_err(|error| err(error.to_string()))?;
    let pixels = &buffer[..info.buffer_size()];
    let rgb = match info.color_type {
        png::ColorType::Rgb => pixels.to_vec(),
        png::ColorType::Rgba => flatten_alpha(pixels),
        png::ColorType::Grayscale => {
            let mut rgb = Vec::with_capacity(pixels.len() * 3);
            for gray in pixels {
                rgb.extend_from_slice(&[*gray, *gray, *gray]);
            }
            rgb
        }
        png::ColorType::GrayscaleAlpha => {
            let mut rgb = Vec::with_capacity(pixels.len() / 2 * 3);
            for pair in pixels.chunks_exact(2) {
                let color = blend(pair[0], pair[1]);
                rgb.extend_from_slice(&[color, color, color]);
            }
            rgb
        }
        _ => return Err(err("this PNG color type is not supported")),
    };
    Ok(RgbImage {
        width: info.width,
        height: info.height,
        data: rgb,
    })
}

fn decode_avif(bytes: &[u8]) -> Result<RgbImage, Error> {
    let hooked = AVIF_HOOK.with(|slot| *slot.borrow()).map(|pointer| {
        let fat: *mut dyn FnMut(&[u8]) -> Result<RgbImage, String> =
            unsafe { std::mem::transmute((pointer.data, pointer.vtable)) };
        unsafe { (*fat)(bytes) }
    });
    if let Some(decoded) = hooked {
        return decoded.map_err(err);
    }
    #[cfg(feature = "avif-native-decode")]
    {
        return decode_avif_native(bytes);
    }
    #[cfg(not(feature = "avif-native-decode"))]
    Err(err("AVIF decode is not available"))
}

#[cfg(feature = "avif-native-decode")]
fn decode_avif_native(bytes: &[u8]) -> Result<RgbImage, Error> {
    let decoder = avif_decode::Decoder::from_avif(bytes).map_err(|error| err(error.to_string()))?;
    let image = decoder.to_image().map_err(|error| err(error.to_string()))?;
    match image {
        avif_decode::Image::Rgb8(img) => Ok(packed_rgb(img.width(), img.height(), img.pixels().map(|px| [px.r, px.g, px.b]))),
        avif_decode::Image::Rgb16(img) => Ok(packed_rgb(
            img.width(),
            img.height(),
            img.pixels().map(|px| [(px.r >> 8) as u8, (px.g >> 8) as u8, (px.b >> 8) as u8]),
        )),
        avif_decode::Image::Rgba8(img) => {
            let mut data = Vec::with_capacity(img.width() * img.height() * 3);
            for pixel in img.pixels() {
                data.extend_from_slice(&[blend(pixel.r, pixel.a), blend(pixel.g, pixel.a), blend(pixel.b, pixel.a)]);
            }
            Ok(RgbImage {
                width: img.width() as u32,
                height: img.height() as u32,
                data,
            })
        }
        _ => Err(err("this AVIF pixel format is not supported")),
    }
}

fn packed_rgb(width: usize, height: usize, pixels: impl Iterator<Item = [u8; 3]>) -> RgbImage {
    let mut data = Vec::with_capacity(width * height * 3);
    for pixel in pixels {
        data.extend_from_slice(&pixel);
    }
    RgbImage {
        width: width as u32,
        height: height as u32,
        data,
    }
}

fn decode_webp(bytes: &[u8]) -> Result<RgbImage, Error> {
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(bytes)).map_err(|error| err(error.to_string()))?;
    let (width, height) = decoder.dimensions();
    let mut buffer = vec![0; decoder.output_buffer_size().unwrap_or(0)];
    if buffer.is_empty() {
        return Err(err("WebP has no pixels"));
    }
    let alpha = decoder.has_alpha();
    decoder.read_image(&mut buffer).map_err(|error| err(error.to_string()))?;
    let data = if alpha { flatten_alpha(&buffer) } else { buffer };
    Ok(RgbImage { width, height, data })
}

fn flatten_alpha(pixels: &[u8]) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(pixels.len() / 4 * 3);
    for pixel in pixels.chunks_exact(4) {
        rgb.push(blend(pixel[0], pixel[3]));
        rgb.push(blend(pixel[1], pixel[3]));
        rgb.push(blend(pixel[2], pixel[3]));
    }
    rgb
}

fn blend(color: u8, alpha: u8) -> u8 {
    ((u16::from(color) * u16::from(alpha) + 255 * (255 - u16::from(alpha))) / 255) as u8
}

fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xD8
}

fn sniff_extension(bytes: &[u8]) -> &'static str {
    if is_jpeg(bytes) {
        "jpg"
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else if is_avif(bytes) {
        "avif"
    } else {
        "img"
    }
}

fn sniff_mime(bytes: &[u8]) -> &'static str {
    match sniff_extension(bytes) {
        "jpg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "avif" => "image/avif",
        _ => "application/octet-stream",
    }
}

fn keep_metadata(source: &[u8], encoded: &[u8], orientation: u16) -> Vec<u8> {
    if encoded.len() < 2 {
        return encoded.to_vec();
    }
    let mut out = vec![0xFF, 0xD8];
    for (marker, payload) in app_segments(source) {
        let exif = marker == 0xE1 && payload.starts_with(b"Exif\0\0");
        if exif && orientation != 1 {
            continue;
        }
        let len = (payload.len() + 2) as u16;
        out.push(0xFF);
        out.push(marker);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&payload);
    }
    out.extend_from_slice(&encoded[2..]);
    out
}

pub fn jpeg_orientation(jpeg: &[u8]) -> u16 {
    for (marker, payload) in app_segments(jpeg) {
        if marker == 0xE1 && payload.starts_with(b"Exif\0\0") {
            if let Some(value) = tiff_orientation(&payload[6..]) {
                return value;
            }
        }
    }
    1
}

fn tiff_orientation(tiff: &[u8]) -> Option<u16> {
    if tiff.len() < 8 {
        return None;
    }
    let little = match &tiff[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |index: usize| -> Option<u16> {
        let bytes = tiff.get(index..index + 2)?;
        Some(if little {
            u16::from_le_bytes([bytes[0], bytes[1]])
        } else {
            u16::from_be_bytes([bytes[0], bytes[1]])
        })
    };
    let u32_at = |index: usize| -> Option<u32> {
        let bytes = tiff.get(index..index + 4)?;
        Some(if little {
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        } else {
            u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        })
    };
    if u16_at(2)? != 42 {
        return None;
    }
    let mut offset = u32_at(4)? as usize;
    let count = u16_at(offset)? as usize;
    offset += 2;
    for _ in 0..count {
        if offset + 12 > tiff.len() {
            break;
        }
        let tag = u16_at(offset)?;
        let kind = u16_at(offset + 2)?;
        if tag == 0x0112 && kind == 3 {
            return u16_at(offset + 8);
        }
        offset += 12;
    }
    None
}

pub fn apply_orientation(image: RgbImage, orientation: u16) -> RgbImage {
    match orientation {
        2 => flip(&image, true, false),
        3 => rotate180(&image),
        4 => flip(&image, false, true),
        5 => rotate90(&flip(&image, true, false), false),
        6 => rotate90(&image, true),
        7 => rotate90(&flip(&image, true, false), true),
        8 => rotate90(&image, false),
        _ => image,
    }
}

fn flip(image: &RgbImage, horizontal: bool, vertical: bool) -> RgbImage {
    let mut data = vec![0u8; image.data.len()];
    for y in 0..image.height {
        for x in 0..image.width {
            let sx = if horizontal { image.width - 1 - x } else { x };
            let sy = if vertical { image.height - 1 - y } else { y };
            let from = ((sy * image.width + sx) * 3) as usize;
            let to = ((y * image.width + x) * 3) as usize;
            data[to..to + 3].copy_from_slice(&image.data[from..from + 3]);
        }
    }
    RgbImage {
        width: image.width,
        height: image.height,
        data,
    }
}

fn rotate180(image: &RgbImage) -> RgbImage {
    flip(image, true, true)
}

fn rotate90(image: &RgbImage, clockwise: bool) -> RgbImage {
    let mut data = vec![0u8; image.data.len()];
    for y in 0..image.height {
        for x in 0..image.width {
            let (dx, dy) = if clockwise {
                (image.height - 1 - y, x)
            } else {
                (y, image.width - 1 - x)
            };
            let from = ((y * image.width + x) * 3) as usize;
            let to = ((dy * image.height + dx) * 3) as usize;
            data[to..to + 3].copy_from_slice(&image.data[from..from + 3]);
        }
    }
    RgbImage {
        width: image.height,
        height: image.width,
        data,
    }
}

pub fn parse_request(spec: &str) -> OptimiseRequest {
    let mut parts = spec.split(',');
    let format = match parts.next().unwrap_or("auto") {
        "jpeg" | "jpg" => OutputFormat::Jpeg,
        "webp" => OutputFormat::Webp,
        "avif" => OutputFormat::Avif,
        _ => OutputFormat::Auto,
    };
    let fidelity = Fidelity::parse(parts.next().unwrap_or("identical"));
    let quality = match parts.next().unwrap_or("auto") {
        "auto" | "" => None,
        text => text.parse::<u8>().ok().map(|value| value.clamp(1, 100)),
    };
    let strip_metadata = parts.next().unwrap_or("1") != "0";
    OptimiseRequest {
        format,
        fidelity,
        quality,
        strip_metadata,
    }
}
