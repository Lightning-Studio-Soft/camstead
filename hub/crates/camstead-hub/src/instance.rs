//! One hub per data folder, and one per machine (ADR 0109, the desktop
//! hub). The Camstead app on a computer can run the hub inside it, and the
//! standalone `camstead-hub` runs on the same kinds of machines: both take
//! these before they start anything.
//!
//! - **`hub.lock`** in the data folder, held exclusively for the hub's
//!   life (`flock` on Unix, `LockFileEx` on Windows). The OS lets go of it
//!   when the process ends, even after a crash, so a stale file never
//!   blocks a start. Two hubs on one database would both talk to its
//!   cameras and fight over its files.
//! - **The API port**: the app's hub and the standalone one keep different
//!   folders (one database sealed, the other plain), so the folder alone
//!   can't see the other. Both use 8443 on a computer: a hub that already
//!   answers there (on loopback, which a wildcard listener also takes)
//!   stops the second one, and macOS's `SO_REUSEADDR` can't let both bind.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The lock file's name in the data folder.
pub const LOCK_FILE: &str = "hub.lock";

/// How long a connection to the port may take before it counts as free.
const PROBE: Duration = Duration::from_millis(400);

/// Why this hub can't start: another one is there.
#[derive(Debug, thiserror::Error)]
pub enum AnotherHub {
    #[error(
        "another Camstead hub is using {folder}{pid}: stop it first (the Camstead app on this computer, or another camstead-hub)",
        folder = .folder.display(),
        pid = .pid.map(|p| format!(" (process {p})")).unwrap_or_default()
    )]
    Folder { folder: PathBuf, pid: Option<u32> },
    #[error(
        "another hub on this computer answers on port {port}: stop it first (the Camstead app's \"Use as hub\", or another camstead-hub), or give this one --port"
    )]
    Port { port: u16 },
    #[error("can't lock {}: {source}", .path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// The data folder's lock, held until this is dropped.
#[derive(Debug)]
pub struct HubLock {
    _file: File,
    path: PathBuf,
}

impl HubLock {
    /// Takes `<data_dir>/hub.lock`, creating the folder and the file. Fails
    /// at once (never waits) when another process holds it. The file keeps
    /// this process's id for the next one's message.
    pub fn acquire(data_dir: &Path) -> Result<Self, AnotherHub> {
        let path = data_dir.join(LOCK_FILE);
        let io = |source| AnotherHub::Io {
            path: path.clone(),
            source,
        };
        std::fs::create_dir_all(data_dir).map_err(io)?;
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(io)?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(AnotherHub::Folder {
                    folder: data_dir.to_path_buf(),
                    pid: holder(&mut file),
                });
            }
            Err(TryLockError::Error(e)) => return Err(io(e)),
        }
        // Best effort: only a message reads it.
        let _ = file
            .set_len(0)
            .and_then(|()| file.write_all(std::process::id().to_string().as_bytes()));
        Ok(Self { _file: file, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// The process id the holder wrote, if it can be read (Windows refuses to
/// read a locked file).
fn holder(file: &mut File) -> Option<u32> {
    let mut text = String::new();
    file.seek(SeekFrom::Start(0)).ok()?;
    file.take(32).read_to_string(&mut text).ok()?;
    text.trim().parse().ok()
}

/// Fails when something on this machine already accepts connections on
/// `port` (another hub, most likely). Port 0 (tests: a free one) is never
/// taken.
pub fn port_free(port: u16) -> Result<(), AnotherHub> {
    if port == 0 {
        return Ok(());
    }
    let to = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    match TcpStream::connect_timeout(&to, PROBE) {
        Ok(_) => Err(AnotherHub::Port { port }),
        Err(_) => Ok(()),
    }
}

/// Both checks, the folder first: the lock to keep, or why not.
pub fn claim(data_dir: &Path, api_port: u16) -> Result<HubLock, AnotherHub> {
    let lock = HubLock::acquire(data_dir)?;
    port_free(api_port)?;
    Ok(lock)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("camstead-instance-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn one_hub_per_data_folder() {
        let d = dir("folder");
        let first = HubLock::acquire(&d).expect("the first takes it");
        assert!(first.path().ends_with(LOCK_FILE));
        let second = HubLock::acquire(&d).expect_err("the second is refused");
        let msg = second.to_string();
        assert!(matches!(second, AnotherHub::Folder { .. }), "{second:?}");
        assert!(msg.contains("another Camstead hub is using"), "{msg}");
        #[cfg(unix)]
        assert!(msg.contains(&format!("process {}", std::process::id())), "{msg}");
        drop(first);
        // Let go with the hub: the next start takes it, the old file stays.
        let again = HubLock::acquire(&d).expect("free again once dropped");
        assert!(again.path().exists());
        drop(again);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_port_that_answers_is_another_hub() {
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = taken.local_addr().unwrap().port();
        let e = port_free(port).expect_err("something answers there");
        assert!(matches!(e, AnotherHub::Port { port: p } if p == port), "{e:?}");
        assert!(e.to_string().contains(&format!("port {port}")), "{e}");
        drop(taken);
        port_free(port).expect("nothing answers once it closed");
        port_free(0).expect("port 0 picks a free one");
    }

    #[test]
    fn a_wildcard_listener_counts_too() {
        // The standalone hub listens on 0.0.0.0; the app's local hub would
        // bind 127.0.0.1 beside it on macOS (SO_REUSEADDR).
        let taken = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
        let port = taken.local_addr().unwrap().port();
        assert!(matches!(port_free(port), Err(AnotherHub::Port { .. })));
    }

    #[test]
    fn claim_keeps_the_folder_free_when_the_port_is_taken() {
        let d = dir("claim");
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = taken.local_addr().unwrap().port();
        assert!(matches!(claim(&d, port), Err(AnotherHub::Port { .. })));
        // The refused start held nothing.
        let lock = claim(&d, 0).expect("the folder is free");
        drop(lock);
        let _ = std::fs::remove_dir_all(&d);
    }
}
