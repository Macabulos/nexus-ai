//! Visual state comparison: detect whether the screen changed and where.

use nexus_core::ScreenImage;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrameDiff {
    /// False when the two frames have different sizes.
    pub same_size: bool,
    /// Share of pixels that changed by at least the pixel threshold (0.0..=1.0).
    pub changed_ratio: f32,
    /// Mean per-channel difference over all pixels (0..255).
    pub mean_difference: f32,
    /// Bounding box of changed pixels in screen coordinates.
    pub changed_region: Option<DiffRect>,
    pub changed_pixels: u64,
    pub total_pixels: u64,
}

impl FrameDiff {
    /// True when the screen changed by at least `ratio` of its pixels.
    pub fn changed(&self, ratio: f32) -> bool {
        !self.same_size || self.changed_ratio >= ratio
    }
}

/// Compare two screenshots. A pixel counts as changed when the largest
/// per-channel difference is at least `pixel_threshold` (0..=255).
pub fn compare(before: &ScreenImage, after: &ScreenImage, pixel_threshold: u8) -> FrameDiff {
    let total_after = after.width as u64 * after.height as u64;
    if before.width != after.width || before.height != after.height {
        return FrameDiff {
            same_size: false,
            changed_ratio: 1.0,
            mean_difference: 255.0,
            changed_region: Some(DiffRect {
                x: after.origin_x,
                y: after.origin_y,
                width: after.width as i32,
                height: after.height as i32,
            }),
            changed_pixels: total_after,
            total_pixels: total_after,
        };
    }
    let total = total_after;
    if total == 0 || !before.is_valid() || !after.is_valid() {
        return FrameDiff {
            same_size: true,
            changed_ratio: 0.0,
            mean_difference: 0.0,
            changed_region: None,
            changed_pixels: 0,
            total_pixels: total,
        };
    }

    let mut changed: u64 = 0;
    let mut sum: u64 = 0;
    let mut any = false;
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (u32::MAX, u32::MAX, 0u32, 0u32);
    let threshold = pixel_threshold as i32;
    for y in 0..before.height {
        for x in 0..before.width {
            let i = ((y * before.width + x) * 4) as usize;
            let dr = (before.rgba[i] as i32 - after.rgba[i] as i32).abs();
            let dg = (before.rgba[i + 1] as i32 - after.rgba[i + 1] as i32).abs();
            let db = (before.rgba[i + 2] as i32 - after.rgba[i + 2] as i32).abs();
            let d = dr.max(dg).max(db);
            sum += d as u64;
            if d >= threshold {
                changed += 1;
                if !any {
                    any = true;
                    min_x = x;
                    min_y = y;
                    max_x = x;
                    max_y = y;
                } else {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
    }
    FrameDiff {
        same_size: true,
        changed_ratio: changed as f32 / total as f32,
        mean_difference: sum as f32 / total as f32,
        changed_region: if any {
            Some(DiffRect {
                x: before.origin_x + min_x as i32,
                y: before.origin_y + min_y as i32,
                width: (max_x - min_x + 1) as i32,
                height: (max_y - min_y + 1) as i32,
            })
        } else {
            None
        },
        changed_pixels: changed,
        total_pixels: total,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, value: u8) -> ScreenImage {
        ScreenImage::new(w, h, 10, 20, vec![value; (w * h * 4) as usize])
    }

    fn image_from(rows: &[[u8; 4]]) -> ScreenImage {
        ScreenImage::new(rows.len() as u32, 1, 0, 0, rows.iter().flatten().copied().collect())
    }

    #[test]
    fn identical_frames_show_no_change() {
        let a = solid(10, 10, 100);
        let diff = compare(&a, &a, 16);
        assert!(diff.same_size);
        assert_eq!(diff.changed_pixels, 0);
        assert_eq!(diff.changed_ratio, 0.0);
        assert!(diff.changed_region.is_none());
        assert!(!diff.changed(0.001));
    }

    #[test]
    fn detects_changed_region_in_screen_coordinates() {
        let before = solid(10, 10, 0);
        let mut after = before.clone();
        // Change a 2x2 block at image (3,4) -> screen (13,24).
        for (x, y) in [(3, 4), (4, 4), (3, 5), (4, 5)] {
            let i = ((y * 10 + x) * 4) as usize;
            after.rgba[i] = 200;
        }
        let diff = compare(&before, &after, 16);
        assert_eq!(diff.changed_pixels, 4);
        assert!((diff.changed_ratio - 0.04).abs() < 1e-6);
        let region = diff.changed_region.clone().unwrap();
        assert_eq!((region.x, region.y, region.width, region.height), (13, 24, 2, 2));
        assert!(diff.changed(0.01));
        assert!(!diff.changed(0.5));
    }

    #[test]
    fn small_noise_below_threshold_is_ignored() {
        let before = solid(4, 4, 100);
        let mut after = before.clone();
        for px in after.rgba.chunks_exact_mut(4) {
            px[0] = 108;
        }
        let diff = compare(&before, &after, 16);
        assert_eq!(diff.changed_pixels, 0);
        assert!(diff.mean_difference > 0.0);
    }

    #[test]
    fn different_sizes_count_as_changed() {
        let diff = compare(&solid(4, 4, 0), &solid(5, 4, 0), 16);
        assert!(!diff.same_size);
        assert!(diff.changed(0.9));
        assert_eq!(diff.changed_region.unwrap().x, 10);
    }

    #[test]
    fn ignores_alpha_only_changes_and_reports_max_channel_difference() {
        let before = image_from(&[[10, 10, 10, 255], [0, 0, 0, 255]]);
        let after = image_from(&[[10, 10, 10, 0], [0, 0, 90, 255]]);
        let diff = compare(&before, &after, 16);
        assert_eq!(diff.changed_pixels, 1);
        assert_eq!(diff.changed_region.unwrap().x, 1);
    }
}
