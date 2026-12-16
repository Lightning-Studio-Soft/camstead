//! Streams and codecs from `Simplify.Encode`, one entry per channel
//! (python-dvr's sample, MIT):
//!
//! ```json
//! [ { "MainFormat":  { "AudioEnable": false, "VideoEnable": true,
//!                      "Video": { "BitRate": 2662, "BitRateControl": "VBR", "Compression": "H.265",
//!                                 "FPS": 25, "GOP": 2, "Quality": 4, "Resolution": "1080P" } },
//!     "ExtraFormat": { "AudioEnable": false, "VideoEnable": true,
//!                      "Video": { "BitRate": 552, "Compression": "H.265", "FPS": 20, "Resolution": "D1", … } } } ]
//! ```
//!
//! `MainFormat` is RTSP `stream=0`, `ExtraFormat` `stream=1`. What each can
//! send is `EncodeCapability`'s `EncodeInfo[n].CompressionMask`, bits of
//! Xiongmai's `SDK_CAPTURE_COMP_t` (5 MJPG, 7 H.264, 8 H.265). The codec
//! switch (ADR 0051) writes the device's own array back with only
//! `Compression` changed.

use camstead_core::api::{StreamId, StreamInfo};
use camstead_core::codec::{CameraCodec, VideoEncoder};
use serde_json::Value;

/// `H.264` → `h264`, `H.265` → `h265`, `MJPG` → `mjpeg`, the rest lowercased.
pub fn codec_id(compression: &str) -> String {
    let c = compression.trim().to_ascii_uppercase().replace(['.', ' ', '+'], "");
    match c.as_str() {
        "H264" | "SMARTH264" => "h264".into(),
        "H265" | "H265X" | "SMARTH265" => "h265".into(),
        "MJPG" | "MJPEG" => "mjpeg".into(),
        _ => compression.trim().to_ascii_lowercase(),
    }
}

/// A Xiongmai resolution name's size (`SDK_CAPTURE_SIZE_t`'s names); 0×0
/// for a name not known here. PAL sizes for the analogue names. The hub
/// takes the real size from the stream; this is what it shows before.
pub fn resolution(name: &str) -> (u32, u32) {
    match name.trim().to_ascii_uppercase().as_str() {
        "QCIF" => (176, 144),
        "CIF" => (352, 288),
        "HD1" | "BCIF" => (704, 288),
        "D1" => (704, 576),
        "960H" => (928, 576),
        "QVGA" => (320, 240),
        "VGA" => (640, 480),
        "NHD" => (640, 360),
        "WSVGA" => (1024, 576),
        "720N" => (640, 720),
        "720P" => (1280, 720),
        "960P" | "1_3M" | "1.3M" => (1280, 960),
        "1080N" => (960, 1080),
        "1080P" => (1920, 1080),
        "UXGA" => (1600, 1200),
        "WUXGA" => (1920, 1200),
        "3M" => (2048, 1536),
        "3M_N" => (1024, 1536),
        "4M" => (2560, 1440),
        "4M_N" => (1280, 1440),
        "5M" => (2592, 1944),
        "5M_N" => (1296, 1944),
        "6M" => (3072, 2048),
        "8M" | "4K" => (3840, 2160),
        "4K_N" => (1920, 2160),
        _ => (0, 0),
    }
}

/// One of a channel's encoders.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Format {
    pub compression: String,
    pub resolution: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub video_enable: bool,
    pub audio_enable: bool,
}

impl Format {
    fn read(v: &Value) -> Option<Self> {
        let video = v.get("Video")?;
        let n = |k: &str| video[k].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
        let res = video["Resolution"].as_str().unwrap_or("").trim().to_string();
        let (width, height) = resolution(&res);
        Some(Self {
            compression: video["Compression"].as_str().unwrap_or("").trim().to_string(),
            width,
            height,
            resolution: res,
            fps: n("FPS"),
            bitrate_kbps: n("BitRate"),
            video_enable: v["VideoEnable"].as_bool().unwrap_or(true),
            audio_enable: v["AudioEnable"].as_bool().unwrap_or(false),
        })
    }

    pub fn codec(&self) -> String {
        codec_id(&self.compression)
    }

    fn wire_codec(&self) -> String {
        match self.codec().as_str() {
            c @ ("h264" | "h265") => c.to_string(),
            "mjpeg" => "jpeg".into(),
            _ => "unknown".into(),
        }
    }

    fn info(&self, id: StreamId) -> StreamInfo {
        StreamInfo {
            id,
            codec: self.wire_codec(),
            width: self.width,
            height: self.height,
            fps: self.fps,
            bitrate_kbps: self.bitrate_kbps,
        }
    }
}

/// Which encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Head {
    Main,
    Extra,
}

impl Head {
    pub fn key(self) -> &'static str {
        match self {
            Head::Main => "MainFormat",
            Head::Extra => "ExtraFormat",
        }
    }
}

/// A channel's entry: its `Simplify.Encode` row (or the object itself
/// when the device answers one for its only channel).
fn row(simplify: &Value, channel: u8) -> Option<&Value> {
    match simplify {
        Value::Array(rows) => rows.get(usize::from(channel)),
        Value::Object(_) if channel == 0 => Some(simplify),
        _ => None,
    }
}

fn row_mut(simplify: &mut Value, channel: u8) -> Option<&mut Value> {
    match simplify {
        Value::Array(rows) => rows.get_mut(usize::from(channel)),
        Value::Object(_) if channel == 0 => Some(simplify),
        _ => None,
    }
}

/// A channel's encoders.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Encode {
    pub main: Option<Format>,
    pub extra: Option<Format>,
}

impl Encode {
    pub fn parse(simplify: &Value, channel: u8) -> Self {
        let Some(r) = row(simplify, channel) else {
            return Self::default();
        };
        Self {
            main: Format::read(&r["MainFormat"]),
            extra: Format::read(&r["ExtraFormat"]),
        }
    }

    /// The extra stream, when it's on.
    pub fn sub(&self) -> Option<&Format> {
        self.extra.as_ref().filter(|f| f.video_enable)
    }

    /// The device serves a stream of its own as `sub` (`stream=1`). Not when
    /// it said its extra stream is off: then the main stream is the only one
    /// (the hub's `sub`, as for a single-link RTSP camera).
    pub fn has_sub(&self) -> bool {
        self.sub().is_some() || self.main.is_none()
    }

    /// The hub's streams. A channel the device didn't describe (an NVR's
    /// network camera) has both, codec unknown until they play.
    pub fn streams(&self) -> Vec<StreamInfo> {
        let unknown = Format::default();
        match (&self.main, self.sub()) {
            (main, Some(sub)) => vec![main.as_ref().unwrap_or(&unknown).info(StreamId::Main), sub.info(StreamId::Sub)],
            (Some(main), None) => vec![main.info(StreamId::Sub)],
            (None, None) => vec![unknown.info(StreamId::Main), unknown.info(StreamId::Sub)],
        }
    }

    pub fn plays_audio(&self) -> bool {
        self.main.iter().chain(self.sub()).any(|f| f.audio_enable)
    }

    pub fn any_h265(&self) -> bool {
        self.main.iter().chain(self.sub()).any(|f| f.codec() == "h265")
    }
}

/// `0x00000180` or 384.
fn mask_of(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => {
            let s = s.trim();
            match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                Some(hex) => u64::from_str_radix(hex, 16).ok(),
                None => s.parse().ok(),
            }
        }
        _ => None,
    }
}

/// What the main and extra encoders take (`EncodeCapability`), as the
/// device spells codecs; `None` where it didn't say.
pub fn choices(capability: &Value) -> [Option<Vec<String>>; 2] {
    let mut out = [None, None];
    for (i, info) in capability["EncodeInfo"].as_array().into_iter().flatten().enumerate() {
        let which = match info["StreamType"].as_str().map(str::to_ascii_lowercase) {
            Some(t) if t.contains("main") => 0,
            Some(t) if t.contains("extra") => 1,
            Some(_) => continue,
            None if i < 2 => i,
            None => continue,
        };
        let Some(mask) = mask_of(&info["CompressionMask"]).filter(|m| *m != 0) else {
            continue;
        };
        let mut list = Vec::new();
        for (bit, name) in [(7, "H.264"), (8, "H.265"), (5, "MJPG")] {
            if mask & (1 << bit) != 0 {
                list.push(name.to_string());
            }
        }
        out[which] = Some(list);
    }
    out
}

/// One of a channel's video encoders, for the hub's codec switch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Encoder {
    pub head: Head,
    pub format: Format,
    /// What it takes; `None`: the device didn't say.
    pub choices: Option<Vec<String>>,
    pub stream: Option<StreamId>,
}

impl Encoder {
    pub fn sends_h265(&self) -> bool {
        self.format.codec() == "h265"
    }

    /// An H.265 encoder that takes H.264: the device lists it, or didn't say
    /// (Xiongmai's H.265 boards all encode H.264 too).
    pub fn switchable(&self) -> bool {
        self.sends_h265() && self.choices.as_ref().is_none_or(|c| c.iter().any(|c| codec_id(c) == "h264"))
    }
}

/// The channel's encoders, largest picture first.
pub fn encoders(enc: &Encode, capability: Option<&Value>) -> Vec<Encoder> {
    let [main_choices, extra_choices] = capability.map(choices).unwrap_or_default();
    let mut out = Vec::new();
    if let Some(m) = &enc.main {
        out.push(Encoder {
            head: Head::Main,
            format: m.clone(),
            choices: main_choices,
            stream: Some(if enc.sub().is_some() { StreamId::Main } else { StreamId::Sub }),
        });
    }
    if let Some(e) = enc.sub() {
        out.push(Encoder {
            head: Head::Extra,
            format: e.clone(),
            choices: extra_choices,
            stream: Some(StreamId::Sub),
        });
    }
    out.sort_by_key(|e| std::cmp::Reverse(u64::from(e.format.width) * u64::from(e.format.height)));
    out
}

/// What the hub's `GET /v1/cameras/{id}/codec` answers.
pub fn camera_codec(encoders: &[Encoder]) -> CameraCodec {
    CameraCodec {
        encoders: encoders
            .iter()
            .map(|e| VideoEncoder {
                codec: e.format.wire_codec(),
                width: e.format.width,
                height: e.format.height,
                fps: e.format.fps,
                codecs: if e.sends_h265() {
                    e.choices.iter().flatten().map(|c| codec_id(c)).collect()
                } else {
                    Vec::new()
                },
                stream: e.stream,
            })
            .collect(),
        can_switch: encoders.iter().any(Encoder::switchable),
    }
}

/// The device's `Simplify.Encode` with `heads` of `channel` set to H.264,
/// everything else as it was; `None` when the channel isn't there.
pub fn switched(simplify: &Value, channel: u8, heads: &[Head]) -> Option<Value> {
    let mut out = simplify.clone();
    let r = row_mut(&mut out, channel)?;
    for h in heads {
        let video = r.get_mut(h.key())?.get_mut("Video")?.as_object_mut()?;
        video.insert("Compression".into(), Value::String("H.264".into()));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample(main: &str, extra: &str, extra_on: bool) -> Value {
        json!([{ "ExtraFormat": { "AudioEnable": false, "VideoEnable": extra_on,
                   "Video": { "BitRate": 552, "BitRateControl": "VBR", "Compression": extra, "FPS": 20, "GOP": 2, "Quality": 3, "Resolution": "D1" } },
                 "MainFormat": { "AudioEnable": true, "VideoEnable": true,
                   "Video": { "BitRate": 2662, "BitRateControl": "VBR", "Compression": main, "FPS": 25, "GOP": 2, "Quality": 4, "Resolution": "1080P" } } }])
    }

    #[test]
    fn main_and_extra_streams() {
        let enc = Encode::parse(&sample("H.265", "H.264", true), 0);
        let streams = enc.streams();
        let s: Vec<(&str, &str, u32, u32, u32)> = streams
            .iter()
            .map(|s| (s.id.as_str(), s.codec.as_str(), s.width, s.height, s.fps))
            .collect();
        assert_eq!(s, vec![("main", "h265", 1920, 1080, 25), ("sub", "h264", 704, 576, 20)]);
        assert!(enc.has_sub() && enc.plays_audio() && enc.any_h265());
        // The extra stream off: main is the only one, as `sub`.
        let one = Encode::parse(&sample("H.264", "H.264", false), 0);
        assert!(!one.has_sub());
        assert_eq!(one.streams().len(), 1);
        assert_eq!(one.streams()[0].id, StreamId::Sub);
        assert_eq!(one.streams()[0].width, 1920);
        // A channel it didn't describe: both, unknown.
        let none = Encode::parse(&sample("H.264", "H.264", true), 3);
        assert_eq!(
            none.streams().iter().map(|s| s.codec.as_str()).collect::<Vec<_>>(),
            ["unknown", "unknown"]
        );
        assert!(none.has_sub());
        assert_eq!(resolution("4K"), (3840, 2160));
        assert_eq!(codec_id("H.265"), "h265");
        assert_eq!(codec_id("MJPG"), "mjpeg");
    }

    #[test]
    fn what_each_encoder_takes_and_the_switch() {
        let cap = json!({ "EncodeInfo": [
            { "CompressionMask": "0x00000180", "Enable": true, "StreamType": "MainStream" },
            { "CompressionMask": "0x00000100", "Enable": true, "StreamType": "ExtraStream" } ] });
        let [main, extra] = choices(&cap);
        assert_eq!(main.unwrap(), ["H.264", "H.265"]);
        assert_eq!(extra.unwrap(), ["H.265"]);
        let simplify = sample("H.265", "H.265", true);
        let enc = Encode::parse(&simplify, 0);
        let list = encoders(&enc, Some(&cap));
        assert_eq!(list[0].head, Head::Main);
        assert!(list[0].switchable());
        assert!(!list[1].switchable(), "H.265 only: left as is");
        let codec = camera_codec(&list);
        assert!(codec.can_switch);
        assert_eq!(codec.encoders[0].codecs, ["h264", "h265"]);
        assert_eq!(codec.encoders[0].stream, Some(StreamId::Main));
        // Without the capability, an H.265 encoder counts as switchable.
        assert!(encoders(&enc, None).iter().all(Encoder::switchable));
        // The write: only Compression changes.
        let out = switched(&simplify, 0, &[Head::Main]).unwrap();
        assert_eq!(out[0]["MainFormat"]["Video"]["Compression"], "H.264");
        assert_eq!(out[0]["ExtraFormat"]["Video"]["Compression"], "H.265");
        let mut back = out.clone();
        back[0]["MainFormat"]["Video"]["Compression"] = json!("H.265");
        assert_eq!(back, simplify, "nothing else changed");
        assert_eq!(switched(&simplify, 2, &[Head::Main]), None);
    }
}
