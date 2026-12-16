//! A JPEG from one H.264 keyframe (ADR 0106), for cameras with no picture
//! of their own: the RTSP presets without a picture address, ONVIF cameras
//! whose `GetSnapshotUri` gives nothing, plain RTSP. The hub decodes a
//! single keyframe when a picture is asked for, never a stream, and never
//! encodes video.
//!
//! - **Decoding:** Cisco's OpenH264 through the `openh264` crate, built
//!   from source (BSD-2-Clause; never its `libloading` feature, which loads
//!   Cisco's binary). A fresh decoder for each picture: a keyframe decodes
//!   on its own. H.265 isn't decoded ([`PictureError::H265`]).
//! - **Encoding:** `jpeg-encoder` (pure Rust), straight from the decoded
//!   planes: the picture's range and matrix (its SPS's video signal type,
//!   [`camstead_media::sps::video_signal`]) are turned into JPEG's full-range
//!   BT.601, so a full-range or BT.709 camera keeps its colours.
//! - **Bounds:** the size comes from the SPS before anything is decoded:
//!   at most [`MAX_SIDE`] a side and [`MAX_PIXELS`] (OpenH264's own limit,
//!   level 5.2's 36,864 macroblocks), and a unit of at most [`MAX_BYTES`].
//!   [`jpeg`] runs at most [`CONCURRENT`] at once, each on a blocking thread.
//!
//! Garbage, an H.265 unit or a frame that isn't a keyframe is an error,
//! never a panic: the hub's release build aborts on one.

use std::sync::Arc;

use camstead_media::sps::{self, VideoSignal};
use camstead_media::{VideoCodec, VideoFrame};
use jpeg_encoder::{Encoder, ImageBuffer, JpegColorType, SamplingFactor};
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use tokio::sync::Semaphore;

pub mod zones;

/// The longest side decoded.
pub const MAX_SIDE: u32 = 8192;
/// The most pixels decoded: 36,864 macroblocks (H.264 level 5.2, OpenH264's
/// limit), 4096 × 2304.
pub const MAX_PIXELS: u64 = 36_864 * 256;
/// The largest access unit taken (a 4K keyframe is 1–2 MB).
pub const MAX_BYTES: usize = 16 << 20;
/// Pictures decoded at once (each a blocking thread and up to ~30 MB at
/// the largest size).
pub const CONCURRENT: usize = 2;
/// JPEG quality: like the cameras' own pictures.
pub const QUALITY: u8 = 85;

static TURNS: Semaphore = Semaphore::const_new(CONCURRENT);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PictureError {
    #[error("not an H.264 keyframe: {0}")]
    NotAKeyframe(&'static str),
    #[error("H.265 pictures aren't decoded")]
    H265,
    #[error("a {width}×{height} picture is too large to decode")]
    TooLarge { width: u32, height: u32 },
    #[error("a {0}-byte unit is too large to decode")]
    TooManyBytes(usize),
    #[error("the keyframe didn't decode: {0}")]
    Decode(String),
    #[error("the JPEG wasn't written: {0}")]
    Encode(String),
    #[error("the picture's task stopped")]
    Stopped,
}

/// A picture, at the keyframe's own size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jpeg {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// What the keyframe's parameter sets say, checked before decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Keyframe {
    width: u32,
    height: u32,
    signal: VideoSignal,
}

/// An H.265 parameter set or IRAP picture's NAL header (layer 0,
/// temporal id 1): what an H.265 keyframe starts with.
fn h265_header(nal: &[u8]) -> bool {
    match nal {
        [first, 1, ..] if first & 0x81 == 0 => matches!(first >> 1, 16..=21 | 32..=34),
        _ => false,
    }
}

fn within(width: u32, height: u32) -> Result<(), PictureError> {
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE || u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(PictureError::TooLarge { width, height });
    }
    Ok(())
}

impl Keyframe {
    /// An Annex B access unit with its SPS, PPS and an IDR slice, of a
    /// size within bounds.
    fn check(annexb: &[u8]) -> Result<Self, PictureError> {
        if annexb.len() > MAX_BYTES {
            return Err(PictureError::TooManyBytes(annexb.len()));
        }
        let nals = camstead_media::mp4::annexb_nals(annexb);
        if nals.is_empty() {
            return Err(PictureError::NotAKeyframe("no NAL units"));
        }
        let kind = |n: &&[u8]| n.first().map(|b| b & 0x1f);
        let sps = nals.iter().find(|n| kind(n) == Some(7));
        let has_pps = nals.iter().any(|n| kind(n) == Some(8));
        let has_idr = nals.iter().any(|n| kind(n) == Some(5));
        // An H.265 keyframe's headers aren't H.264 parameter sets (its
        // IDR_N_LP reads as an H.264 PPS), so it fails the checks below
        // too; this names it.
        if sps.is_none() && nals.iter().any(|n| h265_header(n)) {
            return Err(PictureError::H265);
        }
        let Some(sps) = sps else {
            return Err(PictureError::NotAKeyframe("no SPS"));
        };
        if !has_pps {
            return Err(PictureError::NotAKeyframe("no PPS"));
        }
        if !has_idr {
            return Err(PictureError::NotAKeyframe("no IDR picture"));
        }
        let (width, height) = sps::dimensions(sps).ok_or(PictureError::NotAKeyframe("an SPS that doesn't read"))?;
        within(width, height)?;
        let signal = sps::video_signal(sps).unwrap_or(VideoSignal::UNSPECIFIED);
        Ok(Self { width, height, signal })
    }
}

/// The JPEG of an H.264 keyframe: Annex B, its SPS and PPS in front of the
/// IDR picture (what the hub's `VideoFrame` holds for a keyframe). Blocks
/// for as long as the decode takes (milliseconds for a sub stream, tens of
/// them for 4K): [`jpeg`] runs it on a blocking thread.
pub fn from_keyframe(annexb: &[u8]) -> Result<Jpeg, PictureError> {
    let key = Keyframe::check(annexb)?;
    let mut decoder = Decoder::new().map_err(|e| PictureError::Decode(e.to_string()))?;
    match decoder.decode(annexb) {
        Ok(Some(picture)) => return encode(&picture, key.signal),
        Ok(None) => {}
        Err(e) => return Err(PictureError::Decode(e.to_string())),
    }
    // A picture still in the decoder's buffer.
    let left = decoder.flush_remaining().map_err(|e| PictureError::Decode(e.to_string()))?;
    match left.first() {
        Some(picture) => encode(picture, key.signal),
        None => Err(PictureError::Decode("no picture came out".into())),
    }
}

/// [`from_keyframe`] on a blocking thread, at most [`CONCURRENT`] at once
/// (the others wait their turn). Checked before it waits, so garbage
/// costs nothing.
pub async fn jpeg(annexb: Arc<[u8]>) -> Result<Jpeg, PictureError> {
    Keyframe::check(&annexb)?;
    let turn = TURNS.acquire().await.map_err(|_| PictureError::Stopped)?;
    // The turn goes with the work: a caller that stops waiting (a timeout)
    // doesn't free it while the decode still runs.
    tokio::task::spawn_blocking(move || {
        let _turn = turn;
        from_keyframe(&annexb)
    })
    .await
    .map_err(|_| PictureError::Stopped)?
}

/// [`jpeg`] for one of the hub's frames: an H.264 keyframe.
pub async fn from_frame(frame: &VideoFrame) -> Result<Jpeg, PictureError> {
    if frame.codec != VideoCodec::H264 {
        return Err(PictureError::H265);
    }
    if !frame.keyframe {
        return Err(PictureError::NotAKeyframe("not a keyframe"));
    }
    jpeg(Arc::clone(&frame.data)).await
}

fn encode(picture: &impl YUVSource, signal: VideoSignal) -> Result<Jpeg, PictureError> {
    let (width, height) = picture.dimensions();
    let (w, h) = (u32::try_from(width).unwrap_or(u32::MAX), u32::try_from(height).unwrap_or(u32::MAX));
    within(w, h)?;
    let (y_stride, u_stride, v_stride) = picture.strides();
    let planes = Planes {
        y: picture.y(),
        u: picture.u(),
        v: picture.v(),
        y_stride,
        u_stride,
        v_stride,
        // Within MAX_SIDE, so they fit.
        width: u16::try_from(w).map_err(|_| PictureError::TooLarge { width: w, height: h })?,
        height: u16::try_from(h).map_err(|_| PictureError::TooLarge { width: w, height: h })?,
        colours: Colours::new(signal),
    };
    let mut bytes = Vec::with_capacity(width * height / 4);
    let mut encoder = Encoder::new(&mut bytes, QUALITY);
    encoder.set_sampling_factor(SamplingFactor::F_2_2);
    encoder.encode_image(planes).map_err(|e| PictureError::Encode(e.to_string()))?;
    Ok(Jpeg {
        bytes,
        width: w,
        height: h,
    })
}

/// From the camera's samples to JPEG's (JFIF: full-range BT.601).
#[derive(Debug, Clone)]
#[expect(clippy::large_enum_variant, reason = "one for each picture")]
enum Colours {
    /// BT.601 or unspecified (as ffmpeg takes it): only the range may change.
    Range { luma: [u8; 256], chroma: [u8; 256] },
    /// BT.709: through RGB, from the camera's range.
    Bt709 { full: bool },
}

fn clamp(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

impl Colours {
    fn new(signal: VideoSignal) -> Self {
        if signal.matrix == 1 {
            return Self::Bt709 { full: signal.full_range };
        }
        let mut luma = [0u8; 256];
        let mut chroma = [0u8; 256];
        for (i, (l, c)) in luma.iter_mut().zip(chroma.iter_mut()).enumerate() {
            let v = i as f32;
            if signal.full_range {
                (*l, *c) = (i as u8, i as u8);
            } else {
                *l = clamp((v - 16.0) * 255.0 / 219.0);
                *c = clamp((v - 128.0) * 255.0 / 224.0 + 128.0);
            }
        }
        Self::Range { luma, chroma }
    }

    fn jfif(&self, y: u8, cb: u8, cr: u8) -> (u8, u8, u8) {
        match self {
            Self::Range { luma, chroma } => (luma[usize::from(y)], chroma[usize::from(cb)], chroma[usize::from(cr)]),
            Self::Bt709 { full } => {
                let (y, cb, cr) = (f32::from(y), f32::from(cb) - 128.0, f32::from(cr) - 128.0);
                let (y, cb, cr) = if *full {
                    (y, cb, cr)
                } else {
                    ((y - 16.0) * 255.0 / 219.0, cb * 255.0 / 224.0, cr * 255.0 / 224.0)
                };
                let r = f32::from(clamp(y + 1.5748 * cr));
                let g = f32::from(clamp(y - 0.187_324 * cb - 0.468_124 * cr));
                let b = f32::from(clamp(y + 1.8556 * cb));
                (
                    clamp(0.299 * r + 0.587 * g + 0.114 * b),
                    clamp(-0.168_736 * r - 0.331_264 * g + 0.5 * b + 128.0),
                    clamp(0.5 * r - 0.418_688 * g - 0.081_312 * b + 128.0),
                )
            }
        }
    }
}

/// The decoded planes (4:2:0), row by row for the encoder.
struct Planes<'a> {
    y: &'a [u8],
    u: &'a [u8],
    v: &'a [u8],
    y_stride: usize,
    u_stride: usize,
    v_stride: usize,
    width: u16,
    height: u16,
    colours: Colours,
}

impl ImageBuffer for Planes<'_> {
    fn get_jpeg_color_type(&self) -> JpegColorType {
        JpegColorType::Ycbcr
    }

    fn width(&self) -> u16 {
        self.width
    }

    fn height(&self) -> u16 {
        self.height
    }

    fn fill_buffers(&self, row: u16, buffers: &mut [Vec<u8>; 4]) {
        let row = usize::from(row);
        let (luma, u_row, v_row) = (row * self.y_stride, (row / 2) * self.u_stride, (row / 2) * self.v_stride);
        // Reads past a short plane give black rather than a panic.
        let at = |plane: &[u8], i: usize, or: u8| plane.get(i).copied().unwrap_or(or);
        for x in 0..usize::from(self.width) {
            let (y, cb, cr) = self.colours.jfif(
                at(self.y, luma + x, 16),
                at(self.u, u_row + x / 2, 128),
                at(self.v, v_row + x / 2, 128),
            );
            buffers[0].push(y);
            buffers[1].push(cb);
            buffers[2].push(cr);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn h265_headers_are_told_apart() {
        // VPS, SPS, PPS, IDR_W_RADL, CRA.
        for first in [0x40u8, 0x42, 0x44, 0x26, 0x2a] {
            assert!(h265_header(&[first, 1, 0x0c]), "{first:#x}");
        }
        // H.264's SPS, PPS, IDR and a P slice aren't.
        for first in [0x67u8, 0x68, 0x65, 0x41] {
            assert!(!h265_header(&[first, 1, 0x0c]), "{first:#x}");
        }
    }

    #[test]
    fn sizes_are_bounded() {
        assert!(within(4096, 2304).is_ok());
        assert!(within(1, 1).is_ok());
        assert_eq!(within(0, 90), Err(PictureError::TooLarge { width: 0, height: 90 }));
        assert!(within(8192, 8192).is_err(), "over 36,864 macroblocks");
        assert!(within(8193, 16).is_err(), "a side too long");
    }

    #[test]
    fn video_range_becomes_jpeg_range() {
        let c = Colours::new(VideoSignal::UNSPECIFIED);
        assert_eq!(c.jfif(16, 128, 128), (0, 128, 128));
        assert_eq!(c.jfif(235, 16, 240), (255, 1, 255), "16 and 240 are the ends of video chroma");
        assert_eq!(c.jfif(255, 0, 255), (255, 0, 255), "past them, clamped");
        let full = Colours::new(VideoSignal {
            full_range: true,
            matrix: 6,
        });
        assert_eq!(full.jfif(16, 100, 200), (16, 100, 200));
        // BT.709 grey stays grey, its white white.
        let hd = Colours::new(VideoSignal {
            full_range: false,
            matrix: 1,
        });
        assert_eq!(hd.jfif(126, 128, 128), (128, 128, 128));
        assert_eq!(hd.jfif(235, 128, 128), (255, 128, 128));
    }
}
