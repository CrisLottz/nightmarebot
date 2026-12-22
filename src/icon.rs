//! The tray icon, drawn at runtime so it needs no image file: a ring with a dot, the same mark
//! the overlay draws on screen. Its colour says what Wayfinder is doing. Windows use the
//! program's own icon, the logo `build.rs` puts into it.

use anyhow::{Context, Result};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, GetDC, ReleaseDC,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, HICON, ICONINFO, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, SM_CXICON,
    SM_CXSMICON,
};
use windows::core::PCWSTR;

pub const IDLE: [u8; 4] = [255, 61, 127, 255];
pub const LISTENING: [u8; 4] = [255, 77, 77, 255];
pub const THINKING: [u8; 4] = [255, 176, 32, 255];
pub const DOING: [u8; 4] = [64, 200, 170, 255];

/// The size Windows uses for small icons at the system's scale.
pub fn small_icon_size() -> u32 {
    let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) };
    if size > 0 { size as u32 } else { 16 }
}

/// The program's own icon (id 1, put into it by `build.rs`) at the size Windows uses for a
/// window (`big`) or for its title bar and taskbar button; `None` in a build without it.
pub fn program(big: bool) -> Option<HICON> {
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        let metric = if big { SM_CXICON } else { SM_CXSMICON };
        let size = GetSystemMetricsForDpi(metric, GetDpiForSystem());
        let id = PCWSTR(std::ptr::without_provenance(1)); // MAKEINTRESOURCEW(1)
        let handle = LoadImageW(
            Some(instance.into()),
            id,
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        )
        .ok()?;
        Some(HICON(handle.0))
    }
}

/// The icon's pixels: straight (not premultiplied) RGBA, row by row.
pub fn draw(rgba: [u8; 4], size: u32) -> Vec<u8> {
    let mut pixmap = Pixmap::new(size, size).expect("icon size is not zero");
    let s = size as f32;
    let mut paint = Paint {
        anti_alias: true,
        ..Default::default()
    };
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    let stroke = Stroke {
        width: (s * 0.14).max(1.5),
        ..Default::default()
    };
    if let Some(ring) = PathBuilder::from_circle(s / 2.0, s / 2.0, s * 0.38) {
        pixmap.stroke_path(&ring, &paint, &stroke, Transform::identity(), None);
    }
    if let Some(dot) = PathBuilder::from_circle(s / 2.0, s / 2.0, s * 0.15) {
        pixmap.fill_path(&dot, &paint, FillRule::Winding, Transform::identity(), None);
    }
    pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect()
}

pub fn make(rgba: [u8; 4]) -> Result<HICON> {
    let size = small_icon_size();
    let pixels = draw(rgba, size);
    unsafe {
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32), // top-down rows
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let info = BITMAPINFO {
            bmiHeader: header,
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let screen = GetDC(None);
        let color = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0);
        ReleaseDC(None, screen);
        let color = color.context("creating the icon bitmap")?;
        let out = std::slice::from_raw_parts_mut(bits as *mut u8, pixels.len());
        for (dst, src) in out
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(pixels.as_chunks::<4>().0)
        {
            *dst = [src[2], src[1], src[0], src[3]]; // BGRA
        }
        // The alpha channel does the masking; the mask only has to exist.
        let mask_bits = vec![0u8; size.div_ceil(16) as usize * 2 * size as usize];
        let mask = CreateBitmap(
            size as i32,
            size as i32,
            1,
            1,
            Some(mask_bits.as_ptr() as *const _),
        );
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        });
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon.context("creating the tray icon")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_is_a_ring_with_a_dot() {
        let px = draw(IDLE, 32);
        let alpha = |x: usize, y: usize| px[(y * 32 + x) * 4 + 3];
        assert_eq!(alpha(16, 16), 255, "the dot");
        assert_eq!(alpha(16, 4), 255, "the ring");
        assert_eq!(alpha(16, 9), 0, "the gap between them");
        assert_eq!(alpha(0, 0), 0, "the corner");
        assert_eq!(&px[(16 * 32 + 16) * 4..][..3], &IDLE[..3]);
    }
}
