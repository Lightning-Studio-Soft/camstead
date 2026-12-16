//! The DVRIP frame (Xiongmai's "Sofia" / NETSurveillance protocol, TCP
//! 34567): a 20-byte header, then the payload. The layout and the message
//! ids follow python-dvr (OpenIPC, MIT License, see `NOTICE`), `struct`
//! format `BB2xII2xHI`:
//!
//! | bytes | what |
//! |---|---|
//! | 0 | `0xFF` |
//! | 1 | version (0) |
//! | 2–3 | reserved |
//! | 4–7 | session id (little-endian) |
//! | 8–11 | sequence number |
//! | 12–13 | a media or snapshot message's packet count and this packet's index |
//! | 14–15 | message id |
//! | 16–19 | payload length |
//!
//! A JSON payload ends with `\n\0`. The answer to message `n` is `n + 1`;
//! alarms come unasked as [`msg::ALARM`] once the session asked for them
//! ([`msg::GUARD`]).

use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt};

pub const HEAD: u8 = 0xFF;
pub const HEADER_LEN: usize = 20;
/// The largest payload read (a snapshot is the biggest answer).
pub const MAX_PAYLOAD: usize = 8 << 20;

/// Message ids (Xiongmai's "DVRIP interface protocol", as python-dvr has
/// them). Each answer is the request's id + 1.
pub mod msg {
    /// `LOGIN_REQ2`: the JSON login (`LoginType: DVRIP-Web`, the Sofia hash).
    pub const LOGIN: u16 = 1000;
    pub const LOGOUT: u16 = 1002;
    pub const KEEPALIVE: u16 = 1006;
    /// `SystemInfo`.
    pub const SYSINFO: u16 = 1020;
    pub const CONFIG_SET: u16 = 1040;
    pub const CONFIG_GET: u16 = 1042;
    /// `ChannelTitle`, read.
    pub const CHANNEL_TITLE_GET: u16 = 1048;
    /// `SystemFunction`, `EncodeCapability`.
    pub const ABILITY_GET: u16 = 1360;
    /// `OPPTZControl`.
    pub const PTZ: u16 = 1400;
    /// `AlarmSet` (guard): the session gets the device's alarms from then on.
    pub const GUARD: u16 = 1500;
    /// `AlarmInfo`, pushed by the device.
    pub const ALARM: u16 = 1504;
    /// `OPSNAP`: a JPEG of a channel.
    pub const SNAP: u16 = 1560;
}

/// Return codes (`Ret`), from the protocol's table as python-dvr lists it.
pub mod ret {
    pub const OK: i64 = 100;
    /// Done; the device wants a restart for it to apply.
    pub const OK_RESTART: i64 = 150;
    pub const NOT_PERMITTED: i64 = 103;
    pub const NOT_LOGGED_IN: i64 = 105;
    pub const WRONG_LOGIN: i64 = 106;
    pub const NO_RIGHTS: i64 = 107;
    pub const NO_PTZ_PROTOCOL: i64 = 118;
    pub const NOT_LOGGED_IN_2: i64 = 202;
    pub const WRONG_PASSWORD: i64 = 203;
    pub const NO_SUCH_USER: i64 = 204;
    /// The device locked logins out (too many wrong ones).
    pub const LOCKED: i64 = 205;
    pub const BLACKLISTED: i64 = 206;
    pub const BLACKLISTED_2: i64 = 207;
    pub const INVALID_COMMAND: i64 = 502;
    pub const NOT_SUPPORTED: i64 = 605;
    pub const NO_SUCH_CONFIG: i64 = 607;

    pub fn is_ok(ret: i64) -> bool {
        ret == OK || ret == OK_RESTART
    }

    /// The user or the password is wrong.
    pub fn refuses_login(ret: i64) -> bool {
        matches!(ret, WRONG_LOGIN | WRONG_PASSWORD | NO_SUCH_USER)
    }

    /// The device holds logins from here out.
    pub fn locks(ret: i64) -> bool {
        matches!(ret, LOCKED | BLACKLISTED | BLACKLISTED_2)
    }

    /// The session ended on the device's side.
    pub fn logged_out(ret: i64) -> bool {
        matches!(ret, NOT_LOGGED_IN | NOT_LOGGED_IN_2)
    }

    /// The device doesn't have that (command, configuration, feature).
    pub fn missing(ret: i64) -> bool {
        matches!(ret, INVALID_COMMAND | NOT_SUPPORTED | NO_SUCH_CONFIG | NO_PTZ_PROTOCOL)
    }

    /// The account may not.
    pub fn forbidden(ret: i64) -> bool {
        matches!(ret, NOT_PERMITTED | NO_RIGHTS)
    }
}

/// One frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub version: u8,
    pub session: u32,
    pub seq: u32,
    /// Packets in this message (media, snapshots); 0 or 1 otherwise.
    pub total: u8,
    /// This packet's index among them.
    pub index: u8,
    pub msg: u16,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum FrameError {
    #[error("not a DVRIP frame (first byte {0:#04x})")]
    NotDvrip(u8),
    #[error("a {0}-byte payload is over the limit")]
    TooLong(usize),
}

impl Frame {
    /// A JSON request (or answer): `body` and `\n\0`.
    pub fn json(session: u32, seq: u32, msg: u16, body: &Value) -> Self {
        let mut payload = body.to_string().into_bytes();
        payload.extend_from_slice(b"\n\0");
        Self {
            version: 0,
            session,
            seq,
            total: 0,
            index: 0,
            msg,
            payload,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_LEN + self.payload.len());
        out.push(HEAD);
        out.push(self.version);
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&self.session.to_le_bytes());
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.push(self.total);
        out.push(self.index);
        out.extend_from_slice(&self.msg.to_le_bytes());
        let len = u32::try_from(self.payload.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&self.payload);
        out
    }

    /// The header's fields and the payload's length.
    pub fn header(h: &[u8; HEADER_LEN], max: usize) -> Result<(Frame, usize), FrameError> {
        if h[0] != HEAD {
            return Err(FrameError::NotDvrip(h[0]));
        }
        let u32_at = |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
        let len = usize::try_from(u32_at(16)).unwrap_or(usize::MAX);
        if len > max {
            return Err(FrameError::TooLong(len));
        }
        Ok((
            Frame {
                version: h[1],
                session: u32_at(4),
                seq: u32_at(8),
                total: h[12],
                index: h[13],
                msg: u16::from_le_bytes([h[14], h[15]]),
                payload: Vec::new(),
            },
            len,
        ))
    }

    /// The payload as JSON, if it is.
    pub fn json_body(&self) -> Option<Value> {
        parse_json(&self.payload)
    }
}

/// Reads one frame (header and payload).
pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R, max: usize) -> std::io::Result<Frame> {
    let mut h = [0u8; HEADER_LEN];
    r.read_exact(&mut h).await?;
    let (mut frame, len) = Frame::header(&h, max).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload).await?;
    frame.payload = payload;
    Ok(frame)
}

/// A JSON payload: its `\n\0` tail and any NULs dropped, control
/// characters other than tabs and line breaks left out, bytes that aren't
/// UTF-8 replaced (firmwares write channel titles in GBK). python-dvr reads
/// it the same way (`strict=False`, Latin-1).
pub fn parse_json(payload: &[u8]) -> Option<Value> {
    let end = payload
        .iter()
        .rposition(|b| !matches!(b, 0 | b'\n' | b'\r' | b' '))
        .map_or(0, |i| i + 1);
    let cleaned: Vec<u8> = payload[..end]
        .iter()
        .copied()
        .filter(|b| *b >= 0x20 || matches!(b, b'\t' | b'\n' | b'\r'))
        .collect();
    if !cleaned.starts_with(b"{") && !cleaned.starts_with(b"[") {
        return None;
    }
    serde_json::from_str(&String::from_utf8_lossy(&cleaned)).ok()
}

/// An answer's `Ret`.
pub fn ret_of(v: &Value) -> Option<i64> {
    v["Ret"].as_i64().or_else(|| v["Ret"].as_str().and_then(|s| s.trim().parse().ok()))
}

/// The session id as JSON bodies carry it: `0x0000000B`.
pub fn session_hex(id: u32) -> String {
    format!("{id:#010X}").replace("0X", "0x")
}

/// `0x0000000B` (or a number) → 11.
pub fn parse_session(v: &Value) -> Option<u32> {
    match v {
        Value::String(s) => {
            let s = s.trim();
            let hex = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
            u32::from_str_radix(hex, 16).ok()
        }
        Value::Number(n) => n.as_u64().and_then(|n| u32::try_from(n).ok()),
        _ => None,
    }
}

/// What a return code means, for logs.
pub fn describe(code: i64) -> &'static str {
    match code {
        100 => "OK",
        101 => "unknown error",
        102 => "unsupported version",
        103 => "request not permitted",
        104 => "user already logged in",
        105 | 202 => "user not logged in",
        106 => "username or password incorrect",
        107 => "no permission",
        108 => "timeout",
        117 => "message format error",
        118 => "PTZ protocol not set",
        150 => "OK, restart needed",
        203 => "password incorrect",
        204 => "user invalid",
        205 => "locked",
        206 | 207 => "blacklisted",
        502 => "command invalid",
        605 => "feature not supported",
        607 => "configuration does not exist",
        608 => "configuration parse error",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn a_frame_comes_back_as_it_went() {
        let f = Frame::json(0x0b, 7, msg::KEEPALIVE, &json!({ "Name": "KeepAlive", "SessionID": "0x0000000B" }));
        let bytes = f.encode();
        // python-dvr's struct.pack("BB2xII2xHI", 255, 0, 11, 7, 1006, len).
        assert_eq!(&bytes[..4], &[0xff, 0, 0, 0]);
        assert_eq!(&bytes[4..8], &11u32.to_le_bytes());
        assert_eq!(&bytes[8..12], &7u32.to_le_bytes());
        assert_eq!(&bytes[14..16], &1006u16.to_le_bytes());
        assert_eq!(
            usize::try_from(u32::from_le_bytes(bytes[16..20].try_into().unwrap())).unwrap(),
            f.payload.len()
        );
        assert!(bytes.ends_with(b"}\n\0"));
        let back = read_frame(&mut &bytes[..], MAX_PAYLOAD).await.unwrap();
        assert_eq!(back, f);
        assert_eq!(back.json_body().unwrap()["Name"], "KeepAlive");
    }

    #[tokio::test]
    async fn what_isnt_a_frame_is_refused() {
        let mut bytes = Frame::json(1, 1, msg::LOGIN, &json!({})).encode();
        bytes[0] = b'H';
        assert!(read_frame(&mut &bytes[..], MAX_PAYLOAD).await.is_err());
        let mut long = Frame::json(1, 1, msg::LOGIN, &json!({})).encode();
        long[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read_frame(&mut &long[..], MAX_PAYLOAD).await.is_err());
    }

    #[test]
    fn json_as_firmwares_write_it() {
        // A trailing space in a key (the login's "DeviceType "), a NUL tail,
        // a stray control byte and a GBK title.
        let mut raw = b"{ \"DeviceType \" : \"IPC\", \"Ret\" : 100, \"T\" : \"a\x01b\", \"N\" : \"\xc9\xe3\" }\n\0\0".to_vec();
        raw.push(0);
        let v = parse_json(&raw).unwrap();
        assert_eq!(v["DeviceType "], "IPC");
        assert_eq!(ret_of(&v), Some(100));
        assert_eq!(v["T"], "ab");
        assert!(parse_json(b"\xff\xd8\xff\xe0").is_none(), "a JPEG isn't JSON");
        assert_eq!(ret_of(&json!({ "Ret": "203" })), Some(203));
    }

    #[test]
    fn session_ids_in_bodies() {
        assert_eq!(session_hex(11), "0x0000000B");
        assert_eq!(parse_session(&json!("0x0000000B")), Some(11));
        assert_eq!(parse_session(&json!("0X1f")), Some(31));
        assert_eq!(parse_session(&json!(5)), Some(5));
        assert_eq!(parse_session(&json!(null)), None);
        assert!(ret::refuses_login(203) && ret::locks(205) && ret::logged_out(105) && ret::missing(607));
        assert!(ret::is_ok(150) && !ret::is_ok(106));
    }
}
