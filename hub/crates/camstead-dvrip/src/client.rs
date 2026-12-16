//! What a device's sessions share: where it is, how long things take, the
//! errors, and the lockout guard.
//!
//! **A refused login is sent once, and not again for half an hour.** These
//! boards lock logins out after a few wrong passwords (the device answers
//! `Ret` 205 then), and the hub has loops that would keep trying: the event
//! loop every minute after a refusal, the owner adding again, every channel
//! of a recorder. So a refusal (`Ret` 106, 203 or 204) is remembered by
//! address, user and password ([`Guard`]) and answered without a request for
//! [`Timing::hold`]; a new password is a new login and is tried. A lock
//! (`Ret` 205–207) holds every login to the address as long.
//!
//! Nothing is sent before the login: the research found unauthenticated
//! requests counted as failures on some boards, so the probe only connects.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use camstead_core::driver::DriverError;
use sha2::{Digest, Sha256};
use tokio::time::Instant;

/// DVRIP's TCP port.
pub const PORT: u16 = 34567;

/// How long things take; tests shorten them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// The TCP connection.
    pub connect: Duration,
    /// One request's answer.
    pub request: Duration,
    /// An alarm without `Start` or `Stop` counts as active this long.
    pub pulse: Duration,
    /// An alarm whose `Stop` never came is forgotten after this long without
    /// another `Start` (a stop lost with a dropped session).
    pub held_max: Duration,
    /// A refused login isn't tried again for this long.
    pub hold: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(5),
            request: Duration::from_secs(10),
            pulse: Duration::from_secs(5),
            held_max: Duration::from_secs(120),
            hold: Duration::from_secs(30 * 60),
        }
    }
}

/// The device's DVRIP address: `host`, or `host:port` when it isn't 34567.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
}

impl Endpoint {
    pub fn parse(host: &str) -> Self {
        let host = host.trim();
        match host.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') && !h.is_empty() => match p.parse() {
                Ok(port) => Self { host: h.to_string(), port },
                Err(_) => Self {
                    host: host.to_string(),
                    port: PORT,
                },
            },
            _ => Self {
                host: host.to_string(),
                port: PORT,
            },
        }
    }

    pub fn addr(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// The device refused this login, just now.
    #[error("the camera refused the login")]
    Refused,
    /// Refused earlier: not sent again yet.
    #[error("the camera refused this login {ago_secs} s ago; not trying again for {left_secs} s")]
    Held { ago_secs: u64, left_secs: u64 },
    /// The device said logins are locked.
    #[error("the camera locked out logins from the hub; not trying again for {left_secs} s")]
    Locked { left_secs: u64 },
    /// Nothing listens there.
    #[error("nothing answers at {0}")]
    Unreachable(String),
    #[error("camera unreachable: {0}")]
    Offline(String),
    /// The device ended the session (`Ret` 105, 202): log in again.
    #[error("the camera ended the session")]
    Expired,
    /// The device doesn't have that (`Ret` 502, 605, 607, 118).
    #[error("the camera doesn't have that ({0})")]
    Missing(i64),
    /// The account may not (`Ret` 103, 107).
    #[error("the camera's account may not do that")]
    Forbidden,
    /// Understood and declined.
    #[error("the camera declined ({code}: {what})", code = .0, what = crate::frame::describe(*.0))]
    Declined(i64),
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
            Error::Unreachable(m) | Error::Offline(m) => DriverError::Offline(m),
            Error::Expired => DriverError::Offline("the camera ended the session".into()),
            Error::Missing(_) => DriverError::Unsupported("the camera doesn't have that".into()),
            Error::Forbidden => DriverError::Unsupported("the camera's account may not do that".into()),
            e @ (Error::Declined(_) | Error::Bad(_)) => DriverError::Other(e.to_string()),
        }
    }
}

/// Logins a device refused, and addresses it locked, with when. Shared by
/// every device the factory made.
#[derive(Debug, Default)]
pub struct Guard {
    refused: Mutex<HashMap<String, Instant>>,
    locked: Mutex<HashMap<String, Instant>>,
}

impl Guard {
    pub fn check(&self, login: &str, host: &str, hold: Duration) -> Result<(), Error> {
        let now = Instant::now();
        let left = |at: Instant| hold.saturating_sub(now.saturating_duration_since(at));
        if let Some(at) = self.locked.lock().expect("poisoned").get(host).copied()
            && !left(at).is_zero()
        {
            return Err(Error::Locked {
                left_secs: left(at).as_secs().max(1),
            });
        }
        if let Some(at) = self.refused.lock().expect("poisoned").get(login).copied()
            && !left(at).is_zero()
        {
            return Err(Error::Held {
                ago_secs: now.saturating_duration_since(at).as_secs(),
                left_secs: left(at).as_secs().max(1),
            });
        }
        Ok(())
    }

    pub fn refuse(&self, login: &str) {
        self.refused.lock().expect("poisoned").insert(login.to_string(), Instant::now());
    }

    pub fn lock(&self, host: &str) {
        self.locked.lock().expect("poisoned").insert(host.to_string(), Instant::now());
    }

    pub fn accepted(&self, login: &str, host: &str) {
        self.refused.lock().expect("poisoned").remove(login);
        self.locked.lock().expect("poisoned").remove(host);
    }
}

/// The key a login is remembered by: address, user and a hash of the
/// password, never the password.
pub fn login_key(ep: &Endpoint, username: &str, password: &str) -> String {
    let hash = hex::encode(Sha256::digest(format!("{username}\u{0}{password}").as_bytes()));
    format!("{}|{username}|{}", ep.addr(), &hash[..16])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_their_port() {
        assert_eq!(Endpoint::parse(" 192.168.1.20 ").addr(), "192.168.1.20:34567");
        assert_eq!(Endpoint::parse("192.168.1.20:34568").port, 34568);
        assert_eq!(Endpoint::parse("cam.local").addr(), "cam.local:34567");
        let k = login_key(&Endpoint::parse("10.0.0.2"), "admin", "secret-password");
        assert!(!k.contains("secret-password"), "{k}");
        assert_ne!(k, login_key(&Endpoint::parse("10.0.0.2"), "admin", "another"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_refusal_is_held_then_tried_again() {
        let g = Guard::default();
        let hold = Duration::from_secs(1800);
        assert_eq!(g.check("l", "h", hold), Ok(()));
        g.refuse("l");
        assert!(matches!(g.check("l", "h", hold), Err(Error::Held { .. })));
        assert_eq!(g.check("other", "h", hold), Ok(()), "another password is tried");
        tokio::time::advance(hold).await;
        assert_eq!(g.check("l", "h", hold), Ok(()));
        g.lock("h");
        assert!(
            matches!(g.check("other", "h", hold), Err(Error::Locked { .. })),
            "a lock holds every login"
        );
        g.accepted("other", "h");
        assert_eq!(g.check("other", "h", hold), Ok(()));
        assert_eq!(DriverError::from(Error::Locked { left_secs: 90 }), DriverError::LockedOut(Some(90)));
    }
}
