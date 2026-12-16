//! `monitor.cgi`'s stream: `multipart/x-mixed-replace` parts of
//! `text/plain`, each one line, `doorbell:H` (pressed), `doorbell:L`,
//! `motionsensor:H` (motion) or `motionsensor:L`. The boundary and part
//! headers are skipped; only those lines count.

use bytes::BytesMut;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    Doorbell(bool),
    Motion(bool),
}

/// One line's meaning, if it's an event.
pub fn parse_line(line: &str) -> Option<Said> {
    let (what, level) = line.trim().split_once(':')?;
    let high = match level.trim() {
        "H" => true,
        "L" => false,
        _ => return None,
    };
    match what.trim() {
        "doorbell" => Some(Said::Doorbell(high)),
        "motionsensor" => Some(Said::Motion(high)),
        _ => None,
    }
}

/// Bytes in, whole lines out.
#[derive(Debug, Default)]
pub struct Lines {
    buf: BytesMut,
}

impl Lines {
    /// What `chunk` finished. A line longer than 4 KiB is dropped (no
    /// event line is).
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<Said> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        while let Some(i) = self.buf.iter().position(|b| *b == b'\n') {
            let line = self.buf.split_to(i + 1);
            if let Some(s) = std::str::from_utf8(&line).ok().and_then(parse_line) {
                out.push(s);
            }
        }
        if self.buf.len() > 4096 {
            self.buf.clear();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_monitors_lines() {
        assert_eq!(parse_line("doorbell:H\r\n"), Some(Said::Doorbell(true)));
        assert_eq!(parse_line("doorbell:L"), Some(Said::Doorbell(false)));
        assert_eq!(parse_line("motionsensor:H"), Some(Said::Motion(true)));
        assert_eq!(parse_line("motionsensor:L"), Some(Said::Motion(false)));
        assert_eq!(parse_line("--ioboundary"), None);
        assert_eq!(parse_line("Content-Type: text/plain"), None);
        assert_eq!(parse_line("rfid:H"), None);
    }

    #[test]
    fn parts_split_anywhere() {
        let stream = b"--ioboundary\r\nContent-Type: text/plain\r\n\r\ndoorbell:L\r\n\r\n--ioboundary\r\nContent-Type: text/plain\r\n\r\nmotionsensor:H\r\n\r\n";
        let mut lines = Lines::default();
        let mut said = Vec::new();
        for piece in stream.chunks(7) {
            said.extend(lines.feed(piece));
        }
        assert_eq!(said, vec![Said::Doorbell(false), Said::Motion(true)]);
    }
}
