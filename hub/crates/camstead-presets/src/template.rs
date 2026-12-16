//! A preset's address templates, filled for one camera.
//!
//! `{host}`, `{port}`, `{ch}` (a channel from 1), `{ch0}` (from 0),
//! `{ch:02}` and `{ch0:02}` (two digits). `{user}` and `{pass}` stay as they
//! are: the RTSP driver puts the login in only for its client
//! (`camstead_rtsp::link::fill_login`), so a stored link never holds one.

/// What a template is filled with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vars<'a> {
    /// The camera's address (an IP or a name, no port).
    pub host: &'a str,
    pub port: u16,
    /// The channel as the device's own screens number it, from 1.
    pub channel: u16,
}

/// The template filled in, or which placeholder it doesn't know.
pub fn fill(template: &str, v: &Vars) -> Result<String, String> {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open..];
        let close = after.find('}').ok_or_else(|| format!("an unclosed {{ in {template}"))?;
        let name = &after[1..close];
        let ch0 = v.channel.saturating_sub(1);
        match name {
            "host" => out.push_str(v.host),
            "port" => out.push_str(&v.port.to_string()),
            "ch" => out.push_str(&v.channel.to_string()),
            "ch0" => out.push_str(&ch0.to_string()),
            "ch:02" => out.push_str(&format!("{:02}", v.channel)),
            "ch0:02" => out.push_str(&format!("{ch0:02}")),
            "user" | "pass" => out.push_str(&after[..=close]),
            other => return Err(format!("unknown placeholder {{{other}}}")),
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Whether the template changes with the channel.
pub fn uses_channel(template: &str) -> bool {
    ["{ch}", "{ch0}", "{ch:02}", "{ch0:02}"].iter().any(|p| template.contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(channel: u16) -> Vars<'static> {
        Vars {
            host: "192.168.1.64",
            port: 554,
            channel,
        }
    }

    #[test]
    fn hikvision_numbers_its_streams_by_channel() {
        let t = "rtsp://{host}:{port}/Streaming/Channels/{ch}01";
        assert_eq!(fill(t, &vars(1)).unwrap(), "rtsp://192.168.1.64:554/Streaming/Channels/101");
        assert_eq!(fill(t, &vars(12)).unwrap(), "rtsp://192.168.1.64:554/Streaming/Channels/1201");
    }

    #[test]
    fn dahua_keeps_its_query() {
        let t = "rtsp://{host}:{port}/cam/realmonitor?channel={ch}&subtype=1";
        assert_eq!(
            fill(t, &vars(3)).unwrap(),
            "rtsp://192.168.1.64:554/cam/realmonitor?channel=3&subtype=1"
        );
    }

    #[test]
    fn zero_padded_and_zero_based_channels() {
        assert_eq!(
            fill("rtsp://{host}:{port}/ch{ch:02}/0", &vars(4)).unwrap(),
            "rtsp://192.168.1.64:554/ch04/0"
        );
        assert_eq!(
            fill("rtsp://{host}:{port}/ch_1{ch0:02}", &vars(1)).unwrap(),
            "rtsp://192.168.1.64:554/ch_100"
        );
        assert_eq!(
            fill("rtsp://{host}:{port}/{ch0}/profile2", &vars(2)).unwrap(),
            "rtsp://192.168.1.64:554/1/profile2"
        );
        assert_eq!(
            fill("rtsp://{host}:{port}/ch{ch0}_0.264", &vars(1)).unwrap(),
            "rtsp://192.168.1.64:554/ch0_0.264"
        );
    }

    #[test]
    fn a_login_in_the_path_stays_a_placeholder() {
        let t = "rtsp://{host}:{port}/user={user}&password={pass}&channel={ch}&stream=0.sdp?real_stream";
        assert_eq!(
            fill(t, &vars(1)).unwrap(),
            "rtsp://192.168.1.64:554/user={user}&password={pass}&channel=1&stream=0.sdp?real_stream"
        );
    }

    #[test]
    fn unknown_placeholders_are_refused() {
        assert!(fill("rtsp://{host}:7447/{alias}", &vars(1)).unwrap_err().contains("{alias}"));
        assert!(fill("rtsp://{host:554/x", &vars(1)).is_err());
        assert!(uses_channel("/live/{ch}/1/avm"));
        assert!(!uses_channel("/stream1"));
    }
}
