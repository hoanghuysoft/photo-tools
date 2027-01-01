//! Find the sharp photo pasted on a blurred story frame.
//!
//! Coarse search runs on a half-resolution luma image. A photo edge is a long,
//! straight step where the backdrop blur stops, not a short high-contrast
//! sticker. Each surviving edge is then refined at full resolution and pulled
//! in by a pixel when the border sample is still a blend with the backdrop.

use crate::image::RgbImage;
use crate::ratio::{closest_ratio, within_confirmation, AspectRatio};
use crate::{decode_rgb, OrientedRect, Rect};

/// Below this, the app should open the manual crop instead of saving.
pub const LOW_CONFIDENCE: f64 = 0.5;

pub fn is_low_confidence(confidence: f64) -> bool {
    confidence < LOW_CONFIDENCE
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    pub fn as_str(self) -> &'static str {
        match self {
            Edge::Left => "left",
            Edge::Right => "right",
            Edge::Top => "top",
            Edge::Bottom => "bottom",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Detection {
    pub rect: Rect,
    pub oriented: OrientedRect,
    pub angle_deg: f64,
    pub ratio: Option<AspectRatio>,
    pub aspect: f64,
    pub ratio_error: f64,
    pub confirmed: bool,
    pub weak_edge: Option<Edge>,
    pub snapped: bool,
    /// 0–1. High means the four sides are long, straight, and sharper than the surround.
    pub confidence: f64,
}

pub fn detect_jpeg(jpeg: &[u8]) -> Result<Option<Detection>, crate::Error> {
    Ok(detect_rgb(&decode_rgb(jpeg)?))
}

pub fn detect_rgb(image: &RgbImage) -> Option<Detection> {
    let width = image.width as usize;
    let height = image.height as usize;
    if width < 64 || height < 64 {
        return None;
    }
    let luma = to_luma(&image.data);
    let detail = detail_map(&luma, width, height);

    let axis = detect_axis_aligned(&luma, &detail, width, height);
    if let Some(ref found) = axis {
        // High-confidence straight story with clean borders: fast path, no rotation search needed.
        if found.confidence >= 0.78 && border_is_clean_luma(&luma, width, height, found.rect) {
            return axis;
        }
    }

    let oriented = detect_oriented(&luma, &detail, width, height);
    match (axis, oriented) {
        (Some(a), Some(o)) => {
            if !o.oriented.is_rotated() {
                return Some(a);
            }
            let axis_clean = border_is_clean_luma(&luma, width, height, a.rect);
            if !axis_clean && o.confidence >= 0.45 {
                Some(o)
            } else if o.confidence > a.confidence + 0.12 && !a.snapped {
                Some(o)
            } else {
                Some(a)
            }
        }
        (None, Some(o)) => Some(o),
        (Some(a), None) => Some(a),
        (None, None) => None,
    }
}

fn detect_axis_aligned(luma: &[u8], detail: &[u16], width: usize, height: usize) -> Option<Detection> {
    let scale = if width.max(height) > 900 { 2 } else { 1 };
    let (cw, ch, coarse) = downsample(luma, width, height, scale);
    let vertical = line_scores(&coarse, cw, ch, true);
    if std::env::var_os("PHOTO_TOOLS_DEBUG").is_some() {
        let mut ranked = vertical.clone();
        ranked.sort_by(|a, b| line_score(b).total_cmp(&line_score(a)));
        for line in ranked.iter().take(6) {
            eprintln!(
                "  V x={} votes={} span={}-{} contrast={:.2}",
                line.at * scale,
                line.votes,
                line.span_lo * scale,
                line.span_hi * scale,
                line.contrast
            );
        }
    }
    let (left_c, right_c, left_votes, right_votes, y_span_lo, y_span_hi) =
        best_vertical_pair(&vertical, cw, ch)?;
    let horizontal = line_scores_between(&coarse, cw, ch, left_c, right_c);
    let (top_c, bottom_c, top_votes, bottom_votes) =
        best_horizontal_pair(&horizontal, ch, left_c, right_c, y_span_lo, y_span_hi)?;

    let mut left = refine_vertical(luma, width, height, left_c * scale, top_c * scale, bottom_c * scale, scale, true);
    let mut right = refine_vertical(luma, width, height, right_c * scale, top_c * scale, bottom_c * scale, scale, false);
    let mut top = refine_horizontal(luma, width, height, top_c * scale, left, right, scale, true);
    let mut bottom = refine_horizontal(luma, width, height, bottom_c * scale, left, right, scale, false);
    if right <= left + 16 || bottom <= top + 16 {
        return None;
    }

    let strengths = [
        edge_strength(luma, width, left, top, bottom, true, true),
        edge_strength(luma, width, right, top, bottom, true, false),
        edge_strength(luma, width, top, left, right, false, true),
        edge_strength(luma, width, bottom, left, right, false, false),
    ];
    let soft = soft_edges(luma, width, left, top, right, bottom, &strengths);

    let mut rect = Rect {
        x: left as u32,
        y: top as u32,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
    };
    let mut ratio = None;
    let mut ratio_error = 0.0;
    let mut confirmed = false;
    let mut weak_edge = None;
    let mut snapped = false;
    if let Some((nearest, error)) = closest_ratio(rect.width, rect.height) {
        ratio_error = error;
        if error > 0.01 && error <= 0.04 {
            let candidates = if soft.len() == 1 {
                vec![soft[0]]
            } else {
                vec![Edge::Left, Edge::Right, Edge::Top, Edge::Bottom]
            };
            let mut chosen = None;
            for edge in candidates {
                if let Some(placed) = snap_weak_edge(rect, edge, width as u32, height as u32) {
                    let distance = match edge {
                        Edge::Left => (rect.x as i32 - placed.0.x as i32).abs(),
                        Edge::Right => (rect.right() as i32 - placed.0.right() as i32).abs(),
                        Edge::Top => (rect.y as i32 - placed.0.y as i32).abs(),
                        Edge::Bottom => (rect.bottom() as i32 - placed.0.bottom() as i32).abs(),
                    };
                    if chosen.as_ref().map(|(d, _, _)| distance < *d).unwrap_or(true) {
                        chosen = Some((distance, edge, placed));
                    }
                }
            }
            if let Some((_, edge, placed)) = chosen {
                rect = placed.0;
                ratio = Some(placed.1);
                ratio_error = placed.2;
                confirmed = true;
                snapped = true;
                weak_edge = Some(edge);
                left = rect.x as usize;
                top = rect.y as usize;
                right = rect.right() as usize;
                bottom = rect.bottom() as usize;
            }
        } else if within_confirmation(error) {
            ratio = Some(nearest);
            confirmed = true;
        }
    }

    extend_smooth_top(luma, detail, width, height, &mut left, &mut top, &mut right, &mut bottom, &mut snapped, &mut weak_edge);
    inset_blends(luma, width, height, &mut left, &mut top, &mut right, &mut bottom);
    if right <= left + 16 || bottom <= top + 16 {
        return None;
    }
    rect = Rect {
        x: left as u32,
        y: top as u32,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
    };
    if !rect.contains_origin(width as u32, height as u32) {
        return None;
    }
    let contrast = sharpness_ratio(detail, width, height, rect);
    if contrast < 1.02 {
        if std::env::var_os("PHOTO_TOOLS_DEBUG").is_some() {
            eprintln!("reject contrast {contrast:.2} {rect:?}");
        }
        return None;
    }
    // Recompute the ratio label after the inset, which can move an edge by a pixel.
    if let Some((nearest, error)) = closest_ratio(rect.width, rect.height) {
        ratio_error = error;
        if within_confirmation(error) {
            ratio = Some(nearest);
            confirmed = true;
        } else if !snapped {
            ratio = None;
            confirmed = false;
        }
    }
    let confidence = confidence_of(
        left_votes,
        right_votes,
        top_votes,
        bottom_votes,
        (bottom - top) as f64,
        (right - left) as f64,
        ratio_error,
        contrast,
        snapped,
    );
    if std::env::var_os("PHOTO_TOOLS_DEBUG").is_some() {
        eprintln!(
            "detect {rect:?} ratio={ratio:?} conf={confidence:.3} contrast={contrast:.2} soft={soft:?}"
        );
    }
    let oriented = OrientedRect::from_rect(rect);
    Some(Detection {
        rect,
        oriented,
        angle_deg: 0.0,
        ratio,
        aspect: rect.width as f64 / rect.height as f64,
        ratio_error,
        confirmed,
        weak_edge,
        snapped,
        confidence,
    })
}

fn border_is_clean_luma(luma: &[u8], width: usize, height: usize, rect: Rect) -> bool {
    if !rect.contains_origin(width as u32, height as u32) {
        return false;
    }
    let x0 = rect.x as usize;
    let y0 = rect.y as usize;
    let x1 = rect.right() as usize;
    let y1 = rect.bottom() as usize;
    clean_side(luma, width, x0, y0, y1, true, true, x0 > 2)
        && clean_side(luma, width, x1 - 1, y0, y1, true, false, x1 + 1 < width)
        && clean_side(luma, width, y0, x0, x1, false, true, y0 > 2)
        && clean_side(luma, width, y1 - 1, x0, x1, false, false, y1 + 1 < height)
}

/// True when every side of `rect` is closer to the photo interior than to the backdrop.
pub fn border_is_clean(image: &RgbImage, rect: Rect) -> bool {
    let width = image.width as usize;
    let height = image.height as usize;
    if !rect.contains_origin(image.width, image.height) {
        return false;
    }
    let luma = to_luma(&image.data);
    let x0 = rect.x as usize;
    let y0 = rect.y as usize;
    let x1 = rect.right() as usize;
    let y1 = rect.bottom() as usize;
    clean_side(&luma, width, x0, y0, y1, true, true, x0 > 2)
        && clean_side(&luma, width, x1 - 1, y0, y1, true, false, x1 + 1 < width)
        && clean_side(&luma, width, y0, x0, x1, false, true, y0 > 2)
        && clean_side(&luma, width, y1 - 1, x0, x1, false, false, y1 + 1 < height)
}

fn clean_side(
    luma: &[u8],
    width: usize,
    edge: usize,
    start: usize,
    end: usize,
    vertical: bool,
    outward_low: bool,
    has_outside: bool,
) -> bool {
    if !has_outside || end <= start + 4 {
        return true;
    }
    let mut photo = 0u32;
    let mut backdrop = 0u32;
    let step = ((end - start) / 48).max(1);
    let mut cursor = start;
    while cursor < end {
        let (edge_v, inside, outside) = if vertical {
            let inside_x = if outward_low { edge + 3 } else { edge.saturating_sub(3) };
            let outside_x = if outward_low { edge - 2 } else { edge + 2 };
            (
                luma[cursor * width + edge] as i32,
                luma[cursor * width + inside_x.min(width - 1)] as i32,
                luma[cursor * width + outside_x.min(width - 1)] as i32,
            )
        } else {
            let inside_y = if outward_low { edge + 3 } else { edge.saturating_sub(3) };
            let outside_y = if outward_low { edge - 2 } else { edge + 2 };
            (
                luma[edge * width + cursor] as i32,
                luma[inside_y * width + cursor] as i32,
                luma[outside_y * width + cursor] as i32,
            )
        };
        let to_out = (edge_v - outside).abs();
        let to_in = (edge_v - inside).abs();
        if to_out + to_in >= 8 {
            if to_in <= to_out {
                photo += 1;
            } else {
                backdrop += 1;
            }
        }
        cursor += step;
    }
    if std::env::var_os("PHOTO_TOOLS_DEBUG").is_some() && backdrop * 3 > photo.max(1) * 2 {
        eprintln!("dirty edge={edge} vertical={vertical} photo={photo} backdrop={backdrop}");
    }
    backdrop * 3 <= photo.max(1) * 2
}

#[derive(Clone)]
struct Line {
    at: usize,
    votes: u32,
    span_lo: usize,
    span_hi: usize,
    contrast: f32,
}

fn best_vertical_pair(lines: &[Line], width: usize, height: usize) -> Option<(usize, usize, u32, u32, usize, usize)> {
    let min_span = width * 28 / 100;
    let max_span = width * 94 / 100;
    let mut order: Vec<usize> = (0..lines.len()).filter(|i| lines[*i].votes > 0).collect();
    order.sort_by(|a, b| line_score(&lines[*b]).total_cmp(&line_score(&lines[*a])));
    order.truncate(10);
    let mut best: Option<(f32, usize, usize)> = None;
    for i in 0..order.len() {
        for j in i + 1..order.len() {
            let (l, r) = if lines[order[i]].at < lines[order[j]].at {
                (order[i], order[j])
            } else {
                (order[j], order[i])
            };
            let span = lines[r].at - lines[l].at;
            if span < min_span || span > max_span {
                continue;
            }
            // The two vertical seams should cover a similar band of rows.
            let overlap = overlap(lines[l].span_lo, lines[l].span_hi, lines[r].span_lo, lines[r].span_hi);
            let shorter = (lines[l].span_hi - lines[l].span_lo).min(lines[r].span_hi - lines[r].span_lo).max(1);
            if overlap * 100 < shorter * 40 {
                continue;
            }
            if lines[l].span_hi - lines[l].span_lo < height * 12 / 100 {
                continue;
            }
            let score = line_score(&lines[l]) + line_score(&lines[r]);
            if best.map(|(s, _, _)| score > s).unwrap_or(true) {
                best = Some((score, l, r));
            }
        }
    }
    let (_, l, r) = best?;
    let y_lo = lines[l].span_lo.min(lines[r].span_lo);
    let y_hi = lines[l].span_hi.max(lines[r].span_hi);
    Some((lines[l].at, lines[r].at, lines[l].votes, lines[r].votes, y_lo, y_hi))
}

fn best_horizontal_pair(
    lines: &[Line],
    height: usize,
    left: usize,
    right: usize,
    y_span_lo: usize,
    y_span_hi: usize,
) -> Option<(usize, usize, u32, u32)> {
    let min_span = height * 12 / 100;
    let max_span = height * 92 / 100;
    let width_span = (right - left).max(1);
    let usable: Vec<&Line> = lines
        .iter()
        .filter(|line| {
            let cover = overlap(line.span_lo, line.span_hi, left, right);
            cover * 100 >= width_span * 50 && line.votes > 8
        })
        .collect();
    let fallback: Vec<&Line> = lines.iter().collect();
    let pool: &[&Line] = if usable.len() >= 2 { &usable } else { &fallback };
    // Prefer the seam nearest the vertical edges' own extent, so a sticker or a
    // horizon inside the photo does not replace the outer border.
    let window = (height / 6).max(6);
    let near = |line: &Line, anchor: usize| (line.at as i32 - anchor as i32).unsigned_abs() <= window as u32;
    let top_best = pool.iter().copied().filter(|line| near(line, y_span_lo)).map(line_score).fold(0.0f32, f32::max);
    let bot_best = pool.iter().copied().filter(|line| near(line, y_span_hi)).map(line_score).fold(0.0f32, f32::max);
    let mut top: Option<&Line> = None;
    let mut bottom: Option<&Line> = None;
    for line in pool.iter().copied() {
        // Outermost seam that is still a real edge, so a brighter line inside
        // the photo (a sink, a horizon) does not replace the border.
        if near(line, y_span_lo) && line_score(line) >= top_best * 0.45 {
            if top.map(|cur| line.at < cur.at).unwrap_or(true) {
                top = Some(line);
            }
        }
        if near(line, y_span_hi) && line_score(line) >= bot_best * 0.45 {
            if bottom.map(|cur| line.at > cur.at).unwrap_or(true) {
                bottom = Some(line);
            }
        }
    }
    if let (Some(top), Some(bottom)) = (top, bottom) {
        if bottom.at > top.at + min_span && bottom.at - top.at < max_span {
            return Some((top.at, bottom.at, top.votes, bottom.votes));
        }
    }
    let mut best: Option<(f32, usize, usize, u32, u32)> = None;
    for i in 0..pool.len() {
        for j in i + 1..pool.len() {
            let (t, b) = if pool[i].at < pool[j].at { (pool[i], pool[j]) } else { (pool[j], pool[i]) };
            let span = b.at - t.at;
            if span < min_span || span > max_span {
                continue;
            }
            let score = line_score(t) + line_score(b);
            if best.map(|(s, _, _, _, _)| score > s).unwrap_or(true) {
                best = Some((score, t.at, b.at, t.votes, b.votes));
            }
        }
    }
    let (_, t, b, tv, bv) = best?;
    Some((t, b, tv, bv))
}

fn line_score(line: &Line) -> f32 {
    line.votes as f32 * (1.0 + line.contrast.max(0.0))
}

fn overlap(a0: usize, a1: usize, b0: usize, b1: usize) -> usize {
    a1.min(b1).saturating_sub(a0.max(b0))
}

fn line_scores(luma: &[u8], width: usize, height: usize, vertical: bool) -> Vec<Line> {
    if vertical {
        (1..width - 1)
            .filter_map(|x| score_vertical(luma, width, height, x))
            .collect()
    } else {
        (1..height - 1)
            .filter_map(|y| score_horizontal(luma, width, height, y, 0, width))
            .collect()
    }
}

fn line_scores_between(luma: &[u8], width: usize, height: usize, left: usize, right: usize) -> Vec<Line> {
    let x0 = left.min(right).saturating_add(1);
    let x1 = right.max(left);
    (1..height - 1)
        .filter_map(|y| score_horizontal(luma, width, height, y, x0, x1))
        .collect()
}

fn score_vertical(luma: &[u8], width: usize, height: usize, x: usize) -> Option<Line> {
    let mut votes = 0u32;
    let mut ys = Vec::new();
    for y in 1..height - 1 {
        let here = step_x(luma, width, x, y);
        if here < 4 {
            continue;
        }
        if here >= step_x(luma, width, x - 1, y) && here >= step_x(luma, width, (x + 1).min(width - 1), y) {
            votes += 1;
            ys.push(y);
        }
    }
    finish_line(x, votes, &ys, (height / 20).max(12) as u32, true, luma, width, height)
}

fn score_horizontal(luma: &[u8], width: usize, height: usize, y: usize, x0: usize, x1: usize) -> Option<Line> {
    if x1 <= x0 + 4 || y == 0 || y + 1 >= height {
        return None;
    }
    let mut votes = 0u32;
    let mut xs = Vec::new();
    for x in x0..x1 {
        let here = step_y(luma, width, x, y);
        if here < 4 {
            continue;
        }
        let above = if y > 0 { step_y(luma, width, x, y - 1) } else { 0 };
        let below = if y + 1 < height { step_y(luma, width, x, y + 1) } else { 0 };
        if here >= above && here >= below {
            votes += 1;
            xs.push(x);
        }
    }
    let min_votes = ((x1 - x0) / 8).max(12) as u32;
    finish_line(y, votes, &xs, min_votes, false, luma, width, height)
}

fn finish_line(
    at: usize,
    votes: u32,
    samples: &[usize],
    min_votes: u32,
    vertical: bool,
    luma: &[u8],
    width: usize,
    height: usize,
) -> Option<Line> {
    if votes < min_votes || samples.len() < 8 {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let lo = sorted[sorted.len() / 10];
    let hi = sorted[sorted.len() * 9 / 10];
    let span = hi.saturating_sub(lo);
    let min_span = if vertical { height * 12 / 100 } else { width * 22 / 100 };
    if span < min_span {
        return None;
    }
    // Stickers are short. A real photo edge's votes stretch along most of the photo.
    if votes * 5 < span as u32 {
        return None;
    }
    let (outside, inside) = if vertical {
        let left = mean_detail_cols(luma, width, at.saturating_sub(5), at, lo, hi);
        let right = mean_detail_cols(luma, width, at, (at + 5).min(width), lo, hi);
        if right > left { (left, right) } else { (right, left) }
    } else {
        let above = mean_detail_rows(luma, width, height, at.saturating_sub(5), at, lo, hi);
        let below = mean_detail_rows(luma, width, height, at, (at + 5).min(height), lo, hi);
        if below > above { (above, below) } else { (below, above) }
    };
    // A checkerboard edge inside the photo is textured on both sides. A real
    // border has blur on at least one side, even when the photo itself is smooth.
    if outside > 3.0 && inside > 3.0 && inside < outside * 1.35 {
        return None;
    }
    let contrast = (inside - outside).abs().max(0.15);
    Some(Line {
        at,
        votes,
        span_lo: lo,
        span_hi: hi,
        contrast,
    })
}

fn mean_detail_cols(luma: &[u8], width: usize, x0: usize, x1: usize, y0: usize, y1: usize) -> f32 {
    if x1 <= x0 || y1 <= y0 {
        return 0.0;
    }
    let mut sum = 0u64;
    let mut n = 0u64;
    for y in y0..y1 {
        for x in x0..x1.saturating_sub(1) {
            sum += step_x(luma, width, x + 1, y) as u64;
            n += 1;
        }
    }
    if n == 0 { 0.0 } else { sum as f32 / n as f32 }
}

fn mean_detail_rows(luma: &[u8], width: usize, height: usize, y0: usize, y1: usize, x0: usize, x1: usize) -> f32 {
    if y1 <= y0 || x1 <= x0 {
        return 0.0;
    }
    let mut sum = 0u64;
    let mut n = 0u64;
    for y in y0..y1.saturating_sub(1).min(height.saturating_sub(1)) {
        for x in x0..x1 {
            sum += step_y(luma, width, x, y + 1) as u64;
            n += 1;
        }
    }
    if n == 0 { 0.0 } else { sum as f32 / n as f32 }
}

fn step_x(luma: &[u8], width: usize, x: usize, y: usize) -> u16 {
    if x == 0 || x >= width {
        return 0;
    }
    luma[y * width + x].abs_diff(luma[y * width + x - 1]) as u16
}

fn step_y(luma: &[u8], width: usize, x: usize, y: usize) -> u16 {
    if y == 0 {
        return 0;
    }
    luma[y * width + x].abs_diff(luma[(y - 1) * width + x]) as u16
}

fn refine_vertical(
    luma: &[u8],
    width: usize,
    height: usize,
    rough: usize,
    top: usize,
    bottom: usize,
    scale: usize,
    is_left: bool,
) -> usize {
    let y0 = top.min(bottom).min(height.saturating_sub(1));
    let y1 = bottom.max(top).min(height);
    let lo = rough.saturating_sub(scale * 3 + 4).max(1);
    let hi = (rough + scale * 3 + 4).min(width - 1);
    let mut best_x = rough.clamp(lo, hi);
    let mut best = 0u32;
    for x in lo..=hi {
        let mut score = 0u32;
        for y in y0..y1 {
            let here = step_x(luma, width, x, y) as u32;
            if here < 6 {
                continue;
            }
            let outside = if is_left {
                step_x(luma, width, x.saturating_sub(2), y) as u32
            } else {
                step_x(luma, width, (x + 2).min(width - 1), y) as u32
            };
            let inside = if is_left {
                step_x(luma, width, (x + 2).min(width - 1), y) as u32
            } else {
                step_x(luma, width, x.saturating_sub(2), y) as u32
            };
            if inside > outside.saturating_mul(2).saturating_add(3) {
                score += here;
            }
        }
        if score > best {
            best = score;
            best_x = x;
        }
    }
    // `best_x` is the pixel on the right of the step.
    if is_left {
        best_x
    } else {
        best_x.saturating_sub(1)
    }
}

fn refine_horizontal(
    luma: &[u8],
    width: usize,
    height: usize,
    rough: usize,
    left: usize,
    right: usize,
    scale: usize,
    is_top: bool,
) -> usize {
    let x0 = left.min(right);
    let x1 = right.max(left).min(width);
    let lo = rough.saturating_sub(scale * 3 + 4).max(1);
    let hi = (rough + scale * 3 + 4).min(height - 1);
    let mut best_y = rough.clamp(lo, hi);
    let mut best = 0u32;
    for y in lo..=hi {
        let mut score = 0u32;
        for x in x0..x1 {
            let here = step_y(luma, width, x, y) as u32;
            if here < 6 {
                continue;
            }
            let outside = if is_top {
                step_y(luma, width, x, y.saturating_sub(2)) as u32
            } else {
                step_y(luma, width, x, (y + 2).min(height - 1)) as u32
            };
            let inside = if is_top {
                step_y(luma, width, x, (y + 2).min(height - 1)) as u32
            } else {
                step_y(luma, width, x, y.saturating_sub(2)) as u32
            };
            if inside > outside.saturating_mul(2).saturating_add(3) {
                score += here;
            }
        }
        if score > best {
            best = score;
            best_y = y;
        }
    }
    if is_top {
        best_y
    } else {
        best_y.saturating_sub(1)
    }
}

fn edge_strength(
    luma: &[u8],
    width: usize,
    edge: usize,
    start: usize,
    end: usize,
    vertical: bool,
    _outward_low: bool,
) -> u32 {
    let mut strong = 0u32;
    let step = ((end.saturating_sub(start)) / 80).max(1);
    let mut cursor = start;
    while cursor < end {
        let value = if vertical {
            step_x(luma, width, edge, cursor.min(luma.len() / width - 1))
        } else if edge < luma.len() / width {
            step_y(luma, width, cursor.min(width - 1), edge)
        } else {
            0
        };
        if value >= 8 {
            strong += 1;
        }
        cursor += step;
    }
    strong
}

fn soft_edges(
    luma: &[u8],
    width: usize,
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
    strengths: &[u32; 4],
) -> Vec<Edge> {
    let edges = [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom];
    let mut indexed: Vec<(usize, u32)> = strengths.iter().copied().enumerate().collect();
    indexed.sort_by_key(|(_, strength)| *strength);
    let mut soft = Vec::new();
    if indexed[0].1 * 10 < indexed[1].1.max(1) * 7 {
        soft.push(edges[indexed[0].0]);
    }
    let spreads = [
        outward_support(luma, width, left, top, bottom, true, true),
        outward_support(luma, width, right, top, bottom, true, false),
        outward_support(luma, width, top, left, right, false, true),
        outward_support(luma, width, bottom, left, right, false, false),
    ];
    for (index, spread) in spreads.iter().enumerate() {
        if *spread >= 10 && !soft.contains(&edges[index]) {
            soft.push(edges[index]);
        }
    }
    soft
}

fn outward_support(
    luma: &[u8],
    width: usize,
    edge: usize,
    start: usize,
    end: usize,
    vertical: bool,
    outward_low: bool,
) -> usize {
    // How far the step stays large on the backdrop side of a feathered edge.
    let mut support = 0usize;
    let gate = edge_strength(luma, width, edge, start, end, vertical, outward_low).max(1);
    let _ = gate;
    for delta in 1..24 {
        let at = if outward_low {
            edge.saturating_sub(delta)
        } else {
            edge + delta
        };
        if at == 0 || at >= if vertical { width } else { luma.len() / width } {
            break;
        }
        let strength = edge_strength(luma, width, at, start, end, vertical, outward_low);
        let center = edge_strength(luma, width, edge, start, end, vertical, outward_low).max(1);
        if strength * 100 > center * 35 {
            support = delta;
        } else {
            break;
        }
    }
    support
}

fn row_detail(detail: &[u16], width: usize, y: usize, x0: usize, x1: usize) -> f64 {
    if x1 <= x0 || y * width >= detail.len() {
        return 0.0;
    }
    let mut sum = 0u64;
    for x in x0..x1.min(width) {
        sum += detail[y * width + x] as u64;
    }
    sum as f64 / (x1 - x0) as f64
}

fn extend_smooth_top(
    luma: &[u8],
    detail: &[u16],
    width: usize,
    _height: usize,
    left: &mut usize,
    top: &mut usize,
    right: &mut usize,
    bottom: &mut usize,
    snapped: &mut bool,
    weak: &mut Option<Edge>,
) {
    let interior = row_detail(detail, width, (*top + *bottom) / 2, *left, *right).max(1.0);
    let width_px = (*right - *left) as u32;
    let mut best: Option<(u64, usize)> = None;
    for ratio in crate::ratio::RATIOS {
        let new_height = (width_px as f64 / ratio.value()).round() as i32;
        let new_top = *bottom as i32 - new_height;
        if new_top < 2 || (new_top as usize) + 8 >= *top {
            continue;
        }
        let new_top = new_top as usize;
        let mut smooth = 0u32;
        let mut total = 0u32;
        for y in new_top..*top {
            total += 1;
            if row_detail(detail, width, y, *left, *right) < interior * 0.55 {
                smooth += 1;
            }
        }
        if total == 0 || smooth * 100 < total * 65 {
            continue;
        }
        let mut step = 0u64;
        for x in *left..*right {
            step += step_y(luma, width, x, new_top) as u64;
        }
        let per_pixel = step / (*right - *left).max(1) as u64;
        if per_pixel < 4 {
            continue;
        }
        if best.map(|(s, _)| step > s).unwrap_or(true) {
            best = Some((step, new_top));
        }
    }
    if let Some((_, new_top)) = best {
        *top = new_top;
        *snapped = true;
        *weak = Some(Edge::Top);
    }
}

fn inset_blends(luma: &[u8], width: usize, height: usize, left: &mut usize, top: &mut usize, right: &mut usize, bottom: &mut usize) {
    for _ in 0..2 {
        if blend_column(luma, width, *left, *top, *bottom, true) && *right > *left + 20 {
            *left += 1;
        } else {
            break;
        }
    }
    for _ in 0..2 {
        if blend_column(luma, width, *right, *top, *bottom, false) && *right > *left + 20 {
            *right -= 1;
        } else {
            break;
        }
    }
    for _ in 0..2 {
        if blend_row(luma, width, height, *top, *left, *right, true) && *bottom > *top + 20 {
            *top += 1;
        } else {
            break;
        }
    }
    for _ in 0..1 {
        if blend_row(luma, width, height, *bottom, *left, *right, false) && *bottom > *top + 20 {
            *bottom -= 1;
        } else {
            break;
        }
    }
}

fn blend_column(luma: &[u8], width: usize, x: usize, y0: usize, y1: usize, outward_low: bool) -> bool {
    let mut closer_out = 0u32;
    let mut counted = 0u32;
    let step = ((y1.saturating_sub(y0)) / 40).max(1);
    let mut y = y0;
    while y < y1 {
        let inside_x = if outward_low { (x + 4).min(width - 1) } else { x.saturating_sub(4) };
        let outside_x = if outward_low { x.saturating_sub(2) } else { (x + 2).min(width - 1) };
        if outside_x == x || inside_x == x {
            y += step;
            continue;
        }
        let edge = luma[y * width + x] as i32;
        let inside = luma[y * width + inside_x] as i32;
        let outside = luma[y * width + outside_x] as i32;
        let span = (inside - outside).abs();
        if span >= 6 {
            counted += 1;
            if (edge - outside).abs() + 3 < (edge - inside).abs() {
                closer_out += 1;
            }
        }
        y += step;
    }
    counted >= 8 && closer_out * 2 > counted
}

fn blend_row(luma: &[u8], width: usize, height: usize, y: usize, x0: usize, x1: usize, outward_low: bool) -> bool {
    if y == 0 || y + 1 >= height {
        return false;
    }
    let mut closer_out = 0u32;
    let mut counted = 0u32;
    let step = ((x1.saturating_sub(x0)) / 40).max(1);
    let mut x = x0;
    while x < x1.min(width) {
        let inside_y = if outward_low { (y + 4).min(height - 1) } else { y.saturating_sub(4) };
        let outside_y = if outward_low { y.saturating_sub(2) } else { (y + 2).min(height - 1) };
        if outside_y == y || inside_y == y {
            x += step;
            continue;
        }
        let edge = luma[y * width + x] as i32;
        let inside = luma[inside_y * width + x] as i32;
        let outside = luma[outside_y * width + x] as i32;
        let span = (inside - outside).abs();
        if span >= 6 {
            counted += 1;
            if (edge - outside).abs() + 3 < (edge - inside).abs() {
                closer_out += 1;
            }
        }
        x += step;
    }
    counted >= 8 && closer_out * 2 > counted
}

fn sharpness_ratio(detail: &[u16], width: usize, height: usize, rect: Rect) -> f64 {
    let x0 = rect.x as usize;
    let y0 = rect.y as usize;
    let x1 = rect.right() as usize;
    let y1 = rect.bottom() as usize;
    let mut inside = 0u64;
    let mut inside_n = 0u64;
    let step_y = ((y1 - y0) / 60).max(1);
    let step_x = ((x1 - x0) / 60).max(1);
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            inside += detail[y * width + x] as u64;
            inside_n += 1;
            x += step_x;
        }
        y += step_y;
    }
    // Sample the backdrop a few pixels away from the seam. The seam itself is a
    // strong gradient and would make the surround look sharper than the photo.
    let gap = 6usize;
    let pad = 10usize;
    let mut outside = 0u64;
    let mut outside_n = 0u64;
    let ry0 = y0.saturating_sub(gap + pad);
    let rx0 = x0.saturating_sub(gap + pad);
    let ry1 = (y1 + gap + pad).min(height);
    let rx1 = (x1 + gap + pad).min(width);
    y = ry0;
    while y < ry1 {
        let mut x = rx0;
        while x < rx1 {
            let near = y + gap >= y0 && y < y1 + gap && x + gap >= x0 && x < x1 + gap;
            if !near {
                outside += detail[y * width + x] as u64;
                outside_n += 1;
            }
            x += step_x;
        }
        y += step_y;
    }
    if inside_n == 0 || outside_n == 0 {
        return 1.0;
    }
    (inside as f64 / inside_n as f64) / (outside as f64 / outside_n as f64)
}

fn confidence_of(
    left_votes: u32,
    right_votes: u32,
    top_votes: u32,
    bottom_votes: u32,
    side_v: f64,
    side_h: f64,
    ratio_error: f64,
    contrast: f64,
    snapped: bool,
) -> f64 {
    let vertical = ((left_votes + right_votes) as f64 / (2.0 * side_v.max(1.0))).min(1.0);
    let horizontal = ((top_votes + bottom_votes) as f64 / (2.0 * side_h.max(1.0))).min(1.0);
    let ratio_q = if ratio_error <= 0.01 {
        1.0
    } else {
        (1.0 - ratio_error * 6.0).max(0.0)
    };
    let contrast_q = ((contrast - 1.0) / 2.0).clamp(0.0, 1.0);
    let mut score = 0.45 * (vertical + horizontal) / 2.0 + 0.3 * ratio_q + 0.25 * contrast_q;
    if snapped {
        score = (score * 0.9 + 0.1).min(1.0);
    }
    score.clamp(0.0, 1.0)
}

fn snap_weak_edge(rect: Rect, edge: Edge, image_w: u32, image_h: u32) -> Option<(Rect, AspectRatio, f64)> {
    let limit = 24.max((rect.width.max(rect.height) as f64 * 0.06) as i32);
    let mut best: Option<(i32, Rect, AspectRatio, f64)> = None;
    for ratio in crate::ratio::RATIOS {
        let candidate = place_edge(rect, edge, *ratio, image_w, image_h)?;
        let distance = match edge {
            Edge::Left => (rect.x as i32 - candidate.x as i32).abs(),
            Edge::Right => (rect.right() as i32 - candidate.right() as i32).abs(),
            Edge::Top => (rect.y as i32 - candidate.y as i32).abs(),
            Edge::Bottom => (rect.bottom() as i32 - candidate.bottom() as i32).abs(),
        };
        if distance > limit {
            continue;
        }
        let error = (candidate.width as f64 / candidate.height as f64 - ratio.value()).abs() / ratio.value();
        if best.as_ref().map(|(d, _, _, _)| distance < *d).unwrap_or(true) {
            best = Some((distance, candidate, *ratio, error));
        }
    }
    best.map(|(_, rect, ratio, error)| (rect, ratio, error))
}

fn place_edge(rect: Rect, edge: Edge, ratio: AspectRatio, image_w: u32, image_h: u32) -> Option<Rect> {
    let value = ratio.value();
    let next = match edge {
        Edge::Top | Edge::Bottom => {
            let height = (rect.width as f64 / value).round() as i32;
            if height < 16 {
                return None;
            }
            if edge == Edge::Top {
                let y = rect.bottom() as i32 - height;
                if y < 1 {
                    return None;
                }
                Rect { x: rect.x, y: y as u32, width: rect.width, height: height as u32 }
            } else {
                if rect.y as i32 + height >= image_h as i32 - 1 {
                    return None;
                }
                Rect { x: rect.x, y: rect.y, width: rect.width, height: height as u32 }
            }
        }
        Edge::Left | Edge::Right => {
            let width = (rect.height as f64 * value).round() as i32;
            if width < 16 {
                return None;
            }
            if edge == Edge::Left {
                let x = rect.right() as i32 - width;
                if x < 1 {
                    return None;
                }
                Rect { x: x as u32, y: rect.y, width: width as u32, height: rect.height }
            } else {
                if rect.x as i32 + width >= image_w as i32 - 1 {
                    return None;
                }
                Rect { x: rect.x, y: rect.y, width: width as u32, height: rect.height }
            }
        }
    };
    next.contains_origin(image_w, image_h).then_some(next)
}

fn to_luma(rgb: &[u8]) -> Vec<u8> {
    rgb.chunks_exact(3)
        .map(|pixel| {
            ((pixel[0] as u32 * 19595 + pixel[1] as u32 * 38470 + pixel[2] as u32 * 7471 + 32768) >> 16) as u8
        })
        .collect()
}

fn detail_map(luma: &[u8], width: usize, height: usize) -> Vec<u16> {
    let mut detail = vec![0u16; width * height];
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            let i = y * width + x;
            let dx = luma[i + 1].abs_diff(luma[i - 1]) as u16;
            let dy = luma[i + width].abs_diff(luma[i - width]) as u16;
            detail[i] = dx + dy;
        }
    }
    detail
}

fn downsample(luma: &[u8], width: usize, height: usize, scale: usize) -> (usize, usize, Vec<u8>) {
    if scale <= 1 {
        return (width, height, luma.to_vec());
    }
    let cw = width / scale;
    let ch = height / scale;
    let mut out = vec![0u8; cw * ch];
    for y in 0..ch {
        for x in 0..cw {
            let mut sum = 0u32;
            for dy in 0..scale {
                for dx in 0..scale {
                    sum += luma[(y * scale + dy) * width + x * scale + dx] as u32;
                }
            }
            out[y * cw + x] = (sum / (scale * scale) as u32) as u8;
        }
    }
    (cw, ch, out)
}

// ---------------------------------------------------------------------------
// Oriented (rotated) story cutout detection
// ---------------------------------------------------------------------------

fn detect_oriented(luma: &[u8], detail: &[u16], width: usize, height: usize) -> Option<Detection> {
    let scale = (width.max(height) / 480).clamp(1, 3);
    let (cw, ch, coarse) = downsample(luma, width, height, scale);
    if cw < 48 || ch < 48 {
        return None;
    }

    let pts = collect_edge_points(&coarse, cw, ch);
    if pts.len() < 80 {
        return None;
    }

    let angles = candidate_angles(&pts, cw, ch);
    if std::env::var_os("PHOTO_TOOLS_DEBUG").is_some() {
        eprintln!("oriented pts={} angles={angles:?}", pts.len());
    }

    let mut best: Option<(f64, Detection)> = None;
    for angle_deg in angles {
        let Some(coarse_oriented) = find_rect_in_rotated(&coarse, cw, ch, width, height, scale, angle_deg) else {
            continue;
        };
        let Some((mut oriented, mut cover, mut inlier_weights)) = refine_oriented_full_res(luma, width, height, coarse_oriented) else {
            continue;
        };
        expand_to_outer_edge(luma, width, height, &mut oriented, &mut cover, &mut inlier_weights);
        if oriented.width < 32.0 || oriented.height < 32.0 {
            continue;
        }
        // Reject degenerate candidates where fewer than 3 sides actually locked onto image edges.
        let strong_sides = cover.iter().filter(|&&c| c >= 0.25).count();
        if strong_sides < 3 {
            continue;
        }
        let mean_cover = cover.iter().sum::<f64>() / 4.0;
        if mean_cover < 0.30 {
            continue;
        }

        // Check whether corners stay reasonably inside the frame (or clip only negligibly).
        let corners = oriented.corners();
        let margin = 12.0;
        let out_of_bounds = corners.iter().any(|&(x, y)| {
            x < -margin || y < -margin || x > width as f64 - 1.0 + margin || y > height as f64 - 1.0 + margin
        });
        if out_of_bounds {
            continue;
        }

        // Inset anti-aliased blend rows/columns along each side in the rotated frame.
        inset_oriented_blends(luma, width, height, &mut oriented);
        if oriented.width < 32.0 || oriented.height < 32.0 {
            continue;
        }

        let contrast = sharpness_ratio_oriented(detail, width, height, oriented);
        if contrast < 1.04 {
            if std::env::var_os("PHOTO_TOOLS_DEBUG").is_some() {
                eprintln!("oriented reject contrast {contrast:.2} angle={:.2} {:?}", oriented.angle_deg, oriented);
            }
            continue;
        }

        // Check aspect ratio on the TRUE upright oriented dimensions.
        let out_w = oriented.width.round().max(1.0) as u32;
        let out_h = oriented.height.round().max(1.0) as u32;
        let mut ratio = None;
        let mut ratio_error = 0.0;
        let mut confirmed = false;
        if let Some((nearest, error)) = closest_ratio(out_w, out_h) {
            ratio_error = error;
            if within_confirmation(error) {
                ratio = Some(nearest);
                confirmed = true;
            }
        }

        // Normalize angle to 0 if essentially axis-aligned.
        let final_angle = if oriented.is_rotated() {
            oriented.angle_deg
        } else {
            0.0
        };
        oriented.angle_deg = final_angle;
        let rect = oriented.bounding_rect(width as u32, height as u32);
        if !rect.contains_origin(width as u32, height as u32) {
            continue;
        }

        let confidence = oriented_confidence(&cover, ratio_error, contrast);
        let area_frac = (oriented.width * oriented.height) / (width as f64 * height as f64);
        let min_cover = cover.iter().copied().fold(1.0f64, f64::min);
        let rank = confidence * 0.55
            + mean_cover * 0.25
            + min_cover * 0.10
            + area_frac.min(0.85) * 0.10
            + if confirmed { 0.05 } else { 0.0 };

        if std::env::var_os("PHOTO_TOOLS_DEBUG").is_some() {
            eprintln!(
                "oriented candidate angle={:.3} cx={:.1} cy={:.1} {:.1}x{:.1} cover={:.2},{:.2},{:.2},{:.2} weights={:.0},{:.0},{:.0},{:.0} contrast={contrast:.2} ratio={ratio:?} conf={confidence:.3} rank={rank:.3}",
                oriented.angle_deg,
                oriented.cx,
                oriented.cy,
                oriented.width,
                oriented.height,
                cover[0], cover[1], cover[2], cover[3],
                inlier_weights[0], inlier_weights[1], inlier_weights[2], inlier_weights[3],
            );
        }

        let candidate = Detection {
            rect,
            oriented,
            angle_deg: final_angle,
            ratio,
            aspect: oriented.width / oriented.height,
            ratio_error,
            confirmed,
            weak_edge: None,
            snapped: false,
            confidence,
        };
        if best.as_ref().map(|(r, _)| rank > *r).unwrap_or(true) {
            best = Some((rank, candidate));
        }
    }
    best.map(|(_, d)| d)
}

fn oriented_confidence(cover: &[f64; 4], ratio_error: f64, contrast: f64) -> f64 {
    let mean_cover = cover.iter().sum::<f64>() / 4.0;
    let min_cover = cover.iter().copied().fold(1.0f64, f64::min);
    let edge_q = (0.7 * mean_cover + 0.3 * min_cover).clamp(0.0, 1.0);
    let ratio_q = if ratio_error <= 0.01 {
        1.0
    } else {
        (1.0 - ratio_error * 6.0).max(0.0)
    };
    let contrast_q = ((contrast - 1.0) / 1.5).clamp(0.0, 1.0);
    (0.45 * edge_q + 0.30 * ratio_q + 0.25 * contrast_q).clamp(0.0, 1.0)
}

/// Extract sharp edge points (centered at image center) that have at least one quiet/blurred side.
fn collect_edge_points(luma: &[u8], width: usize, height: usize) -> Vec<(f32, f32)> {
    let mut grad = vec![0.0f32; width * height];
    for y in 1..height - 1 {
        let row = y * width;
        for x in 1..width - 1 {
            let gx = luma[row + x + 1] as f32 - luma[row + x - 1] as f32;
            let gy = luma[row + width + x] as f32 - luma[row - width + x] as f32;
            grad[row + x] = (gx * gx + gy * gy).sqrt() * 0.5;
        }
    }
    let hcx = width as f32 * 0.5;
    let hcy = height as f32 * 0.5;
    let mut pts = Vec::new();
    for y in 5..height.saturating_sub(5) {
        let row = y * width;
        for x in 5..width.saturating_sub(5) {
            let g = grad[row + x];
            if g < 5.0 {
                continue;
            }
            let gx = (luma[row + x + 1] as f32 - luma[row + x - 1] as f32) * 0.5;
            let gy = (luma[row + width + x] as f32 - luma[row - width + x] as f32) * 0.5;
            let norm = (gx * gx + gy * gy).sqrt().max(1e-5);
            let nx = gx / norm;
            let ny = gy / norm;
            let gp = grad[(y as f32 + ny).round() as usize * width + (x as f32 + nx).round() as usize];
            let gm = grad[(y as f32 - ny).round() as usize * width + (x as f32 - nx).round() as usize];
            if g < gp || g < gm {
                continue;
            }
            let mut max_pos = 0.0f32;
            let mut max_neg = 0.0f32;
            for d in [2.0f32, 3.0, 4.0] {
                let px = (x as f32 + nx * d).round() as isize;
                let py = (y as f32 + ny * d).round() as isize;
                if px >= 0 && py >= 0 && (px as usize) < width && (py as usize) < height {
                    max_pos = max_pos.max(grad[py as usize * width + px as usize]);
                }
                let mx = (x as f32 - nx * d).round() as isize;
                let my = (y as f32 - ny * d).round() as isize;
                if mx >= 0 && my >= 0 && (mx as usize) < width && (my as usize) < height {
                    max_neg = max_neg.max(grad[my as usize * width + mx as usize]);
                }
            }
            let quiet = max_pos.min(max_neg);
            let max_quiet = (3.5f32).max(g * 0.25);
            if quiet <= max_quiet {
                pts.push((x as f32 - hcx, y as f32 - hcy));
            }
        }
    }
    const MAX_PTS: usize = 8000;
    if pts.len() > MAX_PTS {
        let step = pts.len() / MAX_PTS + 1;
        pts = pts.into_iter().step_by(step).collect();
    }
    pts
}

/// Radon histogram-energy sweep over `[-45°, +45°]` to find top distinct rotation peaks.
fn candidate_angles(pts: &[(f32, f32)], width: usize, height: usize) -> Vec<f64> {
    let diag = ((width * width + height * height) as f32).sqrt().ceil() as usize + 4;
    let bin_w = 2.0f32;
    let nb = (diag as f32 / bin_w).ceil() as usize + 4;
    let off = (nb / 2) as isize;
    let mut hu = vec![0u32; nb];
    let mut hv = vec![0u32; nb];

    let mut coarse_scores = Vec::with_capacity(181);
    for step in -90..=90 {
        let deg = step as f64 * 0.5;
        let (s, c) = (deg.to_radians() as f32).sin_cos();
        hu.fill(0);
        hv.fill(0);
        for &(rx, ry) in pts {
            let u = ((rx * c + ry * s) / bin_w) as isize + off;
            let v = ((-rx * s + ry * c) / bin_w) as isize + off;
            if u >= 0 && (u as usize) < nb {
                hu[u as usize] += 1;
            }
            if v >= 0 && (v as usize) < nb {
                hv[v as usize] += 1;
            }
        }
        let energy: u64 = hu.iter().map(|&n| (n as u64) * (n as u64)).sum::<u64>()
            + hv.iter().map(|&n| (n as u64) * (n as u64)).sum::<u64>();
        coarse_scores.push((energy, deg));
    }
    coarse_scores.sort_by(|a, b| b.0.cmp(&a.0));

    let mut peaks: Vec<f64> = Vec::new();
    for &(_, deg) in &coarse_scores {
        if peaks.iter().all(|&p| (p - deg).abs() >= 3.0) {
            peaks.push(deg);
            if peaks.len() >= 4 {
                break;
            }
        }
    }

    // Refine each peak to ±0.15° using 1-pixel Radon bins.
    let nb_fine = diag + 8;
    let off_fine = (nb_fine / 2) as isize;
    let mut hu_f = vec![0u32; nb_fine];
    let mut hv_f = vec![0u32; nb_fine];
    let mut refined = Vec::with_capacity(peaks.len());
    for peak in peaks {
        let mut best_deg = peak;
        let mut best_e = 0u64;
        for k in -10..=10 {
            let deg = (peak + k as f64 * 0.15).clamp(-45.0, 45.0);
            let (s, c) = (deg.to_radians() as f32).sin_cos();
            hu_f.fill(0);
            hv_f.fill(0);
            for &(rx, ry) in pts {
                let u = (rx * c + ry * s).round() as isize + off_fine;
                let v = (-rx * s + ry * c).round() as isize + off_fine;
                if u >= 0 && (u as usize) < nb_fine {
                    hu_f[u as usize] += 1;
                }
                if v >= 0 && (v as usize) < nb_fine {
                    hv_f[v as usize] += 1;
                }
            }
            let energy: u64 = hu_f.iter().map(|&n| (n as u64) * (n as u64)).sum::<u64>()
                + hv_f.iter().map(|&n| (n as u64) * (n as u64)).sum::<u64>();
            if energy > best_e {
                best_e = energy;
                best_deg = deg;
            }
        }
        refined.push(best_deg);
    }
    refined
}

/// Rotate the coarse luma image by `-angle_deg` and track valid interior pixels (avoiding frame borders).
fn rotate_coarse(luma: &[u8], cw: usize, ch: usize, angle_deg: f64) -> (usize, usize, Vec<u8>, Vec<bool>) {
    let rad = angle_deg.to_radians();
    let (s, c) = rad.sin_cos();
    let ac = c.abs();
    let as_ = s.abs();
    let rw = (cw as f64 * ac + ch as f64 * as_).ceil() as usize + 2;
    let rh = (cw as f64 * as_ + ch as f64 * ac).ceil() as usize + 2;
    let cx_c = (cw as f64 - 1.0) * 0.5;
    let cy_c = (ch as f64 - 1.0) * 0.5;
    let cx_r = (rw as f64 - 1.0) * 0.5;
    let cy_r = (rh as f64 - 1.0) * 0.5;

    let mut out = vec![0u8; rw * rh];
    let mut valid = vec![false; rw * rh];
    let max_x = cw as f64 - 1.0;
    let max_y = ch as f64 - 1.0;
    let margin = 2.0;

    for ry in 0..rh {
        let ly = ry as f64 - cy_r;
        let row = ry * rw;
        for rx in 0..rw {
            let lx = rx as f64 - cx_r;
            let sx = cx_c + lx * c - ly * s;
            let sy = cy_c + lx * s + ly * c;
            if sx >= 0.0 && sy >= 0.0 && sx <= max_x && sy <= max_y {
                out[row + rx] = sample_luma_bilinear(luma, cw, ch, sx, sy).round().clamp(0.0, 255.0) as u8;
                valid[row + rx] = sx >= margin && sy >= margin && sx <= max_x - margin && sy <= max_y - margin;
            }
        }
    }
    (rw, rh, out, valid)
}

fn find_rect_in_rotated(
    coarse: &[u8],
    cw: usize,
    ch: usize,
    full_w: usize,
    full_h: usize,
    scale: usize,
    angle_deg: f64,
) -> Option<OrientedRect> {
    let (rw, rh, rot, valid) = rotate_coarse(coarse, cw, ch, angle_deg);
    let vertical = line_scores_masked(&rot, &valid, rw, rh, 0, rh, true, cw, ch);
    let (left_r, right_r, _lv, _rv, y_span_lo, y_span_hi) =
        best_vertical_pair_sized(&vertical, cw, ch)?;
    let horizontal = line_scores_masked(&rot, &valid, rw, rh, left_r.saturating_add(1), right_r, false, cw, ch);
    let (top_r, bottom_r, _tv, _bv) =
        best_horizontal_pair_sized(&horizontal, ch, left_r, right_r, y_span_lo, y_span_hi)?;

    if right_r <= left_r + 12 || bottom_r <= top_r + 12 {
        return None;
    }

    // Map center of rotated coarse rect back to full-res source coords.
    let rad = angle_deg.to_radians();
    let (s, c) = rad.sin_cos();
    let cx_r = (rw as f64 - 1.0) * 0.5;
    let cy_r = (rh as f64 - 1.0) * 0.5;
    let lcx = (left_r + right_r) as f64 * 0.5 - cx_r;
    let lcy = (top_r + bottom_r) as f64 * 0.5 - cy_r;
    let cx_c = (cw as f64 - 1.0) * 0.5;
    let cy_c = (ch as f64 - 1.0) * 0.5;
    let scx = cx_c + lcx * c - lcy * s;
    let scy = cy_c + lcx * s + lcy * c;

    let full_cx = ((scx + 0.5) * scale as f64 - 0.5).clamp(0.0, full_w as f64 - 1.0);
    let full_cy = ((scy + 0.5) * scale as f64 - 0.5).clamp(0.0, full_h as f64 - 1.0);
    let full_rw = (right_r - left_r) as f64 * scale as f64;
    let full_rh = (bottom_r - top_r) as f64 * scale as f64;

    Some(OrientedRect {
        cx: full_cx,
        cy: full_cy,
        width: full_rw,
        height: full_rh,
        angle_deg,
    })
}

fn best_vertical_pair_sized(lines: &[Line], orig_w: usize, orig_h: usize) -> Option<(usize, usize, u32, u32, usize, usize)> {
    let min_span = orig_w * 28 / 100;
    let max_span = orig_w * 96 / 100;
    let mut order: Vec<usize> = (0..lines.len()).filter(|i| lines[*i].votes > 0).collect();
    order.sort_by(|a, b| line_score(&lines[*b]).total_cmp(&line_score(&lines[*a])));
    order.truncate(12);
    let mut best: Option<(f32, usize, usize)> = None;
    for i in 0..order.len() {
        for j in i + 1..order.len() {
            let (l, r) = if lines[order[i]].at < lines[order[j]].at {
                (order[i], order[j])
            } else {
                (order[j], order[i])
            };
            let span = lines[r].at - lines[l].at;
            if span < min_span || span > max_span {
                continue;
            }
            let ov = overlap(lines[l].span_lo, lines[l].span_hi, lines[r].span_lo, lines[r].span_hi);
            let shorter = (lines[l].span_hi - lines[l].span_lo).min(lines[r].span_hi - lines[r].span_lo).max(1);
            if ov * 100 < shorter * 40 {
                continue;
            }
            if lines[l].span_hi - lines[l].span_lo < orig_h * 12 / 100 {
                continue;
            }
            let score = line_score(&lines[l]) + line_score(&lines[r]);
            if best.map(|(s, _, _)| score > s).unwrap_or(true) {
                best = Some((score, l, r));
            }
        }
    }
    let (_, l, r) = best?;
    let y_lo = lines[l].span_lo.min(lines[r].span_lo);
    let y_hi = lines[l].span_hi.max(lines[r].span_hi);
    Some((lines[l].at, lines[r].at, lines[l].votes, lines[r].votes, y_lo, y_hi))
}

fn best_horizontal_pair_sized(
    lines: &[Line],
    orig_h: usize,
    left: usize,
    right: usize,
    y_span_lo: usize,
    y_span_hi: usize,
) -> Option<(usize, usize, u32, u32)> {
    best_horizontal_pair(lines, orig_h, left, right, y_span_lo, y_span_hi)
}

#[allow(clippy::too_many_arguments)]
fn line_scores_masked(
    luma: &[u8],
    valid: &[bool],
    rw: usize,
    rh: usize,
    range_lo: usize,
    range_hi: usize,
    vertical: bool,
    orig_w: usize,
    orig_h: usize,
) -> Vec<Line> {
    if vertical {
        (2..rw.saturating_sub(2))
            .filter_map(|x| {
                let mut votes = 0u32;
                let mut ys = Vec::new();
                for y in 2..rh.saturating_sub(2) {
                    let i = y * rw + x;
                    if !valid[i] || !valid[i - 2] || !valid[i + 2] {
                        continue;
                    }
                    let here = step_x(luma, rw, x, y);
                    if here < 4 {
                        continue;
                    }
                    if here >= step_x(luma, rw, x - 1, y) && here >= step_x(luma, rw, x + 1, y) {
                        votes += 1;
                        ys.push(y);
                    }
                }
                finish_line_masked(x, votes, &ys, (orig_h / 20).max(12) as u32, true, luma, valid, rw, rh, orig_w, orig_h)
            })
            .collect()
    } else {
        let x0 = range_lo.max(2);
        let x1 = range_hi.min(rw.saturating_sub(2));
        if x1 <= x0 + 4 {
            return Vec::new();
        }
        (2..rh.saturating_sub(2))
            .filter_map(|y| {
                let mut votes = 0u32;
                let mut xs = Vec::new();
                for x in x0..x1 {
                    let i = y * rw + x;
                    if !valid[i] || !valid[i - 2 * rw] || !valid[i + 2 * rw] {
                        continue;
                    }
                    let here = step_y(luma, rw, x, y);
                    if here < 4 {
                        continue;
                    }
                    if here >= step_y(luma, rw, x, y - 1) && here >= step_y(luma, rw, x, y + 1) {
                        votes += 1;
                        xs.push(x);
                    }
                }
                let min_votes = ((x1 - x0) / 8).max(12) as u32;
                finish_line_masked(y, votes, &xs, min_votes, false, luma, valid, rw, rh, orig_w, orig_h)
            })
            .collect()
    }
}

#[allow(clippy::too_many_arguments)]
fn finish_line_masked(
    at: usize,
    votes: u32,
    samples: &[usize],
    min_votes: u32,
    vertical: bool,
    luma: &[u8],
    valid: &[bool],
    rw: usize,
    rh: usize,
    orig_w: usize,
    orig_h: usize,
) -> Option<Line> {
    if votes < min_votes || samples.len() < 8 {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let lo = sorted[sorted.len() / 10];
    let hi = sorted[sorted.len() * 9 / 10];
    let span = hi.saturating_sub(lo);
    let min_span = if vertical { orig_h * 12 / 100 } else { orig_w * 22 / 100 };
    if span < min_span {
        return None;
    }
    if votes * 5 < span as u32 {
        return None;
    }
    let (outside, inside) = if vertical {
        let left = mean_detail_cols_masked(luma, valid, rw, at.saturating_sub(5), at, lo, hi);
        let right = mean_detail_cols_masked(luma, valid, rw, at, (at + 5).min(rw), lo, hi);
        if right > left { (left, right) } else { (right, left) }
    } else {
        let above = mean_detail_rows_masked(luma, valid, rw, rh, at.saturating_sub(5), at, lo, hi);
        let below = mean_detail_rows_masked(luma, valid, rw, rh, at, (at + 5).min(rh), lo, hi);
        if below > above { (above, below) } else { (below, above) }
    };
    if outside > 3.0 && inside > 3.0 && inside < outside * 1.35 {
        return None;
    }
    let contrast = (inside - outside).abs().max(0.15);
    Some(Line {
        at,
        votes,
        span_lo: lo,
        span_hi: hi,
        contrast,
    })
}

fn mean_detail_cols_masked(luma: &[u8], valid: &[bool], width: usize, x0: usize, x1: usize, y0: usize, y1: usize) -> f32 {
    if x1 <= x0 || y1 <= y0 {
        return 0.0;
    }
    let mut sum = 0u64;
    let mut n = 0u64;
    for y in y0..y1 {
        let row = y * width;
        for x in x0..x1.saturating_sub(1) {
            if valid[row + x] && valid[row + x + 1] {
                sum += step_x(luma, width, x + 1, y) as u64;
                n += 1;
            }
        }
    }
    if n == 0 { 0.0 } else { sum as f32 / n as f32 }
}

fn mean_detail_rows_masked(luma: &[u8], valid: &[bool], width: usize, height: usize, y0: usize, y1: usize, x0: usize, x1: usize) -> f32 {
    if y1 <= y0 || x1 <= x0 {
        return 0.0;
    }
    let mut sum = 0u64;
    let mut n = 0u64;
    for y in y0..y1.saturating_sub(1).min(height.saturating_sub(1)) {
        let row = y * width;
        for x in x0..x1 {
            if valid[row + x] && valid[row + width + x] {
                sum += step_y(luma, width, x, y + 1) as u64;
                n += 1;
            }
        }
    }
    if n == 0 { 0.0 } else { sum as f32 / n as f32 }
}

/// Iteratively refine `(cx, cy, width, height, angle_deg)` directly on the full-resolution luma image.
fn refine_oriented_full_res(
    luma: &[u8],
    width: usize,
    height: usize,
    mut oriented: OrientedRect,
) -> Option<(OrientedRect, [f64; 4], [f64; 4])> {
    let mut last_cover = [0.0f64; 4];
    let mut last_weights = [0.0f64; 4];
    let unit = (width.max(height) as f64 / 600.0).clamp(1.0, 4.0);
    let searches = [unit * 14.0, unit * 7.0, (unit * 2.5).max(4.0)];

    for (iter, &search) in searches.iter().enumerate() {
        let sides = [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom];
        let mut fits = [None; 4];
        let mut delta_angle_num = 0.0f64;
        let mut delta_angle_den = 0.0f64;

        for (idx, &side) in sides.iter().enumerate() {
            if let Some(fit) = fit_edge_line(luma, width, height, oriented, side, search) {
                // Convert each side's local slope into a consistent CW angle update Δθ.
                let da = match side {
                    Edge::Left => -fit.slope.atan(),
                    Edge::Right => fit.slope.atan(),
                    Edge::Top => fit.slope.atan(),
                    Edge::Bottom => -fit.slope.atan(),
                };
                if fit.cover >= 0.20 {
                    delta_angle_num += da * fit.weight;
                    delta_angle_den += fit.weight;
                }
                last_cover[idx] = fit.cover;
                last_weights[idx] = fit.weight;
                fits[idx] = Some(fit);
            } else {
                last_cover[idx] = 0.0;
                last_weights[idx] = 0.0;
            }
        }

        let b_left = fits[0].filter(|f| f.cover >= 0.15).map(|f| f.intercept).unwrap_or(0.0);
        let b_right = fits[1].filter(|f| f.cover >= 0.15).map(|f| f.intercept).unwrap_or(0.0);
        let b_top = fits[2].filter(|f| f.cover >= 0.15).map(|f| f.intercept).unwrap_or(0.0);
        let b_bottom = fits[3].filter(|f| f.cover >= 0.15).map(|f| f.intercept).unwrap_or(0.0);

        let lx_min = -oriented.width * 0.5 + b_left;
        let lx_max = oriented.width * 0.5 - b_right;
        let ly_min = -oriented.height * 0.5 + b_top;
        let ly_max = oriented.height * 0.5 - b_bottom;

        let new_w = lx_max - lx_min;
        let new_h = ly_max - ly_min;
        if new_w < 32.0 || new_h < 32.0 {
            return None;
        }
        let dcx = (lx_min + lx_max) * 0.5;
        let dcy = (ly_min + ly_max) * 0.5;
        let (ncx, ncy) = oriented.local_to_source(dcx, dcy);
        oriented.cx = ncx;
        oriented.cy = ncy;
        oriented.width = new_w;
        oriented.height = new_h;

        if delta_angle_den > 0.0 {
            let step_deg = (delta_angle_num / delta_angle_den).to_degrees().clamp(-3.0, 3.0);
            let damping = if iter == 0 { 1.0 } else { 0.85 };
            oriented.angle_deg = (oriented.angle_deg + step_deg * damping).clamp(-45.0, 45.0);
        }
    }
    Some((oriented, last_cover, last_weights))
}

/// If a refined edge accidentally locked onto a strong internal line (e.g. a door frame
/// or horizon parallel to the real border), push it outward to the outermost full-length
/// edge that has quiet blurred backdrop beyond it.
fn expand_to_outer_edge(
    luma: &[u8],
    width: usize,
    height: usize,
    oriented: &mut OrientedRect,
    cover: &mut [f64; 4],
    inlier_weights: &mut [f64; 4],
) {
    let sides = [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom];
    let unit = (width.max(height) as f64 / 600.0).clamp(1.0, 4.0);
    let mut expanded_any = false;

    for (idx, &side) in sides.iter().enumerate() {
        let side_len = match side {
            Edge::Left | Edge::Right => oriented.height,
            Edge::Top | Edge::Bottom => oriented.width,
        };
        let max_expand = (side_len * 0.10).clamp(24.0, 140.0);
        let rad = oriented.angle_deg.to_radians();
        let (s, c) = rad.sin_cos();
        let (span, half_perp, is_vert, inward_pos) = match side {
            Edge::Left => (oriented.height, oriented.width * 0.5, true, true),
            Edge::Right => (oriented.height, oriented.width * 0.5, true, false),
            Edge::Top => (oriented.width, oriented.height * 0.5, false, true),
            Edge::Bottom => (oriented.width, oriented.height * 0.5, false, false),
        };
        let sample_at = |t: f64, d: f64| -> Option<f64> {
            let (lx, ly) = if is_vert {
                if inward_pos { (-half_perp + d, t) } else { (half_perp - d, t) }
            } else if inward_pos {
                (t, -half_perp + d)
            } else {
                (t, half_perp - d)
            };
            let sx = oriented.cx + lx * c - ly * s;
            let sy = oriented.cy + lx * s + ly * c;
            if sx < 1.0 || sy < 1.0 || sx > width as f64 - 2.0 || sy > height as f64 - 2.0 {
                return None;
            }
            Some(sample_luma_bilinear(luma, width, height, sx, sy))
        };

        let n_samples = 80usize;
        let t_max = span * 0.44;
        let max_d = max_expand.round() as i32;
        let mut best_outer: Option<(f64, f64)> = None; // (d, hit_frac)

        for di in (4..=max_d).rev() {
            let d = -(di as f64);
            let mut hits = 0u32;
            let mut total = 0u32;
            for i in 0..n_samples {
                let t = -t_max + (i as f64 / (n_samples - 1) as f64) * 2.0 * t_max;
                let (Some(lp), Some(lm)) = (sample_at(t, d + 1.0), sample_at(t, d - 1.0)) else {
                    continue;
                };
                total += 1;
                let g = (lp - lm).abs() * 0.5;
                if g < 4.5 {
                    continue;
                }
                let mut q_out = 0.0f64;
                let mut q_ok = true;
                for od in [3.5f64, 5.5, 7.5] {
                    if let (Some(a), Some(b)) = (sample_at(t, d - od), sample_at(t, d - od - 1.5)) {
                        q_out = q_out.max((a - b).abs());
                    } else {
                        q_ok = false;
                    }
                }
                if q_ok && (q_out <= 5.0 || q_out <= g * 0.55) {
                    hits += 1;
                }
            }
            if total >= 24 {
                let frac = hits as f64 / total as f64;
                if frac >= 0.45 || (frac >= 0.35 && frac > cover[idx] + 0.10) {
                    best_outer = Some((d, frac));
                    break; // Iterating outermost-first finds the true outer boundary.
                }
            }
        }

        let Some((outer_d, _)) = best_outer else {
            continue;
        };

        // Shift this side out to `outer_d` temporarily and fit it tightly at full res.
        let mut shifted = *oriented;
        let shift = -outer_d;
        let (dcx, dcy) = match side {
            Edge::Left => (-shift * 0.5, 0.0),
            Edge::Right => (shift * 0.5, 0.0),
            Edge::Top => (0.0, -shift * 0.5),
            Edge::Bottom => (0.0, shift * 0.5),
        };
        let (ncx, ncy) = shifted.local_to_source(dcx, dcy);
        shifted.cx = ncx;
        shifted.cy = ncy;
        match side {
            Edge::Left | Edge::Right => shifted.width += shift,
            Edge::Top | Edge::Bottom => shifted.height += shift,
        }

        let corners = shifted.corners();
        if corners.iter().any(|&(x, y)| {
            x < -8.0 || y < -8.0 || x > width as f64 - 1.0 + 8.0 || y > height as f64 - 1.0 + 8.0
        }) {
            continue;
        }

        let Some(fit) = fit_edge_line(luma, width, height, shifted, side, (unit * 4.0).clamp(5.0, 10.0)) else {
            continue;
        };
        if fit.cover >= 0.45 || (fit.cover >= 0.35 && fit.cover >= cover[idx] + 0.10) {
            let b = fit.intercept;
            let (mut lx0, mut lx1, mut ly0, mut ly1) = (
                -shifted.width * 0.5,
                shifted.width * 0.5,
                -shifted.height * 0.5,
                shifted.height * 0.5,
            );
            match side {
                Edge::Left => lx0 += b,
                Edge::Right => lx1 -= b,
                Edge::Top => ly0 += b,
                Edge::Bottom => ly1 -= b,
            }
            if lx1 - lx0 >= 32.0 && ly1 - ly0 >= 32.0 {
                let (fcx, fcy) = shifted.local_to_source((lx0 + lx1) * 0.5, (ly0 + ly1) * 0.5);
                oriented.cx = fcx;
                oriented.cy = fcy;
                oriented.width = lx1 - lx0;
                oriented.height = ly1 - ly0;
                cover[idx] = fit.cover;
                inlier_weights[idx] = fit.weight;
                expanded_any = true;
                if std::env::var_os("PHOTO_TOOLS_DEBUG").is_some() {
                    eprintln!(
                        "oriented expand side={:?} by {:.1}px cover={:.2}",
                        side,
                        shift - b,
                        fit.cover
                    );
                }
            }
        }
    }

    if expanded_any {
        if let Some((refined, rc, rw)) = refine_oriented_one_pass(luma, width, height, *oriented, (unit * 2.5).clamp(4.0, 8.0)) {
            *oriented = refined;
            *cover = rc;
            *inlier_weights = rw;
        }
    }
}

fn refine_oriented_one_pass(
    luma: &[u8],
    width: usize,
    height: usize,
    mut oriented: OrientedRect,
    search: f64,
) -> Option<(OrientedRect, [f64; 4], [f64; 4])> {
    let sides = [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom];
    let mut fits = [None; 4];
    let mut cover = [0.0f64; 4];
    let mut weights = [0.0f64; 4];
    let mut delta_angle_num = 0.0f64;
    let mut delta_angle_den = 0.0f64;
    for (idx, &side) in sides.iter().enumerate() {
        if let Some(fit) = fit_edge_line(luma, width, height, oriented, side, search) {
            let da = match side {
                Edge::Left => -fit.slope.atan(),
                Edge::Right => fit.slope.atan(),
                Edge::Top => fit.slope.atan(),
                Edge::Bottom => -fit.slope.atan(),
            };
            if fit.cover >= 0.20 {
                delta_angle_num += da * fit.weight;
                delta_angle_den += fit.weight;
            }
            cover[idx] = fit.cover;
            weights[idx] = fit.weight;
            fits[idx] = Some(fit);
        }
    }
    let b_left = fits[0].filter(|f| f.cover >= 0.15).map(|f| f.intercept).unwrap_or(0.0);
    let b_right = fits[1].filter(|f| f.cover >= 0.15).map(|f| f.intercept).unwrap_or(0.0);
    let b_top = fits[2].filter(|f| f.cover >= 0.15).map(|f| f.intercept).unwrap_or(0.0);
    let b_bottom = fits[3].filter(|f| f.cover >= 0.15).map(|f| f.intercept).unwrap_or(0.0);
    let lx_min = -oriented.width * 0.5 + b_left;
    let lx_max = oriented.width * 0.5 - b_right;
    let ly_min = -oriented.height * 0.5 + b_top;
    let ly_max = oriented.height * 0.5 - b_bottom;
    if lx_max - lx_min < 32.0 || ly_max - ly_min < 32.0 {
        return None;
    }
    let (ncx, ncy) = oriented.local_to_source((lx_min + lx_max) * 0.5, (ly_min + ly_max) * 0.5);
    oriented.cx = ncx;
    oriented.cy = ncy;
    oriented.width = lx_max - lx_min;
    oriented.height = ly_max - ly_min;
    if delta_angle_den > 0.0 {
        let step_deg = (delta_angle_num / delta_angle_den).to_degrees().clamp(-1.5, 1.5);
        oriented.angle_deg = (oriented.angle_deg + step_deg * 0.85).clamp(-45.0, 45.0);
    }
    Some((oriented, cover, weights))
}

#[derive(Clone, Copy)]
struct LineFit {
    slope: f64,
    intercept: f64,
    cover: f64,
    weight: f64,
}

/// Fit a straight line `d(t) = slope * t + intercept` (inward offset vs tangent coordinate `t`)
/// across one side of `oriented` using sub-pixel perpendicular edge sampling + consensus IRLS.
fn fit_edge_line(
    luma: &[u8],
    width: usize,
    height: usize,
    oriented: OrientedRect,
    side: Edge,
    search: f64,
) -> Option<LineFit> {
    let rad = oriented.angle_deg.to_radians();
    let (s, c) = rad.sin_cos();
    let (span, half_perp, is_vert, inward_pos) = match side {
        Edge::Left => (oriented.height, oriented.width * 0.5, true, true),
        Edge::Right => (oriented.height, oriented.width * 0.5, true, false),
        Edge::Top => (oriented.width, oriented.height * 0.5, false, true),
        Edge::Bottom => (oriented.width, oriented.height * 0.5, false, false),
    };

    let sample_at = |t: f64, d: f64| -> Option<f64> {
        let (lx, ly) = if is_vert {
            if inward_pos {
                (-half_perp + d, t)
            } else {
                (half_perp - d, t)
            }
        } else if inward_pos {
            (t, -half_perp + d)
        } else {
            (t, half_perp - d)
        };
        let sx = oriented.cx + lx * c - ly * s;
        let sy = oriented.cy + lx * s + ly * c;
        if sx < 1.0 || sy < 1.0 || sx > width as f64 - 2.0 || sy > height as f64 - 2.0 {
            return None;
        }
        Some(sample_luma_bilinear(luma, width, height, sx, sy))
    };

    let n_samples = 120usize;
    let t_max = span * 0.44;
    let step = if search > 16.0 { 1.0f64 } else { 0.5f64 };
    let grad_half = if search > 16.0 { 1.0f64 } else { 0.5f64 };
    let n_d = ((search * 2.0) / step).round() as i32;
    let mut grad_buf = vec![0.0f64; (n_d + 1) as usize];
    let mut samples: Vec<(f64, f64, f64)> = Vec::with_capacity(n_samples);

    for i in 0..n_samples {
        let frac = if n_samples > 1 { i as f64 / (n_samples - 1) as f64 } else { 0.5 };
        let t = -t_max + frac * (2.0 * t_max);

        let mut best_idx: Option<usize> = None;
        let mut best_score = 0.0f64;

        for k in 0..=n_d {
            let d = -search + k as f64 * step;
            let (Some(lp), Some(lm)) = (sample_at(t, d + grad_half), sample_at(t, d - grad_half)) else {
                grad_buf[k as usize] = 0.0;
                continue;
            };
            let g = (lp - lm).abs() * (0.5 / grad_half);
            grad_buf[k as usize] = g;
            if g < 4.5 {
                continue;
            }
            // Measure quietness on the outward (backdrop) side.
            let mut q_out = 0.0f64;
            let mut q_ok = true;
            for od in [2.5f64, 3.5, 4.5] {
                if let (Some(a), Some(b)) = (sample_at(t, d - od), sample_at(t, d - od - 1.0)) {
                    q_out = q_out.max((a - b).abs());
                } else {
                    q_ok = false;
                }
            }
            if !q_ok || (q_out > 4.5 && q_out > g * 0.50) {
                continue;
            }
            // Slightly favor outward seams so parallel internal frames are less likely to win.
            let dist_penalty = if d < 0.0 {
                1.0 - ((-d) / (search * 4.0)).min(0.20)
            } else {
                1.0 - (d / (search * 2.2)).min(0.45)
            };
            let score = g * dist_penalty / (1.0 + 0.12 * q_out);
            if score > best_score {
                best_score = score;
                best_idx = Some(k as usize);
            }
        }

        if let Some(k) = best_idx {
            let mut d = -search + k as f64 * step;
            // Sub-pixel parabolic refinement around peak gradient.
            if k > 0 && k < n_d as usize {
                let g0 = grad_buf[k - 1];
                let g1 = grad_buf[k];
                let g2 = grad_buf[k + 1];
                let denom = g0 - 2.0 * g1 + g2;
                if denom.abs() > 1e-3 {
                    let shift = 0.5 * (g0 - g2) / denom;
                    d += shift.clamp(-0.5, 0.5) * step;
                }
            }
            samples.push((t, d, grad_buf[k]));
        }
    }

    if samples.len() < 12 {
        return None;
    }

    // Coarse consensus line via 1D slope sweep + median intercept (immune to outliers and residual tilt).
    let mut best_slope = 0.0f64;
    let mut best_intercept = 0.0f64;
    let mut best_support = 0.0f64;
    let mut res_buf = Vec::with_capacity(samples.len());
    for si in -20..=20 {
        let slope = si as f64 * 0.002;
        res_buf.clear();
        for &(t, d, _) in &samples {
            res_buf.push(d - slope * t);
        }
        res_buf.sort_by(|a, b| a.total_cmp(b));
        let med = res_buf[res_buf.len() / 2];
        let mut sup = 0.0f64;
        for &(t, d, g) in &samples {
            let r = (d - (slope * t + med)).abs();
            if r < 2.0 {
                sup += (1.0 - r * 0.4) * g.min(40.0);
            }
        }
        if sup > best_support {
            best_support = sup;
            best_slope = slope;
            best_intercept = med;
        }
    }

    // 2 rounds of IRLS (weighted least squares with Tukey-like falloff).
    let mut slope = best_slope;
    let mut intercept = best_intercept;
    let mut inliers = 0usize;
    let mut total_w = 0.0f64;
    for round in 0..2 {
        let tol = if round == 0 { 2.5 } else { 1.8 };
        let mut sw = 0.0f64;
        let mut st = 0.0f64;
        let mut sd = 0.0f64;
        let mut stt = 0.0f64;
        let mut std_ = 0.0f64;
        let mut count = 0usize;
        for &(t, d, g) in &samples {
            let r = (d - (slope * t + intercept)).abs();
            if r >= tol {
                continue;
            }
            let u = r / tol;
            let w = (1.0 - u * u).powi(2) * g.min(50.0);
            sw += w;
            st += w * t;
            sd += w * d;
            stt += w * t * t;
            std_ += w * t * d;
            count += 1;
        }
        let denom = sw * stt - st * st;
        if count < 10 || denom.abs() < 1e-6 {
            break;
        }
        slope = (sw * std_ - st * sd) / denom;
        intercept = (sd - slope * st) / sw;
        inliers = count;
        total_w = sw;
    }

    if inliers < 10 {
        return None;
    }
    Some(LineFit {
        slope,
        intercept,
        cover: inliers as f64 / n_samples as f64,
        weight: total_w,
    })
}

/// Pull each side of `oriented` inward by up to 2.5 px (0.5 px steps) when the edge still sits in the blend ramp.
fn inset_oriented_blends(luma: &[u8], width: usize, height: usize, oriented: &mut OrientedRect) {
    let sides = [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom];
    let mut insets = [0.0f64; 4];

    for (idx, &side) in sides.iter().enumerate() {
        for step_i in 0..5 {
            let d = step_i as f64 * 0.5;
            if blend_oriented_side(luma, width, height, *oriented, side, d) {
                insets[idx] = d + 0.5;
            } else {
                break;
            }
        }
    }

    let lx_min = -oriented.width * 0.5 + insets[0];
    let lx_max = oriented.width * 0.5 - insets[1];
    let ly_min = -oriented.height * 0.5 + insets[2];
    let ly_max = oriented.height * 0.5 - insets[3];
    if lx_max - lx_min > 24.0 && ly_max - ly_min > 24.0 {
        let dcx = (lx_min + lx_max) * 0.5;
        let dcy = (ly_min + ly_max) * 0.5;
        let (ncx, ncy) = oriented.local_to_source(dcx, dcy);
        oriented.cx = ncx;
        oriented.cy = ncy;
        oriented.width = lx_max - lx_min;
        oriented.height = ly_max - ly_min;
    }
}

fn blend_oriented_side(
    luma: &[u8],
    width: usize,
    height: usize,
    oriented: OrientedRect,
    side: Edge,
    d: f64,
) -> bool {
    let rad = oriented.angle_deg.to_radians();
    let (s, c) = rad.sin_cos();
    let (span, half_perp, is_vert, inward_pos) = match side {
        Edge::Left => (oriented.height, oriented.width * 0.5, true, true),
        Edge::Right => (oriented.height, oriented.width * 0.5, true, false),
        Edge::Top => (oriented.width, oriented.height * 0.5, false, true),
        Edge::Bottom => (oriented.width, oriented.height * 0.5, false, false),
    };
    let sample_at = |t: f64, off: f64| -> Option<f64> {
        let (lx, ly) = if is_vert {
            if inward_pos { (-half_perp + off, t) } else { (half_perp - off, t) }
        } else if inward_pos {
            (t, -half_perp + off)
        } else {
            (t, half_perp - off)
        };
        let sx = oriented.cx + lx * c - ly * s;
        let sy = oriented.cy + lx * s + ly * c;
        if sx < 0.0 || sy < 0.0 || sx > width as f64 - 1.0 || sy > height as f64 - 1.0 {
            return None;
        }
        Some(sample_luma_bilinear(luma, width, height, sx, sy))
    };

    let n = 60usize;
    let t_max = span * 0.45;
    let mut blended = 0u32;
    let mut counted = 0u32;
    let mut ramp_sum = 0.0f64;
    let mut inner_sum = 0.0f64;
    let mut ramp_n = 0u32;
    for i in 0..n {
        let t = -t_max + (i as f64 / (n - 1) as f64) * 2.0 * t_max;
        let (Some(edge), Some(in1), Some(in2), Some(in3), Some(in4), Some(outside)) = (
            sample_at(t, d),
            sample_at(t, d + 1.0),
            sample_at(t, d + 2.0),
            sample_at(t, d + 3.0),
            sample_at(t, d + 4.0),
            sample_at(t, d - 2.5),
        ) else {
            continue;
        };
        ramp_sum += (in1 - edge).abs();
        inner_sum += (in4 - in3).abs().max((in3 - in2).abs());
        ramp_n += 1;
        let jump = (in2 - outside).abs();
        if jump >= 8.0 {
            counted += 1;
            // Only count samples sitting strictly on the monotonic ramp from outside to inside;
            // oscillating photo texture (stripes, foliage, checkerboards) should not be inset.
            let step_from_out = edge - outside;
            let step_to_in = in2 - edge;
            if step_from_out * step_to_in > 0.0 && step_to_in.abs() > jump * 0.25 {
                blended += 1;
            }
        }
    }
    if counted >= 8 && blended * 2 >= counted {
        return true;
    }
    // Also detect the tail of an anti-aliased/JPEG-ringing seam where the
    // inward-facing step is still noticeably steeper than the interior 2 px in.
    if ramp_n >= 16 {
        let ramp_mean = ramp_sum / ramp_n as f64;
        let inner_mean = inner_sum / ramp_n as f64;
        if ramp_mean > 6.0 && ramp_mean > inner_mean * 1.85 {
            return true;
        }
    }
    false
}

fn sharpness_ratio_oriented(detail: &[u16], width: usize, height: usize, oriented: OrientedRect) -> f64 {
    let rad = oriented.angle_deg.to_radians();
    let (s, c) = rad.sin_cos();
    let hw = oriented.width * 0.5;
    let hh = oriented.height * 0.5;
    let step_x = (oriented.width / 60.0).max(1.0);
    let step_y = (oriented.height / 60.0).max(1.0);

    let mut inside = 0u64;
    let mut inside_n = 0u64;
    let mut ly = -hh;
    while ly <= hh {
        let mut lx = -hw;
        while lx <= hw {
            let sx = (oriented.cx + lx * c - ly * s).round() as isize;
            let sy = (oriented.cy + lx * s + ly * c).round() as isize;
            if sx >= 0 && sy >= 0 && (sx as usize) < width && (sy as usize) < height {
                inside += detail[sy as usize * width + sx as usize] as u64;
                inside_n += 1;
            }
            lx += step_x;
        }
        ly += step_y;
    }

    let gap = 6.0;
    let pad = 12.0;
    let mut outside = 0u64;
    let mut outside_n = 0u64;
    let mut ly = -(hh + gap + pad);
    while ly <= hh + gap + pad {
        let mut lx = -(hw + gap + pad);
        while lx <= hw + gap + pad {
            let near = lx.abs() <= hw + gap && ly.abs() <= hh + gap;
            if !near {
                let sx = (oriented.cx + lx * c - ly * s).round() as isize;
                let sy = (oriented.cy + lx * s + ly * c).round() as isize;
                if sx >= 0 && sy >= 0 && (sx as usize) < width && (sy as usize) < height {
                    outside += detail[sy as usize * width + sx as usize] as u64;
                    outside_n += 1;
                }
            }
            lx += step_x;
        }
        ly += step_y;
    }
    if inside_n == 0 || outside_n == 0 {
        return 1.0;
    }
    let out_mean = outside as f64 / outside_n as f64;
    if out_mean < 1e-6 {
        return 10.0;
    }
    (inside as f64 / inside_n as f64) / out_mean
}

fn sample_luma_bilinear(luma: &[u8], width: usize, height: usize, x: f64, y: f64) -> f64 {
    let x = x.clamp(0.0, width as f64 - 1.0);
    let y = y.clamp(0.0, height as f64 - 1.0);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(width - 1);
    let y1 = (y0 + 1).min(height - 1);
    let fx = x - x0 as f64;
    let fy = y - y0 as f64;
    let v00 = luma[y0 * width + x0] as f64;
    let v10 = luma[y0 * width + x1] as f64;
    let v01 = luma[y1 * width + x0] as f64;
    let v11 = luma[y1 * width + x1] as f64;
    (v00 * (1.0 - fx) + v10 * fx) * (1.0 - fy) + (v01 * (1.0 - fx) + v11 * fx) * fy
}
