use photo_tools_core::{
    app_segments, decode_rgb, export, geometry, huffman_tables, plan_crop, quant_tables,
    ExportMode, Rect, RgbImage,
};

/// Decode with the box upsampler. Smooth upsampling borrows chroma from
/// neighboring MCUs, so a coefficient-exact crop would still disagree with the
/// full frame along the cut. The fast upsampler only uses the copied block.
fn decode_fast(jpeg: &[u8]) -> RgbImage {
    let mut decompressor = turbojpeg::Decompressor::new().unwrap();
    decompressor.set_fast_upsample(true).unwrap();
    let header = decompressor.read_header(jpeg).unwrap();
    let mut pixels = vec![0u8; header.width * header.height * 3];
    let image = turbojpeg::Image {
        pixels: pixels.as_mut_slice(),
        width: header.width,
        pitch: header.width * 3,
        height: header.height,
        format: turbojpeg::PixelFormat::RGB,
    };
    decompressor.decompress(jpeg, image).unwrap();
    RgbImage {
        width: header.width as u32,
        height: header.height as u32,
        data: pixels,
    }
}

fn encode(
    width: usize,
    height: usize,
    pixels: &[u8],
    quality: i32,
    subsamp: turbojpeg::Subsamp,
) -> Vec<u8> {
    let mut compressor = turbojpeg::Compressor::new().unwrap();
    compressor.set_quality(quality).unwrap();
    compressor.set_subsamp(subsamp).unwrap();
    let image = turbojpeg::Image {
        pixels,
        width,
        pitch: width * 3,
        height,
        format: turbojpeg::PixelFormat::RGB,
    };
    compressor.compress_to_vec(image).unwrap()
}

fn noise_image(width: usize, height: usize, seed: u64) -> Vec<u8> {
    let mut state = seed;
    let mut pixels = vec![0u8; width * height * 3];
    for (index, pixel) in pixels.chunks_exact_mut(3).enumerate() {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let x = (index % width) as u8;
        let y = (index / width) as u8;
        pixel[0] = ((state >> 33) as u8).wrapping_add(x.wrapping_mul(3));
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        pixel[1] = ((state >> 33) as u8).wrapping_add(y.wrapping_mul(5));
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        pixel[2] = ((state >> 40) as u8).wrapping_add(x ^ y);
    }
    pixels
}

fn insert_app_segments(jpeg: &[u8]) -> Vec<u8> {
    assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
    let mut out = vec![0xFF, 0xD8];
    // APP1 is where EXIF lives. The tail is a marker the decoder does not have to parse.
    let exif = b"Exif\0\0PhotoToolsEXIF";
    push_app(&mut out, 0xE1, exif);
    // APP2 is where an ICC profile lives. Keep the payload free of the
    // ICC_PROFILE header so libjpeg does not try to validate a fake profile.
    let icc = b"PhotoToolsICC-APP2";
    push_app(&mut out, 0xE2, icc);
    out.extend_from_slice(&jpeg[2..]);
    out
}

fn push_app(out: &mut Vec<u8>, marker: u8, payload: &[u8]) {
    out.push(0xFF);
    out.push(marker);
    let len = (payload.len() + 2) as u16;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(payload);
}

#[test]
fn lossless_crop_is_a_bit_exact_dct_copy() {
    let width = 160;
    let height = 128;
    let pixels = noise_image(width, height, 42);
    let jpeg = insert_app_segments(&encode(
        width,
        height,
        &pixels,
        75,
        turbojpeg::Subsamp::Sub2x2,
    ));
    let geom = geometry(&jpeg).unwrap();
    assert_eq!((geom.mcu_width, geom.mcu_height), (16, 16));
    assert_eq!((geom.width, geom.height), (width as u32, height as u32));

    let requested = Rect {
        x: 20,
        y: 22,
        width: 90,
        height: 70,
    };
    let plan = plan_crop(&geom, requested, ExportMode::Lossless).unwrap();
    assert_eq!(plan.used.x, 16);
    assert_eq!(plan.used.y, 16);
    assert_eq!(plan.pad_left, 4);
    assert_eq!(plan.pad_top, 6);
    assert_eq!(plan.used.right(), requested.right());
    assert_eq!(plan.used.bottom(), requested.bottom());

    let cropped = export(&jpeg, requested, ExportMode::Lossless).unwrap();
    let original = decode_fast(&jpeg);
    let result = decode_fast(&cropped);
    assert_eq!(result.width, plan.used.width);
    assert_eq!(result.height, plan.used.height);
    for y in 0..result.height {
        for x in 0..result.width {
            assert_eq!(
                result.pixel(x, y),
                original.pixel(plan.used.x + x, plan.used.y + y),
                "pixel {x},{y} was re-encoded"
            );
        }
    }

    assert_eq!(
        quant_tables(&jpeg),
        quant_tables(&cropped),
        "quant tables changed"
    );
    assert_eq!(
        huffman_tables(&jpeg),
        huffman_tables(&cropped),
        "huffman tables changed"
    );
    let apps = app_segments(&cropped);
    let blob: Vec<u8> = apps
        .iter()
        .flat_map(|(_, payload)| payload.clone())
        .collect();
    assert!(
        blob.windows(b"PhotoToolsEXIF".len())
            .any(|window| window == b"PhotoToolsEXIF"),
        "EXIF APP1 was dropped"
    );
    assert!(
        blob.windows(b"PhotoToolsICC".len())
            .any(|window| window == b"PhotoToolsICC"),
        "ICC APP2 was dropped"
    );

    // A quality-100 re-encode of the same pixels is a different file: new quant
    // tables, and the decoded samples are not the original coefficients.
    let exact = export(&jpeg, requested, ExportMode::ExactJpeg).unwrap();
    assert_eq!(quant_tables(&jpeg), quant_tables(&exact), "exact jpeg should reuse source quant tables");
    let exact_header = {
        let mut decompressor = turbojpeg::Decompressor::new().unwrap();
        decompressor.read_header(&exact).unwrap().subsamp
    };
    let source_header = {
        let mut decompressor = turbojpeg::Decompressor::new().unwrap();
        decompressor.read_header(&jpeg).unwrap().subsamp
    };
    assert_eq!(exact_header, source_header);
    let exact_image = decode_rgb(&exact).unwrap();
    assert_eq!(
        (exact_image.width, exact_image.height),
        (requested.width, requested.height)
    );
    let mut differs = false;
    for y in 0..requested.height {
        for x in 0..requested.width {
            if exact_image.pixel(x, y) != original.pixel(requested.x + x, requested.y + y) {
                differs = true;
                break;
            }
        }
    }
    assert!(
        differs,
        "quality-100 re-encode unexpectedly matched every source pixel"
    );
}

#[test]
fn exact_png_matches_the_requested_pixels() {
    let width = 96;
    let height = 64;
    let pixels = noise_image(width, height, 7);
    let jpeg = encode(width, height, &pixels, 90, turbojpeg::Subsamp::Sub2x2);
    let requested = Rect {
        x: 10,
        y: 8,
        width: 40,
        height: 30,
    };
    let png_bytes = export(&jpeg, requested, ExportMode::Png).unwrap();
    assert_eq!(&png_bytes[..8], b"\x89PNG\r\n\x1a\n");

    let decoder = png::Decoder::new(std::io::Cursor::new(&png_bytes));
    let mut reader = decoder.read_info().unwrap();
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buffer).unwrap();
    assert_eq!(info.width, requested.width);
    assert_eq!(info.height, requested.height);
    let original = decode_rgb(&jpeg).unwrap();
    for y in 0..requested.height {
        for x in 0..requested.width {
            let i = ((y * requested.width + x) * 3) as usize;
            let png_pixel = [buffer[i], buffer[i + 1], buffer[i + 2]];
            assert_eq!(png_pixel, original.pixel(requested.x + x, requested.y + y));
        }
    }
}

#[test]
fn fixture_progressive_crop_keeps_coefficients() {
    let Some(path) = std::env::var_os("PHOTO_TOOLS_FIXTURE") else {
        eprintln!("skip fixture lossless: PHOTO_TOOLS_FIXTURE is unset");
        return;
    };
    let path = std::path::PathBuf::from(path);
    if !path.is_file() {
        eprintln!("skip fixture lossless: {} is missing", path.display());
        return;
    }
    let jpeg = std::fs::read(&path).unwrap();
    let detection = photo_tools_core::detect_jpeg(&jpeg)
        .unwrap()
        .expect("rectangle");
    let cropped = export(&jpeg, detection.rect, ExportMode::Lossless).unwrap();
    assert_eq!(quant_tables(&jpeg), quant_tables(&cropped));
    // Progressive input is rewritten as baseline, so Huffman tables are re-packed.
    // The coefficients themselves are still the copied blocks.
    assert!(jpeg.windows(2).any(|marker| marker == [0xFF, 0xC2]));
    assert!(cropped.windows(2).any(|marker| marker == [0xFF, 0xC0]));
    let geom = geometry(&jpeg).unwrap();
    let plan = plan_crop(&geom, detection.rect, ExportMode::Lossless).unwrap();
    let original = decode_fast(&jpeg);
    let result = decode_fast(&cropped);
    assert_eq!(result.width, plan.used.width);
    assert_eq!(result.height, plan.used.height);
    for y in 0..result.height {
        for x in 0..result.width {
            assert_eq!(
                result.pixel(x, y),
                original.pixel(plan.used.x + x, plan.used.y + y),
                "fixture pixel {x},{y}"
            );
        }
    }
}

#[test]
fn lossless_pad_is_at_most_one_mcu() {
    let pixels = noise_image(80, 80, 9);
    let jpeg = encode(80, 80, &pixels, 80, turbojpeg::Subsamp::Sub2x2);
    let geom = geometry(&jpeg).unwrap();
    let requested = Rect {
        x: 15,
        y: 31,
        width: 40,
        height: 33,
    };
    let plan = plan_crop(&geom, requested, ExportMode::Lossless).unwrap();
    assert!(plan.pad_left < geom.mcu_width);
    assert!(plan.pad_top < geom.mcu_height);
    assert_eq!(plan.pad_left, 15);
    assert_eq!(plan.pad_top, 15);
    assert_eq!(plan.used.x, 0);
    assert_eq!(plan.used.y, 16);
}
