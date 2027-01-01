use photo_tools_core::{border_is_clean, detect_jpeg, detect_rgb, AspectRatio, Edge, RgbImage};

fn assert_near(label: &str, got: u32, expect: u32) {
    let delta = got as i32 - expect as i32;
    assert!(
        delta.abs() <= 2,
        "{label}: got {got}, expected {expect} (delta {delta})"
    );
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 33) as u32
    }
}

fn box_blur(pixels: &mut [f32], width: usize, height: usize, radius: usize, passes: usize) {
    let mut tmp = vec![0.0f32; pixels.len()];
    for _ in 0..passes {
        for y in 0..height {
            let mut acc = 0.0f32;
            let mut count = 0usize;
            for x in 0..=radius.min(width - 1) {
                acc += pixels[y * width + x];
                count += 1;
            }
            for x in 0..width {
                tmp[y * width + x] = acc / count as f32;
                let add = x + radius + 1;
                let remove = x as isize - radius as isize;
                if add < width {
                    acc += pixels[y * width + add];
                    count += 1;
                }
                if remove >= 0 {
                    acc -= pixels[y * width + remove as usize];
                    count -= 1;
                }
            }
        }
        for x in 0..width {
            let mut acc = 0.0f32;
            let mut count = 0usize;
            for y in 0..=radius.min(height - 1) {
                acc += tmp[y * width + x];
                count += 1;
            }
            for y in 0..height {
                pixels[y * width + x] = acc / count as f32;
                let add = y + radius + 1;
                let remove = y as isize - radius as isize;
                if add < height {
                    acc += tmp[add * width + x];
                    count += 1;
                }
                if remove >= 0 {
                    acc -= tmp[remove as usize * width + x];
                    count -= 1;
                }
            }
        }
    }
}

struct Story {
    canvas_w: usize,
    canvas_h: usize,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    seed: u64,
    /// Blend this many rows at the top of the photo into the backdrop.
    feather_top: usize,
    /// Replace this many top rows of the photo with a smooth sky before pasting.
    sky_rows: usize,
    /// Paint a hard internal cross so content edges cannot steal the border.
    internal_bar: bool,
}

fn story(spec: Story) -> RgbImage {
    let Story {
        canvas_w,
        canvas_h,
        x,
        y,
        width,
        height,
        seed,
        feather_top,
        sky_rows,
        internal_bar,
    } = spec;
    let mut rng = Rng(seed);
    let mut sharp = vec![0.0f32; width * height];
    for row in 0..height {
        for col in 0..width {
            let noise = (rng.next() % 256) as f32;
            let checker = if (col / 5 + row / 4) % 2 == 0 {
                150.0
            } else {
                0.0
            };
            sharp[row * width + col] = (noise * 0.7 + checker).clamp(0.0, 255.0);
        }
    }
    for row in 0..sky_rows.min(height) {
        let value = 180.0 - 50.0 * (row as f32 / sky_rows.max(1) as f32);
        for col in 0..width {
            sharp[row * width + col] = value;
        }
    }
    if internal_bar {
        let bar_x = width / 2;
        for row in 20..height.saturating_sub(20) {
            for col in bar_x..bar_x.saturating_add(5).min(width) {
                sharp[row * width + col] = 255.0;
            }
        }
        let bar_y = height / 2;
        for row in bar_y..bar_y.saturating_add(5).min(height) {
            for col in 8..width.saturating_sub(8) {
                sharp[row * width + col] = 0.0;
            }
        }
    }

    let mut back = vec![0.0f32; canvas_w * canvas_h];
    for cy in 0..canvas_h {
        let sy = cy * height / canvas_h;
        for cx in 0..canvas_w {
            let sx = cx * width / canvas_w;
            back[cy * canvas_w + cx] = sharp[sy * width + sx];
        }
    }
    box_blur(&mut back, canvas_w, canvas_h, 9, 3);

    let mut canvas = back.clone();
    for row in 0..height {
        for col in 0..width {
            canvas[(y + row) * canvas_w + (x + col)] = sharp[row * width + col];
        }
    }
    for i in 0..feather_top.min(height) {
        let alpha = (i + 1) as f32 / (feather_top as f32 + 1.0);
        for col in 0..width {
            let dst = (y + i) * canvas_w + (x + col);
            let src = sharp[i * width + col];
            canvas[dst] = (1.0 - alpha) * back[dst] + alpha * src;
        }
    }

    let mut data = Vec::with_capacity(canvas.len() * 3);
    for value in canvas {
        let byte = value.round().clamp(0.0, 255.0) as u8;
        data.extend_from_slice(&[byte, byte, byte]);
    }
    RgbImage {
        width: canvas_w as u32,
        height: canvas_h as u32,
        data,
    }
}

fn planted(label: &str, spec: Story, ratio: Option<&str>) {
    let x = spec.x as u32;
    let y = spec.y as u32;
    let width = spec.width as u32;
    let height = spec.height as u32;
    let image = story(spec);
    let detection = detect_rgb(&image).unwrap_or_else(|| panic!("{label}: no rectangle"));
    let rect = detection.rect;
    assert_near(&format!("{label} x"), rect.x, x);
    assert_near(&format!("{label} y"), rect.y, y);
    assert_near(&format!("{label} right"), rect.right() - 1, x + width - 1);
    assert_near(
        &format!("{label} bottom"),
        rect.bottom() - 1,
        y + height - 1,
    );
    match ratio {
        Some(expected) => {
            let found = detection
                .ratio
                .unwrap_or_else(|| panic!("{label}: ratio missing, aspect {}", detection.aspect));
            assert_eq!(found.label(), expected, "{label}");
            assert!(detection.confirmed, "{label} should confirm {expected}");
        }
        None => {
            assert!(
                !detection.snapped,
                "{label} snapped to {:?}",
                detection.ratio
            );
            assert!(
                !detection.confirmed,
                "{label} confirmed {:?}",
                detection.ratio
            );
        }
    }
}

#[test]
fn synthetic_standard_ratios_and_positions() {
    let cases = [
        ("3:4", 900, 1400, 160, 240, 540, 720, "3:4"),
        ("4:3", 1100, 800, 80, 90, 800, 600, "4:3"),
        ("9:16", 760, 1400, 90, 140, 540, 960, "9:16"),
        ("16:9", 1200, 860, 70, 150, 960, 540, "16:9"),
        ("1:1", 1000, 1200, 180, 220, 600, 600, "1:1"),
        ("4:5", 980, 1300, 50, 300, 640, 800, "4:5"),
        ("5:4", 1100, 860, 70, 100, 800, 640, "5:4"),
        ("2:3", 860, 1300, 120, 180, 480, 720, "2:3"),
        ("3:2", 1100, 860, 60, 120, 780, 520, "3:2"),
    ];
    for (label, cw, ch, x, y, rw, rh, ratio) in cases {
        planted(
            label,
            Story {
                canvas_w: cw,
                canvas_h: ch,
                x,
                y,
                width: rw,
                height: rh,
                seed: 11,
                feather_top: 0,
                sky_rows: 0,
                internal_bar: false,
            },
            Some(ratio),
        );
    }
}

#[test]
fn synthetic_off_center_and_second_seed() {
    planted(
        "off-center 3:4",
        Story {
            canvas_w: 800,
            canvas_h: 1200,
            x: 36,
            y: 80,
            width: 450,
            height: 600,
            seed: 29,
            feather_top: 0,
            sky_rows: 0,
            internal_bar: false,
        },
        Some("3:4"),
    );
}

#[test]
fn internal_edges_do_not_steal_the_border() {
    planted(
        "internal bar",
        Story {
            canvas_w: 820,
            canvas_h: 1100,
            x: 90,
            y: 120,
            width: 420,
            height: 560,
            seed: 5,
            feather_top: 0,
            sky_rows: 0,
            internal_bar: true,
        },
        Some("3:4"),
    );
}

#[test]
fn odd_ratio_is_not_snapped() {
    planted(
        "odd",
        Story {
            canvas_w: 1000,
            canvas_h: 1100,
            x: 80,
            y: 120,
            width: 700,
            height: 500,
            seed: 8,
            feather_top: 0,
            sky_rows: 0,
            internal_bar: false,
        },
        None,
    );
}

#[test]
fn weak_top_from_a_blurry_sky_uses_the_ratio() {
    let spec = Story {
        canvas_w: 900,
        canvas_h: 1500,
        x: 140,
        y: 260,
        width: 540,
        height: 720,
        seed: 17,
        feather_top: 0,
        sky_rows: 180,
        internal_bar: false,
    };
    let image = story(spec);
    let detection = detect_rgb(&image).expect("sky story");
    assert_near("sky x", detection.rect.x, 140);
    assert_near("sky y", detection.rect.y, 260);
    assert_near("sky right", detection.rect.right() - 1, 140 + 540 - 1);
    assert_near("sky bottom", detection.rect.bottom() - 1, 260 + 720 - 1);
    assert_eq!(
        detection.ratio.map(|ratio| ratio.label()),
        Some("3:4".to_string())
    );
    assert!(detection.confirmed);
}

#[test]
fn feathered_top_snaps_to_three_by_four() {
    let spec = Story {
        canvas_w: 900,
        canvas_h: 1500,
        x: 150,
        y: 280,
        width: 540,
        height: 720,
        seed: 19,
        feather_top: 26,
        sky_rows: 0,
        internal_bar: false,
    };
    let image = story(spec);
    let detection = detect_rgb(&image).expect("feathered story");
    assert_eq!(detection.weak_edge, Some(Edge::Top), "{detection:?}");
    assert!(detection.snapped, "{detection:?}");
    assert_eq!(
        detection.ratio.map(AspectRatio::label),
        Some("3:4".to_string())
    );
    assert_near("feather x", detection.rect.x, 150);
    assert_near("feather y", detection.rect.y, 280);
    assert_near("feather right", detection.rect.right() - 1, 150 + 540 - 1);
    assert_near("feather bottom", detection.rect.bottom() - 1, 280 + 720 - 1);
}

#[test]
fn plain_photo_without_a_frame_is_rejected() {
    let mut rng = Rng(3);
    let width = 320u32;
    let height = 240u32;
    let mut data = Vec::with_capacity((width * height * 3) as usize);
    for _ in 0..width * height {
        let v = (rng.next() % 256) as u8;
        data.extend_from_slice(&[v, v, v]);
    }
    let image = RgbImage {
        width,
        height,
        data,
    };
    assert!(detect_rgb(&image).is_none());
}

#[test]
fn fixture_story_sample() {
    let Some(path) = std::env::var_os("PHOTO_TOOLS_FIXTURE") else {
        eprintln!("skip fixture: PHOTO_TOOLS_FIXTURE is unset");
        return;
    };
    let path = std::path::PathBuf::from(path);
    if !path.is_file() {
        eprintln!("skip fixture: {} is missing", path.display());
        return;
    }
    let jpeg = std::fs::read(&path).unwrap();
    let detection = photo_tools_core::detect_jpeg(&jpeg)
        .unwrap()
        .unwrap_or_else(|| panic!("fixture: no rectangle"));
    let rect = detection.rect;
    assert_near("fixture x", rect.x, 228);
    assert_near("fixture y", rect.y, 782);
    assert_near("fixture right", rect.right() - 1, 989);
    assert_near("fixture bottom", rect.bottom() - 1, 1796);
    assert_eq!(
        detection.ratio.map(AspectRatio::label),
        Some("3:4".to_string())
    );
    assert!(detection.confirmed, "error {}", detection.ratio_error);
    assert!(!detection.snapped);
    eprintln!(
        "fixture detection: x={} y={} {}x{} right={} bottom={} ratio={} error={:.4} confidence={:.3}",
        rect.x,
        rect.y,
        rect.width,
        rect.height,
        rect.right() - 1,
        rect.bottom() - 1,
        detection.ratio.unwrap().label(),
        detection.ratio_error,
        detection.confidence
    );
    let image = photo_tools_core::decode_rgb(&jpeg).unwrap();
    assert!(border_is_clean(&image, rect), "fixture border still looks like backdrop");
}

/// Label-above story. Bounds were measured on the 1206×2144 file by taking the
/// per-row argmax of |Δluma| inside the photo's vertical span (the sticker
/// around y 715–800, x 560–799 is outside that span). The step is between
/// columns 309 and 310 on every sampled row, so the first photo column is 310.
/// The right step is between 995 and 996, so the last photo column is 995.
/// The top step is between rows 874 and 875; the bottom step is between 1788
/// and 1789 (the white sink is above that line and is part of the photo).
#[test]
fn fixture_label_above() {
    expect_fixture(
        "PHOTO_TOOLS_FIXTURE_LABEL_ABOVE",
        310,
        875,
        995,
        1788,
        "3:4",
    );
}

/// Label-below story. The landscape photo's left step is at x=253 (first photo
/// column; 341 of the rows in the photo band agree). The right step's majority
/// vote is x=1027, the first backdrop column, so the last photo column is 1026.
/// The top step is y=907 and the bottom step is y=1487, so the last photo row
/// is 1486. The sticker around y 1687–1814 is below the photo and is ignored.
#[test]
fn fixture_label_below() {
    expect_fixture(
        "PHOTO_TOOLS_FIXTURE_LABEL_BELOW",
        253,
        907,
        1026,
        1486,
        "4:3",
    );
}

fn expect_fixture(env: &str, x: u32, y: u32, right: u32, bottom: u32, ratio: &str) {
    let Some(path) = std::env::var_os(env) else {
        eprintln!("skip fixture: {env} is unset");
        return;
    };
    let path = std::path::PathBuf::from(path);
    if !path.is_file() {
        eprintln!("skip fixture: {} is missing", path.display());
        return;
    }
    let jpeg = std::fs::read(&path).unwrap();
    let detection = detect_jpeg(&jpeg).unwrap().unwrap_or_else(|| panic!("{env}: no rectangle"));
    let rect = detection.rect;
    assert_near(&format!("{env} x"), rect.x, x);
    assert_near(&format!("{env} y"), rect.y, y);
    assert_near(&format!("{env} right"), rect.right() - 1, right);
    assert_near(&format!("{env} bottom"), rect.bottom() - 1, bottom);
    assert_eq!(detection.ratio.map(AspectRatio::label).as_deref(), Some(ratio), "{detection:?}");
    assert!(detection.confidence >= 0.5, "confidence {}", detection.confidence);
    let image = photo_tools_core::decode_rgb(&jpeg).unwrap();
    assert!(border_is_clean(&image, rect), "{env} border still looks like backdrop");
    eprintln!(
        "{env}: x={} y={} right={} bottom={} confidence={:.3}",
        rect.x,
        rect.y,
        rect.right() - 1,
        rect.bottom() - 1,
        detection.confidence
    );
}

fn rotated_story(
    canvas_w: usize,
    canvas_h: usize,
    cx: f64,
    cy: f64,
    photo_w: usize,
    photo_h: usize,
    angle_deg: f64,
    seed: u64,
    internal_bar: bool,
) -> RgbImage {
    let mut rng = Rng(seed);
    let mut sharp = vec![0.0f32; photo_w * photo_h];
    for row in 0..photo_h {
        for col in 0..photo_w {
            let noise = (rng.next() % 256) as f32;
            let checker = if (col / 5 + row / 4) % 2 == 0 { 150.0 } else { 0.0 };
            sharp[row * photo_w + col] = (noise * 0.7 + checker).clamp(0.0, 255.0);
        }
    }
    if internal_bar {
        let bar_x = photo_w / 2;
        for row in 20..photo_h.saturating_sub(20) {
            for col in bar_x..bar_x.saturating_add(5).min(photo_w) {
                sharp[row * photo_w + col] = 255.0;
            }
        }
        let bar_y = photo_h / 2;
        for row in bar_y..bar_y.saturating_add(5).min(photo_h) {
            for col in 8..photo_w.saturating_sub(8) {
                sharp[row * photo_w + col] = 0.0;
            }
        }
    }
    let mut back = vec![0.0f32; canvas_w * canvas_h];
    for y in 0..canvas_h {
        let sy = y * photo_h / canvas_h;
        for x in 0..canvas_w {
            let sx = x * photo_w / canvas_w;
            back[y * canvas_w + x] = sharp[sy * photo_w + sx];
        }
    }
    box_blur(&mut back, canvas_w, canvas_h, 9, 3);

    let rad = angle_deg.to_radians();
    let (s, c) = rad.sin_cos();
    let hw = photo_w as f64 * 0.5;
    let hh = photo_h as f64 * 0.5;
    let mut data = Vec::with_capacity(canvas_w * canvas_h * 3);
    for y in 0..canvas_h {
        for x in 0..canvas_w {
            let dx = x as f64 - cx;
            let dy = y as f64 - cy;
            let lx = dx * c + dy * s;
            let ly = -dx * s + dy * c;
            let value = if lx.abs() <= hw && ly.abs() <= hh {
                let px = (lx + hw).floor().clamp(0.0, (photo_w - 1) as f64) as usize;
                let py = (ly + hh).floor().clamp(0.0, (photo_h - 1) as f64) as usize;
                sharp[py * photo_w + px]
            } else {
                back[y * canvas_w + x]
            };
            let byte = value.round().clamp(0.0, 255.0) as u8;
            data.extend_from_slice(&[byte, byte, byte]);
        }
    }
    RgbImage {
        width: canvas_w as u32,
        height: canvas_h as u32,
        data,
    }
}

#[test]
fn synthetic_rotated_stories() {
    let cases = [
        ("tilt -3.3 3:4", 576, 1024, 290.0, 510.0, 390, 520, -3.3, 41, false, "3:4"),
        ("tilt +5.5 3:4", 600, 1060, 300.0, 520.0, 390, 520, 5.5, 42, false, "3:4"),
        ("tilt -12.0 3:4", 600, 1060, 305.0, 530.0, 360, 480, -12.0, 43, true, "3:4"),
        ("tilt +22.0 3:4", 640, 1100, 320.0, 540.0, 300, 400, 22.0, 44, false, "3:4"),
        ("tilt -33.0 3:4", 640, 1100, 320.0, 550.0, 270, 360, -33.0, 45, false, "3:4"),
        ("tilt +8.0 4:3", 720, 960, 355.0, 470.0, 480, 360, 8.0, 46, false, "4:3"),
        ("tilt -4.0 off-center", 720, 1180, 340.0, 500.0, 420, 560, -4.0, 47, false, "3:4"),
        ("tilt +1.8 subtle", 600, 1024, 300.0, 512.0, 420, 560, 1.8, 48, false, "3:4"),
    ];
    for (label, cw, ch, cx, cy, pw, ph, angle, seed, bar, ratio) in cases {
        let image = rotated_story(cw, ch, cx, cy, pw, ph, angle, seed, bar);
        let detection = detect_rgb(&image).unwrap_or_else(|| panic!("{label}: no rectangle"));
        let ang_err = (detection.angle_deg - angle).abs();
        assert!(
            ang_err <= 0.35,
            "{label}: angle got {:.3}, expected {:.3} (err {:.3})",
            detection.angle_deg,
            angle,
            ang_err
        );
        assert!(
            (detection.oriented.cx - cx).abs() <= 4.0 && (detection.oriented.cy - cy).abs() <= 4.0,
            "{label}: center got ({:.1}, {:.1}), expected ({cx:.1}, {cy:.1})",
            detection.oriented.cx,
            detection.oriented.cy
        );
        assert!(
            (detection.oriented.width - pw as f64).abs() <= 8.0
                && (detection.oriented.height - ph as f64).abs() <= 8.0,
            "{label}: size got {:.1}x{:.1}, expected {pw}x{ph}",
            detection.oriented.width,
            detection.oriented.height
        );
        assert_eq!(
            detection.ratio.map(AspectRatio::label).as_deref(),
            Some(ratio),
            "{label}: {detection:?}"
        );
        assert!(
            detection.confidence >= 0.7,
            "{label}: low confidence {:.3}",
            detection.confidence
        );
    }
}

#[test]
fn fixture_rotated_story_sample() {
    let Some(path) = std::env::var_os("PHOTO_TOOLS_FIXTURE_ROTATED") else {
        eprintln!("skip fixture: PHOTO_TOOLS_FIXTURE_ROTATED is unset");
        return;
    };
    let path = std::path::PathBuf::from(path);
    if !path.is_file() {
        eprintln!("skip fixture: {} is missing", path.display());
        return;
    }
    let jpeg = std::fs::read(&path).unwrap();
    let detection = detect_jpeg(&jpeg)
        .unwrap()
        .unwrap_or_else(|| panic!("rotated fixture: no rectangle"));
    assert!(
        (detection.angle_deg - (-3.3)).abs() <= 0.25,
        "rotated fixture angle {}",
        detection.angle_deg
    );
    assert_eq!(
        detection.ratio.map(AspectRatio::label).as_deref(),
        Some("3:4"),
        "{detection:?}"
    );
    assert!(detection.confirmed, "{detection:?}");
    assert!(detection.confidence >= 0.8, "confidence {}", detection.confidence);

    let straightened_png =
        photo_tools_core::export_oriented(&jpeg, detection.oriented, photo_tools_core::ExportMode::Png)
            .unwrap();
    assert!(!straightened_png.is_empty());
    let straightened_jpg = photo_tools_core::export_oriented(
        &jpeg,
        detection.oriented,
        photo_tools_core::ExportMode::ExactJpeg,
    )
    .unwrap();
    let decoded = photo_tools_core::decode_rgb(&straightened_jpg).unwrap();
    assert_eq!(decoded.width, detection.oriented.width.round() as u32);
    assert_eq!(decoded.height, detection.oriented.height.round() as u32);
}
