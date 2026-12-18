//! RGBA screen image shared by the computer and vision modules.

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenImage {
    pub width: u32,
    pub height: u32,
    /// X of the top-left pixel in virtual-screen coordinates.
    pub origin_x: i32,
    /// Y of the top-left pixel in virtual-screen coordinates.
    pub origin_y: i32,
    /// Row-major RGBA pixels, 4 bytes per pixel.
    pub rgba: Vec<u8>,
}

impl ScreenImage {
    pub fn new(width: u32, height: u32, origin_x: i32, origin_y: i32, rgba: Vec<u8>) -> Self {
        Self {
            width,
            height,
            origin_x,
            origin_y,
            rgba,
        }
    }

    pub fn is_valid(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self.rgba.len() == self.width as usize * self.height as usize * 4
    }

    /// Pixel at image coordinates (not screen coordinates).
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        Some([self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]])
    }

    /// Encode the image as PNG bytes.
    pub fn png_bytes(&self) -> Result<Vec<u8>, String> {
        if !self.is_valid() {
            return Err("The screen image has an invalid size.".to_string());
        }
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
            writer.write_image_data(&self.rgba).map_err(|e| e.to_string())?;
        }
        Ok(out)
    }

    /// Encode the image as a `data:image/png;base64,...` URL for the UI.
    pub fn data_url(&self) -> Result<String, String> {
        let png = self.png_bytes()?;
        Ok(format!("data:image/png;base64,{}", STANDARD.encode(png)))
    }
}
