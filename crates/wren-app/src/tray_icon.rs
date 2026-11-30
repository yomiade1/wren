//! Tray icon images: the app icon scaled down, with a badge for the state. Pure RGBA
//! arithmetic so it can be tested; the tray hands the pixels to Windows.

/// Side of the tray icon in pixels. Windows scales it for the taskbar's DPI.
pub const SIZE: u32 = 32;

/// What the tray icon shows besides the bird.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Badge {
    /// Ready.
    None,
    /// Listening or transcribing: a rose dot.
    Recording,
    /// Paused: the bird is greyed out, with a grey dot.
    Paused,
    /// Dictation does not work (key, engine or microphone): an amber dot.
    Problem,
}

/// Scales straight-alpha RGBA `src` (`width` x `height`) to `size` x `size` by averaging
/// each source block, weighting colour by alpha so transparent edges do not darken.
pub fn downscale(src: &[u8], width: u32, height: u32, size: u32) -> Vec<u8> {
    let mut out = vec![0u8; (size * size * 4) as usize];
    if width == 0 || height == 0 || src.len() < (width * height * 4) as usize {
        return out;
    }
    for oy in 0..size {
        let y0 = oy * height / size;
        let y1 = ((oy + 1) * height / size).max(y0 + 1).min(height);
        for ox in 0..size {
            let x0 = ox * width / size;
            let x1 = ((ox + 1) * width / size).max(x0 + 1).min(width);
            let (mut r, mut g, mut b, mut a, mut n) = (0u64, 0u64, 0u64, 0u64, 0u64);
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = ((y * width + x) * 4) as usize;
                    let alpha = u64::from(src[i + 3]);
                    r += u64::from(src[i]) * alpha;
                    g += u64::from(src[i + 1]) * alpha;
                    b += u64::from(src[i + 2]) * alpha;
                    a += alpha;
                    n += 1;
                }
            }
            let o = ((oy * size + ox) * 4) as usize;
            if let (Some(r), Some(g), Some(b)) =
                (r.checked_div(a), g.checked_div(a), b.checked_div(a))
            {
                out[o] = r as u8;
                out[o + 1] = g as u8;
                out[o + 2] = b as u8;
                out[o + 3] = (a / n.max(1)) as u8;
            }
        }
    }
    out
}

/// Draws `badge` onto a `size` x `size` RGBA icon in place.
pub fn apply(pixels: &mut [u8], size: u32, badge: Badge) {
    let colour = match badge {
        Badge::None => return,
        Badge::Recording => [0xe8, 0x2a, 0x63],
        Badge::Paused => {
            grey_out(pixels);
            [0x8a, 0x82, 0x8e]
        }
        Badge::Problem => [0xf0, 0x9a, 0x1a],
    };
    let s = size as f32;
    let radius = s * 0.24;
    let ring = s * 0.07;
    let (cx, cy) = (s - radius - ring, s - radius - ring);
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let d = (dx * dx + dy * dy).sqrt();
            let i = ((y * size + x) * 4) as usize;
            // A white ring keeps the dot visible on dark and light taskbars.
            let ring_cover = (radius + ring + 0.5 - d).clamp(0.0, 1.0);
            if ring_cover > 0.0 {
                blend(&mut pixels[i..i + 4], [0xff, 0xff, 0xff], ring_cover);
            }
            let dot_cover = (radius + 0.5 - d).clamp(0.0, 1.0);
            if dot_cover > 0.0 {
                blend(&mut pixels[i..i + 4], colour, dot_cover);
            }
        }
    }
}

/// The tray icon for `badge`, from the app icon's RGBA.
pub fn render(app_icon: &[u8], width: u32, height: u32, badge: Badge) -> Vec<u8> {
    let mut pixels = downscale(app_icon, width, height, SIZE);
    apply(&mut pixels, SIZE, badge);
    pixels
}

fn grey_out(pixels: &mut [u8]) {
    for px in pixels.as_chunks_mut::<4>().0 {
        let luma = (u32::from(px[0]) * 30 + u32::from(px[1]) * 59 + u32::from(px[2]) * 11) / 100;
        let grey = (luma as u8 / 2).saturating_add(64);
        px[0] = grey;
        px[1] = grey;
        px[2] = grey;
        px[3] = (u32::from(px[3]) * 3 / 4) as u8;
    }
}

/// Paints `colour` over straight-alpha `px` with coverage `cover`.
fn blend(px: &mut [u8], colour: [u8; 3], cover: f32) {
    let below_a = f32::from(px[3]) / 255.0;
    let out_a = cover + below_a * (1.0 - cover);
    if out_a <= 0.0 {
        return;
    }
    for c in 0..3 {
        let below = f32::from(px[c]) * below_a * (1.0 - cover);
        px[c] = ((f32::from(colour[c]) * cover + below) / out_a).round() as u8;
    }
    px[3] = (out_a * 255.0).round() as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        rgba.repeat((w * h) as usize)
    }

    fn pixel(p: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        [p[i], p[i + 1], p[i + 2], p[i + 3]]
    }

    #[test]
    fn downscale_keeps_colour_and_ignores_transparent_pixels() {
        // Left half opaque blue, right half transparent black.
        let (w, h) = (64, 64);
        let mut src = Vec::new();
        for _y in 0..h {
            for x in 0..w {
                src.extend_from_slice(if x < 32 {
                    &[0, 0, 255, 255]
                } else {
                    &[0, 0, 0, 0]
                });
            }
        }
        let out = downscale(&src, w, h, 2);
        assert_eq!(pixel(&out, 2, 0, 0), [0, 0, 255, 255]);
        assert_eq!(pixel(&out, 2, 1, 1)[3], 0);
        // A block half covered keeps full blue, half alpha.
        let out = downscale(&src, w, h, 1);
        assert_eq!(pixel(&out, 1, 0, 0), [0, 0, 255, 127]);
    }

    #[test]
    fn short_or_empty_input_gives_a_transparent_icon() {
        assert!(downscale(&[1, 2, 3], 4, 4, 8).iter().all(|b| *b == 0));
        assert!(downscale(&[], 0, 0, 8).iter().all(|b| *b == 0));
    }

    #[test]
    fn each_badge_draws_its_own_colour_in_the_corner() {
        let icon = solid(64, 64, [20, 120, 60, 255]);
        let plain = render(&icon, 64, 64, Badge::None);
        let dot = (SIZE - 9, SIZE - 9);
        assert_eq!(pixel(&plain, SIZE, dot.0, dot.1), [20, 120, 60, 255]);

        let rec = render(&icon, 64, 64, Badge::Recording);
        assert_eq!(pixel(&rec, SIZE, dot.0, dot.1), [0xe8, 0x2a, 0x63, 255]);
        // The top-left is untouched.
        assert_eq!(pixel(&rec, SIZE, 2, 2), [20, 120, 60, 255]);

        let problem = render(&icon, 64, 64, Badge::Problem);
        assert_eq!(pixel(&problem, SIZE, dot.0, dot.1), [0xf0, 0x9a, 0x1a, 255]);

        let paused = render(&icon, 64, 64, Badge::Paused);
        let corner = pixel(&paused, SIZE, 2, 2);
        assert_eq!(corner[0], corner[1]);
        assert_eq!(corner[1], corner[2]);
        assert!(corner[3] < 255);
    }

    #[test]
    fn the_badge_shows_on_a_transparent_icon() {
        let icon = solid(32, 32, [0, 0, 0, 0]);
        let rec = render(&icon, 32, 32, Badge::Recording);
        assert_eq!(pixel(&rec, SIZE, SIZE - 9, SIZE - 9)[3], 255);
    }
}
