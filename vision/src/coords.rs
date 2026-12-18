//! Coordinate mapping between screenshot pixels and virtual-screen pixels.

use nexus_core::ScreenImage;

/// Convert image pixel coordinates to virtual-screen coordinates.
pub fn image_to_screen(image: &ScreenImage, x: u32, y: u32) -> Option<(i32, i32)> {
    if x < image.width && y < image.height {
        Some((image.origin_x + x as i32, image.origin_y + y as i32))
    } else {
        None
    }
}

/// Convert virtual-screen coordinates to image pixel coordinates.
pub fn screen_to_image(image: &ScreenImage, sx: i32, sy: i32) -> Option<(u32, u32)> {
    let x = sx - image.origin_x;
    let y = sy - image.origin_y;
    if x >= 0 && y >= 0 && (x as u32) < image.width && (y as u32) < image.height {
        Some((x as u32, y as u32))
    } else {
        None
    }
}

/// Crop a region given in virtual-screen coordinates. Returns `None` when the
/// region does not overlap the image.
pub fn crop_screen_region(image: &ScreenImage, x: i32, y: i32, width: u32, height: u32) -> Option<ScreenImage> {
    if width == 0 || height == 0 {
        return None;
    }
    let (ix, iy) = screen_to_image(image, x, y)?;
    let w = width.min(image.width - ix);
    let h = height.min(image.height - iy);
    if w == 0 || h == 0 {
        return None;
    }
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for row in iy..iy + h {
        let start = ((row * image.width + ix) * 4) as usize;
        rgba.extend_from_slice(&image.rgba[start..start + (w * 4) as usize]);
    }
    Some(ScreenImage::new(w, h, x, y, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image() -> ScreenImage {
        // 4x2 image placed at screen position (-100, 50).
        let mut rgba = Vec::new();
        for i in 0..8u8 {
            rgba.extend_from_slice(&[i, i, i, 255]);
        }
        ScreenImage::new(4, 2, -100, 50, rgba)
    }

    #[test]
    fn maps_between_image_and_screen() {
        let img = image();
        assert_eq!(image_to_screen(&img, 0, 0), Some((-100, 50)));
        assert_eq!(image_to_screen(&img, 3, 1), Some((-97, 51)));
        assert_eq!(image_to_screen(&img, 4, 0), None);
        assert_eq!(screen_to_image(&img, -100, 50), Some((0, 0)));
        assert_eq!(screen_to_image(&img, -99, 51), Some((1, 1)));
        assert_eq!(screen_to_image(&img, -101, 50), None);
        assert_eq!(screen_to_image(&img, -96, 50), None);
    }

    #[test]
    fn crops_a_region() {
        let img = image();
        let cropped = crop_screen_region(&img, -99, 50, 2, 2).unwrap();
        assert_eq!((cropped.width, cropped.height), (2, 2));
        assert_eq!((cropped.origin_x, cropped.origin_y), (-99, 50));
        assert_eq!(cropped.pixel(0, 0), Some([1, 1, 1, 255]));
        assert_eq!(cropped.pixel(1, 1), Some([6, 6, 6, 255]));
        // Clipped at the right edge.
        let clipped = crop_screen_region(&img, -98, 50, 100, 100).unwrap();
        assert_eq!((clipped.width, clipped.height), (2, 2));
        assert!(crop_screen_region(&img, 500, 500, 10, 10).is_none());
        assert!(crop_screen_region(&img, -100, 50, 0, 10).is_none());
    }
}
