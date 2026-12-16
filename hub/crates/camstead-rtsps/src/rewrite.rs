//! The two names of one stream: retina's (`rtsp://127.0.0.1:<port>/<token>…`)
//! and the camera's (`rtsps://<host>:<port>…`). Requests going out are
//! renamed (and re-signed) to the camera's, answers coming in to retina's,
//! so each side sees its own URL everywhere: request lines, `Content-Base`,
//! `Content-Location`, `RTP-Info`, the SDP's `a=control`.

use std::borrow::Cow;

use bytes::Bytes;

use crate::digest::Authorization;
use crate::framing::Message;

/// The default RTSPS port (RFC 2326 §3.2).
pub const DEFAULT_PORT: u16 = 322;

#[derive(Debug, Clone)]
pub(crate) struct Mapping {
    /// `rtsp://127.0.0.1:<port>/<token>`: what retina is given.
    local: String,
    /// The camera's URL up to its path: `rtsps://host:port` as it was given.
    remote: String,
    /// Lowercase, as the URL has it (`[::1]` with brackets).
    host: String,
    port: u16,
    /// Whether the given URL named its port.
    explicit_port: bool,
}

impl Mapping {
    pub fn new(local: String, remote: &url::Url) -> Self {
        let host = remote.host_str().unwrap_or_default().to_ascii_lowercase();
        let port = remote.port().unwrap_or(DEFAULT_PORT);
        let authority = match remote.port() {
            Some(p) => format!("{host}:{p}"),
            None => host.clone(),
        };
        Self {
            local,
            remote: format!("{}://{authority}", remote.scheme()),
            host,
            port,
            explicit_port: remote.port().is_some(),
        }
    }

    pub fn local_base(&self) -> &str {
        &self.local
    }

    /// Whether `s` starts with retina's name for the stream.
    pub fn is_local(&self, s: &str) -> bool {
        s.strip_prefix(&self.local).is_some_and(ends_url_base)
    }

    /// Every retina name in `s` as the camera's.
    pub fn to_camera<'a>(&self, s: &'a str) -> Cow<'a, str> {
        if !s.contains(&self.local) {
            return Cow::Borrowed(s);
        }
        let mut out = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(i) = rest.find(&self.local) {
            let after = &rest[i + self.local.len()..];
            out.push_str(&rest[..i]);
            if ends_url_base(after) {
                out.push_str(&self.remote);
            } else {
                out.push_str(&self.local);
            }
            rest = after;
        }
        out.push_str(rest);
        Cow::Owned(out)
    }

    /// Every URL of the camera's in `s` (`rtsps://` or `rtsp://`, its host
    /// with its port, or without when it's the default) as retina's.
    pub fn to_local<'a>(&self, s: &'a str) -> Cow<'a, str> {
        let lower = s.to_ascii_lowercase();
        if !lower.contains("rtsp://") && !lower.contains("rtsps://") {
            return Cow::Borrowed(s);
        }
        let mut out = String::with_capacity(s.len() + 32);
        let mut i = 0;
        let mut changed = false;
        while i < s.len() {
            let found = [
                lower[i..].find("rtsps://").map(|p| (p, 8)),
                lower[i..].find("rtsp://").map(|p| (p, 7)),
            ]
            .into_iter()
            .flatten()
            .min_by_key(|(p, _)| *p);
            let Some((at, scheme_len)) = found else { break };
            let start = i + at;
            let auth_start = start + scheme_len;
            let auth_end = s[auth_start..]
                .find(|c: char| matches!(c, '/' | '?' | '#' | ';' | ',' | '"' | '\'' | '>' | '<') || c.is_whitespace())
                .map_or(s.len(), |e| auth_start + e);
            out.push_str(&s[i..start]);
            if self.is_camera(&lower[auth_start..auth_end]) {
                out.push_str(&self.local);
                changed = true;
            } else {
                out.push_str(&s[start..auth_end]);
            }
            i = auth_end;
        }
        if !changed {
            return Cow::Borrowed(s);
        }
        out.push_str(&s[i..]);
        Cow::Owned(out)
    }

    /// Whether a (lowercase) authority is the camera's.
    fn is_camera(&self, authority: &str) -> bool {
        // A login before the host never comes back from a camera; ignore it.
        let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
        if authority == self.host {
            return self.port == DEFAULT_PORT || !self.explicit_port;
        }
        match authority.rsplit_once(':') {
            Some((h, p)) if !p.contains(']') => h == self.host && p.parse::<u16>().ok() == Some(self.port),
            _ => false,
        }
    }

    /// A request from retina, for the camera: its URI, headers and Digest
    /// answer renamed. `None` when it isn't retina's (the first request
    /// must name the token).
    pub fn request_out(&self, m: &Message, login: &Login, first: bool) -> Option<Message> {
        let method = m.method()?;
        let uri = m.uri().unwrap_or_default();
        if first && !self.is_local(uri) {
            return None;
        }
        let mut out = m.clone();
        out.start = self.to_camera(&m.start).into_owned();
        for (name, value) in &mut out.headers {
            if name.eq_ignore_ascii_case("Authorization") {
                if let Some(a) = Authorization::parse(value)
                    && let Some(signed_for) = a.get("uri")
                    && self.is_local(signed_for)
                {
                    let new_uri = self.to_camera(signed_for).into_owned();
                    // Not signed with the camera's login: passed on as it
                    // was (the camera refuses it).
                    if let Some(b) = a.resigned(method, &login.username, &login.password, &new_uri) {
                        *value = b.encode();
                    }
                }
                continue;
            }
            *value = self.to_camera(value).into_owned();
        }
        Some(out)
    }

    /// A message from the camera, for retina: its URLs (start line,
    /// headers, an SDP body) renamed.
    pub fn message_in(&self, m: &Message) -> Message {
        let mut out = m.clone();
        out.start = self.to_local(&m.start).into_owned();
        for (_, value) in &mut out.headers {
            *value = self.to_local(value).into_owned();
        }
        let sdp = m.header("Content-Type").is_some_and(|t| t.to_ascii_lowercase().contains("sdp")) || m.body.starts_with(b"v=0");
        if sdp
            && let Ok(text) = std::str::from_utf8(&m.body)
            && let Cow::Owned(t) = self.to_local(text)
        {
            out.body = Bytes::from(t);
        }
        out
    }
}

/// What follows a URL's base: its path, query, fragment, or nothing.
fn ends_url_base(after: &str) -> bool {
    after.is_empty() || after.starts_with(['/', '?', '#', ';', ',', '"', ' ', '\r', '\n', '>'])
}

/// The camera's login, for re-signing Digest answers.
#[derive(Clone)]
pub(crate) struct Login {
    pub username: String,
    pub password: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::framing::{Framer, Unit};

    fn mapping(url: &str) -> Mapping {
        Mapping::new("rtsp://127.0.0.1:40000/tok".into(), &url::Url::parse(url).unwrap())
    }

    #[test]
    fn retinas_names_become_the_cameras_and_back() {
        let m = mapping("rtsps://Cam.Lan:322/stream0");
        assert_eq!(m.to_camera("rtsp://127.0.0.1:40000/tok/stream0"), "rtsps://cam.lan:322/stream0");
        assert_eq!(
            m.to_camera("rtsp://127.0.0.1:40000/tok/stream0/trackID=1"),
            "rtsps://cam.lan:322/stream0/trackID=1"
        );
        assert_eq!(
            m.to_camera("rtsp://127.0.0.1:40000/tokx/s"),
            "rtsp://127.0.0.1:40000/tokx/s",
            "another token"
        );
        assert!(m.is_local("rtsp://127.0.0.1:40000/tok/stream0") && !m.is_local("rtsp://127.0.0.1:40000/token"));
        // What the camera writes, whatever the scheme's case, with the
        // default port or without it.
        for theirs in [
            "rtsps://cam.lan:322/stream0/",
            "RTSPS://CAM.LAN:322/stream0/",
            "rtsps://cam.lan/stream0/",
            "rtsp://cam.lan:322/stream0/",
        ] {
            assert_eq!(m.to_local(theirs), "rtsp://127.0.0.1:40000/tok/stream0/", "{theirs}");
        }
        for not_theirs in ["rtsps://cam.lan:3220/s", "rtsps://cam.lan.evil:322/s", "rtsps://other:322/s"] {
            assert_eq!(m.to_local(not_theirs), not_theirs);
        }
        let rtp_info = "url=rtsps://cam.lan:322/stream0/trackID=0;seq=1;rtptime=2,url=rtsps://cam.lan:322/stream0/trackID=1;seq=3";
        assert_eq!(
            m.to_local(rtp_info),
            "url=rtsp://127.0.0.1:40000/tok/stream0/trackID=0;seq=1;rtptime=2,url=rtsp://127.0.0.1:40000/tok/stream0/trackID=1;seq=3"
        );
    }

    #[test]
    fn another_port_must_be_named() {
        let m = mapping("rtsps://10.0.0.5:7441/AbC?x=1");
        assert_eq!(m.to_camera("rtsp://127.0.0.1:40000/tok/AbC?x=1"), "rtsps://10.0.0.5:7441/AbC?x=1");
        assert_eq!(m.to_local("rtsps://10.0.0.5:7441/AbC/"), "rtsp://127.0.0.1:40000/tok/AbC/");
        assert_eq!(m.to_local("rtsps://10.0.0.5/AbC/"), "rtsps://10.0.0.5/AbC/", "322 isn't 7441");
        // No port given: the default one.
        let m = mapping("rtsps://10.0.0.5/live");
        assert_eq!(m.to_camera("rtsp://127.0.0.1:40000/tok/live"), "rtsps://10.0.0.5/live");
        assert_eq!(m.to_local("rtsps://10.0.0.5:322/live/"), "rtsp://127.0.0.1:40000/tok/live/");
    }

    fn message(raw: &str) -> Message {
        let mut f = Framer::default();
        f.push(raw.as_bytes());
        match f.next().unwrap() {
            Some(Unit::Message(m)) => m,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_sdp_answer_comes_back_in_retinas_names_with_its_new_length() {
        let m = mapping("rtsps://cam:322/stream0");
        let sdp = "v=0\r\na=control:rtsps://cam:322/stream0/\r\nm=video 0 RTP/AVP 96\r\na=control:trackID=0\r\n";
        let raw = format!(
            "RTSP/1.0 200 OK\r\nCSeq: 2\r\nContent-Base: rtsps://cam:322/stream0/\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{sdp}",
            sdp.len()
        );
        let out = m.message_in(&message(&raw));
        assert_eq!(out.header("Content-Base"), Some("rtsp://127.0.0.1:40000/tok/stream0/"));
        let body = std::str::from_utf8(&out.body).unwrap();
        assert!(body.contains("a=control:rtsp://127.0.0.1:40000/tok/stream0/\r\n"), "{body}");
        let wire = String::from_utf8(out.encode()).unwrap();
        assert!(wire.contains(&format!("Content-Length: {}\r\n", body.len())), "{wire}");
    }

    #[test]
    fn requests_go_out_in_the_cameras_names_signed_for_them() {
        let m = mapping("rtsps://cam:322/stream0");
        let login = Login {
            username: "u".into(),
            password: "p".into(),
        };
        let local_uri = "rtsp://127.0.0.1:40000/tok/stream0";
        let mut a = Authorization::parse(&format!(
            r#"Digest username="u", realm="r", nonce="n", uri="{local_uri}", response="x""#
        ))
        .unwrap();
        let signed = a.response_for("DESCRIBE", local_uri, "p").unwrap();
        a = Authorization::parse(&a.encode().replace("response=\"x\"", &format!("response=\"{signed}\""))).unwrap();
        let req = message(&format!(
            "DESCRIBE {local_uri} RTSP/1.0\r\nCSeq: 2\r\nAuthorization: {}\r\nAccept: application/sdp\r\n\r\n",
            a.encode()
        ));
        let out = m.request_out(&req, &login, true).unwrap();
        assert_eq!(out.start, "DESCRIBE rtsps://cam:322/stream0 RTSP/1.0");
        let auth = Authorization::parse(out.header("Authorization").unwrap()).unwrap();
        assert_eq!(auth.get("uri"), Some("rtsps://cam:322/stream0"));
        assert_eq!(
            auth.get("response"),
            auth.response_for("DESCRIBE", "rtsps://cam:322/stream0", "p").as_deref(),
            "signed for the camera's URI"
        );
        // Signed with another password: passed on as it was.
        let wrong = Login {
            username: "u".into(),
            password: "q".into(),
        };
        let out = m.request_out(&req, &wrong, true).unwrap();
        assert_eq!(out.header("Authorization"), req.header("Authorization"));
        // The first request must name the token.
        let stranger = message("DESCRIBE rtsp://127.0.0.1:40000/stream0 RTSP/1.0\r\nCSeq: 1\r\n\r\n");
        assert!(m.request_out(&stranger, &login, true).is_none());
    }
}
