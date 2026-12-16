//! The "bubble" protocol of ESeeCloud and dvr163 devices, as go2rtc's
//! `bubble` source speaks it (pkg/bubble, MIT):
//!
//! - `GET /bubble/live?ch=0&stream=0 HTTP/1.1` answered `200` with
//!   `Content-Type: video/bubble`, then an XML description of the inputs
//!   and their streams (up to 1024 bytes, padded with `#` by some), not
//!   well formed: `<bubble version="1.0" vin="1"><vin0 stream="2">
//!   <stream0 name="720p.264" size="2304x1296" …/>…<vin0></bubble>`;
//! - then frames: `0xAA`, a big-endian length (5 + the payload's), a kind,
//!   a big-endian ticket (milliseconds on media), the payload;
//! - the login (kind 0, ticket `0x0E16C271`): 48 bytes, the length 44, a
//!   zero, the user and the password in 20 bytes each (plain); the answer
//!   is 44 bytes, `[4] == 3`, `[8] == 1` when the login was right;
//! - opening a stream (kind `0x0A`, ticket `0x0E16C2DF`): the channel, the
//!   stream (0 main, 1 sub) and 1, little-endian;
//! - media (kind 1): a length, the type (0 sound, 1 a keyframe, 2 another
//!   frame), the channel, then an Annex B frame, or for sound a 36-byte
//!   header (the codec's name at 20, `g711a`; its rate at 28) and the
//!   samples.

use bytes::Bytes;
use camstead_cloudkeys::{AudioCodec, VideoCodec};

pub const SYNC: u8 = 0xAA;
pub const AUTH: u8 = 0x00;
pub const MEDIA: u8 = 0x01;
pub const HEARTBEAT: u8 = 0x02;
/// The device has as many viewers as it takes, and closes.
pub const TOO_MANY: u8 = 0x08;
pub const OPEN: u8 = 0x0A;
pub const LOGIN_TICKET: u32 = 0x0E16_C271;
pub const OPEN_TICKET: u32 = 0x0E16_C2DF;
/// The user's and the password's room in the login.
pub const FIELD: usize = 20;
/// No frame is larger (a 4K keyframe is about 1 MB).
pub const MAX_FRAME: usize = 8 << 20;

/// One frame on the wire.
pub fn frame(kind: u8, ticket: u32, payload: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(10 + payload.len());
    b.push(SYNC);
    b.extend_from_slice(&u32::try_from(5 + payload.len()).unwrap_or(u32::MAX).to_be_bytes());
    b.push(kind);
    b.extend_from_slice(&ticket.to_be_bytes());
    b.extend_from_slice(payload);
    b
}

/// The HTTP request that starts a session.
pub fn request(channel: u32, stream: u32) -> String {
    format!("GET /bubble/live?ch={channel}&stream={stream} HTTP/1.1\r\n\r\n")
}

/// The login's payload; `Err` when the user or password won't fit.
pub fn login(user: &str, password: &str) -> Result<[u8; 48], &'static str> {
    if user.len() > FIELD || password.len() > FIELD {
        return Err("the user and the password take 20 characters at most");
    }
    let mut b = [0u8; 48];
    b[..4].copy_from_slice(&44u32.to_be_bytes());
    b[8..8 + user.len()].copy_from_slice(user.as_bytes());
    b[28..28 + password.len()].copy_from_slice(password.as_bytes());
    Ok(b)
}

/// The login's answer: whether it was right, or `None` if it isn't one.
pub fn login_answer(payload: &[u8]) -> Option<bool> {
    (payload.len() == 44 && payload[4] == 3).then(|| payload[8] == 1)
}

/// A login's user and password, as a device reads them (the fake).
pub fn login_fields(payload: &[u8]) -> Option<(String, String)> {
    if payload.len() != 48 {
        return None;
    }
    let field = |b: &[u8]| {
        let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
        String::from_utf8_lossy(&b[..end]).into_owned()
    };
    Some((field(&payload[8..28]), field(&payload[28..48])))
}

/// Opening `channel`'s `stream`.
pub fn open(channel: u32, stream: u32) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[..4].copy_from_slice(&channel.to_le_bytes());
    b[4..8].copy_from_slice(&stream.to_le_bytes());
    b[8..12].copy_from_slice(&1u32.to_le_bytes());
    b
}

/// What a media frame carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Media {
    Video {
        keyframe: bool,
        channel: u8,
        data: Bytes,
    },
    /// `codec`: `None` for a codec Camstead doesn't play (AAC's framing
    /// isn't known here).
    Audio {
        channel: u8,
        codec: Option<AudioCodec>,
        rate: u32,
        data: Bytes,
    },
}

/// The sound header's length.
pub const AUDIO_HEADER: usize = 36;

pub fn media(payload: &Bytes) -> Option<Media> {
    if payload.len() < 6 {
        return None;
    }
    let channel = payload[5];
    match payload[4] {
        1 | 2 => Some(Media::Video {
            keyframe: payload[4] == 1,
            channel,
            data: payload.slice(6..),
        }),
        0 if payload.len() >= 6 + AUDIO_HEADER => {
            let h = &payload[6..6 + AUDIO_HEADER];
            let name_end = h[20..28].iter().position(|c| *c == 0).map_or(28, |i| 20 + i);
            let name = String::from_utf8_lossy(&h[20..name_end]).to_ascii_lowercase();
            let rate = u32::from_le_bytes([h[28], h[29], h[30], h[31]]);
            let codec = match name.as_str() {
                "g711a" | "g711" | "alaw" | "pcma" => Some(AudioCodec::Pcma),
                "g711u" | "ulaw" | "pcmu" => Some(AudioCodec::Pcmu),
                _ => None,
            };
            Some(Media::Audio {
                channel,
                codec,
                rate: if rate == 0 { 8000 } else { rate },
                data: payload.slice(6 + AUDIO_HEADER..),
            })
        }
        _ => None,
    }
}

/// A sound payload as a device writes it (the fake).
pub fn audio_payload(channel: u8, name: &str, rate: u32, pts_us: u64, samples: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(6 + AUDIO_HEADER + samples.len());
    b.extend_from_slice(&u32::try_from(AUDIO_HEADER + samples.len()).unwrap_or(0).to_be_bytes());
    b.push(0);
    b.push(channel);
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&u32::try_from(samples.len()).unwrap_or(0).to_le_bytes());
    b.extend_from_slice(&pts_us.to_le_bytes());
    b.extend_from_slice(&u32::try_from(pts_us / 1_000_000).unwrap_or(0).to_le_bytes());
    let mut n = [0u8; 8];
    n[..name.len().min(8)].copy_from_slice(&name.as_bytes()[..name.len().min(8)]);
    b.extend_from_slice(&n);
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(samples);
    b
}

/// A video payload as a device writes it (the fake).
pub fn video_payload(channel: u8, keyframe: bool, frame: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(6 + frame.len());
    b.extend_from_slice(&u32::try_from(frame.len()).unwrap_or(0).to_be_bytes());
    b.push(if keyframe { 1 } else { 2 });
    b.push(channel);
    b.extend_from_slice(frame);
    b
}

/// One of an input's streams, as the XML says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamDesc {
    pub name: String,
    pub codec: VideoCodec,
    pub size: (u32, u32),
}

/// The device's inputs (a recorder's channels) and each one's streams.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Layout {
    pub inputs: Vec<Vec<StreamDesc>>,
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let i = tag.find(&key)? + key.len();
    let end = tag[i..].find('"')?;
    Some(&tag[i..i + end])
}

/// The XML's inputs and streams; at least one input.
pub fn layout(xml: &str) -> Layout {
    let head = xml.find("<bubble").map(|i| &xml[i..]).unwrap_or(xml);
    let head_tag = head.split('>').next().unwrap_or_default();
    let count = attr(head_tag, "vin")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, 256);
    let mut inputs = Vec::with_capacity(count);
    for i in 0..count {
        let open = format!("<vin{i} ");
        let Some(start) = head.find(&open) else {
            // An input the XML leaves out: like the first.
            inputs.push(inputs.first().cloned().unwrap_or_default());
            continue;
        };
        let rest = &head[start..];
        let end = rest[1..]
            .find("<vin")
            .map(|e| e + 1)
            .or_else(|| rest.find("</bubble"))
            .unwrap_or(rest.len());
        let block = &rest[..end];
        let mut streams = Vec::new();
        for k in 0..8 {
            let Some(s) = block.find(&format!("<stream{k} ")) else { break };
            let tag = block[s..].split('>').next().unwrap_or_default();
            let name = attr(tag, "name").unwrap_or_default().to_string();
            let size = attr(tag, "size")
                .and_then(|v| v.split_once('x'))
                .and_then(|(w, h)| Some((w.trim().parse().ok()?, h.trim().parse().ok()?)))
                .unwrap_or((0, 0));
            let codec = if name.contains(".265") || name.contains("h265") {
                VideoCodec::H265
            } else {
                VideoCodec::H264
            };
            streams.push(StreamDesc { name, codec, size });
        }
        inputs.push(streams);
    }
    Layout { inputs }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<bubble version="1.0" vin="1"><vin0 stream="2"><stream0 name="720p.264" size="2304x1296" x1="yes" x2="yes" x4="yes" /><stream1 name="360p.265" size="640x360" x1="yes" x2="yes" x4="yes" /><vin0></bubble>########"#;

    #[test]
    fn the_xml_as_go2rtc_quotes_it() {
        let l = layout(XML);
        assert_eq!(l.inputs.len(), 1);
        assert_eq!(
            l.inputs[0],
            vec![
                StreamDesc {
                    name: "720p.264".into(),
                    codec: VideoCodec::H264,
                    size: (2304, 1296)
                },
                StreamDesc {
                    name: "360p.265".into(),
                    codec: VideoCodec::H265,
                    size: (640, 360)
                },
            ]
        );
    }

    #[test]
    fn a_recorders_inputs() {
        let xml = r#"<bubble version="1.0" vin="3"><vin0 stream="1"><stream0 name="1080p.264" size="1920x1080" /><vin0><vin1 stream="1"><stream0 name="1080p.265" size="1920x1080" /><vin1></bubble>"#;
        let l = layout(xml);
        assert_eq!(l.inputs.len(), 3);
        assert_eq!(l.inputs[1][0].codec, VideoCodec::H265);
        // The third, left out, is taken as the first.
        assert_eq!(l.inputs[2], l.inputs[0]);
        assert_eq!(layout("junk").inputs, vec![Vec::new()]);
    }

    #[test]
    fn frames_and_the_login() {
        assert_eq!(
            frame(OPEN, OPEN_TICKET, &[1, 2])[..10],
            [0xAA, 0, 0, 0, 7, 0x0A, 0x0E, 0x16, 0xC2, 0xDF]
        );
        let l = login("admin", "secret").unwrap();
        assert_eq!(&l[..4], &[0, 0, 0, 44]);
        assert_eq!(login_fields(&l), Some(("admin".into(), "secret".into())));
        assert!(login("admin", "a password longer than twenty").is_err());
        let mut answer = [0u8; 44];
        answer[4] = 3;
        assert_eq!(login_answer(&answer), Some(false));
        answer[8] = 1;
        assert_eq!(login_answer(&answer), Some(true));
        assert_eq!(login_answer(&[0u8; 12]), None);
        assert_eq!(open(2, 1), [2, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn media_round_trips() {
        let v = Bytes::from(video_payload(3, true, &[0, 0, 0, 1, 0x65]));
        assert_eq!(
            media(&v),
            Some(Media::Video {
                keyframe: true,
                channel: 3,
                data: Bytes::from_static(&[0, 0, 0, 1, 0x65])
            })
        );
        let a = Bytes::from(audio_payload(0, "g711a", 8000, 40_000, &[0xd5; 320]));
        let Some(Media::Audio { codec, rate, data, .. }) = media(&a) else {
            panic!("sound");
        };
        assert_eq!((codec, rate, data.len()), (Some(AudioCodec::Pcma), 8000, 320));
        let aac = Bytes::from(audio_payload(0, "aac", 16000, 0, &[1, 2, 3]));
        assert!(matches!(media(&aac), Some(Media::Audio { codec: None, .. })));
    }
}
