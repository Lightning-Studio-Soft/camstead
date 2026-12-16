//! A refused setup code is sent once, then held: the same code isn't sent
//! to the same accessory again for 30 minutes (accessories count failed
//! tries, and refuse every pairing after 100 until they're reset). Another
//! code is tried. An accessory that asks for a pause, or that refuses more
//! tries, is held as it says.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::time::Instant;

/// How long a refused code is held.
pub const HOLD: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// This code was refused: the seconds left.
    Code(u64),
    /// The accessory takes no tries now: the seconds left.
    Accessory(u64),
}

#[derive(Default)]
pub struct Guard {
    codes: Mutex<HashMap<(String, [u8; 32]), Instant>>,
    accessories: Mutex<HashMap<String, Instant>>,
}

fn digest(code: &str) -> [u8; 32] {
    Sha256::digest(code.as_bytes()).into()
}

fn left(until: Instant) -> u64 {
    until.saturating_duration_since(Instant::now()).as_secs().max(1)
}

impl Guard {
    /// Whether `code` may be sent to `target` (an accessory's pairing id or
    /// address) now.
    pub fn check(&self, target: &str, code: &str) -> Result<(), Held> {
        let now = Instant::now();
        if let Some(until) = self.accessories.lock().expect("poisoned").get(target).copied()
            && until > now
        {
            return Err(Held::Accessory(left(until)));
        }
        let mut codes = self.codes.lock().expect("poisoned");
        codes.retain(|_, until| *until > now);
        match codes.get(&(target.to_string(), digest(code))) {
            Some(until) => Err(Held::Code(left(*until))),
            None => Ok(()),
        }
    }

    /// The accessory refused `code`.
    pub fn refused(&self, target: &str, code: &str) {
        self.codes
            .lock()
            .expect("poisoned")
            .insert((target.to_string(), digest(code)), Instant::now() + HOLD);
    }

    /// The accessory takes no tries for `for_`.
    pub fn hold_accessory(&self, target: &str, for_: Duration) {
        self.accessories
            .lock()
            .expect("poisoned")
            .insert(target.to_string(), Instant::now() + for_);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_refused_code_is_held_and_another_is_tried() {
        let g = Guard::default();
        assert_eq!(g.check("AA", "031-45-154"), Ok(()));
        g.refused("AA", "031-45-154");
        assert!(matches!(g.check("AA", "031-45-154"), Err(Held::Code(s)) if s > 1700));
        assert_eq!(g.check("AA", "031-45-155"), Ok(()), "another code");
        assert_eq!(g.check("BB", "031-45-154"), Ok(()), "another accessory");
        tokio::time::advance(HOLD + Duration::from_secs(1)).await;
        assert_eq!(g.check("AA", "031-45-154"), Ok(()));
        g.hold_accessory("AA", Duration::from_secs(60));
        assert_eq!(g.check("AA", "999-45-155"), Err(Held::Accessory(60)));
    }
}
