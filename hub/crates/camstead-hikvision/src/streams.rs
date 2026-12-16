//! A channel's streams: `/Streaming/Channels/{ch}01` (main) and `{ch}02`
//! (sub) over RTSP, each described by `/ISAPI/Streaming/channels/{id}`
//! (codec, size, frame rate, bit rate, sound), and the codec switch.
//!
//! Many 4K and 8 MP models ship with H.265 (or H.265+, Hikvision's "Smart
//! Codec": the same codec with long, changing GOPs) on the main stream.
//! The owner can switch it to H.264 through the hub's codec switch
//! (`/v1/cameras/{id}/codec`, ADR 0051): the hub reads the stream's whole
//! `StreamingChannel`, changes `Video/videoCodecType` and turns
//! `SmartCodec` and `SVC` off, `PUT`s it back with everything else as it
//! was, and reads it again (Scrypted's `configureCodecs` makes the same
//! change; facts only).

use camstead_core::api::{StreamId, StreamInfo};
use camstead_core::codec::{H264, H265, VideoEncoder};

use crate::xml::{self, Edits};

/// The stream id: channel × 100 + 1 (main) or 2 (sub).
pub fn stream_id(channel: u32, stream: StreamId) -> u32 {
    channel * 100
        + match stream {
            StreamId::Main => 1,
            StreamId::Sub => 2,
        }
}

/// One stream as its `StreamingChannel` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stream {
    pub id: u32,
    /// `h264`, `h265`, `jpeg` (MJPEG), or the device's own name, lowercase.
    pub codec: String,
    /// H.264+ / H.265+ (Smart Codec) is on.
    pub smart: bool,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
    /// The sound's codec, when the stream carries sound.
    pub audio: Option<String>,
}

/// `H.265` → `h265`.
pub fn codec_name(hik: &str) -> String {
    let c = hik.trim().to_ascii_uppercase().replace(['.', ' '], "");
    match c.trim_end_matches('+') {
        "H264" | "AVC" => "h264".into(),
        "H265" | "HEVC" => "h265".into(),
        "MJPEG" | "JPEG" => "jpeg".into(),
        other => other.to_ascii_lowercase(),
    }
}

/// `h264` → `H.264`, as the device writes it.
pub fn hik_codec(name: &str) -> Option<&'static str> {
    match name {
        "h264" => Some("H.264"),
        "h265" => Some("H.265"),
        _ => None,
    }
}

pub fn parse_stream(text: &str) -> Result<Stream, String> {
    let doc = xml::parse(text.trim())?;
    let root = doc.root_element();
    if root.tag_name().name() != "StreamingChannel" {
        return Err(format!("expected StreamingChannel, got {}", root.tag_name().name()));
    }
    let video = xml::child(root, "Video").ok_or("a stream without video")?;
    let u = |name: &str| xml::child_u32(video, name).unwrap_or(0);
    let hik = xml::child_text(video, "videoCodecType").unwrap_or("H.264");
    let smart = hik.ends_with('+') || xml::child(video, "SmartCodec").and_then(|s| xml::child_bool(s, "enabled")) == Some(true);
    let bitrate = match xml::child_text(video, "videoQualityControlType") {
        Some(t) if t.eq_ignore_ascii_case("CBR") => u("constantBitRate"),
        _ => match u("vbrUpperCap") {
            0 => u("constantBitRate"),
            n => n,
        },
    };
    let audio = xml::child(root, "Audio")
        .filter(|a| xml::child_bool(*a, "enabled") == Some(true))
        .and_then(|a| xml::child_text(a, "audioCompressionType"))
        .map(str::to_string);
    Ok(Stream {
        id: xml::child_u32(root, "id").unwrap_or(0),
        codec: codec_name(hik),
        smart,
        width: u("videoResolutionWidth"),
        height: u("videoResolutionHeight"),
        // `maxFrameRate` is in hundredths (2500 = 25 fps).
        fps: u("maxFrameRate").div_ceil(100),
        bitrate_kbps: bitrate,
        audio,
    })
}

impl Stream {
    pub fn info(&self, id: StreamId) -> StreamInfo {
        StreamInfo {
            id,
            codec: self.codec.clone(),
            width: self.width,
            height: self.height,
            fps: self.fps,
            bitrate_kbps: self.bitrate_kbps,
        }
    }

    /// Sound the hub can play and record: AAC, and G.711 (Hikvision's
    /// default, ADR 0050). G.726, MP2L2, PCM and Opus stay silent.
    pub fn audio_supported(&self) -> bool {
        self.audio
            .as_deref()
            .is_some_and(|a| matches!(a.to_ascii_lowercase().replace('.', "").as_str(), "aac" | "g711ulaw" | "g711alaw"))
    }
}

/// The codecs a stream can send (`…/capabilities`), as the hub names them
/// (`h264`, `h265`, `jpeg`).
pub fn codec_options(caps: &str) -> Vec<String> {
    let Ok(doc) = xml::parse(caps.trim()) else { return Vec::new() };
    let Some(node) = xml::path(doc.root_element(), &["Video", "videoCodecType"]) else {
        return Vec::new();
    };
    let mut out: Vec<String> = xml::options(node)
        .iter()
        .map(|o| codec_name(o))
        .filter(|c| matches!(c.as_str(), H264 | H265 | "jpeg"))
        .collect();
    out.dedup();
    out
}

/// `xml` (a `StreamingChannel` as read) with its codec set to `to`
/// (`H.264`/`H.265`); to H.264 also with Smart Codec and SVC off. The rest
/// goes back as it came.
pub fn switch_codec(text: &str, to: &str) -> Result<String, String> {
    let doc = xml::parse(text)?;
    let root = doc.root_element();
    let video = xml::child(root, "Video").ok_or("a stream without video")?;
    let codec = xml::child(video, "videoCodecType").ok_or("a stream without a codec")?;
    let mut edits = Edits::new();
    edits.set_text(text, codec, to);
    if to == "H.264" {
        for block in ["SmartCodec", "SVC"] {
            if let Some(enabled) = xml::child(video, block).and_then(|b| xml::child(b, "enabled")) {
                edits.set_text(text, enabled, "false");
            }
        }
    }
    Ok(edits.apply(text))
}

/// The stream as the hub's codec view shows it (ADR 0051): what it sends,
/// and for an H.265 one what its capabilities say it can send instead.
pub fn encoder(stream: &Stream, options: &[String], id: StreamId) -> VideoEncoder {
    let codec = match stream.codec.as_str() {
        c @ (H264 | H265 | "jpeg") => c.to_string(),
        _ => "unknown".into(),
    };
    VideoEncoder {
        codecs: if codec == H265 { options.to_vec() } else { Vec::new() },
        codec,
        width: stream.width,
        height: stream.height,
        fps: stream.fps,
        stream: Some(id),
    }
}

/// It sends H.265 and can send H.264 instead.
pub fn switchable(stream: &Stream, options: &[String]) -> bool {
    stream.codec == H265 && options.iter().any(|o| o == H264)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: &str = include_str!("../tests/fixtures/streaming_channel_101.xml");
    const SUB: &str = include_str!("../tests/fixtures/streaming_channel_102.xml");
    const CAPS: &str = include_str!("../tests/fixtures/streaming_channel_101_capabilities.xml");

    #[test]
    fn reads_each_streams_codec_size_and_rates() {
        let main = parse_stream(MAIN).unwrap();
        assert_eq!(
            main,
            Stream {
                id: 101,
                codec: "h265".into(),
                smart: true,
                width: 3840,
                height: 2160,
                fps: 20,
                bitrate_kbps: 8192,
                audio: Some("G.711ulaw".into()),
            }
        );
        assert!(main.audio_supported(), "G.711 µ-law plays (ADR 0050)");
        for (codec, plays) in [
            ("G.711alaw", true),
            ("AAC", true),
            ("G.726", false),
            ("MP2L2", false),
            ("OPUS", false),
        ] {
            let s = Stream {
                audio: Some(codec.into()),
                ..main.clone()
            };
            assert_eq!(s.audio_supported(), plays, "{codec}");
        }
        let sub = parse_stream(SUB).unwrap();
        assert_eq!(
            (sub.codec.as_str(), sub.smart, sub.fps, sub.bitrate_kbps, sub.audio.clone()),
            ("h264", false, 15, 512, None)
        );
        assert_eq!(sub.info(StreamId::Sub).codec, "h264");
        assert_eq!(stream_id(1, StreamId::Main), 101);
        assert_eq!(stream_id(12, StreamId::Sub), 1202);
    }

    #[test]
    fn codec_names_both_ways() {
        assert_eq!(codec_name("H.265+"), "h265");
        assert_eq!(codec_name("H.264"), "h264");
        assert_eq!(codec_name("MJPEG"), "jpeg");
        assert_eq!(hik_codec("h264"), Some("H.264"));
        assert_eq!(hik_codec("jpeg"), None);
        assert_eq!(codec_options(CAPS), vec!["h264", "h265"]);
        assert_eq!(codec_options("<StreamingChannel/>"), Vec::<String>::new());
    }

    #[test]
    fn the_switch_changes_the_codec_and_turns_smart_codec_off_only() {
        let out = switch_codec(MAIN, "H.264").unwrap();
        let s = parse_stream(&out).unwrap();
        assert_eq!((s.codec.as_str(), s.smart), ("h264", false));
        // Everything else is as it was, byte for byte.
        let expected = MAIN
            .replace("<videoCodecType>H.265<", "<videoCodecType>H.264<")
            .replace("<SmartCodec><enabled>true<", "<SmartCodec><enabled>false<");
        assert_eq!(out, expected);
        // Back to H.265 leaves Smart Codec alone.
        let back = switch_codec(&out, "H.265").unwrap();
        assert_eq!(parse_stream(&back).unwrap().codec, "h265");
        assert!(back.contains("<SmartCodec><enabled>false<"));
    }

    #[test]
    fn an_h265_stream_that_lists_h264_can_switch() {
        let main = parse_stream(MAIN).unwrap();
        let sub = parse_stream(SUB).unwrap();
        let options = codec_options(CAPS);
        let e = encoder(&main, &options, StreamId::Main);
        assert_eq!(
            (e.codec.as_str(), e.width, e.height, e.fps, e.stream),
            ("h265", 3840, 2160, 20, Some(StreamId::Main))
        );
        assert_eq!(e.codecs, vec!["h264", "h265"]);
        assert!(switchable(&main, &options));
        // A stream whose capabilities list nothing, or one in H.264, can't.
        assert!(!switchable(&main, &[]));
        assert!(!switchable(&sub, &options));
        assert!(
            encoder(&sub, &options, StreamId::Sub).codecs.is_empty(),
            "only an H.265 one lists them"
        );
    }
}
