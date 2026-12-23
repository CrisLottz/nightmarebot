//! Screenshots of one window, scaled down and encoded as PNG for the model.
//!
//! The window paints itself into a bitmap (`PrintWindow` with full content), so the picture is
//! of that window only, even when another window covers part of it: what is on top (a password
//! manager, a chat) never reaches the model. Copying the screen instead (`BitBlt`) is the
//! fallback for the rare window that paints nothing, only while that window is in front, and
//! with what other windows cover of it painted black.
//! Wayfinder's own overlay never shows up: its windows are excluded from capture.

use anyhow::{Result, bail};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, HBITMAP, HDC, ReleaseDC, SRCCOPY,
    SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowRect, PW_RENDERFULLCONTENT,
};

use crate::uia::{self, ForegroundWindow, Rect, Shown};

/// Captures what `window` shows inside its visible frame, as the window paints it.
pub fn capture_window(window: &ForegroundWindow) -> Result<Image> {
    // The window paints itself, so one that does not answer would never be done.
    uia::check_responding(window.hwnd)?;
    let hwnd = HWND(window.hwnd as *mut _);
    let painted = unsafe { painted_by_window(hwnd, window.rect) };
    match painted {
        Ok(image) if !image.is_black() => Ok(image),
        other => {
            if unsafe { GetForegroundWindow() } != hwnd {
                bail!(
                    "\"{}\" did not paint itself for the screenshot; bring it to the front and try again",
                    window.title
                );
            }
            if let Err(e) = other {
                log::warn!("the window did not paint itself ({e:#}); copying the screen");
            }
            let covering = covering(window.hwnd, &uia::shown_windows(), &|w| {
                uia::owners(w).iter().any(|o| o.hwnd == window.hwnd)
            });
            let image = monitor_without(window.rect, &covering)?;
            if !covering.is_empty() && image.is_black() {
                bail!("other windows cover the window, which does not paint itself");
            }
            Ok(image)
        }
    }
}

/// What to paint black in a copy of the screen meant to show only `target`: every window above
/// it in `shown` (front first), except its own dialogs and menus (`owned`) and the overlays that
/// everything shows through, which would black out the whole of it.
fn covering(
    target: isize,
    shown: &[Shown],
    owned: &dyn Fn(&ForegroundWindow) -> bool,
) -> Vec<(Rect, bool)> {
    shown
        .iter()
        .take_while(|w| w.window.hwnd != target)
        .filter(|w| !w.see_through && !owned(&w.window))
        .map(|w| (w.window.rect, true))
        .collect()
}

/// The window paints its whole rectangle (borders included) into a bitmap; the visible frame
/// is cut out of it.
unsafe fn painted_by_window(hwnd: HWND, visible: Rect) -> Result<Image> {
    let mut full = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut full)? };
    let full: Rect = full.into();
    if full.is_empty() || visible.is_empty() {
        bail!("the window has no size");
    }
    let (fw, fh) = (full.width(), full.height());
    let bgra = unsafe {
        with_bitmap(fw, fh, |memory, _| {
            if !PrintWindow(hwnd, memory, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool() {
                bail!("PrintWindow failed");
            }
            Ok(())
        })?
    };
    // The visible frame inside the full rectangle, clamped to it.
    let left = (visible.left - full.left).clamp(0, fw);
    let top = (visible.top - full.top).clamp(0, fh);
    let right = (visible.right - full.left).clamp(left, fw);
    let bottom = (visible.bottom - full.top).clamp(top, fh);
    let (w, h) = (right - left, bottom - top);
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for y in top..bottom {
        let row = &bgra[((y * fw + left) * 4) as usize..((y * fw + right) * 4) as usize];
        rgb.extend(
            row.as_chunks::<4>()
                .0
                .iter()
                .flat_map(|&[b, g, r, _]| [r, g, b]),
        );
    }
    Ok(Image {
        width: w as u32,
        height: h as u32,
        rgb,
    })
}

/// An RGB image, 3 bytes per pixel, rows top to bottom.
#[derive(Debug, Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

/// The rectangles of the monitors, left to right (physical pixels).
pub fn monitors() -> Vec<Rect> {
    unsafe extern "system" fn visit(
        _: windows::Win32::Graphics::Gdi::HMONITOR,
        _: HDC,
        rect: *mut RECT,
        data: windows::Win32::Foundation::LPARAM,
    ) -> windows::core::BOOL {
        unsafe {
            let found = &mut *(data.0 as *mut Vec<Rect>);
            if let Some(r) = rect.as_ref() {
                found.push(Rect::from(*r));
            }
            windows::core::BOOL(1)
        }
    }
    let mut found: Vec<Rect> = Vec::new();
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::EnumDisplayMonitors(
            None,
            None,
            Some(visit),
            windows::Win32::Foundation::LPARAM(&mut found as *mut Vec<Rect> as isize),
        );
    }
    found.sort_by_key(|r| (r.left, r.top));
    found
}

/// What one monitor (or any part of the screen) shows, with what `hidden` windows show of
/// themselves painted black. `windows` are the windows on screen front first, each with whether
/// it is to be hidden: a hidden window covered by another one hides nothing of it.
pub fn monitor_without(monitor: Rect, windows: &[(Rect, bool)]) -> Result<Image> {
    let mut image = capture(monitor)?;
    let mask = hidden_pixels(monitor, windows);
    for (i, hidden) in mask.iter().enumerate() {
        if *hidden {
            image.rgb[i * 3..i * 3 + 3].fill(0);
        }
    }
    Ok(image)
}

/// Which pixels of `monitor` show a hidden window: the windows are laid from the back to the
/// front, so the one on top owns each pixel.
fn hidden_pixels(monitor: Rect, windows: &[(Rect, bool)]) -> Vec<bool> {
    let (w, h) = (
        monitor.width().max(0) as usize,
        monitor.height().max(0) as usize,
    );
    let mut mask = vec![false; w * h];
    for (rect, hidden) in windows.iter().rev() {
        let left = rect.left.max(monitor.left);
        let right = rect.right.min(monitor.right);
        let top = rect.top.max(monitor.top);
        let bottom = rect.bottom.min(monitor.bottom);
        if left >= right || top >= bottom {
            continue;
        }
        for y in top..bottom {
            let row = (y - monitor.top) as usize * w;
            mask[row + (left - monitor.left) as usize..row + (right - monitor.left) as usize]
                .fill(*hidden);
        }
    }
    mask
}

/// What the screen shows in `rect` (physical pixels): whatever is on top there, except
/// Wayfinder's own overlay, whose windows are excluded from capture.
pub fn screen_area(rect: Rect) -> Result<Image> {
    capture(rect)
}

/// Copies a rectangle of the screen, in physical pixels: whatever is on top there.
fn capture(rect: Rect) -> Result<Image> {
    if rect.is_empty() {
        bail!("nothing to capture: the rectangle is empty");
    }
    let (w, h) = (rect.width(), rect.height());
    let bgra = unsafe {
        with_bitmap(w, h, |memory, screen| {
            BitBlt(
                memory,
                0,
                0,
                w,
                h,
                Some(screen),
                rect.left,
                rect.top,
                SRCCOPY,
            )?;
            Ok(())
        })?
    };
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

/// A `w`×`h` bitmap selected into a memory DC for `paint`, then read back as BGRA rows.
unsafe fn with_bitmap(
    w: i32,
    h: i32,
    paint: impl FnOnce(HDC, HDC) -> Result<()>,
) -> Result<Vec<u8>> {
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap: HBITMAP = CreateCompatibleBitmap(screen, w, h);
        let previous = SelectObject(memory, bitmap.into());
        let painted = paint(memory, screen);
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
        painted?;
        if lines != h {
            bail!("the capture returned {lines} of {h} rows");
        }
    }
    Ok(bgra)
}

impl Image {
    /// Some windows paint nothing for `PrintWindow`: all black.
    pub fn is_black(&self) -> bool {
        self.rgb.iter().all(|&v| v == 0)
    }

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

    #[test]
    fn a_private_window_is_hidden_only_where_it_shows() {
        let r = |l, t, rr, b| Rect {
            left: l,
            top: t,
            right: rr,
            bottom: b,
        };
        let monitor = r(0, 0, 10, 10);
        // Front first: a window on the left half, over a private one that fills the monitor.
        let windows = [(r(0, 0, 5, 10), false), (r(0, 0, 10, 10), true)];
        let mask = hidden_pixels(monitor, &windows);
        assert!(!mask[0], "covered by the window in front");
        assert!(mask[7], "the private window shows on the right");
        // On another monitor it hides nothing here.
        let mask = hidden_pixels(monitor, &[(r(20, 0, 30, 10), true)]);
        assert!(mask.iter().all(|h| !h));
    }

    #[test]
    fn a_copy_of_the_screen_leaves_out_what_covers_the_window() {
        let r = |l, t, rr, b| Rect {
            left: l,
            top: t,
            right: rr,
            bottom: b,
        };
        let shown = |hwnd: isize, rect: Rect, see_through: bool| Shown {
            window: ForegroundWindow {
                hwnd,
                title: String::new(),
                process: "app.exe".into(),
                app: "app.exe".into(),
                rect,
                vm: None,
            },
            covers: !see_through,
            see_through,
        };
        let windows = [
            shown(1, r(0, 0, 100, 100), true),    // an overlay over everything
            shown(2, r(80, 80, 100, 100), false), // a notification, always on top
            shown(3, r(20, 20, 40, 40), false),   // the window's own dialog
            shown(4, r(0, 0, 100, 100), false),   // the window
            shown(5, r(0, 0, 100, 100), false),   // behind it
        ];
        assert_eq!(
            covering(4, &windows, &|w| w.hwnd == 3),
            [(r(80, 80, 100, 100), true)]
        );
        let mask = hidden_pixels(r(0, 0, 100, 100), &covering(4, &windows, &|w| w.hwnd == 3));
        assert!(mask[90 * 100 + 90] && !mask[0] && !mask[30 * 100 + 30]);
    }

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
