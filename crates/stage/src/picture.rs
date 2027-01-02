//! The window's picture, sent only where it changed.

/// A picture as the system gives it: blue, green, red and one more byte a pixel, `row` bytes a line.
#[derive(Clone, Default)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub row: usize,
    pub bytes: Vec<u8>,
}

/// Left, top, width and height, in pixels.
pub type Area = [usize; 4];

/// The least area holding both.
pub fn both(a: Area, b: Area) -> Area {
    let (left, top) = (a[0].min(b[0]), a[1].min(b[1]));
    let (right, bottom) = (
        (a[0] + a[2]).max(b[0] + b[2]),
        (a[1] + a[3]).max(b[1] + b[3]),
    );
    [left, top, right - left, bottom - top]
}

impl Picture {
    fn line(&self, y: usize) -> &[u8] {
        &self.bytes[y * self.row..][..self.width * 4]
    }

    /// The least area holding all that differs from `was`; the whole of it when its size changed. `None`: nothing did.
    pub fn changed(&self, was: &Picture) -> Option<Area> {
        if (self.width, self.height) != (was.width, was.height) {
            return (self.width * self.height > 0).then_some([0, 0, self.width, self.height]);
        }
        let differs = |&y: &usize| self.line(y) != was.line(y);
        let top = (0..self.height).find(differs)?;
        let bottom = (top..self.height).rev().find(differs)?;
        let (mut left, mut right) = (self.width, 0);
        for y in top..=bottom {
            let pixels = || {
                let (now, was) = (
                    self.line(y).as_chunks::<4>().0,
                    was.line(y).as_chunks::<4>().0,
                );
                now.iter().zip(was).map(|(a, b)| a != b)
            };
            if let Some(x) = pixels().position(|d| d) {
                left = left.min(x);
                right = right.max(pixels().rposition(|d| d).unwrap_or(x));
            }
        }
        Some([left, top, right + 1 - left, bottom + 1 - top])
    }

    /// Puts `other` over it, its corner at `left` and `top`, as far as it fits.
    pub fn put(&mut self, other: &Picture, left: usize, top: usize) {
        let width = other.width.min(self.width.saturating_sub(left));
        for y in 0..other.height.min(self.height.saturating_sub(top)) {
            let to = &mut self.bytes[(top + y) * self.row + left * 4..][..width * 4];
            let from = &other.line(y)[..width * 4];
            for (to, from) in (to.as_chunks_mut::<4>().0.iter_mut()).zip(from.as_chunks::<4>().0) {
                // Its colours come already dimmed by how much of it is there.
                let rest = 255 - u32::from(from[3]);
                for (to, from) in to.iter_mut().zip(from) {
                    *to = (u32::from(*from) + u32::from(*to) * rest / 255).min(255) as u8;
                }
            }
        }
    }

    /// `area` of it at half its size, as a JPEG: a quarter of the pixels, for while a finger moves something.
    pub fn light(&self, [left, top, width, height]: Area, quality: u8) -> Option<Vec<u8>> {
        let (wide, tall) = (width.div_ceil(2), height.div_ceil(2));
        let mut half = Picture {
            width: wide,
            height: tall,
            row: wide * 4,
            bytes: Vec::with_capacity(wide * tall * 4),
        };
        for y in 0..tall {
            let line = |y: usize| &self.line(top + y.min(height - 1))[left * 4..][..width * 4];
            let (up, down) = (line(y * 2), line(y * 2 + 1));
            for x in 0..wide {
                let (a, b) = (x * 2 * 4, (x * 2 + 1).min(width - 1) * 4);
                half.bytes.extend((0..4).map(|i| {
                    let all = [up[a + i], up[b + i], down[a + i], down[b + i]];
                    (all.iter().map(|&p| u32::from(p)).sum::<u32>() / 4) as u8
                }));
            }
        }
        half.jpeg([0, 0, wide, tall], quality)
    }

    /// `area` of it as a JPEG.
    pub fn jpeg(&self, [left, top, width, height]: Area, quality: u8) -> Option<Vec<u8>> {
        let mut pixels = Vec::with_capacity(width * height * 4);
        for y in top..top + height {
            pixels.extend_from_slice(&self.line(y)[left * 4..][..width * 4]);
        }
        let mut out = Vec::new();
        jpeg_encoder::Encoder::new(&mut out, quality)
            .encode(
                &pixels,
                width.try_into().ok()?,
                height.try_into().ok()?,
                jpeg_encoder::ColorType::Bgra,
            )
            .ok()?;
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_goes_over_its_window() {
        let of = |size, pixel: [u8; 4]| Picture {
            width: size,
            height: size,
            row: size * 4,
            bytes: pixel.repeat(size * size),
        };
        let mut window = of(3, [100, 100, 100, 255]);
        // Half there, and out of the window on two sides.
        window.put(&of(2, [50, 0, 0, 128]), 2, 2);
        assert_eq!(window.bytes[..4], [100, 100, 100, 255]);
        assert_eq!(window.bytes[32..], [99, 49, 49, 255]);
    }

    #[test]
    fn only_what_changed_is_sent() {
        // Two bytes of padding a line, which are never looked at.
        let was = Picture {
            width: 5,
            height: 4,
            row: 22,
            bytes: vec![0; 88],
        };
        let mut now = was.clone();
        now.bytes[20] = 1;
        assert_eq!(now.changed(&was), None, "the padding");
        now.bytes[22 + 3 * 4] = 1;
        now.bytes[2 * 22 + 4] = 1;
        assert_eq!(now.changed(&was), Some([1, 1, 3, 2]));
        assert_eq!(now.changed(&Picture::default()), Some([0, 0, 5, 4]));
        assert!(
            now.light([1, 1, 3, 2], 75)
                .unwrap()
                .starts_with(&[0xFF, 0xD8])
        );
        assert!(
            now.jpeg([1, 1, 3, 2], 75)
                .unwrap()
                .starts_with(&[0xFF, 0xD8])
        );
    }
}
