//! The hub's own motion detection (ADR 0112): what a camera's sub stream
//! shows, as a [`LumaGrid`] of block averages, against a slowly updated
//! background. Pure and clock-free: each picture comes with its time.
//! `camstead-picture` makes the grids from decoded H.264.

use crate::hub_zones::{Position, SENSITIVITY_MAX, SENSITIVITY_MIN, UNIT};

/// The grid's blocks across and down (any picture's shape).
pub const GRID_W: usize = 64;
pub const GRID_H: usize = 36;
/// Pictures analysed at most this often (pictures in between are skipped).
pub const ANALYSE_EVERY_MS: u64 = 200;
/// Motion ends this long after the last picture that had any.
pub const HOLD_MS: u64 = 3_000;
/// Over this share of all blocks changed at once is light (a lamp, the
/// infrared switching, exposure), not motion.
pub const LIGHT_CHANGE: f64 = 0.5;

/// A picture's luma averaged into [`GRID_W`] × [`GRID_H`] blocks, row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LumaGrid {
    pub cells: Vec<u8>,
}

impl LumaGrid {
    /// From a luma plane (`stride` bytes a row). Every other pixel and row
    /// is read: enough for an average, half the work.
    pub fn from_luma(y: &[u8], width: usize, height: usize, stride: usize) -> Option<Self> {
        if width < GRID_W || height < GRID_H || stride < width || y.len() < stride * (height - 1) + width {
            return None;
        }
        let mut sums = vec![0u32; GRID_W * GRID_H];
        let mut counts = vec![0u32; GRID_W * GRID_H];
        // Block of each column, worked out once.
        let cols: Vec<usize> = (0..width).map(|x| x * GRID_W / width).collect();
        for row in (0..height).step_by(2) {
            let line = &y[row * stride..row * stride + width];
            let base = (row * GRID_H / height) * GRID_W;
            for x in (0..width).step_by(2) {
                let i = base + cols[x];
                sums[i] += u32::from(line[x]);
                counts[i] += 1;
            }
        }
        let cells = sums
            .iter()
            .zip(&counts)
            .map(|(s, c)| if *c == 0 { 0 } else { (s / c) as u8 })
            .collect();
        Some(Self { cells })
    }
}

/// What one analysed picture showed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Analysis {
    /// Motion in the zone now (held [`HOLD_MS`] after the last).
    pub active: bool,
    /// Blocks changed in the zone in this picture.
    pub changed: usize,
    /// The picture was taken as a change of light.
    pub light: bool,
    /// Around the changed blocks in the zone, when there were enough.
    pub area: Option<Position>,
}

/// One camera's detector.
#[derive(Debug, Clone)]
pub struct MotionDetector {
    background: Vec<f32>,
    mask: Vec<bool>,
    threshold: f32,
    min_blocks: usize,
    /// Pictures in a row with motion needed to start.
    confirm: u32,
    streak: u32,
    active: bool,
    last_motion: Option<u64>,
    last_analysed: Option<u64>,
    hold: u64,
    keyframes_only: bool,
}

/// A block differs from the background by more than this (luma levels):
/// sensitivity 10 → 5, 1 → 32.
pub fn threshold(sensitivity: u8) -> f32 {
    let s = sensitivity.clamp(SENSITIVITY_MIN, SENSITIVITY_MAX);
    32.0 - f32::from(s - SENSITIVITY_MIN) * 3.0
}

/// Changed blocks in the zone that make motion: sensitivity 10 → 1, 1 → 12.
pub fn min_blocks(sensitivity: u8) -> usize {
    let s = usize::from(sensitivity.clamp(SENSITIVITY_MIN, SENSITIVITY_MAX));
    12 - (s - 1) * 11 / 9
}

impl MotionDetector {
    /// `mask`: [`GRID_W`] × [`GRID_H`] blocks, true where motion counts
    /// (`Zone::block_mask`). `keyframes_only`: pictures come seconds apart,
    /// so one with motion is enough and motion is held one and a half gaps.
    pub fn new(sensitivity: u8, mask: Vec<bool>, keyframes_only: bool) -> Self {
        let mask = if mask.len() == GRID_W * GRID_H {
            mask
        } else {
            vec![true; GRID_W * GRID_H]
        };
        Self {
            background: Vec::new(),
            mask,
            threshold: threshold(sensitivity),
            min_blocks: min_blocks(sensitivity),
            confirm: if keyframes_only { 1 } else { 2 },
            streak: 0,
            active: false,
            last_motion: None,
            last_analysed: None,
            hold: HOLD_MS,
            keyframes_only,
        }
    }

    pub fn active(&self) -> bool {
        self.active
    }

    /// When motion was last seen in the zone (the picture's time).
    pub fn last_motion(&self) -> Option<u64> {
        self.last_motion
    }

    /// Whether a picture at `at_ms` would be analysed ([`ANALYSE_EVERY_MS`]).
    pub fn wants(&self, at_ms: u64) -> bool {
        self.last_analysed
            .is_none_or(|last| at_ms < last || at_ms >= last + ANALYSE_EVERY_MS)
    }

    /// Ends motion held past its time with no picture (a stalled stream).
    pub fn tick(&mut self, now_ms: u64) -> bool {
        if self.active && self.last_motion.is_some_and(|t| now_ms >= t + self.hold) {
            self.active = false;
            self.streak = 0;
        }
        self.active
    }

    /// Analyses one picture taken at `at_ms`.
    pub fn push(&mut self, at_ms: u64, grid: &LumaGrid) -> Analysis {
        // Keyframes come seconds apart: motion is held one and a half gaps.
        if self.keyframes_only
            && let Some(last) = self.last_analysed
        {
            self.hold = HOLD_MS.max(at_ms.saturating_sub(last) * 3 / 2);
        }
        self.last_analysed = Some(at_ms);
        if grid.cells.len() != GRID_W * GRID_H {
            return Analysis {
                active: self.tick(at_ms),
                ..Analysis::default()
            };
        }
        if self.background.len() != grid.cells.len() {
            self.background = grid.cells.iter().map(|v| f32::from(*v)).collect();
            return Analysis {
                active: self.tick(at_ms),
                ..Analysis::default()
            };
        }
        let changed: Vec<bool> = grid
            .cells
            .iter()
            .zip(&self.background)
            .map(|(v, b)| (f32::from(*v) - b).abs() > self.threshold)
            .collect();
        let all = changed.iter().filter(|c| **c).count();
        if all as f64 > LIGHT_CHANGE * changed.len() as f64 {
            // A change of light: start again from this picture.
            self.background = grid.cells.iter().map(|v| f32::from(*v)).collect();
            self.streak = 0;
            return Analysis {
                active: self.tick(at_ms),
                light: true,
                ..Analysis::default()
            };
        }
        // The background follows slowly, and more slowly where something
        // moves, so a parked car becomes background in a minute or so.
        for ((b, v), c) in self.background.iter_mut().zip(&grid.cells).zip(&changed) {
            let rate = if *c { 0.02 } else { 0.1 };
            *b += (f32::from(*v) - *b) * rate;
        }
        let (mut n, mut left, mut top, mut right, mut bottom) = (0usize, GRID_W, GRID_H, 0usize, 0usize);
        for (i, c) in changed.iter().enumerate() {
            if *c && self.mask[i] {
                let (x, y) = (i % GRID_W, i / GRID_W);
                n += 1;
                left = left.min(x);
                top = top.min(y);
                right = right.max(x + 1);
                bottom = bottom.max(y + 1);
            }
        }
        let moving = n >= self.min_blocks;
        let area = moving.then(|| Position {
            kind: crate::api::Detection::Motion,
            x: (left * usize::from(UNIT) / GRID_W) as u16,
            y: (top * usize::from(UNIT) / GRID_H) as u16,
            width: ((right - left) * usize::from(UNIT) / GRID_W) as u16,
            height: ((bottom - top) * usize::from(UNIT) / GRID_H) as u16,
            score: None,
        });
        if moving {
            self.streak += 1;
            if self.streak >= self.confirm {
                self.active = true;
                self.last_motion = Some(at_ms);
            }
        } else {
            self.streak = 0;
        }
        Analysis {
            active: self.tick(at_ms),
            changed: n,
            light: false,
            area,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grey picture with a bright square of `side` blocks at `(bx, by)`.
    fn picture(bx: usize, by: usize, side: usize) -> LumaGrid {
        let mut cells = vec![100u8; GRID_W * GRID_H];
        for y in by..(by + side).min(GRID_H) {
            for x in bx..(bx + side).min(GRID_W) {
                cells[y * GRID_W + x] = 200;
            }
        }
        LumaGrid { cells }
    }

    fn left_half() -> Vec<bool> {
        (0..GRID_W * GRID_H).map(|i| i % GRID_W < GRID_W / 2).collect()
    }

    #[test]
    fn sensitivity_sets_the_threshold_and_the_size() {
        assert_eq!(threshold(10), 5.0);
        assert_eq!(threshold(1), 32.0);
        assert_eq!(threshold(0), 32.0, "clamped");
        assert_eq!(min_blocks(10), 1);
        assert_eq!(min_blocks(1), 12);
        assert!(min_blocks(5) > min_blocks(6));
    }

    #[test]
    fn grids_average_the_luma() {
        let (w, h) = (128, 72);
        let mut y = vec![0u8; w * h];
        for row in 0..h {
            for x in 0..w {
                y[row * w + x] = if x < w / 2 { 50 } else { 150 };
            }
        }
        let g = LumaGrid::from_luma(&y, w, h, w).unwrap();
        assert_eq!(g.cells.len(), GRID_W * GRID_H);
        assert_eq!(g.cells[0], 50);
        assert_eq!(g.cells[GRID_W - 1], 150);
        assert!(LumaGrid::from_luma(&y, 32, 16, 32).is_none(), "smaller than the grid");
        assert!(LumaGrid::from_luma(&y[..10], w, h, w).is_none(), "a short plane");
    }

    #[test]
    fn motion_inside_the_zone_starts_and_ends() {
        let mut d = MotionDetector::new(5, left_half(), false);
        let still = picture(0, 0, 0);
        let mut t = 0;
        for _ in 0..5 {
            assert!(!d.push(t, &still).active);
            t += 200;
        }
        // A square moving in the left half: two pictures to start.
        assert!(!d.push(t, &picture(5, 10, 4)).active);
        t += 200;
        let a = d.push(t, &picture(7, 10, 4));
        assert!(a.active && a.changed >= min_blocks(5));
        let area = a.area.unwrap();
        assert!(area.x < UNIT / 2 && area.width > 0);
        // Still again: held for HOLD_MS, then over.
        t += 200;
        assert!(d.push(t, &still).active);
        t += HOLD_MS;
        assert!(!d.push(t, &still).active);
    }

    #[test]
    fn motion_outside_the_zone_or_under_privacy_is_ignored() {
        let mut d = MotionDetector::new(10, left_half(), false);
        d.push(0, &picture(0, 0, 0));
        for (i, x) in [40usize, 44, 48, 52].iter().enumerate() {
            let a = d.push(200 * (i as u64 + 1), &picture(*x, 10, 6));
            assert!(!a.active && a.changed == 0, "the right half isn't the zone");
        }
    }

    #[test]
    fn light_changes_are_not_motion() {
        let mut d = MotionDetector::new(10, vec![true; GRID_W * GRID_H], false);
        d.push(0, &picture(0, 0, 0));
        let lit = LumaGrid {
            cells: vec![180u8; GRID_W * GRID_H],
        };
        for t in [200, 400, 600] {
            let a = d.push(t, &lit);
            assert!(!a.active);
        }
        assert!(!d.active(), "the background follows the light");
    }

    #[test]
    fn keyframes_only_starts_on_one_picture_and_holds_longer() {
        let mut d = MotionDetector::new(5, vec![true; GRID_W * GRID_H], true);
        d.push(0, &picture(0, 0, 0));
        assert!(d.push(2_000, &picture(10, 10, 4)).active);
        assert!(d.push(4_000, &picture(0, 0, 0)).active);
        // Held one and a half gaps (3 s) after the picture with motion.
        assert!(d.tick(4_999));
        assert!(!d.tick(5_000));
        // Keyframes 4 s apart: held 6 s.
        assert!(d.push(9_000, &picture(30, 10, 4)).active);
        assert!(d.push(13_000, &picture(0, 0, 0)).active);
        assert!(!d.tick(15_000));
    }

    #[test]
    fn analysis_is_spaced() {
        let mut d = MotionDetector::new(5, vec![true; GRID_W * GRID_H], false);
        assert!(d.wants(0));
        d.push(1_000, &picture(0, 0, 0));
        assert!(!d.wants(1_100));
        assert!(d.wants(1_200));
        assert!(d.wants(10), "a clock that went back");
    }
}
