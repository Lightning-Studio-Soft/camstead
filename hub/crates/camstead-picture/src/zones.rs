//! What hub zones need from pictures (ADR 0112):
//! - [`MotionDecoder`]: a camera's H.264 stream decoded frame by frame (or
//!   keyframe by keyframe) into the motion detector's luma grids;
//! - [`mask_jpeg`]: a JPEG with privacy zones painted black.

use camstead_core::detection::MaskArea;
use camstead_core::motion::LumaGrid;
use jpeg_encoder::{ColorType, Encoder};
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use crate::{MAX_BYTES, MAX_SIDE, PictureError, QUALITY, within};

/// One camera's stream, decoded in order. Frames must come in the order
/// the camera sent them from a keyframe on; after a gap, start again at a
/// keyframe ([`MotionDecoder::reset`]).
pub struct MotionDecoder {
    decoder: Decoder,
    /// A keyframe was decoded since the last reset: P frames may follow.
    started: bool,
}

impl MotionDecoder {
    pub fn new() -> Result<Self, PictureError> {
        Ok(Self {
            decoder: Decoder::new().map_err(|e| PictureError::Decode(e.to_string()))?,
            started: false,
        })
    }

    /// Frames were lost: wait for the next keyframe.
    pub fn reset(&mut self) {
        self.started = false;
    }

    /// Decodes one access unit (Annex B); its luma grid when a picture came
    /// out. A P frame before any keyframe is skipped (`Ok(None)`). A
    /// keyframe's size is checked against the bounds before it's decoded.
    pub fn decode(&mut self, annexb: &[u8], keyframe: bool) -> Result<Option<LumaGrid>, PictureError> {
        if annexb.len() > MAX_BYTES {
            return Err(PictureError::TooManyBytes(annexb.len()));
        }
        if keyframe {
            crate::Keyframe::check(annexb)?;
            self.started = true;
        } else if !self.started {
            return Ok(None);
        }
        match self.decoder.decode(annexb) {
            Ok(Some(p)) => {
                let (w, h) = p.dimensions();
                let (ys, _, _) = p.strides();
                Ok(LumaGrid::from_luma(p.y(), w, h, ys))
            }
            Ok(None) => Ok(None),
            Err(e) => {
                self.started = false;
                Err(PictureError::Decode(e.to_string()))
            }
        }
    }
}

/// The pixel rectangle of an area on a `width × height` picture: whole
/// pixels, rounded outwards, so nothing of the area shows at its edges.
pub fn pixel_rect(area: &MaskArea, width: usize, height: usize) -> (usize, usize, usize, usize) {
    let (w, h) = (width as f64, height as f64);
    let left = ((area.x * w).floor().max(0.0) as usize).min(width);
    let top = ((area.y * h).floor().max(0.0) as usize).min(height);
    let right = (((area.x + area.width) * w).ceil().max(0.0) as usize).min(width);
    let bottom = (((area.y + area.height) * h).ceil().max(0.0) as usize).min(height);
    (left, top, right.max(left), bottom.max(top))
}

/// Paints `areas` black on an RGB picture (3 bytes a pixel, row by row).
pub fn paint_rgb(rgb: &mut [u8], width: usize, height: usize, areas: &[MaskArea]) {
    for area in areas {
        let (left, top, right, bottom) = pixel_rect(area, width, height);
        for row in top..bottom {
            let start = (row * width + left) * 3;
            let end = (row * width + right) * 3;
            if let Some(line) = rgb.get_mut(start..end) {
                line.fill(0);
            }
        }
    }
}

/// `jpeg` with `areas` painted black, encoded again at the hub's
/// [`QUALITY`]. Nothing to paint: the same bytes. An error rather than the
/// picture unmasked: the caller serves nothing.
pub fn mask_jpeg(jpeg: &[u8], areas: &[MaskArea]) -> Result<Vec<u8>, PictureError> {
    if areas.is_empty() {
        return Ok(jpeg.to_vec());
    }
    if jpeg.len() > MAX_BYTES {
        return Err(PictureError::TooManyBytes(jpeg.len()));
    }
    let side = MAX_SIDE as usize;
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGB)
        .set_max_width(side)
        .set_max_height(side);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    decoder.decode_headers().map_err(|e| PictureError::Decode(e.to_string()))?;
    let info = decoder.info().ok_or_else(|| PictureError::Decode("no size".into()))?;
    let (width, height) = (usize::from(info.width), usize::from(info.height));
    within(u32::from(info.width), u32::from(info.height))?;
    let mut rgb = decoder.decode().map_err(|e| PictureError::Decode(e.to_string()))?;
    if rgb.len() < width * height * 3 {
        return Err(PictureError::Decode("a short picture".into()));
    }
    paint_rgb(&mut rgb, width, height, areas);
    let mut out = Vec::with_capacity(jpeg.len());
    Encoder::new(&mut out, QUALITY)
        .encode(&rgb, info.width, info.height, ColorType::Rgb)
        .map_err(|e| PictureError::Encode(e.to_string()))?;
    Ok(out)
}

/// [`mask_jpeg`] on a blocking thread.
pub async fn mask(jpeg: std::sync::Arc<[u8]>, areas: Vec<MaskArea>) -> Result<Vec<u8>, PictureError> {
    tokio::task::spawn_blocking(move || mask_jpeg(&jpeg, &areas))
        .await
        .map_err(|_| PictureError::Stopped)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_round_outwards_and_stay_inside() {
        let a = MaskArea {
            x: 0.1,
            y: 0.25,
            width: 0.3,
            height: 0.5,
        };
        assert_eq!(pixel_rect(&a, 640, 360), (64, 90, 256, 270));
        let edge = MaskArea {
            x: 0.9,
            y: 0.9,
            width: 0.1 + 1e-9,
            height: 0.1,
        };
        assert_eq!(pixel_rect(&edge, 10, 10), (9, 9, 10, 10));
        let odd = MaskArea {
            x: 0.33,
            y: 0.0,
            width: 0.01,
            height: 1.0,
        };
        let (l, _, r, _) = pixel_rect(&odd, 100, 10);
        assert!(l <= 33 && r >= 34, "a thin area still covers its pixels");
    }

    #[test]
    fn painting_blacks_out_only_the_area() {
        let (w, h) = (8, 4);
        let mut rgb = vec![200u8; w * h * 3];
        let a = MaskArea {
            x: 0.5,
            y: 0.5,
            width: 0.5,
            height: 0.5,
        };
        paint_rgb(&mut rgb, w, h, &[a]);
        let px = |x: usize, y: usize| &rgb[(y * w + x) * 3..(y * w + x) * 3 + 3];
        assert_eq!(px(4, 2), &[0, 0, 0]);
        assert_eq!(px(7, 3), &[0, 0, 0]);
        assert_eq!(px(3, 2), &[200, 200, 200]);
        assert_eq!(px(4, 1), &[200, 200, 200]);
    }

    #[test]
    fn garbage_is_an_error_not_a_picture() {
        let a = MaskArea {
            x: 0.0,
            y: 0.0,
            width: 0.5,
            height: 0.5,
        };
        assert!(mask_jpeg(b"not a jpeg", &[a]).is_err());
        assert_eq!(mask_jpeg(b"anything", &[]).unwrap(), b"anything", "nothing to mask");
    }
}
