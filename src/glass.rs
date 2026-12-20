//! Frosted glass for the caption: what is behind it, blurred, under a tint dark enough to read
//! white text on.
//!
//! The overlay copies the screen behind the caption (its own windows are excluded from capture,
//! so they are never in the copy), blurs it and draws it inside the caption's shape. The copy
//! lives in memory only while the caption is shown: it is never written or sent anywhere.

/// Blurs premultiplied RGBA pixels in place: `passes` box blurs of `radius`, across and then
/// down, which together come close to a Gaussian blur. Edges repeat their last pixel.
pub fn blur(rgba: &mut [u8], width: usize, height: usize, radius: usize, passes: usize) {
    if width == 0 || height == 0 || radius == 0 || rgba.len() < width * height * 4 {
        return;
    }
    let mut line = Vec::new();
    for _ in 0..passes {
        for y in 0..height {
            let row = y * width * 4;
            box_line(rgba, row, 4, width, radius, &mut line);
        }
        for x in 0..width {
            box_line(rgba, x * 4, width * 4, height, radius, &mut line);
        }
    }
}

/// One box blur along a line of `len` pixels starting at byte `start`, `stride` bytes apart.
fn box_line(
    rgba: &mut [u8],
    start: usize,
    stride: usize,
    len: usize,
    radius: usize,
    line: &mut Vec<[u8; 4]>,
) {
    line.clear();
    line.extend((0..len).map(|i| {
        let p = start + i * stride;
        [rgba[p], rgba[p + 1], rgba[p + 2], rgba[p + 3]]
    }));
    let at = |i: isize| line[i.clamp(0, len as isize - 1) as usize];
    let window = (2 * radius + 1) as u32;
    let mut sum = [0u32; 4];
    for i in -(radius as isize)..=(radius as isize) {
        let px = at(i);
        for c in 0..4 {
            sum[c] += px[c] as u32;
        }
    }
    for i in 0..len {
        let p = start + i * stride;
        for c in 0..4 {
            rgba[p + c] = ((sum[c] + window / 2) / window) as u8;
        }
        let gone = at(i as isize - radius as isize);
        let next = at(i as isize + radius as isize + 1);
        for c in 0..4 {
            sum[c] = sum[c] + next[c] as u32 - gone[c] as u32;
        }
    }
}

/// Makes a blurred backdrop look like acrylic glass rather than mud: colors a third richer, and a
/// faint fixed grain that also hides the banding of smooth gradients. Opaque RGBA.
pub fn vivid(rgba: &mut [u8]) {
    for (i, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let [r, g, b] = [px[0] as f32, px[1] as f32, px[2] as f32];
        let gray = 0.299 * r + 0.587 * g + 0.114 * b;
        // A cheap hash of the position: the same grain on every frame, so it does not crawl.
        let grain = ((i as u32).wrapping_mul(2_654_435_761) >> 29) as f32 - 3.5;
        for (c, value) in px.iter_mut().take(3).zip([r, g, b]) {
            *c = (gray + (value - gray) * 1.35 + grain)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
    }
}

/// How much light a color gives (relative luminance, 0 black to 1 white), from sRGB bytes.
pub fn luminance([r, g, b]: [u8; 3]) -> f32 {
    let linear = |c: u8| {
        let c = c as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// The tint's color: a deep blue-black.
pub const TINT: [u8; 3] = [14, 16, 26];

/// The most light the glass may let through under the text: white text then keeps a contrast
/// of at least 4.5:1 (WCAG AA), with room for the sheen at the top.
const MOST_LIGHT: f32 = 0.13;

/// How opaque the tint must be over a backdrop whose brightest point has `brightest` luminance,
/// so white text stays readable: thin over a dark desktop, so it looks like glass, nearly solid
/// over a white page.
pub fn tint_alpha(brightest: f32) -> f32 {
    let tint = luminance(TINT);
    let needed = if brightest <= MOST_LIGHT {
        0.0
    } else {
        (brightest - MOST_LIGHT) / (brightest - tint)
    };
    needed.clamp(0.42, 0.9)
}

/// The contrast between white text and a background of luminance `background`.
pub fn contrast_with_white(background: f32) -> f32 {
    1.05 / (background + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_color_stays_the_same_and_a_point_spreads() {
        let (w, h) = (9, 7);
        let mut flat = [40u8, 80, 120, 255].repeat(w * h);
        blur(&mut flat, w, h, 2, 3);
        assert!(flat.chunks(4).all(|p| p == [40, 80, 120, 255]));

        let mut dot = vec![0u8; w * h * 4];
        let centre = (3 * w + 4) * 4;
        dot[centre..centre + 4].copy_from_slice(&[255, 255, 255, 255]);
        blur(&mut dot, w, h, 1, 1);
        assert!(dot[centre] < 255, "the point is spread out");
        assert!(dot[centre + 4] > 0, "onto its neighbours");
        assert_eq!(dot[0], 0, "but not to the far corner");
    }

    #[test]
    fn colors_get_richer_and_grays_stay_gray() {
        let mut px = [120u8, 120, 120, 255, 200, 100, 100, 255];
        vivid(&mut px);
        assert!(
            px[0].abs_diff(px[1]) <= 1 && px[1].abs_diff(px[2]) <= 1,
            "gray stays gray"
        );
        assert!(
            px[4] > 200 && px[5] < 100,
            "red gets redder: {:?}",
            &px[4..7]
        );
        assert_eq!(px[7], 255, "alpha is left alone");
    }

    #[test]
    fn white_text_stays_readable_over_any_backdrop() {
        for brightest in [0.0, 0.05, 0.2, 0.5, 0.8, 1.0] {
            let a = tint_alpha(brightest);
            let under_text = brightest * (1.0 - a) + luminance(TINT) * a;
            assert!(
                contrast_with_white(under_text) >= 4.5,
                "over {brightest}: alpha {a}, contrast {}",
                contrast_with_white(under_text)
            );
        }
        assert!(tint_alpha(0.02) < 0.5, "a dark desktop still shows through");
        assert!(tint_alpha(1.0) > 0.8, "a white page is darkened a lot");
    }
}
