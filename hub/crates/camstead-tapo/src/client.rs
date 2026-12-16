//! What a Tapo device's connections share: its ports, how long things take,
//! the errors, and the lockout guard.
//!
//! **A refused password is tried once, then not again for half an hour.**
//! Tapo counts login-phase requests and blocks logins for 30 minutes after
//! too many (its answer carries `time`, `max_time` and `sec_left`; pytapo,
//! MIT). The hub has loops that would keep trying (the event loop after a
//! refusal, the owner adding again, every camera behind a hub, both
//! streams), so a refusal is remembered by address and password
//! ([`Guard`]) and answered without a request for [`Timing::hold`]; another
//! password is a new login and is tried. A camera that says it's blocked
//! holds every login to its address for as long as it said.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use camstead_core::driver::DriverError;
use sha2::{Digest, Sha256};
use tokio::time::Instant;

/// The ports of a Tapo device. Tests and QA move them (a fake camera can't
/// listen on 443 or 554 without root).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ports {
    /// The local API (HTTPS).
    pub api: u16,
    /// The stream (plain HTTP, encrypted parts).
    pub stream: u16,
    /// RTSP, with the Camera Account.
    pub rtsp: u16,
    /// ONVIF, with the Camera Account.
    pub onvif: u16,
    /// UDP: a doorbell's (or a hub's) broadcast when its button is pressed.
    pub doorbell: u16,
}

impl Default for Ports {
    fn default() -> Self {
        Self {
            api: 443,
            stream: 8800,
            rtsp: 554,
            onvif: 2020,
            doorbell: 20005,
        }
    }
}

impl Ports {
    /// `api=18443,stream=18800,rtsp=18554,onvif=12020,doorbell=20005` (any
    /// of them; the rest stay): the hub's `CAMSTEAD_TAPO_PORTS`, for QA
    /// with fake cameras.
    pub fn parse(spec: &str) -> Option<Self> {
        let mut p = Self::default();
        for part in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let (k, v) = part.split_once('=')?;
            let v: u16 = v.trim().parse().ok().filter(|v| *v > 0)?;
            match k.trim() {
                "api" => p.api = v,
                "stream" => p.stream = v,
                "rtsp" => p.rtsp = v,
                "onvif" => p.onvif = v,
                "doorbell" => p.doorbell = v,
                _ => return None,
            }
        }
        Some(p)
    }
}

/// How long things take; tests shorten them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// A TCP connection.
    pub connect: Duration,
    /// One request's answer.
    pub request: Duration,
    /// A refused password isn't tried again for this long.
    pub hold: Duration,
    /// How often a camera with no event feed of its own is checked (the
    /// local API answers: it's there).
    pub watch: Duration,
    /// A doorbell press counts as a visitor this long.
    pub ring: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(5),
            request: Duration::from_secs(10),
            hold: Duration::from_secs(30 * 60),
            watch: Duration::from_secs(30),
            ring: Duration::from_secs(5),
        }
    }
}

/// `host` or `host:port`: the port is the local API's.
pub fn split_host(input: &str, default_port: u16) -> (String, u16) {
    let input = input.trim();
    match input.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') && !h.is_empty() => match p.parse::<u16>() {
            Ok(port) if port > 0 => (h.to_string(), port),
            _ => (input.to_string(), default_port),
        },
        _ => (input.to_string(), default_port),
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// The device refused this password, just now.
    #[error("the camera refused the TP-Link password")]
    Refused,
    /// Refused earlier: not sent again yet.
    #[error("the camera refused this password {ago_secs} s ago; not trying again for {left_secs} s")]
    Held { ago_secs: u64, left_secs: u64 },
    /// The device blocks logins for a while (too many wrong ones).
    #[error("the camera blocks logins for {left_secs} s")]
    Locked { left_secs: u64 },
    #[error("camera unreachable: {0}")]
    Offline(String),
    /// The device said no to a request (its `error_code`).
    #[error("the camera declined ({0}: {what})", what = describe(*.0))]
    Declined(i64),
    /// The account may not (a third-party login, `user_group` not root).
    #[error("this login may not control the camera")]
    Forbidden,
    #[error("unexpected answer: {0}")]
    Bad(String),
}

impl Error {
    pub fn is_auth(&self) -> bool {
        matches!(self, Error::Refused | Error::Held { .. } | Error::Locked { .. })
    }
}

impl From<Error> for DriverError {
    fn from(e: Error) -> Self {
        match e {
            Error::Refused | Error::Held { .. } => DriverError::AuthFailed,
            Error::Locked { left_secs } => DriverError::LockedOut(Some(u32::try_from(left_secs).unwrap_or(u32::MAX))),
            Error::Offline(m) => DriverError::Offline(m),
            Error::Declined(code) if code == codes::PRIVACY_ON => DriverError::Other("the camera is in privacy mode".into()),
            Error::Declined(code) if [codes::NO_METHOD, codes::NO_PARAMETER, codes::UNSUPPORTED].contains(&code) => {
                DriverError::Unsupported("the camera doesn't have that".into())
            }
            Error::Forbidden => DriverError::Unsupported("this login may not control the camera".into()),
            e @ (Error::Declined(_) | Error::Bad(_)) => DriverError::Other(e.to_string()),
        }
    }
}

/// The error codes the driver tells apart (pytapo's `ERROR_CODES`).
pub mod codes {
    /// The session ended: log in again.
    pub const INVALID_STOK: i64 = -40401;
    /// The first secure login step's answer ("invalid nonce": send the proof).
    pub const SECURE_LOGIN: i64 = -40413;
    /// "Device blocked": too many wrong logins.
    pub const BLOCKED: i64 = -40404;
    /// Wrong login on the plain login.
    pub const BAD_LOGIN: i64 = -40411;
    /// A refused login the TPAP way.
    pub const TPAP_FAILED: i64 = -40418;
    /// The old login isn't taken: the camera wants TPAP.
    pub const NEEDS_TPAP: i64 = -40211;
    pub const NO_METHOD: i64 = -40210;
    pub const NO_PARAMETER: i64 = -40101;
    pub const UNSUPPORTED: i64 = -40106;
    pub const PRIVACY_ON: i64 = -64324;
    pub const PRESET_MISSING: i64 = -64302;
    pub const MOTOR_LIMIT: i64 = -64304;
    pub const TALK_IN_USE: i64 = -52411;
    pub const TOO_MANY_CLIENTS: i64 = -52407;
}

/// What a code means, for errors.
pub fn describe(code: i64) -> &'static str {
    match code {
        codes::INVALID_STOK => "the session ended",
        codes::BLOCKED => "logins are blocked",
        codes::NO_METHOD | codes::UNSUPPORTED => "no such function",
        codes::NO_PARAMETER => "no such setting",
        codes::PRIVACY_ON => "privacy mode is on",
        codes::PRESET_MISSING => "no such preset",
        codes::MOTOR_LIMIT => "the motor is at its limit",
        -64303 => "the motor is busy",
        -64305 => "the camera is moving",
        -64306 => "every preset slot is taken",
        codes::TALK_IN_USE => "someone else is talking",
        codes::TOO_MANY_CLIENTS => "too many viewers",
        -52419 => "too many connections",
        -1 => "the request was refused",
        _ => "unknown",
    }
}

/// Logins a device refused, and addresses it blocked, with when and for
/// how long. Shared by the factory's devices and its streams.
#[derive(Debug, Default)]
pub struct Guard {
    refused: Mutex<HashMap<String, Instant>>,
    locked: Mutex<HashMap<String, (Instant, Duration)>>,
    /// Logins sent (tests: one refused password costs one).
    pub(crate) tries: std::sync::atomic::AtomicU64,
}

impl Guard {
    pub fn check(&self, login: &str, host: &str, hold: Duration) -> Result<(), Error> {
        let now = Instant::now();
        if let Some((at, how_long)) = self.locked.lock().expect("poisoned").get(host).copied() {
            let left = how_long.saturating_sub(now.saturating_duration_since(at));
            if !left.is_zero() {
                return Err(Error::Locked {
                    left_secs: left.as_secs().max(1),
                });
            }
        }
        if let Some(at) = self.refused.lock().expect("poisoned").get(login).copied() {
            let left = hold.saturating_sub(now.saturating_duration_since(at));
            if !left.is_zero() {
                return Err(Error::Held {
                    ago_secs: now.saturating_duration_since(at).as_secs(),
                    left_secs: left.as_secs().max(1),
                });
            }
        }
        Ok(())
    }

    /// One login goes out (counted).
    pub fn sending(&self) {
        self.tries.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// Logins sent so far.
    pub fn tries(&self) -> u64 {
        self.tries.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn refuse(&self, login: &str) {
        self.refused.lock().expect("poisoned").insert(login.to_string(), Instant::now());
    }

    /// The device blocks logins from here for `for_how_long`.
    pub fn lock(&self, host: &str, for_how_long: Duration) {
        self.locked
            .lock()
            .expect("poisoned")
            .insert(host.to_string(), (Instant::now(), for_how_long));
    }

    pub fn accepted(&self, login: &str, host: &str) {
        self.refused.lock().expect("poisoned").remove(login);
        self.locked.lock().expect("poisoned").remove(host);
    }
}

/// The key a login is remembered by: the address and a hash of the
/// password, never the password.
pub fn login_key(host: &str, password: &str) -> String {
    let hash = hex::encode(Sha256::digest(format!("tapo\u{0}{password}").as_bytes()));
    format!("{host}|{}", &hash[..16])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_and_addresses() {
        assert_eq!(split_host(" 192.168.1.20 ", 443), ("192.168.1.20".into(), 443));
        assert_eq!(split_host("127.0.0.2:18443", 443), ("127.0.0.2".into(), 18443));
        assert_eq!(split_host("cam.lan:x", 443), ("cam.lan:x".into(), 443));
        let p = Ports::parse("stream=18800, rtsp=18554").unwrap();
        assert_eq!((p.api, p.stream, p.rtsp, p.onvif), (443, 18800, 18554, 2020));
        assert_eq!(Ports::parse("bogus=1"), None);
        assert_eq!(Ports::parse("rtsp=0"), None);
        let k = login_key("10.0.0.2", "secret-password");
        assert!(!k.contains("secret-password"), "{k}");
        assert_ne!(k, login_key("10.0.0.2", "another"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_refusal_is_held_and_a_block_holds_every_login() {
        let g = Guard::default();
        let hold = Duration::from_secs(1800);
        assert_eq!(g.check("l", "h", hold), Ok(()));
        g.refuse("l");
        assert!(matches!(g.check("l", "h", hold), Err(Error::Held { .. })));
        assert_eq!(g.check("other", "h", hold), Ok(()), "another password is tried");
        tokio::time::advance(hold).await;
        assert_eq!(g.check("l", "h", hold), Ok(()));
        g.lock("h", Duration::from_secs(600));
        assert!(matches!(g.check("other", "h", hold), Err(Error::Locked { left_secs: 600 })));
        tokio::time::advance(Duration::from_secs(601)).await;
        assert_eq!(g.check("other", "h", hold), Ok(()), "as long as the camera said");
        assert_eq!(DriverError::from(Error::Locked { left_secs: 90 }), DriverError::LockedOut(Some(90)));
        assert_eq!(
            DriverError::from(Error::Held { ago_secs: 1, left_secs: 2 }),
            DriverError::AuthFailed
        );
    }
}
