//! Pictures as the models take them: 8-bit RGB, rows top to bottom.

use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use crate::AiError;

/// The largest side a picture may have (as `camstead-picture`'s `MAX_SIDE`).
pub const MAX_SIDE: usize = 8192;

/// An 8-bit RGB picture, `width * height * 3` bytes, rows top to bottom.
#[derive(Clone, PartialEq, Eq)]
pub struct Rgb {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl std::fmt::Debug for Rgb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Rgb({}x{})", self.width, self.height)
    }
}

impl Rgb {
    pub fn new(width: usize, height: usize, data: Vec<u8>) -> Result<Self, AiError> {
        let want = width
            .checked_mul(height)
            .and_then(|p| p.checked_mul(3))
            .ok_or_else(|| AiError::Picture("too large".into()))?;
        if width == 0 || height == 0 || data.len() != want {
            return Err(AiError::Picture(format!("{width}x{height} with {} bytes", data.len())));
        }
        Ok(Self { width, height, data })
    }

    /// A JPEG (a camera's snapshot, an event picture), read as RGB.
    pub fn from_jpeg(bytes: &[u8]) -> Result<Self, AiError> {
        let opts = DecoderOptions::default()
            .jpeg_set_out_colorspace(ColorSpace::RGB)
            .set_max_width(MAX_SIDE)
            .set_max_height(MAX_SIDE);
        let mut d = JpegDecoder::new_with_options(ZCursor::new(bytes), opts);
        let data = d.decode().map_err(|e| AiError::Picture(format!("{e:?}")))?;
        let (width, height) = d.dimensions().ok_or_else(|| AiError::Picture("no size".into()))?;
        Self::new(width, height, data)
    }

    fn px(&self, x: usize, y: usize) -> [f32; 3] {
        let i = (y * self.width + x) * 3;
        [f32::from(self.data[i]), f32::from(self.data[i + 1]), f32::from(self.data[i + 2])]
    }

    /// A bilinear sample at `(x, y)` in this picture's pixels (centres at
    /// `.5`), clamped to the edges.
    fn sample(&self, x: f32, y: f32) -> [f32; 3] {
        let fx = (x - 0.5).clamp(0.0, (self.width - 1) as f32);
        let fy = (y - 0.5).clamp(0.0, (self.height - 1) as f32);
        let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let (ax, ay) = (fx - x0 as f32, fy - y0 as f32);
        let (a, b, c, d) = (self.px(x0, y0), self.px(x1, y0), self.px(x0, y1), self.px(x1, y1));
        let mut out = [0.0; 3];
        for k in 0..3 {
            let top = a[k] + (b[k] - a[k]) * ax;
            let bottom = c[k] + (d[k] - c[k]) * ax;
            out[k] = top + (bottom - top) * ay;
        }
        out
    }

    /// The part `(left, top, width, height)` of this picture resized to
    /// `out_w × out_h` (bilinear, with a box pre-filter when shrinking a lot
    /// so small detail doesn't alias), as planar CHW floats through `map`.
    pub fn resize_planar(&self, crop: (f32, f32, f32, f32), out_w: usize, out_h: usize, map: impl Fn(usize, f32) -> f32) -> Vec<f32> {
        let (left, top, cw, ch) = crop;
        let sx = cw / out_w as f32;
        let sy = ch / out_h as f32;
        // Shrinking more than twice: average a few bilinear samples.
        let nx = (sx / 2.0).ceil().clamp(1.0, 4.0) as usize;
        let ny = (sy / 2.0).ceil().clamp(1.0, 4.0) as usize;
        let plane = out_w * out_h;
        let mut out = vec![0.0; plane * 3];
        for oy in 0..out_h {
            for ox in 0..out_w {
                let mut acc = [0.0f32; 3];
                for j in 0..ny {
                    for i in 0..nx {
                        let x = left + (ox as f32 + (i as f32 + 0.5) / nx as f32) * sx;
                        let y = top + (oy as f32 + (j as f32 + 0.5) / ny as f32) * sy;
                        let s = self.sample(x, y);
                        for k in 0..3 {
                            acc[k] += s[k];
                        }
                    }
                }
                let n = (nx * ny) as f32;
                for (k, a) in acc.iter().enumerate() {
                    out[k * plane + oy * out_w + ox] = map(k, a / n);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resize_keeps_a_flat_colour_and_its_channels_apart() {
        let pic = Rgb::new(8, 4, [10u8, 20, 30].repeat(32)).unwrap();
        let out = pic.resize_planar((0.0, 0.0, 8.0, 4.0), 3, 2, |_, v| v);
        assert_eq!(out.len(), 18);
        assert!(out[..6].iter().all(|v| (*v - 10.0).abs() < 1e-3));
        assert!(out[6..12].iter().all(|v| (*v - 20.0).abs() < 1e-3));
        assert!(out[12..].iter().all(|v| (*v - 30.0).abs() < 1e-3));
    }

    #[test]
    fn sizes_that_dont_match_their_bytes_are_refused() {
        assert!(Rgb::new(2, 2, vec![0; 11]).is_err());
        assert!(Rgb::new(0, 2, vec![]).is_err());
        assert!(Rgb::from_jpeg(b"not a jpeg").is_err());
    }
}
