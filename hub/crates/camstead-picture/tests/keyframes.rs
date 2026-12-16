//! Keyframes of ffmpeg's testsrc2 (never a camera's picture) to JPEGs, and
//! everything that isn't one refused without a panic.
//!
//! Fixtures (`tests/fixtures/`, made with ffmpeg 8 and libx264/libx265):
//! - `testsrc2-160x90-high.h264`: High profile (CABAC, 8×8 transforms),
//!   video range, no matrix said; a keyframe then a P frame. 90 rows are
//!   six macroblock rows cropped by 6.
//! - `testsrc2-160x90-full-bt709.h264`: Main profile, full range, BT.709;
//!   one keyframe.
//! - `testsrc2-64x64.h265`: one H.265 keyframe.

use std::sync::Arc;
use std::time::Instant;

use camstead_media::{VideoCodec, VideoFrame};
use camstead_picture::{Jpeg, MAX_SIDE, PictureError, from_frame, from_keyframe, jpeg};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;

const HIGH: &[u8] = include_bytes!("fixtures/testsrc2-160x90-high.h264");
const FULL_709: &[u8] = include_bytes!("fixtures/testsrc2-160x90-full-bt709.h264");
const H265: &[u8] = include_bytes!("fixtures/testsrc2-64x64.h265");

/// The bars along the bottom of testsrc2 at 160×90 (y 82), as ffmpeg
/// decodes the fixtures to RGB (`-pix_fmt rgb24`, which follows their range
/// and matrix): red, green, yellow, blue, magenta, cyan.
const BARS_HIGH: [(usize, [u8; 3]); 6] = [
    (12, [253, 0, 0]),
    (40, [0, 254, 0]),
    (66, [253, 253, 0]),
    (94, [0, 0, 254]),
    (120, [254, 0, 253]),
    (148, [0, 255, 255]),
];
const BARS_FULL_709: [(usize, [u8; 3]); 6] = [
    (12, [252, 0, 0]),
    (40, [0, 254, 0]),
    (66, [252, 252, 0]),
    (94, [0, 0, 251]),
    (120, [253, 0, 251]),
    (148, [0, 254, 254]),
];
/// JPEG at quality 85 with 4:2:0 chroma, in the middle of a flat bar. Read
/// as video range or BT.601, the full-range BT.709 red comes out 230 and
/// green's red 19: further off than this.
const TOLERANCE: u8 = 12;

fn nals(annexb: &[u8]) -> Vec<&[u8]> {
    camstead_media::mp4::annexb_nals(annexb)
}

fn with_start_codes(nals: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for n in nals {
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(n);
    }
    out
}

/// The stream's access units: parameter sets and SEI go with the picture
/// after them.
fn access_units(annexb: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut cur: Vec<&[u8]> = Vec::new();
    for nal in nals(annexb) {
        cur.push(nal);
        if matches!(nal[0] & 0x1f, 1 | 5) {
            out.push(with_start_codes(&cur));
            cur.clear();
        }
    }
    out
}

fn rgb_of(j: &Jpeg) -> (Vec<u8>, usize, usize) {
    let mut d = JpegDecoder::new(ZCursor::new(&j.bytes));
    let rgb = d.decode().expect("a JPEG that reads back");
    let info = d.info().expect("its header");
    (rgb, usize::from(info.width), usize::from(info.height))
}

fn assert_bars(j: &Jpeg, bars: &[(usize, [u8; 3])]) {
    let (rgb, w, h) = rgb_of(j);
    assert_eq!((w, h), (160, 90));
    for (x, want) in bars {
        let at = (82 * w + x) * 3;
        let got = &rgb[at..at + 3];
        for (g, e) in got.iter().zip(want) {
            assert!(g.abs_diff(*e) <= TOLERANCE, "x {x}: {got:?}, ffmpeg {want:?}");
        }
    }
}

#[test]
fn a_keyframe_becomes_a_jpeg_of_its_size() {
    let units = access_units(HIGH);
    assert_eq!(units.len(), 2, "a keyframe and a P frame");
    let started = Instant::now();
    let j = from_keyframe(&units[0]).expect("the keyframe decodes");
    assert_eq!((j.width, j.height), (160, 90), "cropped as the SPS says");
    assert_eq!(&j.bytes[..3], b"\xff\xd8\xff", "a JPEG");
    assert_bars(&j, &BARS_HIGH);
    eprintln!("160×90: {} bytes in {:?}", j.bytes.len(), started.elapsed());
}

#[test]
fn full_range_and_bt709_keep_their_colours() {
    let units = access_units(FULL_709);
    let j = from_keyframe(&units[0]).expect("the keyframe decodes");
    assert_eq!((j.width, j.height), (160, 90));
    assert_bars(&j, &BARS_FULL_709);
}

#[test]
fn a_frame_that_is_not_a_keyframe_is_refused() {
    let units = access_units(HIGH);
    assert_eq!(from_keyframe(&units[1]), Err(PictureError::NotAKeyframe("no SPS")));
    // With the parameter sets in front, still no IDR picture.
    let key = nals(&units[0]);
    let p = nals(&units[1]);
    let p_with_sets = with_start_codes(&[key[0], key[1], p[0]]);
    assert_eq!(from_keyframe(&p_with_sets), Err(PictureError::NotAKeyframe("no IDR picture")));
    // An IDR picture without its PPS.
    assert_eq!(
        from_keyframe(&with_start_codes(&[key[0], key[key.len() - 1]])),
        Err(PictureError::NotAKeyframe("no PPS"))
    );
}

#[test]
fn h265_is_refused() {
    assert_eq!(from_keyframe(H265), Err(PictureError::H265));
}

#[test]
fn garbage_is_an_error_not_a_panic() {
    assert_eq!(from_keyframe(&[]), Err(PictureError::NotAKeyframe("no NAL units")));
    assert_eq!(from_keyframe(&[0, 0, 1, 0, 0, 1]), Err(PictureError::NotAKeyframe("no NAL units")));
    let noise: Vec<u8> = (0u32..4096).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    assert!(from_keyframe(&noise).is_err());
    // Noise after real parameter sets and an IDR header: OpenH264 reads it
    // and says it's broken (no error concealment).
    let units = access_units(HIGH);
    let key = nals(&units[0]);
    let mut idr = key[key.len() - 1][..8].to_vec();
    idr.extend_from_slice(&noise);
    let r = from_keyframe(&with_start_codes(&[key[0], key[1], &idr]));
    assert!(matches!(r, Err(PictureError::Decode(_))), "{r:?}");
    // A keyframe cut short, in its slice or before it.
    let unit = &units[0];
    for cut in [unit.len() / 2, unit.len() - 40] {
        let r = from_keyframe(&unit[..cut]);
        assert!(matches!(r, Err(PictureError::Decode(_))), "cut at {cut}: {r:?}");
    }
    assert_eq!(from_keyframe(&unit[..60]), Err(PictureError::NotAKeyframe("no IDR picture")));
    // An SPS that stops early.
    assert_eq!(
        from_keyframe(&with_start_codes(&[&key[0][..5], key[1], key[key.len() - 1]])),
        Err(PictureError::NotAKeyframe("an SPS that doesn't read"))
    );
}

/// Bits for an SPS, MSB first, with Exp-Golomb codes.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    n: usize,
}

impl Bits {
    fn bit(&mut self, b: u32) -> &mut Self {
        if self.n.is_multiple_of(8) {
            self.out.push(0);
        }
        if b & 1 == 1 {
            *self.out.last_mut().unwrap() |= 0x80 >> (self.n % 8);
        }
        self.n += 1;
        self
    }

    fn bits(&mut self, v: u32, n: u32) -> &mut Self {
        for i in (0..n).rev() {
            self.bit(v >> i);
        }
        self
    }

    fn ue(&mut self, v: u32) -> &mut Self {
        let x = v + 1;
        let len = 32 - x.leading_zeros();
        self.bits(0, len - 1).bits(x, len)
    }
}

/// A Baseline SPS for a picture of `mbs_w` × `mbs_h` macroblocks.
fn sps(mbs_w: u32, mbs_h: u32) -> Vec<u8> {
    let mut b = Bits::default();
    b.bits(0x67, 8).bits(66, 8).bits(0, 8).bits(40, 8);
    b.ue(0).ue(0).ue(2).ue(1).bit(0); // id, frame_num, POC type 2, refs, gaps
    b.ue(mbs_w - 1).ue(mbs_h - 1).bit(1).bit(1).bit(0).bit(0); // size, frame_mbs_only, direct_8x8, no crop, no VUI
    b.bit(1); // stop bit
    b.out
}

#[test]
fn absurd_sizes_are_refused_before_decoding() {
    let units = access_units(HIGH);
    let key = nals(&units[0]);
    let (pps, idr) = (key[1], key[key.len() - 1]);
    // 16384 × 16384.
    let huge = sps(1024, 1024);
    assert_eq!(
        from_keyframe(&with_start_codes(&[&huge, pps, idr])),
        Err(PictureError::TooLarge {
            width: 16384,
            height: 16384
        })
    );
    // One side over the limit, the area fine.
    let wide = sps(MAX_SIDE / 16 + 1, 1);
    assert!(matches!(
        from_keyframe(&with_start_codes(&[&wide, pps, idr])),
        Err(PictureError::TooLarge { width: 8208, height: 16 })
    ));
    // A unit too large to take.
    let mut big = with_start_codes(&key);
    big.resize(camstead_picture::MAX_BYTES + 1, 0);
    assert!(matches!(from_keyframe(&big), Err(PictureError::TooManyBytes(_))));
}

fn frame(data: Vec<u8>, keyframe: bool, codec: VideoCodec) -> VideoFrame {
    VideoFrame {
        seq: 1,
        data: Arc::from(data),
        keyframe,
        ts90k: 0,
        received: Instant::now(),
        discontinuity: false,
        session: 1,
        codec,
    }
}

#[tokio::test]
async fn the_hub_s_frames_decode_on_a_blocking_thread_a_few_at_a_time() {
    let units = access_units(HIGH);
    // More at once than may run: the others wait their turn.
    let all = futures_join(
        (0..6)
            .map(|_| {
                let unit: Arc<[u8]> = Arc::from(units[0].clone());
                tokio::spawn(jpeg(unit))
            })
            .collect(),
    )
    .await;
    for j in all {
        assert_eq!(j.map(|j| (j.width, j.height)), Ok((160, 90)));
    }
    let key = frame(units[0].clone(), true, VideoCodec::H264);
    assert_eq!(from_frame(&key).await.map(|j| j.width), Ok(160));
    let p = frame(units[1].clone(), false, VideoCodec::H264);
    assert_eq!(from_frame(&p).await, Err(PictureError::NotAKeyframe("not a keyframe")));
    let hevc = frame(H265.to_vec(), true, VideoCodec::H265);
    assert_eq!(from_frame(&hevc).await, Err(PictureError::H265));
}

async fn futures_join(tasks: Vec<tokio::task::JoinHandle<Result<Jpeg, PictureError>>>) -> Vec<Result<Jpeg, PictureError>> {
    let mut out = Vec::new();
    for t in tasks {
        out.push(t.await.expect("the task"));
    }
    out
}
