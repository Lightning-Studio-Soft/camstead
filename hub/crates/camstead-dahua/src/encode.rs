//! A channel's streams as its encoder says (`configManager.cgi?action=getConfig&name=Encode`,
//! HTTP API §4.5.4): `MainFormat[0]` is the main stream (`subtype=0`),
//! `ExtraFormat[k]` the extra streams (`subtype=k+1`). Which codecs each
//! takes is `encode.cgi?action=getConfigCaps` (§4.5.3).
//!
//! The codec is read again on every reconnect: an NVR's "H.265 Auto
//! Switch" turns its cameras back to H.265, and some firmware puts the
//! extra streams back after a reboot (IPCamTalk, in the research notes).

use camstead_core::api::{StreamId, StreamInfo};

use crate::kv::Table;

/// One stream's encoder settings, as far as the camera said.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Format {
    /// `H.264`, `H.265`, `MJPG`… as the camera spells it.
    pub compression: Option<String>,
    pub profile: Option<String>,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub video_enable: bool,
    pub audio_enable: bool,
    pub audio: Option<String>,
}

impl Format {
    fn read(t: &Table, head: &str) -> Option<Self> {
        let get = |k: &str| t.get(&format!("{head}.{k}"));
        let int = |k: &str| t.int(&format!("{head}.{k}")).and_then(|n| u32::try_from(n).ok());
        let compression = get("Video.Compression").map(str::to_string);
        compression.as_ref()?;
        Some(Self {
            compression,
            profile: get("Video.Profile").map(str::to_string),
            width: int("Video.Width").unwrap_or(0),
            height: int("Video.Height").unwrap_or(0),
            fps: int("Video.FPS").unwrap_or(0),
            bitrate_kbps: int("Video.BitRate").unwrap_or(0),
            video_enable: t.bool(&format!("{head}.VideoEnable")).unwrap_or(true),
            audio_enable: t.bool(&format!("{head}.AudioEnable")).unwrap_or(false),
            audio: get("Audio.Compression").map(str::to_string),
        })
    }

    /// The hub's codec name (`h264`, `h265`, `mjpeg`).
    pub fn codec(&self) -> String {
        codec_id(self.compression.as_deref().unwrap_or(""))
    }

    /// Video the hub takes: H.264 or H.265 (ADR 0049), not MJPEG.
    pub fn plays_video(&self) -> bool {
        matches!(self.codec().as_str(), "h264" | "h265")
    }

    /// Sound the hub can play: AAC-LC and G.711 (A-law, µ-law; ADR 0050).
    /// G.726, PCM, G.722 and the rest stay silent.
    pub fn plays_audio(&self) -> bool {
        self.audio_enable
            && self.audio.as_deref().is_some_and(|a| {
                matches!(
                    a.to_ascii_uppercase().replace(['.', ' '], "").as_str(),
                    "AAC" | "G711A" | "G711MU" | "G711U"
                )
            })
    }

    fn info(&self, id: StreamId) -> StreamInfo {
        StreamInfo {
            id,
            codec: self.codec(),
            width: self.width,
            height: self.height,
            fps: self.fps,
            bitrate_kbps: self.bitrate_kbps,
        }
    }
}

/// `H.264` → `h264`, `H.265` → `h265`, `MJPG` → `mjpeg`, the rest lowercased.
pub fn codec_id(compression: &str) -> String {
    let c = compression.trim().to_ascii_uppercase().replace(['.', ' '], "");
    match c.as_str() {
        "H264" | "H264B" | "H264H" => "h264".into(),
        "H265" => "h265".into(),
        "MJPG" | "MJPEG" => "mjpeg".into(),
        _ => compression.trim().to_ascii_lowercase(),
    }
}

/// A channel's encoder.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Encode {
    pub main: Option<Format>,
    /// `ExtraFormat[0..]`, as many as the camera listed.
    pub extra: Vec<Option<Format>>,
}

impl Encode {
    /// `channel`: 0-based (the table's `Encode[n]`).
    pub fn parse(t: &Table, channel: u8) -> Self {
        let head = format!("table.Encode[{channel}]");
        let main = Format::read(t, &format!("{head}.MainFormat[0]"));
        let extras = t.indexes(&format!("{head}.ExtraFormat"));
        let count = extras.last().map_or(0, |n| n + 1).min(3);
        let extra = (0..count).map(|k| Format::read(t, &format!("{head}.ExtraFormat[{k}]"))).collect();
        Self { main, extra }
    }

    /// The extra stream used as the hub's `sub`: the first one switched on
    /// that's H.264 (every phone plays it), else H.265 (ADR 0049), else the
    /// first one switched on (a camera whose extra stream 1 was turned to
    /// MJPEG keeps working on 2). `max_extra` is the camera's
    /// `MaxExtraStream`. Its index `k` (`subtype=k+1`).
    pub fn sub_index(&self, max_extra: usize) -> Option<usize> {
        let usable = |k: &usize| self.extra.get(*k).and_then(Option::as_ref).is_some_and(|f| f.video_enable);
        let candidates: Vec<usize> = (0..max_extra.min(self.extra.len())).filter(usable).collect();
        let with = |codec: &str| {
            candidates
                .iter()
                .copied()
                .find(|k| self.extra[*k].as_ref().is_some_and(|f| f.codec() == codec))
        };
        with("h264").or_else(|| with("h265")).or_else(|| candidates.first().copied())
    }

    pub fn sub(&self, max_extra: usize) -> Option<&Format> {
        self.sub_index(max_extra).and_then(|k| self.extra[k].as_ref())
    }

    pub fn streams(&self, max_extra: usize) -> Vec<StreamInfo> {
        let mut out = Vec::new();
        if let Some(m) = &self.main {
            out.push(m.info(StreamId::Main));
        }
        if let Some(s) = self.sub(max_extra) {
            out.push(s.info(StreamId::Sub));
        }
        out
    }

    /// The streams carry sound the hub can play.
    pub fn plays_audio(&self, max_extra: usize) -> bool {
        self.main.as_ref().is_some_and(Format::plays_audio) || self.sub(max_extra).is_some_and(Format::plays_audio)
    }
}

/// `MaxExtraStream`: 1–3 (a doorbell has 1; asking for a stream it doesn't
/// have answers 404 on every try, rroller/dahua #237). 1 when unreadable.
pub fn max_extra(t: &Table) -> usize {
    t.int("table.MaxExtraStream")
        .and_then(|n| usize::try_from(n).ok())
        .map_or(1, |n| n.min(3))
}

/// The video codecs a stream takes (`caps.MainFormat[0].Video.CompressionTypes=H.264,H.265,MJPG`),
/// as the camera spells them: H.264 and H.265 only (MJPEG isn't live video
/// for the hub; asking for it is how a sub stream gets stuck on it).
pub fn codec_choices(caps: &Table, head: &str) -> Vec<String> {
    let mut out: Vec<String> = caps
        .get(&format!("caps.{head}.Video.CompressionTypes"))
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|c| matches!(codec_id(c).as_str(), "h264" | "h265"))
        .map(str::to_string)
        .collect();
    out.dedup();
    out
}

/// The `setConfig` query that turns each stream in `heads` (`MainFormat[0]`,
/// `ExtraFormat[k]`) to H.264 with the Main profile, which every decoder
/// plays (Scrypted's `configureCodecs` writes the same). Its size, frame
/// rate and bit rate stay.
pub fn switch_query(channel: u8, heads: &[&str]) -> String {
    let mut q = String::from("/cgi-bin/configManager.cgi?action=setConfig");
    for head in heads {
        let base = format!("Encode[{channel}].{head}.Video");
        q.push_str(&format!("&{base}.Compression=H.264&{base}.Profile=Main"));
    }
    q
}

/// One of a channel's video encoders (`MainFormat[0]`, a switched-on
/// `ExtraFormat[k]`), for the hub's codec switch (ADR 0051).
#[derive(Debug, Clone, PartialEq)]
pub struct Encoder {
    pub head: String,
    pub format: Format,
    /// What it takes, as the camera spells it (`H.264`, `H.265`); `None`:
    /// the camera's capabilities didn't answer.
    pub choices: Option<Vec<String>>,
    pub stream: Option<StreamId>,
}

impl Encoder {
    pub fn sends_h265(&self) -> bool {
        self.format.codec() == "h265"
    }

    /// An H.265 encoder that takes H.264: the camera lists it, or didn't
    /// say (every Dahua encoder that does H.265 does H.264).
    pub fn switchable(&self) -> bool {
        self.sends_h265() && self.choices.as_ref().is_none_or(|c| c.iter().any(|c| codec_id(c) == "h264"))
    }
}

/// The channel's encoders, largest picture first. `caps`: `getConfigCaps`,
/// `None` when it didn't answer.
pub fn encoders(enc: &Encode, caps: Option<&Table>, max_extra: usize) -> Vec<Encoder> {
    let sub = enc.sub_index(max_extra);
    let mut out = Vec::new();
    let mut add = |head: String, f: &Format, stream: Option<StreamId>| {
        out.push(Encoder {
            choices: caps.map(|c| codec_choices(c, &head)),
            head,
            format: f.clone(),
            stream,
        });
    };
    if let Some(m) = &enc.main {
        add("MainFormat[0]".into(), m, Some(StreamId::Main));
    }
    for (k, f) in enc.extra.iter().enumerate().take(max_extra) {
        if let Some(f) = f.as_ref().filter(|f| f.video_enable) {
            add(format!("ExtraFormat[{k}]"), f, (sub == Some(k)).then_some(StreamId::Sub));
        }
    }
    out.sort_by_key(|e| std::cmp::Reverse(u64::from(e.format.width) * u64::from(e.format.height)));
    out
}

/// The hub's codec name for an encoder (`contracts/hub-api.md` → "Video codec").
fn wire_codec(f: &Format) -> String {
    match f.codec().as_str() {
        c @ ("h264" | "h265") => c.to_string(),
        "mjpeg" => "jpeg".into(),
        _ => "unknown".into(),
    }
}

/// What the hub's `GET /v1/cameras/{id}/codec` answers.
pub fn camera_codec(encoders: &[Encoder]) -> camstead_core::codec::CameraCodec {
    camstead_core::codec::CameraCodec {
        encoders: encoders
            .iter()
            .map(|e| camstead_core::codec::VideoEncoder {
                codec: wire_codec(&e.format),
                width: e.format.width,
                height: e.format.height,
                fps: e.format.fps,
                // What an H.265 encoder can send instead; empty for the others.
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

#[cfg(test)]
mod tests {
    use super::*;

    const ENCODE: &str = "table.Encode[0].MainFormat[0].AudioEnable=true\n\
        table.Encode[0].MainFormat[0].Audio.Compression=G.711A\n\
        table.Encode[0].MainFormat[0].Video.Compression=H.265\n\
        table.Encode[0].MainFormat[0].Video.Profile=Main\n\
        table.Encode[0].MainFormat[0].Video.Width=2688\n\
        table.Encode[0].MainFormat[0].Video.Height=1520\n\
        table.Encode[0].MainFormat[0].Video.FPS=20.000000\n\
        table.Encode[0].MainFormat[0].Video.BitRate=4096\n\
        table.Encode[0].MainFormat[0].VideoEnable=true\n\
        table.Encode[0].MainFormat[1].Video.Compression=H.264\n\
        table.Encode[0].ExtraFormat[0].Video.Compression=MJPG\n\
        table.Encode[0].ExtraFormat[0].Video.Width=704\n\
        table.Encode[0].ExtraFormat[0].Video.Height=480\n\
        table.Encode[0].ExtraFormat[0].VideoEnable=true\n\
        table.Encode[0].ExtraFormat[1].Video.Compression=H.264\n\
        table.Encode[0].ExtraFormat[1].Video.Width=640\n\
        table.Encode[0].ExtraFormat[1].Video.Height=360\n\
        table.Encode[0].ExtraFormat[1].Video.FPS=10\n\
        table.Encode[0].ExtraFormat[1].Video.BitRate=512\n\
        table.Encode[0].ExtraFormat[1].VideoEnable=true\n\
        table.Encode[0].ExtraFormat[1].AudioEnable=true\n\
        table.Encode[0].ExtraFormat[1].Audio.Compression=AAC\n";

    #[test]
    fn main_and_the_first_h264_extra_stream() {
        let e = Encode::parse(&Table::parse(ENCODE), 0);
        let main = e.main.as_ref().unwrap();
        assert_eq!(main.codec(), "h265");
        assert_eq!((main.width, main.height, main.fps, main.bitrate_kbps), (2688, 1520, 20, 4096));
        assert_eq!(e.extra.len(), 2);
        assert_eq!(e.sub_index(2), Some(1), "extra 1 is MJPEG: extra 2 is sub");
        assert_eq!(e.sub_index(1), Some(0), "a camera with one extra stream uses it");
        let streams = e.streams(2);
        assert_eq!(streams.len(), 2);
        assert_eq!((streams[1].codec.as_str(), streams[1].width), ("h264", 640));
        assert!(e.plays_audio(2), "AAC on the sub stream");
        assert!(e.plays_audio(1), "G.711A on main (ADR 0050)");
        for (codec, plays) in [("G.711Mu", true), ("G.726", false), ("PCM", false)] {
            let other = Encode::parse(
                &Table::parse(&ENCODE.replace("Compression=G.711A", &format!("Compression={codec}"))),
                0,
            );
            assert_eq!(other.plays_audio(1), plays, "{codec} on main, MJPEG sub without sound");
        }
        assert!(Encode::parse(&Table::parse(ENCODE), 1).main.is_none(), "no channel 2");
    }

    #[test]
    fn codecs_and_the_switch() {
        assert_eq!(codec_id("H.264"), "h264");
        assert_eq!(codec_id("H.264H"), "h264");
        assert_eq!(codec_id(" H.265 "), "h265");
        assert_eq!(codec_id("MJPG"), "mjpeg");
        let caps = Table::parse(
            "caps.MainFormat[0].Video.CompressionTypes=H.264, H.265,MJPG\ncaps.ExtraFormat[0].Video.CompressionTypes=H.264,MJPG\n",
        );
        assert_eq!(codec_choices(&caps, "MainFormat[0]"), vec!["H.264", "H.265"]);
        assert_eq!(codec_choices(&caps, "ExtraFormat[0]"), vec!["H.264"]);
        assert_eq!(
            switch_query(0, &["MainFormat[0]"]),
            "/cgi-bin/configManager.cgi?action=setConfig&Encode[0].MainFormat[0].Video.Compression=H.264&Encode[0].MainFormat[0].Video.Profile=Main"
        );
        assert_eq!(
            switch_query(3, &["MainFormat[0]", "ExtraFormat[1]"]),
            "/cgi-bin/configManager.cgi?action=setConfig&Encode[3].MainFormat[0].Video.Compression=H.264&Encode[3].MainFormat[0].Video.Profile=Main\
             &Encode[3].ExtraFormat[1].Video.Compression=H.264&Encode[3].ExtraFormat[1].Video.Profile=Main"
        );
        assert_eq!(max_extra(&Table::parse("table.MaxExtraStream=2")), 2);
        assert_eq!(max_extra(&Table::default()), 1);
    }

    #[test]
    fn the_encoders_the_hub_can_switch() {
        let enc = Encode::parse(&Table::parse(ENCODE), 0);
        let caps = Table::parse(
            "caps.MainFormat[0].Video.CompressionTypes=H.264,H.265,MJPG\ncaps.ExtraFormat[1].Video.CompressionTypes=H.264,MJPG\n",
        );
        let list = encoders(&enc, Some(&caps), 2);
        let heads: Vec<(&str, Option<StreamId>)> = list.iter().map(|e| (e.head.as_str(), e.stream)).collect();
        assert_eq!(
            heads,
            vec![
                ("MainFormat[0]", Some(StreamId::Main)),
                ("ExtraFormat[0]", None),
                ("ExtraFormat[1]", Some(StreamId::Sub))
            ],
            "largest first; the MJPEG one isn't the hub's"
        );
        let codec = camera_codec(&list);
        assert!(codec.can_switch);
        assert_eq!(codec.encoders[0].codec, "h265");
        assert_eq!(codec.encoders[0].codecs, vec!["h264", "h265"]);
        assert_eq!(codec.encoders[1].codec, "jpeg");
        assert!(codec.encoders[2].codecs.is_empty(), "only an H.265 encoder lists its choices");
        // An H.265 encoder that lists no H.264: nothing to switch.
        let h265_only = Table::parse("caps.MainFormat[0].Video.CompressionTypes=H.265\n");
        assert!(!camera_codec(&encoders(&enc, Some(&h265_only), 2)).can_switch);
        // Capabilities that didn't answer: a Dahua's H.265 takes H.264.
        assert!(camera_codec(&encoders(&enc, None, 2)).can_switch);
    }
}
