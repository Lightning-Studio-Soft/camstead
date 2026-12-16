//! What this machine can afford (ADR 0113 "Tiers"): the hub picks its tier
//! from its cores, memory and platform, and shows it.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// Too little memory: no AI.
    Off,
    /// The hub inside the phone app: detection on event pictures only.
    Phone,
    /// A Raspberry Pi or a small box: detection.
    Small,
    /// A computer: detection, smart search and captions.
    Desktop,
}

impl Tier {
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Off => "off",
            Tier::Phone => "phone",
            Tier::Small => "small",
            Tier::Desktop => "desktop",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Tier::Off, Tier::Phone, Tier::Small, Tier::Desktop]
            .into_iter()
            .find(|t| t.as_str() == s)
    }

    pub fn detection(self) -> bool {
        self >= Tier::Phone
    }

    pub fn search(self) -> bool {
        self >= Tier::Desktop
    }

    pub fn captions(self) -> bool {
        self >= Tier::Desktop
    }

    /// The least time between two looks at one camera while it's busy
    /// (motion, or its sub stream flowing). `None`: event pictures only.
    pub fn sample_every(self) -> Option<std::time::Duration> {
        match self {
            Tier::Off | Tier::Phone => None,
            Tier::Small => Some(std::time::Duration::from_secs(2)),
            Tier::Desktop => Some(std::time::Duration::from_secs(1)),
        }
    }
}

/// The facts a tier is picked from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    pub cores: usize,
    /// Total memory in MiB; 0 when unknown.
    pub memory_mib: u64,
    pub arch: String,
    pub os: String,
    /// The hub runs inside the phone app (`camstead-embed` on Android, iOS).
    pub phone: bool,
}

impl Machine {
    /// This machine.
    pub fn here(phone: bool) -> Self {
        Self {
            cores: std::thread::available_parallelism().map_or(1, usize::from),
            memory_mib: memory_mib().unwrap_or(0),
            arch: std::env::consts::ARCH.into(),
            os: std::env::consts::OS.into(),
            phone: phone || matches!(std::env::consts::OS, "android" | "ios"),
        }
    }

    /// The tier and the reason, in a few words, for the settings page.
    pub fn tier(&self) -> (Tier, &'static str) {
        let gib = self.memory_mib / 1024;
        let small_arm = matches!(self.arch.as_str(), "arm" | "aarch64") && self.os == "linux" && self.cores <= 4;
        if self.memory_mib != 0 && self.memory_mib < 1536 {
            (Tier::Off, "under 1.5 GB of memory")
        } else if self.phone {
            (Tier::Phone, "a phone")
        } else if self.cores < 4 || (self.memory_mib != 0 && gib < 6) {
            (Tier::Small, "under 4 cores or 6 GB")
        } else if small_arm {
            (Tier::Small, "a small ARM board")
        } else {
            (Tier::Desktop, "a computer")
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn memory_mib() -> Option<u64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = info.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib / 1024)
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn memory_mib() -> Option<u64> {
    let mut bytes: u64 = 0;
    let mut len = std::mem::size_of::<u64>();
    let name = c"hw.memsize";
    // SAFETY: `hw.memsize` is a 64-bit integer; `bytes` and `len` are ours.
    let rc = unsafe { libc::sysctlbyname(name.as_ptr(), (&raw mut bytes).cast(), &raw mut len, std::ptr::null_mut(), 0) };
    (rc == 0).then_some(bytes / (1024 * 1024))
}

#[cfg(windows)]
fn memory_mib() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: a zeroed MEMORYSTATUSEX with its length set, as the call asks.
    let mut s: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    s.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: `s` is valid for the call.
    let ok = unsafe { GlobalMemoryStatusEx(&mut s) };
    (ok != 0).then_some(s.ullTotalPhys / (1024 * 1024))
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos", target_os = "ios", windows)))]
fn memory_mib() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(cores: usize, gib: u64, arch: &str, os: &str, phone: bool) -> Machine {
        Machine {
            cores,
            memory_mib: gib * 1024,
            arch: arch.into(),
            os: os.into(),
            phone,
        }
    }

    #[test]
    fn tiers_follow_the_machine() {
        assert_eq!(m(32, 64, "x86_64", "linux", false).tier().0, Tier::Desktop);
        assert_eq!(m(8, 16, "aarch64", "macos", false).tier().0, Tier::Desktop);
        assert_eq!(m(4, 8, "aarch64", "linux", false).tier().0, Tier::Small, "a Raspberry Pi 5");
        assert_eq!(m(4, 4, "x86_64", "linux", false).tier().0, Tier::Small, "a small box");
        assert_eq!(m(8, 3, "arm", "android", true).tier().0, Tier::Phone, "the Moto");
        assert_eq!(m(4, 1, "arm", "linux", false).tier().0, Tier::Off);
        assert!(Tier::Phone.detection() && !Tier::Phone.search() && Tier::Phone.sample_every().is_none());
        assert!(Tier::Desktop.captions() && !Tier::Small.captions() && !Tier::Off.detection());
    }

    #[test]
    fn this_machine_has_cores_and_memory() {
        let here = Machine::here(false);
        assert!(here.cores >= 1);
        if cfg!(any(target_os = "linux", target_os = "macos", windows)) {
            assert!(here.memory_mib > 0);
        }
    }
}
