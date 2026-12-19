//! Screenshots of a screen rectangle, scaled down and encoded as PNG for the model.
//!
//! GDI's `BitBlt` from the screen reads the composited desktop. It takes a few tens of
//! milliseconds at 1080p, which is nothing next to the model's time, and needs no extra setup.
//! NightmareBot's own overlay never shows up: its windows are excluded from capture.

use anyhow::{Result, bail};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
};

use crate::uia::Rect;

/// An RGB image, 3 bytes per pixel, rows top to bottom.
#[derive(Debug, Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

/// Captures a rectangle of the screen, in physical pixels.
pub fn capture(rect: Rect) -> Result<Image> {
    if rect.is_empty() {
        bail!("nothing to capture: the rectangle is empty");
    }
    let (w, h) = (rect.width(), rect.height());
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let previous = SelectObject(memory, bitmap.into());
        let copied = BitBlt(
            memory,
            0,
            0,
            w,
            h,
            Some(screen),
            rect.left,
            rect.top,
            SRCCOPY,
        );
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // negative: rows top to bottom
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let lines = GetDIBits(
            memory,
            bitmap,
            0,
            h as u32,
            Some(bgra.as_mut_ptr() as *mut _),
            &mut info,
            DIB_RGB_COLORS,
        );
        SelectObject(memory, previous);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        copied?;
        if lines != h {
            bail!("the screen capture returned {lines} of {h} rows");
        }
    }
    let rgb = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[b, g, r, _]| [r, g, b])
        .collect();
    Ok(Image {
        width: w as u32,
        height: h as u32,
        rgb,
    })
}

impl Image {
    /// Scales the image down so its longest side is at most `max_side`, averaging the pixels each
    /// output pixel covers (a box filter keeps small text readable better than skipping pixels).
    pub fn fit(&self, max_side: u32) -> Image {
        let longest = self.width.max(self.height);
        if longest <= max_side || max_side == 0 {
            return self.clone();
        }
        let scale = max_side as f64 / longest as f64;
        let nw = ((self.width as f64 * scale).round() as u32).max(1);
        let nh = ((self.height as f64 * scale).round() as u32).max(1);
        let mut out = vec![0u8; (nw * nh * 3) as usize];
        for oy in 0..nh {
            let y0 = (oy as u64 * self.height as u64 / nh as u64) as u32;
            let y1 =
                (((oy + 1) as u64 * self.height as u64).div_ceil(nh as u64) as u32).max(y0 + 1);
            for ox in 0..nw {
                let x0 = (ox as u64 * self.width as u64 / nw as u64) as u32;
                let x1 =
                    (((ox + 1) as u64 * self.width as u64).div_ceil(nw as u64) as u32).max(x0 + 1);
                let mut sum = [0u32; 3];
                for y in y0..y1.min(self.height) {
                    let row = (y * self.width) as usize * 3;
                    for x in x0..x1.min(self.width) {
                        let i = row + x as usize * 3;
                        sum[0] += self.rgb[i] as u32;
                        sum[1] += self.rgb[i + 1] as u32;
                        sum[2] += self.rgb[i + 2] as u32;
                    }
                }
                let n = (y1.min(self.height) - y0) * (x1.min(self.width) - x0);
                let o = ((oy * nw + ox) * 3) as usize;
                for c in 0..3 {
                    out[o + c] = (sum[c] / n.max(1)) as u8;
                }
            }
        }
        Image {
            width: nw,
            height: nh,
            rgb: out,
        }
    }

    pub fn to_png(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&self.rgb)?;
        writer.finish()?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, color: [u8; 3]) -> Image {
        Image {
            width,
            height,
            rgb: color.repeat((width * height) as usize),
        }
    }

    #[test]
    fn small_images_are_left_alone() {
        let img = solid(100, 50, [1, 2, 3]);
        let fitted = img.fit(1280);
        assert_eq!((fitted.width, fitted.height), (100, 50));
    }

    #[test]
    fn the_longest_side_is_scaled_to_the_limit_keeping_the_ratio() {
        let fitted = solid(1920, 1080, [10, 20, 30]).fit(1280);
        assert_eq!((fitted.width, fitted.height), (1280, 720));
        assert_eq!(&fitted.rgb[..3], &[10, 20, 30]);
    }

    #[test]
    fn scaling_averages_the_pixels() {
        // A 2×1 image, black and white, scaled to 1×1 is mid grey.
        let img = Image {
            width: 2,
            height: 1,
            rgb: vec![0, 0, 0, 255, 255, 255],
        };
        let fitted = img.fit(1);
        assert_eq!(fitted.rgb, vec![127, 127, 127]);
    }

    #[test]
    fn png_has_the_signature() {
        let png = solid(4, 4, [255, 0, 0]).to_png().unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }
}
