//! An RTSP connection's bytes, cut into what the bridge rewrites: messages
//! (a start line, headers, a body of `Content-Length` bytes) and
//! interleaved data (`$`, a channel, a 16-bit length, RTP or RTCP), which
//! passes as it came (RFC 2326 §10.12).

use bytes::{Buf, Bytes, BytesMut};

/// A message's start line and headers can't be longer than this.
const MAX_HEAD: usize = 64 * 1024;
/// Nor its body (an SDP, a parameter list).
const MAX_BODY: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unit {
    /// A whole interleaved frame, its 4-byte header included.
    Data(Bytes),
    /// A request or a response.
    Message(Message),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Message {
    /// The start line.
    pub start: String,
    /// Each header as (name, value), in order.
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
}

impl Message {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// A request's method (`DESCRIBE`…), `None` for a response.
    pub fn method(&self) -> Option<&str> {
        if self.start.starts_with("RTSP/") {
            return None;
        }
        self.start.split(' ').next()
    }

    /// A request's URI.
    pub fn uri(&self) -> Option<&str> {
        self.method()?;
        self.start.split(' ').nth(1)
    }

    /// The bytes on the wire, `Content-Length` set to the body's.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.start.len() + 256 + self.body.len());
        out.extend_from_slice(self.start.as_bytes());
        out.extend_from_slice(b"\r\n");
        let mut length_written = false;
        for (name, value) in &self.headers {
            if name.eq_ignore_ascii_case("Content-Length") {
                if length_written {
                    continue;
                }
                length_written = true;
                out.extend_from_slice(format!("{name}: {}\r\n", self.body.len()).as_bytes());
                continue;
            }
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(b": ");
            out.extend_from_slice(value.as_bytes());
            out.extend_from_slice(b"\r\n");
        }
        if !length_written && !self.body.is_empty() {
            out.extend_from_slice(format!("Content-Length: {}\r\n", self.body.len()).as_bytes());
        }
        out.extend_from_slice(b"\r\n");
        out.extend_from_slice(&self.body);
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum FrameError {
    #[error("an RTSP message's head is too long")]
    HeadTooLong,
    #[error("an RTSP message's body is too long")]
    BodyTooLong,
    #[error("an RTSP message isn't text: {0}")]
    NotText(String),
    #[error("a bad Content-Length: {0}")]
    BadLength(String),
}

/// Bytes in, units out.
#[derive(Default)]
pub(crate) struct Framer {
    buf: BytesMut,
}

impl Framer {
    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }

    /// The next whole unit, or `None` until more bytes come.
    pub fn next(&mut self) -> Result<Option<Unit>, FrameError> {
        // Blank lines between messages (some servers send them) carry nothing.
        while matches!(self.buf.first(), Some(b'\r' | b'\n')) {
            self.buf.advance(1);
        }
        let Some(&first) = self.buf.first() else {
            return Ok(None);
        };
        if first == b'$' {
            if self.buf.len() < 4 {
                return Ok(None);
            }
            let len = usize::from(u16::from_be_bytes([self.buf[2], self.buf[3]]));
            if self.buf.len() < 4 + len {
                return Ok(None);
            }
            return Ok(Some(Unit::Data(self.buf.split_to(4 + len).freeze())));
        }
        let Some((head_len, sep)) = head_end(&self.buf) else {
            if self.buf.len() > MAX_HEAD {
                return Err(FrameError::HeadTooLong);
            }
            return Ok(None);
        };
        if head_len > MAX_HEAD {
            return Err(FrameError::HeadTooLong);
        }
        let head = std::str::from_utf8(&self.buf[..head_len]).map_err(|e| FrameError::NotText(e.to_string()))?;
        let mut lines = head.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
        let start = lines.next().unwrap_or_default().to_string();
        let mut headers: Vec<(String, String)> = Vec::new();
        for line in lines {
            if line.is_empty() {
                continue;
            }
            // A folded line goes on the header before it.
            if line.starts_with([' ', '\t'])
                && let Some((_, v)) = headers.last_mut()
            {
                v.push(' ');
                v.push_str(line.trim());
                continue;
            }
            match line.split_once(':') {
                Some((n, v)) => headers.push((n.trim().to_string(), v.trim().to_string())),
                None => headers.push((line.trim().to_string(), String::new())),
            }
        }
        let length = match headers.iter().find(|(n, _)| n.eq_ignore_ascii_case("Content-Length")) {
            Some((_, v)) => v.parse::<usize>().map_err(|_| FrameError::BadLength(v.clone()))?,
            None => 0,
        };
        if length > MAX_BODY {
            return Err(FrameError::BodyTooLong);
        }
        let total = head_len + sep + length;
        if self.buf.len() < total {
            return Ok(None);
        }
        let mut all = self.buf.split_to(total);
        let body = all.split_off(head_len + sep).freeze();
        Ok(Some(Unit::Message(Message { start, headers, body })))
    }
}

/// Where a message's head ends: its length and the blank line's (`\r\n\r\n`
/// or a bare `\n\n`).
fn head_end(buf: &[u8]) -> Option<(usize, usize)> {
    let crlf = buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| (i, 4));
    let lf = buf.windows(2).position(|w| w == b"\n\n").map(|i| (i, 2));
    match (crlf, lf) {
        (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(f: &mut Framer) -> Vec<Unit> {
        let mut out = Vec::new();
        while let Some(u) = f.next().unwrap() {
            out.push(u);
        }
        out
    }

    #[test]
    fn messages_and_interleaved_data_come_apart_whatever_the_chunks() {
        let sdp = "v=0\r\nm=video 0 RTP/AVP 96\r\n";
        let reply = format!(
            "RTSP/1.0 200 OK\r\nCSeq: 2\r\nContent-Base: rtsps://h:322/s/\r\nContent-Length: {}\r\n\r\n{sdp}",
            sdp.len()
        );
        let mut wire = reply.clone().into_bytes();
        wire.extend_from_slice(&[b'$', 0, 0, 3, 1, 2, 3]);
        wire.extend_from_slice(b"\r\n");
        wire.extend_from_slice(b"GET_PARAMETER rtsps://h:322/s/ RTSP/1.0\nCSeq: 3\n\n");
        // One byte at a time, then all at once: the same units.
        let mut slow = Framer::default();
        let mut got = Vec::new();
        for b in &wire {
            slow.push(&[*b]);
            got.extend(units(&mut slow));
        }
        let mut fast = Framer::default();
        fast.push(&wire);
        assert_eq!(got, units(&mut fast));
        assert_eq!(got.len(), 3);
        let Unit::Message(m) = &got[0] else { panic!() };
        assert_eq!(m.start, "RTSP/1.0 200 OK");
        assert_eq!(m.header("content-base"), Some("rtsps://h:322/s/"));
        assert_eq!(m.body, sdp.as_bytes());
        assert_eq!(m.method(), None);
        assert_eq!(m.encode(), reply.as_bytes(), "encodes back to what came");
        assert_eq!(got[1], Unit::Data(Bytes::from_static(&[b'$', 0, 0, 3, 1, 2, 3])));
        let Unit::Message(m) = &got[2] else { panic!() };
        assert_eq!((m.method(), m.uri()), (Some("GET_PARAMETER"), Some("rtsps://h:322/s/")));
    }

    #[test]
    fn a_body_that_changes_gets_its_length() {
        let m = Message {
            start: "RTSP/1.0 200 OK".into(),
            headers: vec![("CSeq".into(), "1".into()), ("Content-Length".into(), "3".into())],
            body: Bytes::from_static(b"hello"),
        };
        assert_eq!(m.encode(), b"RTSP/1.0 200 OK\r\nCSeq: 1\r\nContent-Length: 5\r\n\r\nhello");
    }

    #[test]
    fn oversized_or_broken_messages_are_errors() {
        let mut f = Framer::default();
        f.push(&vec![b'A'; MAX_HEAD + 10]);
        assert_eq!(f.next(), Err(FrameError::HeadTooLong));
        let mut f = Framer::default();
        f.push(b"RTSP/1.0 200 OK\r\nContent-Length: x\r\n\r\n");
        assert!(matches!(f.next(), Err(FrameError::BadLength(_))));
        let mut f = Framer::default();
        f.push(format!("RTSP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n", MAX_BODY + 1).as_bytes());
        assert_eq!(f.next(), Err(FrameError::BodyTooLong));
    }
}
