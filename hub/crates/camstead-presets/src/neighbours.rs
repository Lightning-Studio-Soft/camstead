//! The neighbour table: which MAC each address on the home network has, as
//! far as the hub's machine has seen. Its first half (the OUI) names the
//! maker of the camera's network chip: a weak hint, since Wi-Fi modules and
//! a maker's other products share them.

use std::collections::HashMap;
use std::net::Ipv4Addr;

/// `ec:71:db:0:0:1` or `EC-71-DB-00-00-01` as `ec:71:db:00:00:01`; None for
/// anything that isn't six hex octets, or all zeros (an incomplete entry).
pub fn normal_mac(s: &str) -> Option<String> {
    let octets = s
        .trim()
        .split([':', '-'])
        .map(|p| (1..=2).contains(&p.len()).then(|| u8::from_str_radix(p, 16).ok()).flatten())
        .collect::<Option<Vec<u8>>>()?;
    (octets.len() == 6 && octets.iter().any(|o| *o != 0)).then(|| octets.iter().map(|o| format!("{o:02x}")).collect::<Vec<_>>().join(":"))
}

/// Linux's `/proc/net/arp`: complete entries only (flags not `0x0`).
pub fn parse_proc_arp(table: &str) -> Vec<(Ipv4Addr, String)> {
    table
        .lines()
        .skip(1)
        .filter_map(|l| {
            let cols: Vec<&str> = l.split_whitespace().collect();
            let (ip, flags, hw) = (cols.first()?, cols.get(2)?, cols.get(3)?);
            if *flags == "0x0" {
                return None;
            }
            Some((ip.parse().ok()?, normal_mac(hw)?))
        })
        .collect()
}

/// What `arp -an` (macOS) or `arp -a` (Windows) lists: an address and a
/// MAC on a line, in either form.
pub fn parse_arp_listing(listing: &str) -> Vec<(Ipv4Addr, String)> {
    listing
        .lines()
        .filter_map(|line| {
            let (mut ip, mut hw) = (None, None);
            for word in line.split_whitespace() {
                let word = word.trim_start_matches('(').trim_end_matches(')');
                match word.parse::<Ipv4Addr>() {
                    Ok(a) if ip.is_none() => ip = Some(a),
                    _ if hw.is_none() => hw = normal_mac(word),
                    _ => {}
                }
            }
            Some((ip?, hw?))
        })
        .collect()
}

/// The table now (empty where it can't be read: Android).
pub fn table() -> HashMap<Ipv4Addr, String> {
    #[cfg(any(target_os = "macos", windows))]
    {
        listing().map(|t| parse_arp_listing(&t).into_iter().collect()).unwrap_or_default()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        std::fs::read_to_string("/proc/net/arp")
            .map(|t| parse_proc_arp(&t).into_iter().collect())
            .unwrap_or_default()
    }
}

#[cfg(any(target_os = "macos", windows))]
fn listing() -> Option<String> {
    #[cfg(target_os = "macos")]
    let (program, args) = (std::path::PathBuf::from("/usr/sbin/arp"), ["-an"]);
    #[cfg(windows)]
    let (program, args) = (
        std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
            .join("System32")
            .join("ARP.EXE"),
        ["-a"],
    );
    let out = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_lists_complete_entries() {
        let t = "IP address       HW type     Flags       HW address            Mask     Device\n\
                 192.168.1.64     0x1         0x2         c0:56:e3:00:00:01     *        wlan0\n\
                 192.168.1.70     0x1         0x0         00:00:00:00:00:00     *        wlan0\n\
                 192.168.1.71     0x1         0x2         F0-A7-31-00-00-02     *        wlan0\n";
        assert_eq!(
            parse_proc_arp(t),
            vec![
                ("192.168.1.64".parse().unwrap(), "c0:56:e3:00:00:01".to_string()),
                ("192.168.1.71".parse().unwrap(), "f0:a7:31:00:00:02".to_string()),
            ]
        );
    }

    #[test]
    fn macos_and_windows_listings() {
        let mac = "? (192.168.1.64) at c0:56:e3:0:0:1 on en0 ifscope [ethernet]\n\
                   ? (192.168.1.70) at (incomplete) on en0 ifscope [ethernet]\n";
        assert_eq!(
            parse_arp_listing(mac),
            vec![("192.168.1.64".parse().unwrap(), "c0:56:e3:00:00:01".into())]
        );
        let win = "Interface: 192.168.1.2 --- 0x7\n  Internet Address      Physical Address      Type\n  \
                   192.168.1.64          c0-56-e3-00-00-01     dynamic\n";
        assert_eq!(
            parse_arp_listing(win),
            vec![("192.168.1.64".parse().unwrap(), "c0:56:e3:00:00:01".into())]
        );
    }

    #[test]
    fn macs_are_normalised() {
        assert_eq!(normal_mac("EC-71-DB-0-0-1").as_deref(), Some("ec:71:db:00:00:01"));
        assert_eq!(normal_mac("00:00:00:00:00:00"), None);
        assert_eq!(normal_mac("c0:56:e3"), None);
        assert_eq!(normal_mac("zz:56:e3:00:00:01"), None);
    }
}
