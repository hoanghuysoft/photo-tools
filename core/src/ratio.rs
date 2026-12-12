/// A standard still-photo aspect ratio, stored as width:height.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AspectRatio {
    pub width: u32,
    pub height: u32,
}

impl AspectRatio {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    pub fn label(self) -> String {
        format!("{}:{}", self.width, self.height)
    }

    /// Width divided by height.
    pub fn value(self) -> f64 {
        self.width as f64 / self.height as f64
    }
}

pub const RATIOS: &[AspectRatio] = &[
    AspectRatio::new(3, 4),
    AspectRatio::new(4, 3),
    AspectRatio::new(9, 16),
    AspectRatio::new(16, 9),
    AspectRatio::new(1, 1),
    AspectRatio::new(4, 5),
    AspectRatio::new(5, 4),
    AspectRatio::new(2, 3),
    AspectRatio::new(3, 2),
];

/// Nearest standard ratio and the relative error `|aspect - ratio| / ratio`.
pub fn closest_ratio(width: u32, height: u32) -> Option<(AspectRatio, f64)> {
    if width == 0 || height == 0 {
        return None;
    }
    let aspect = width as f64 / height as f64;
    RATIOS
        .iter()
        .copied()
        .map(|ratio| {
            let error = (aspect - ratio.value()).abs() / ratio.value();
            (ratio, error)
        })
        .min_by(|left, right| {
            left.1
                .partial_cmp(&right.1)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
}

/// A crop is confirmed when its aspect is within about 1% of a standard ratio.
pub fn within_confirmation(error: f64) -> bool {
    error <= 0.01
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_pixels_match_three_by_four() {
        let (ratio, error) = closest_ratio(762, 1015).unwrap();
        assert_eq!(ratio.label(), "3:4");
        assert!(within_confirmation(error), "error {error}");
    }

    #[test]
    fn odd_ratio_is_not_confirmed() {
        let (ratio, error) = closest_ratio(700, 500).unwrap();
        assert!(!within_confirmation(error), "{ratio:?} error {error}");
    }
}
