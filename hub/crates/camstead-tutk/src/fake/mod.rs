//! Fake TUTK devices (feature `fake`), for the drivers' tests, their fakes
//! and the QA script (`docs/qa/2026-10-23-tutk`). They speak the device's
//! side of what [`crate::iotc`], [`crate::av`] and [`crate::legacy`] speak
//! (checked in the QA against go2rtc's own client too), and leave the
//! maker's commands and media to a firmware the maker's crate plugs in:
//!
//! - [`av::FakeAvCamera`]: a DTLS camera (IOTC plain or CC51, DTLS 0xCCAC
//!   as the server on channel 0, the AV login, acknowledgements, IOCtrl,
//!   frames, the speaker channel as the DTLS client on channel 1), with an
//!   [`av::Firmware`] (Wyze's K commands in `camstead-wyze`).
//! - [`legacy::FakeLegacyCamera`]: the older TUTK (sessions 16 and 25),
//!   with a [`legacy::Firmware`] (Xiaomi's miss in `camstead-xiaomi`).
//!
//! Every UID, ENR, MAC and key a test gives them is made up; they answer
//! only on the address they're bound to (loopback, or the QA's private
//! network namespace).

pub mod av;
pub mod legacy;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// What a fake device saw and did.
#[derive(Debug, Default)]
pub struct Stats {
    /// Discoveries answered, and refused (a wrong UID or auth key).
    pub discoveries: AtomicU64,
    pub refused_discoveries: AtomicU64,
    /// Sessions that got as far as DTLS (or the client start).
    pub sessions: AtomicU64,
    pub dtls_failed: AtomicU64,
    pub logins: AtomicU64,
    pub refused_logins: AtomicU64,
    pub commands: AtomicU64,
    pub acks: AtomicU64,
    pub frames: AtomicU64,
    pub keyframes: AtomicU64,
    pub audio_frames: AtomicU64,
    /// The speaker channel: opened, sound frames heard, their samples, and
    /// the tone's pitch as zero crossings said (Hz).
    pub speakers: AtomicU64,
    pub talk_frames: AtomicU64,
    pub talk_samples: AtomicU64,
    pub talk_hz: AtomicU64,
    /// Sessions open now.
    pub open: AtomicU64,
}

impl Stats {
    pub fn get(c: &AtomicU64) -> u64 {
        c.load(Ordering::SeqCst)
    }

    pub fn add(c: &AtomicU64) {
        c.fetch_add(1, Ordering::SeqCst);
    }

    /// The counters as `name value` pairs (for a fake's state page).
    pub fn snapshot(&self) -> Vec<(&'static str, u64)> {
        let g = Self::get;
        vec![
            ("discoveries", g(&self.discoveries)),
            ("refusedDiscoveries", g(&self.refused_discoveries)),
            ("sessions", g(&self.sessions)),
            ("dtlsFailed", g(&self.dtls_failed)),
            ("logins", g(&self.logins)),
            ("refusedLogins", g(&self.refused_logins)),
            ("commands", g(&self.commands)),
            ("acks", g(&self.acks)),
            ("frames", g(&self.frames)),
            ("keyframes", g(&self.keyframes)),
            ("audioFrames", g(&self.audio_frames)),
            ("speakers", g(&self.speakers)),
            ("talkFrames", g(&self.talk_frames)),
            ("talkSamples", g(&self.talk_samples)),
            ("talkHz", g(&self.talk_hz)),
            ("open", g(&self.open)),
        ]
    }
}

/// A switch a test flips: the device stops answering anything (as one
/// unplugged), and its sessions end.
#[derive(Debug, Default)]
pub struct Power {
    off: AtomicBool,
}

impl Power {
    pub fn set_off(&self, off: bool) {
        self.off.store(off, Ordering::SeqCst);
    }

    pub fn is_off(&self) -> bool {
        self.off.load(Ordering::SeqCst)
    }
}

/// G.711 µ-law and A-law to linear (the fakes read the hub's talk back).
pub fn g711_to_linear(alaw: bool, b: u8) -> i16 {
    if alaw {
        let a = b ^ 0x55;
        let t = i32::from(a & 0x0f) << 4;
        let seg = (a & 0x70) >> 4;
        let t = match seg {
            0 => t + 8,
            1 => t + 0x108,
            s => (t + 0x108) << (s - 1),
        };
        (if a & 0x80 != 0 { t } else { -t }) as i16
    } else {
        let u = !b;
        let t = ((i32::from(u & 0x0f) << 3) + 0x84) << ((u & 0x70) >> 4);
        (if u & 0x80 != 0 { 0x84 - t } else { t - 0x84 }) as i16
    }
}

/// The pitch of `samples` at `rate`, from their zero crossings.
pub fn pitch(samples: &[i16], rate: u32) -> u64 {
    if samples.len() < 2 {
        return 0;
    }
    let crossings = samples.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count() as u64;
    crossings * u64::from(rate) / (2 * samples.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_cloudkeys::sound::alaw;

    #[test]
    fn g711_back_to_linear_and_a_pitch() {
        for s in [-30000i16, -1000, -8, 0, 8, 1000, 30000] {
            let back = g711_to_linear(true, alaw(s));
            assert!(
                (i32::from(back) - i32::from(s)).abs() <= i32::from(s).abs() / 16 + 16,
                "{s} → {back}"
            );
        }
        assert_eq!(g711_to_linear(false, 0xff), 0);
        let tone: Vec<i16> = (0..8000)
            .map(|i| ((f64::from(i) / 8000.0 * 600.0 * std::f64::consts::TAU).sin() * 8000.0) as i16)
            .collect();
        let hz = pitch(&tone, 8000);
        assert!((590..=610).contains(&hz), "{hz}");
    }
}
