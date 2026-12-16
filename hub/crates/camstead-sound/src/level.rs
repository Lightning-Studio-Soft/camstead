//! Loud sound by level (ADR 0117 point 3): every 100 ms block's level in
//! dBFS, against the room's own quiet.

/// One block: 100 ms at 16 kHz.
pub const BLOCK: usize = 1600;
/// The quietest level counted: digital silence reads as this.
pub const SILENCE_DB: f32 = -100.0;
/// How fast the room's quiet rises toward a louder room: 0.2 dB a second.
pub const FLOOR_RISE_PER_BLOCK: f32 = 0.02;
/// Blocks in a row over the threshold that make a loud sound (200 ms: a
/// click or a pop isn't one).
pub const LOUD_BLOCKS: u32 = 2;

/// A block's RMS level in dBFS (full scale 1.0).
pub fn dbfs(block: &[f32]) -> f32 {
    if block.is_empty() {
        return SILENCE_DB;
    }
    let power = block.iter().map(|x| f64::from(*x) * f64::from(*x)).sum::<f64>() / block.len() as f64;
    if power <= 0.0 {
        return SILENCE_DB;
    }
    ((10.0 * power.log10()) as f32).max(SILENCE_DB)
}

/// What "loud" means at a sensitivity (1..=100, higher hears more): how far
/// over the room's quiet (30 dB at 1, 6 dB at 100) and over what level
/// (−30 dBFS at 1, −50 at 100).
pub fn thresholds(sensitivity: u8) -> (f32, f32) {
    let s = f32::from(sensitivity.clamp(1, 100) - 1) / 99.0;
    (30.0 - 24.0 * s, -30.0 - 20.0 * s)
}

/// The room's quiet: drops at once to a quieter block, rises slowly.
#[derive(Debug, Default, Clone, Copy)]
pub struct Floor(Option<f32>);

impl Floor {
    pub fn get(&self) -> Option<f32> {
        self.0
    }

    pub fn update(&mut self, db: f32) {
        self.0 = Some(match self.0 {
            Some(f) if db > f => (f + FLOOR_RISE_PER_BLOCK).min(db),
            _ => db,
        });
    }
}

/// Blocks in, "loud now" out.
#[derive(Debug, Clone)]
pub struct Level {
    margin: f32,
    absolute: f32,
    floor: Floor,
    run: u32,
}

impl Level {
    pub fn new(sensitivity: u8) -> Self {
        let (margin, absolute) = thresholds(sensitivity);
        Self {
            margin,
            absolute,
            floor: Floor::default(),
            run: 0,
        }
    }

    pub fn floor(&self) -> Option<f32> {
        self.floor.get()
    }

    /// One block's level: whether the sound is loud as of this block.
    pub fn block(&mut self, db: f32) -> bool {
        let over = self.floor.get().is_some_and(|f| db >= f + self.margin && db >= self.absolute);
        self.run = if over { self.run + 1 } else { 0 };
        self.floor.update(db);
        self.run >= LOUD_BLOCKS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(amplitude: f32) -> Vec<f32> {
        (0..BLOCK)
            .map(|i| amplitude * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 16_000.0).sin())
            .collect()
    }

    #[test]
    fn levels_in_dbfs() {
        assert_eq!(dbfs(&[0.0; BLOCK]), SILENCE_DB);
        assert_eq!(dbfs(&[]), SILENCE_DB);
        // A full-scale sine is −3 dBFS RMS; a tenth of it −23.
        assert!((dbfs(&sine(1.0)) + 3.01).abs() < 0.05);
        assert!((dbfs(&sine(0.1)) + 23.01).abs() < 0.05);
    }

    #[test]
    fn sensitivity_moves_both_thresholds() {
        assert_eq!(thresholds(1), (30.0, -30.0));
        assert_eq!(thresholds(100), (6.0, -50.0));
        assert_eq!(thresholds(0), thresholds(1));
        let (m, a) = thresholds(50);
        assert!((17.0..19.0).contains(&m) && (-41.0..-39.0).contains(&a));
    }

    #[test]
    fn loud_takes_two_blocks_over_the_quiet() {
        let mut l = Level::new(50);
        for _ in 0..50 {
            assert!(!l.block(-60.0));
        }
        // A click: one block.
        assert!(!l.block(-20.0));
        assert!(!l.block(-60.0));
        // A shout: two blocks and on.
        assert!(!l.block(-20.0));
        assert!(l.block(-20.0));
        assert!(l.block(-25.0));
        assert!(!l.block(-60.0));
    }

    #[test]
    fn quiet_but_not_loud_enough_stays_quiet() {
        // 18 dB over a very quiet room, but under −40 dBFS: not loud.
        let mut l = Level::new(50);
        for _ in 0..20 {
            l.block(-80.0);
        }
        assert!(!l.block(-55.0) && !l.block(-55.0) && !l.block(-55.0));
    }

    #[test]
    fn a_steady_noise_becomes_the_new_quiet() {
        let mut l = Level::new(50);
        for _ in 0..20 {
            l.block(-70.0);
        }
        // A fan starts at −35: loud at first, then the room's quiet rises
        // to it (35 dB at 0.2 dB a second: about three minutes).
        let mut loud = 0;
        for _ in 0..2500 {
            if l.block(-35.0) {
                loud += 1;
            }
        }
        assert!(loud > 0 && loud < 1000, "{loud}");
        assert!(!l.block(-35.0));
        assert!((l.floor().unwrap() + 35.0).abs() < 0.01);
        // And a quiet room again takes the floor down at once.
        l.block(-70.0);
        assert_eq!(l.floor(), Some(-70.0));
    }

    #[test]
    fn the_more_sensitive_hears_softer_sounds() {
        let hears = |s: u8, db: f32| {
            let mut l = Level::new(s);
            for _ in 0..20 {
                l.block(-65.0);
            }
            l.block(db);
            l.block(db)
        };
        assert!(!hears(1, -45.0));
        assert!(hears(100, -45.0));
        assert!(hears(1, -20.0));
    }
}
