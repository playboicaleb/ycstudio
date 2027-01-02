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
            now.jpeg([1, 1, 3, 2], 75)
                .unwrap()
                .starts_with(&[0xFF, 0xD8])
        );
    }
}
