use std::io::Cursor;

use photo_tools_core::{
    apply_orientation, choose_output, optimise_image, optimise_image_reporting, search_quality, ssim,
    Candidate, Fidelity, OptimiseRequest, OutputFormat, RgbImage,
};

fn gradient(width: u32, height: u32) -> RgbImage {
    let mut data = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        for x in 0..width {
            let red = (x * 255 / width.max(1)) as u8;
            let green = (y * 255 / height.max(1)) as u8;
            data.extend_from_slice(&[red, green, 40]);
        }
    }
    RgbImage { width, height, data }
}

fn encode_png(image: &RgbImage) -> Vec<u8> {
    let mut buffer = Vec::new();
    let mut encoder = png::Encoder::new(Cursor::new(&mut buffer), image.width, image.height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&image.data)
        .unwrap();
    buffer
}

fn encode_jpeg(image: &RgbImage, quality: i32) -> Vec<u8> {
    let mut compressor = mozjpeg::Compress::new(mozjpeg::ColorSpace::JCS_RGB);
    compressor.set_size(image.width as usize, image.height as usize);
    compressor.set_quality(quality as f32);
    compressor.set_fastest_defaults();
    compressor.set_chroma_sampling_pixel_sizes((2, 2), (2, 2));
    let mut started = compressor.start_compress(Vec::new()).unwrap();
    started.write_scanlines(&image.data).unwrap();
    started.finish().unwrap()
}

#[test]
fn identical_windows_score_one() {
    let pixels = vec![10.0; 64];
    assert!((ssim(&pixels, &pixels, 8, 8) - 1.0).abs() < 1e-9);
}

#[test]
fn search_stops_at_the_lowest_quality_that_clears_the_bar() {
    let (probe, reached, attempts) = search_quality(0.995, |quality| {
        let score = if quality >= 50 { 0.997 } else { 0.90 };
        (1000 - quality as usize, score)
    });
    assert!(reached);
    assert!((50..=58).contains(&probe.quality));
    assert!(attempts >= 2 && attempts <= 7);
}

#[test]
fn search_reports_when_even_the_ceiling_misses() {
    let (probe, reached, attempts) = search_quality(0.995, |_quality| (100, 0.90));
    assert!(!reached);
    assert_eq!(probe.quality, 96);
    assert_eq!(attempts, 1);
}

#[test]
fn choice_prefers_the_smallest_file_that_reached_the_bar() {
    let candidates = vec![
        Candidate {
            format: "jpeg".into(),
            extension: "jpg".into(),
            mime: "image/jpeg".into(),
            bytes: vec![0; 800],
            quality: 70,
            score: 0.996,
            attempts: 6,
            reached: true,
        },
        Candidate {
            format: "webp".into(),
            extension: "webp".into(),
            mime: "image/webp".into(),
            bytes: vec![0; 500],
            quality: 40,
            score: 0.90,
            attempts: 6,
            reached: false,
        },
        Candidate {
            format: "webp".into(),
            extension: "webp".into(),
            mime: "image/webp".into(),
            bytes: vec![0; 650],
            quality: 60,
            score: 0.997,
            attempts: 6,
            reached: true,
        },
    ];
    assert_eq!(choose_output(10_000, &candidates), Some(2));
    assert_eq!(choose_output(600, &candidates), Some(1));
    assert_eq!(choose_output(400, &candidates), None);
}

#[test]
fn smooth_picture_shrinks_and_never_grows() {
    let png = encode_png(&gradient(64, 48));
    let result = optimise_image(
        &png,
        &OptimiseRequest {
            format: OutputFormat::Jpeg,
            fidelity: Fidelity::Identical,
            ..OptimiseRequest::default()
        },
    )
    .unwrap();
    assert!(result.bytes.len() <= png.len());
    assert!(!result.kept_original);
    assert!(result.reached_target);
    assert!(result.score >= 0.995);
    assert_eq!(result.format, "jpeg");
}

#[test]
fn webp_stays_within_the_original_size() {
    let png = encode_png(&gradient(32, 32));
    let result = optimise_image(
        &png,
        &OptimiseRequest {
            format: OutputFormat::Webp,
            fidelity: Fidelity::Identical,
            ..OptimiseRequest::default()
        },
    )
    .unwrap();
    assert!(result.bytes.len() <= png.len());
    if !result.kept_original {
        assert_eq!(result.format, "webp");
        assert!(result.bytes.starts_with(b"RIFF"));
    }
}

#[test]
fn mozjpeg_and_avif_never_grow_a_smooth_picture() {
    let png = encode_png(&gradient(48, 48));
    for format in [OutputFormat::Jpeg, OutputFormat::Avif, OutputFormat::Auto] {
        let result = optimise_image(
            &png,
            &OptimiseRequest {
                format,
                fidelity: Fidelity::Identical,
                ..OptimiseRequest::default()
            },
        )
        .unwrap();
        assert!(result.bytes.len() <= png.len(), "{format:?} grew");
        if !result.kept_original {
            assert!(result.reached_target, "{format:?} score {}", result.score);
            match result.format.as_str() {
                "jpeg" => assert!(result.bytes.starts_with(&[0xFF, 0xD8])),
                "webp" => assert!(result.bytes.starts_with(b"RIFF")),
                "avif" => assert!(result.bytes.windows(4).any(|brand| brand == b"avif")),
                other => panic!("unexpected format {other}"),
            }
        }
    }
}

#[test]
fn cancel_stops_before_a_finished_file() {
    let png = encode_png(&gradient(32, 24));
    let mut calls = 0;
    let error = optimise_image_reporting(
        &png,
        &OptimiseRequest {
            format: OutputFormat::Jpeg,
            ..OptimiseRequest::default()
        },
        &mut |_| {
            calls += 1;
            false
        },
    )
    .unwrap_err();
    assert_eq!(error.message, "Cancelled");
    assert_eq!(calls, 1);
}

#[test]
fn an_already_small_jpeg_is_kept() {
    // A quality-30 file is already smaller than a quality-100 re-encode, so the
    // optimiser has to hand the original bytes back.
    let jpeg = encode_jpeg(&gradient(64, 48), 30);
    let result = optimise_image(
        &jpeg,
        &OptimiseRequest {
            format: OutputFormat::Jpeg,
            fidelity: Fidelity::Identical,
            quality: Some(100),
            ..OptimiseRequest::default()
        },
    )
    .unwrap();
    assert!(result.bytes.len() <= jpeg.len());
    assert!(result.kept_original);
    assert_eq!(result.bytes, jpeg);
    assert!(result.message.contains("Kept the original"));
}

#[test]
fn orientation_six_turns_the_image_upright() {
    let image = RgbImage {
        width: 2,
        height: 1,
        data: vec![1, 0, 0, 2, 0, 0],
    };
    let turned = apply_orientation(image, 6);
    assert_eq!(turned.width, 1);
    assert_eq!(turned.height, 2);
    assert_eq!(&turned.data[0..3], &[1, 0, 0]);
    assert_eq!(&turned.data[3..6], &[2, 0, 0]);
}
