//! Crop the story fixture and print the detection. Used to produce the
//! lossless JPEG and exact PNG artifacts; not part of the app.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use photo_tools_core::{
    decode_rgb, detect_jpeg, export, export_oriented, geometry, plan_crop, ExportMode, OrientedRect,
};

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let fixture = args.next().or_else(|| env::var("PHOTO_TOOLS_FIXTURE").ok());
    let Some(fixture) = fixture else {
        eprintln!("usage: crop-fixture <jpeg> [output-dir]");
        return ExitCode::from(2);
    };
    let out_dir = PathBuf::from(args.next().unwrap_or_else(|| "/tmp/photo-tools-out".into()));
    let jpeg = match fs::read(&fixture) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("read {fixture}: {error}");
            return ExitCode::from(1);
        }
    };
    let detection = match detect_jpeg(&jpeg) {
        Ok(Some(detection)) => detection,
        Ok(None) => {
            eprintln!("no rectangle found");
            return ExitCode::from(1);
        }
        Err(error) => {
            eprintln!("detect: {error}");
            return ExitCode::from(1);
        }
    };
    let rect = detection.rect;
    println!(
        "detection x={} y={} width={} height={} inclusive_right={} inclusive_bottom={} angle_deg={:.3} oriented=({:.1},{:.1} {:.1}x{:.1}) ratio={} confirmed={} snapped={} weak={:?} error={:.6} confidence={:.3}",
        rect.x,
        rect.y,
        rect.width,
        rect.height,
        rect.right() - 1,
        rect.bottom() - 1,
        detection.angle_deg,
        detection.oriented.cx,
        detection.oriented.cy,
        detection.oriented.width,
        detection.oriented.height,
        detection.ratio.as_ref().map(|ratio| ratio.label()).unwrap_or_else(|| "custom".into()),
        detection.confirmed,
        detection.snapped,
        detection.weak_edge.map(|edge| edge.as_str()),
        detection.ratio_error,
        detection.confidence,
    );

    let geom = match geometry(&jpeg) {
        Ok(geom) => geom,
        Err(error) => {
            eprintln!("geometry: {error}");
            return ExitCode::from(1);
        }
    };
    let plan = match plan_crop(&geom, rect, ExportMode::Lossless) {
        Ok(plan) => plan,
        Err(error) => {
            eprintln!("plan: {error}");
            return ExitCode::from(1);
        }
    };
    println!(
        "lossless mcu={}x{} used x={} y={} {}x{} pad_left={} pad_top={}",
        plan.mcu_width,
        plan.mcu_height,
        plan.used.x,
        plan.used.y,
        plan.used.width,
        plan.used.height,
        plan.pad_left,
        plan.pad_top
    );

    if let Err(error) = fs::create_dir_all(&out_dir) {
        eprintln!("mkdir: {error}");
        return ExitCode::from(1);
    }
    match export_oriented(&jpeg, detection.oriented, ExportMode::ExactJpeg) {
        Ok(bytes) => {
            let path = out_dir.join("exact.jpg");
            if let Err(error) = fs::write(&path, &bytes) {
                eprintln!("write exact: {error}");
                return ExitCode::from(1);
            }
            println!("wrote {} ({} bytes)", path.display(), bytes.len());
        }
        Err(error) => {
            eprintln!("exact export: {error}");
            return ExitCode::from(1);
        }
    }
    match export(&jpeg, rect, ExportMode::Lossless) {
        Ok(bytes) => {
            let path = out_dir.join("lossless.jpg");
            if let Err(error) = fs::write(&path, &bytes) {
                eprintln!("write lossless: {error}");
                return ExitCode::from(1);
            }
            println!("wrote {} ({} bytes)", path.display(), bytes.len());
        }
        Err(error) => {
            eprintln!("lossless export: {error}");
            return ExitCode::from(1);
        }
    }
    if let Ok(image) = decode_rgb(&jpeg) {
        let path = out_dir.join("detection.png");
        if let Err(error) = write_overlay(&image, detection.oriented, &path) {
            eprintln!("overlay: {error}");
            return ExitCode::from(1);
        }
        println!("wrote {}", path.display());
    }
    match export_oriented(&jpeg, detection.oriented, ExportMode::Png) {
        Ok(bytes) => {
            let path = out_dir.join("exact.png");
            if let Err(error) = fs::write(&path, &bytes) {
                eprintln!("write png: {error}");
                return ExitCode::from(1);
            }
            println!("wrote {} ({} bytes)", path.display(), bytes.len());
        }
        Err(error) => {
            eprintln!("png export: {error}");
            return ExitCode::from(1);
        }
    }
    ExitCode::SUCCESS
}

fn write_overlay(image: &photo_tools_core::RgbImage, oriented: OrientedRect, path: &std::path::Path) -> Result<(), String> {
    let mut pixels = image.data.clone();
    let width = image.width as i32;
    let height = image.height as i32;
    let paint = |x: i32, y: i32, pixels: &mut [u8]| {
        if x < 0 || y < 0 || x >= width || y >= height {
            return;
        }
        let index = ((y as u32 * image.width + x as u32) * 3) as usize;
        pixels[index] = 40;
        pixels[index + 1] = 220;
        pixels[index + 2] = 80;
    };
    let corners = oriented.corners();
    for i in 0..4 {
        let (x0, y0) = corners[i];
        let (x1, y1) = corners[(i + 1) % 4];
        let steps = ((x1 - x0).hypot(y1 - y0).ceil() as usize).max(1);
        for s in 0..=steps {
            let t = s as f64 / steps as f64;
            let x = (x0 + (x1 - x0) * t).round() as i32;
            let y = (y0 + (y1 - y0) * t).round() as i32;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    paint(x + dx, y + dy, &mut pixels);
                }
            }
        }
    }
    let file = std::fs::File::create(path).map_err(|error| error.to_string())?;
    let mut encoder = png::Encoder::new(file, image.width, image.height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .map_err(|error| error.to_string())?
        .write_image_data(&pixels)
        .map_err(|error| error.to_string())
}
