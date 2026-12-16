//! Hub zones on real H.264 (ADR 0112): a test video made here with
//! OpenH264's encoder (a textured background and a bright box that moves
//! inside the zone, leaves, then moves outside it), decoded by
//! `MotionDecoder` and watched by the hub's `MotionDetector`; and privacy
//! zones checked on the JPEGs that come out. `tests/ffmpeg_zones.rs` does
//! the same with ffmpeg's test pattern.

use camstead_core::detection::MaskArea;
use camstead_core::motion::{GRID_H, GRID_W, MotionDetector};
use camstead_picture::zones::{MotionDecoder, mask_jpeg};
use openh264::encoder::Encoder;
use openh264::formats::YUVBuffer;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;

const W: usize = 640;
const H: usize = 360;
const FPS: u64 = 15;

/// Where the box is at frame `n` (its top-left pixel), if anywhere:
/// 1–4 s across the left half, 4–6 s gone, 6–10 s across the right half.
fn box_at(n: u64) -> Option<(usize, usize)> {
    let t = n * 1000 / FPS;
    match t {
        1000..4000 => Some((20 + ((t - 1000) as usize * 200 / 3000), 150)),
        6000..10000 => Some((380 + ((t - 6000) as usize * 200 / 4000), 150)),
        _ => None,
    }
}

fn picture(n: u64) -> YUVBuffer {
    let mut yuv = vec![128u8; W * H * 3 / 2];
    for y in 0..H {
        for x in 0..W {
            // A still scene with some texture.
            yuv[y * W + x] = (60 + ((x / 16 + y / 16) % 4) * 20) as u8;
        }
    }
    if let Some((bx, by)) = box_at(n) {
        for y in by..by + 48 {
            for x in bx..bx + 48 {
                yuv[y * W + x] = 235;
            }
        }
    }
    YUVBuffer::from_vec(yuv, W, H)
}

/// Annex B access units and whether each is a keyframe: a keyframe every
/// 2 s, as cameras send.
fn video(seconds: u64) -> Vec<(Vec<u8>, bool)> {
    let mut enc = Encoder::new().expect("encoder");
    (0..seconds * FPS)
        .map(|n| {
            if n % (2 * FPS) == 0 {
                enc.force_intra_frame();
            }
            let bits = enc.encode(&picture(n)).expect("encode").to_vec();
            let key = camstead_media::mp4::annexb_nals(&bits)
                .iter()
                .any(|u| u.first().map(|b| b & 0x1f) == Some(5));
            (bits, key)
        })
        .collect()
}

fn left_half() -> Vec<bool> {
    (0..GRID_W * GRID_H).map(|i| i % GRID_W < GRID_W / 2).collect()
}

/// When the detector says motion, in ms from the start.
fn watch(units: &[(Vec<u8>, bool)], keyframes_only: bool) -> Vec<u64> {
    let mut dec = MotionDecoder::new().unwrap();
    let mut det = MotionDetector::new(5, left_half(), keyframes_only);
    let mut active = Vec::new();
    for (n, (unit, key)) in units.iter().enumerate() {
        if keyframes_only && !key {
            continue;
        }
        let at = n as u64 * 1000 / FPS;
        let Some(grid) = dec.decode(unit, *key).expect("decodes") else {
            continue;
        };
        if det.wants(at) && det.push(at, &grid).active {
            active.push(at);
        }
    }
    active
}

#[test]
fn a_box_moving_inside_the_zone_is_motion_and_outside_it_is_not() {
    let units = video(10);
    assert!(units[0].1, "starts with a keyframe");
    let active = watch(&units, false);
    assert!(!active.is_empty(), "the box in the zone was seen");
    let first = active[0];
    assert!((1000..2000).contains(&first), "seen within a second of moving: {first} ms");
    // Held for 3 s after it left (4 s), then nothing while it moves on the
    // right, outside the zone.
    let last = *active.last().unwrap();
    assert!(last < 7_500, "the box outside the zone isn't motion: {active:?}");
    assert!(active.iter().all(|t| *t >= 1000), "nothing before it moved");
}

#[test]
fn keyframes_only_sees_it_later_and_still_not_outside() {
    let units = video(10);
    let active = watch(&units, true);
    // Keyframes at 0, 2, 4, 6, 8 s: the box shows on the one at 2 s.
    // Held a gap and a half (3 s): still on at 4 s, over by 6 s, and the
    // box on the right at 6 and 8 s isn't motion.
    assert_eq!(active, vec![2000, 4000]);
}

#[test]
fn a_p_frame_before_any_keyframe_is_skipped() {
    let units = video(1);
    let mut dec = MotionDecoder::new().unwrap();
    assert_eq!(dec.decode(&units[1].0, false).unwrap(), None);
    assert!(dec.decode(&units[0].0, true).unwrap().is_some());
    assert!(dec.decode(&units[1].0, false).unwrap().is_some());
    dec.reset();
    assert_eq!(dec.decode(&units[2].0, false).unwrap(), None, "after a gap, a keyframe first");
}

fn rgb(jpeg: &[u8]) -> (Vec<u8>, usize, usize) {
    let mut d = JpegDecoder::new(ZCursor::new(jpeg));
    let px = d.decode().expect("a JPEG that reads back");
    let info = d.info().unwrap();
    (px, usize::from(info.width), usize::from(info.height))
}

#[test]
fn privacy_zones_are_black_in_the_picture_and_the_rest_is_kept() {
    let units = video(2);
    // The keyframe at 0 s, as the hub makes a picture of it.
    let jpeg = camstead_picture::from_keyframe(&units[0].0).expect("a picture").bytes;
    let area = MaskArea {
        x: 0.5,
        y: 0.0,
        width: 0.5,
        height: 0.5,
    };
    let masked = mask_jpeg(&jpeg, &[area]).expect("masked");
    let (before, w, h) = rgb(&jpeg);
    let (after, w2, h2) = rgb(&masked);
    assert_eq!((w, h), (w2, h2), "the same size");
    let at = |px: &[u8], x: usize, y: usize| {
        let i = (y * w + x) * 3;
        [px[i], px[i + 1], px[i + 2]]
    };
    // Every pixel of the area is black (JPEG may ring by a level or two).
    for y in (0..h / 2).step_by(3) {
        for x in (w / 2..w).step_by(3) {
            let p = at(&after, x, y);
            assert!(p.iter().all(|c| *c <= 6), "({x}, {y}) is {p:?}");
        }
    }
    // Away from its edges, the rest is the picture as it was.
    let mut worst = 0i32;
    for y in (h / 2 + 8..h).step_by(5) {
        for x in (0..w / 2 - 8).step_by(5) {
            let (a, b) = (at(&before, x, y), at(&after, x, y));
            for c in 0..3 {
                worst = worst.max((i32::from(a[c]) - i32::from(b[c])).abs());
            }
        }
    }
    assert!(worst <= 12, "the unmasked part changed by {worst}");
}
