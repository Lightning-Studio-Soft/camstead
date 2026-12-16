//! The media services: Media 1 (`ver10/media`) and Media 2 (`ver20/media`,
//! Profile T). Profiles, their encoders, their RTSP streams and snapshot
//! addresses, and the switch from H.265 to H.264 (ADR 0051).
//!
//! Media 1 is what the driver was checked with (the E1 Pro); Media 2 is
//! used when Media 1 is missing or has no stream the hub can use. A
//! switch reads the encoder's options, writes the same configuration with
//! H.264 at the nearest size, frame rate and keyframe interval the camera
//! takes, and reads the profiles back.

use camstead_core::api::{StreamId, StreamInfo};

use crate::soap::{self, Client, MEDIA, MEDIA2, SCHEMA, SoapError};

/// Which media service a profile came from (and the calls go to).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Version {
    #[default]
    V1,
    V2,
}

impl Version {
    fn namespace(self) -> &'static str {
        match self {
            Version::V1 => MEDIA,
            Version::V2 => MEDIA2,
        }
    }
}

/// One media profile, as much as the hub needs.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Profile {
    pub token: String,
    /// `H264`, `H265`, `JPEG`, `MPEG4`, or empty when the camera didn't
    /// say (Dahua recorders leave most unset).
    pub encoding: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
    /// The profile has a PTZ configuration (moving the camera needs one).
    pub ptz: bool,
    /// Its video encoder, as read (for a codec switch).
    pub encoder: Option<Encoder>,
}

/// A video encoder configuration, kept whole: a switch writes it back with
/// only what has to change.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Encoder {
    pub token: String,
    pub name: String,
    pub use_count: String,
    pub quality: String,
    pub encoding_interval: Option<String>,
    pub gov_length: Option<u32>,
    /// `H264Profile` (Media 1) or the `Profile` attribute (Media 2).
    pub profile: Option<String>,
    /// Media 2's `ConstantBitRate`.
    pub constant_bitrate: Option<String>,
    pub multicast: Option<Multicast>,
    /// Media 1's `SessionTimeout`.
    pub session_timeout: Option<String>,
    pub guaranteed_frame_rate: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Multicast {
    pub kind: String,
    pub address: String,
    pub port: String,
    pub ttl: String,
    pub auto_start: String,
}

/// `H264`, `H265`… from what cameras write (`H.264`, `HEVC`, `h265`).
pub fn normalize(encoding: &str) -> String {
    let e: String = encoding
        .trim()
        .to_ascii_uppercase()
        .chars()
        .filter(|c| !matches!(c, '.' | '-' | '_' | ' '))
        .collect();
    match e.as_str() {
        "H264" | "AVC" => "H264".into(),
        "H265" | "HEVC" => "H265".into(),
        "JPEG" | "MJPEG" => "JPEG".into(),
        "MPEG4" | "MPV4ES" | "MP4VES" => "MPEG4".into(),
        _ => e,
    }
}

/// The hub's name for a codec (`h264`, `h265`, `unknown`).
pub fn wire_codec(encoding: &str) -> String {
    match normalize(encoding).as_str() {
        "" => "unknown".into(),
        e => e.to_ascii_lowercase(),
    }
}

impl Profile {
    pub fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    pub fn info(&self, id: StreamId) -> StreamInfo {
        StreamInfo {
            id,
            codec: wire_codec(&self.encoding),
            width: self.width,
            height: self.height,
            fps: self.fps,
            bitrate_kbps: self.bitrate_kbps,
        }
    }

    pub fn is_h265(&self) -> bool {
        self.encoding == "H265"
    }
}

/// A number as cameras write it (`25`, `25.000000`).
fn number(text: Option<&str>) -> u32 {
    text.and_then(|t| t.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map_or(0, |v| v.round().min(f64::from(u32::MAX)) as u32)
}

fn child<'a, 'i>(node: roxmltree::Node<'a, 'i>, local: &str) -> Option<roxmltree::Node<'a, 'i>> {
    node.children().find(|n| n.is_element() && n.tag_name().name() == local)
}

fn child_text<'a>(node: roxmltree::Node<'a, '_>, local: &str) -> Option<&'a str> {
    child(node, local).and_then(|n| n.text()).map(str::trim)
}

fn encoder(node: roxmltree::Node, version: Version) -> Encoder {
    let multicast = child(node, "Multicast").map(|m| {
        let addr = child(m, "Address");
        let kind = addr.and_then(|a| child_text(a, "Type")).unwrap_or("IPv4").to_string();
        let address = addr
            .and_then(|a| child_text(a, "IPv4Address").or_else(|| child_text(a, "IPv6Address")))
            .unwrap_or("0.0.0.0")
            .to_string();
        Multicast {
            kind,
            address,
            port: child_text(m, "Port").unwrap_or("0").to_string(),
            ttl: child_text(m, "TTL").unwrap_or("0").to_string(),
            auto_start: child_text(m, "AutoStart").unwrap_or("false").to_string(),
        }
    });
    let (gov_length, profile) = match version {
        Version::V1 => {
            let h264 = child(node, "H264");
            (
                h264.and_then(|h| child_text(h, "GovLength")).map(|t| number(Some(t))),
                h264.and_then(|h| child_text(h, "H264Profile")).map(str::to_string),
            )
        }
        Version::V2 => (
            node.attribute("GovLength").map(|t| number(Some(t))),
            node.attribute("Profile").map(str::to_string),
        ),
    };
    let rate = child(node, "RateControl");
    Encoder {
        token: node.attribute("token").unwrap_or("").to_string(),
        name: child_text(node, "Name").unwrap_or("").to_string(),
        use_count: child_text(node, "UseCount").unwrap_or("1").to_string(),
        quality: child_text(node, "Quality").unwrap_or("1").to_string(),
        encoding_interval: rate.and_then(|r| child_text(r, "EncodingInterval")).map(str::to_string),
        gov_length,
        profile,
        constant_bitrate: rate.and_then(|r| r.attribute("ConstantBitRate")).map(str::to_string),
        multicast,
        session_timeout: child_text(node, "SessionTimeout").map(str::to_string),
        guaranteed_frame_rate: node.attribute("GuaranteedFrameRate").map(str::to_string),
    }
}

/// The video profiles in a `GetProfilesResponse` of either version.
pub fn parse_profiles(xml: &str, version: Version) -> Result<Vec<Profile>, SoapError> {
    let doc = soap::parse(xml)?;
    let (encoder_name, ptz_name) = match version {
        Version::V1 => ("VideoEncoderConfiguration", "PTZConfiguration"),
        Version::V2 => ("VideoEncoder", "PTZ"),
    };
    let mut out = Vec::new();
    for p in soap::find_all(doc.root(), "Profiles") {
        let Some(token) = p.attribute("token") else { continue };
        let Some(enc) = soap::find(p, encoder_name) else {
            continue;
        };
        let rate = child(enc, "RateControl");
        let resolution = child(enc, "Resolution");
        out.push(Profile {
            token: token.to_string(),
            encoding: normalize(child_text(enc, "Encoding").unwrap_or("")),
            width: number(resolution.and_then(|r| child_text(r, "Width"))),
            height: number(resolution.and_then(|r| child_text(r, "Height"))),
            fps: number(rate.and_then(|r| child_text(r, "FrameRateLimit"))),
            bitrate_kbps: number(rate.and_then(|r| child_text(r, "BitrateLimit"))),
            ptz: soap::find(p, ptz_name).is_some(),
            encoder: Some(encoder(enc, version)),
        });
    }
    Ok(out)
}

/// The main stream (the largest H.264 or H.265 profile) and a smaller one
/// for live view, when there is one. At the same size H.264 comes first:
/// every phone plays it, and H.265 only where the phone decodes it (ADR
/// 0049; the hub serves the other stream, or says why, and
/// `capabilities.codecSwitch` offers H.264, ADR 0051). Profiles that don't
/// say their codec (Dahua recorders) only when no profile does; JPEG and
/// MPEG-4 never.
pub fn pick(profiles: &[Profile]) -> Option<(Profile, Option<Profile>)> {
    let said = |p: &&Profile| matches!(p.encoding.as_str(), "H264" | "H265");
    let mut video: Vec<&Profile> = profiles.iter().filter(said).collect();
    if video.is_empty() {
        video = profiles.iter().filter(|p| p.encoding.is_empty()).collect();
    }
    video.sort_by_key(|p| (std::cmp::Reverse(p.pixels()), p.encoding != "H264"));
    let main = (*video.first()?).clone();
    let smaller: Vec<&&Profile> = video.iter().filter(|p| p.pixels() < main.pixels()).collect();
    let least = smaller.last().map(|p| p.pixels());
    // The smallest size; of those, H.264 first.
    let sub = smaller
        .iter()
        .filter(|p| Some(p.pixels()) == least)
        .min_by_key(|p| p.encoding != "H264")
        .map(|p| (**p).clone());
    Some((main, sub))
}

pub fn stream_uri_body(token: &str, version: Version) -> String {
    match version {
        Version::V1 => format!(
            "<GetStreamUri xmlns=\"{MEDIA}\"><StreamSetup><Stream xmlns=\"{SCHEMA}\">RTP-Unicast</Stream>\
             <Transport xmlns=\"{SCHEMA}\"><Protocol>RTSP</Protocol></Transport></StreamSetup>\
             <ProfileToken>{}</ProfileToken></GetStreamUri>",
            soap::escape(token)
        ),
        Version::V2 => format!(
            "<GetStreamUri xmlns=\"{MEDIA2}\"><Protocol>RTSP</Protocol><ProfileToken>{}</ProfileToken></GetStreamUri>",
            soap::escape(token)
        ),
    }
}

pub fn snapshot_uri_body(token: &str, version: Version) -> String {
    format!(
        "<GetSnapshotUri xmlns=\"{}\"><ProfileToken>{}</ProfileToken></GetSnapshotUri>",
        version.namespace(),
        soap::escape(token)
    )
}

pub fn profiles_body(version: Version) -> String {
    match version {
        Version::V1 => format!("<GetProfiles xmlns=\"{MEDIA}\"/>"),
        Version::V2 => format!("<GetProfiles xmlns=\"{MEDIA2}\"><Type>All</Type></GetProfiles>"),
    }
}

/// The `Uri` in a `GetStreamUriResponse` or `GetSnapshotUriResponse`.
pub fn parse_uri(xml: &str) -> Result<String, SoapError> {
    let doc = soap::parse(xml)?;
    soap::text(doc.root(), "Uri")
        .map(str::to_string)
        .ok_or_else(|| SoapError::Invalid("no Uri".into()))
}

/// `url` without any `user:pass@` (the hub passes credentials apart).
pub fn without_userinfo(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => {
            let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
            let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
            format!("{scheme}://{host}{path}")
        }
        None => url.to_string(),
    }
}

pub async fn profiles(client: &Client, media: &str, version: Version) -> Result<Vec<Profile>, SoapError> {
    parse_profiles(&client.call(media, &profiles_body(version)).await?, version)
}

pub async fn stream_uri(client: &Client, media: &str, token: &str, version: Version) -> Result<String, SoapError> {
    Ok(without_userinfo(&parse_uri(
        &ask_twice(client, media, &stream_uri_body(token, version)).await?,
    )?))
}

pub async fn snapshot_uri(client: &Client, media: &str, token: &str, version: Version) -> Result<String, SoapError> {
    parse_uri(&ask_twice(client, media, &snapshot_uri_body(token, version)).await?)
}

/// Asked again after a fault: a busy E1 Pro answers a token it just listed
/// with `ter:NoProfile` or `ter:InvalidArgVal` after ~10 s, and with the
/// address the next time (2026-10-12).
async fn ask_twice(client: &Client, media: &str, body: &str) -> Result<String, SoapError> {
    match client.call(media, body).await {
        Err(SoapError::Fault(why)) => {
            tracing::debug!(%why, "ONVIF address refused; asking again");
            client.call(media, body).await
        }
        answer => answer,
    }
}

// ------------------------------------------------------------ codec switch

/// What an encoder takes for one codec.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CodecOptions {
    /// `H264`, `H265`, `JPEG`…
    pub encoding: String,
    pub resolutions: Vec<(u32, u32)>,
    /// Frame rates it takes: a range (Media 1) or a list (Media 2).
    pub fps_range: Option<(u32, u32)>,
    pub fps_list: Vec<u32>,
    pub gov_range: Option<(u32, u32)>,
    pub profiles: Vec<String>,
    pub bitrate_range: Option<(u32, u32)>,
}

fn range(node: Option<roxmltree::Node>) -> Option<(u32, u32)> {
    let n = node?;
    let (lo, hi) = (child_text(n, "Min")?, child_text(n, "Max")?);
    Some((number(Some(lo)), number(Some(hi))))
}

fn resolutions(node: roxmltree::Node) -> Vec<(u32, u32)> {
    node.children()
        .filter(|n| n.is_element() && n.tag_name().name() == "ResolutionsAvailable")
        .map(|r| (number(child_text(r, "Width")), number(child_text(r, "Height"))))
        .filter(|(w, h)| *w > 0 && *h > 0)
        .collect()
}

/// The codecs in a `GetVideoEncoderConfigurationOptionsResponse`.
pub fn parse_options(xml: &str, version: Version) -> Result<Vec<CodecOptions>, SoapError> {
    let doc = soap::parse(xml)?;
    let mut out = Vec::new();
    match version {
        Version::V1 => {
            let Some(options) = soap::find(doc.root(), "Options") else {
                return Ok(out);
            };
            let ext = child(options, "Extension");
            for codec in ["H264", "H265", "JPEG", "MPEG4"] {
                // Standard codecs are children of Options; some cameras put
                // H.265 under Extension.
                let Some(node) = child(options, codec).or_else(|| ext.and_then(|e| child(e, codec))) else {
                    continue;
                };
                let bitrate = ext.and_then(|e| child(e, codec)).and_then(|n| range(child(n, "BitrateRange")));
                out.push(CodecOptions {
                    encoding: codec.into(),
                    resolutions: resolutions(node),
                    fps_range: range(child(node, "FrameRateRange")),
                    fps_list: Vec::new(),
                    gov_range: range(child(node, "GovLengthRange")),
                    profiles: node
                        .children()
                        .filter(|n| n.is_element() && n.tag_name().name().ends_with("ProfilesSupported"))
                        .filter_map(|n| n.text())
                        .map(|t| t.trim().to_string())
                        .collect(),
                    bitrate_range: bitrate.or_else(|| range(child(node, "BitrateRange"))),
                });
            }
        }
        Version::V2 => {
            for options in soap::find_all(doc.root(), "Options") {
                let Some(encoding) = child_text(options, "Encoding") else {
                    continue;
                };
                let list = |name: &str| -> Vec<String> {
                    options
                        .attribute(name)
                        .map(|v| v.split_whitespace().map(str::to_string).collect())
                        .unwrap_or_default()
                };
                let gov: Vec<u32> = list("GovLengthRange").iter().map(|v| number(Some(v))).collect();
                out.push(CodecOptions {
                    encoding: normalize(encoding),
                    resolutions: resolutions(options),
                    fps_range: None,
                    fps_list: list("FrameRatesSupported")
                        .iter()
                        .map(|v| number(Some(v)))
                        .filter(|v| *v > 0)
                        .collect(),
                    gov_range: (gov.len() == 2).then(|| (gov[0], gov[1])),
                    profiles: list("ProfilesSupported"),
                    bitrate_range: range(child(options, "BitrateRange")),
                });
            }
        }
    }
    Ok(out)
}

pub fn options_body(encoder: &str, profile: &str, version: Version) -> String {
    format!(
        "<GetVideoEncoderConfigurationOptions xmlns=\"{}\"><ConfigurationToken>{}</ConfigurationToken>\
         <ProfileToken>{}</ProfileToken></GetVideoEncoderConfigurationOptions>",
        version.namespace(),
        soap::escape(encoder),
        soap::escape(profile)
    )
}

pub async fn options(client: &Client, media: &str, p: &Profile, version: Version) -> Result<Vec<CodecOptions>, SoapError> {
    let enc = p.encoder.as_ref().map_or("", |e| e.token.as_str());
    parse_options(&client.call(media, &options_body(enc, &p.token, version)).await?, version)
}

/// What an H.265 encoder becomes as H.264.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub gov_length: u32,
    pub profile: Option<String>,
    pub bitrate_kbps: u32,
}

fn clamp(v: u32, (lo, hi): (u32, u32)) -> u32 {
    if lo <= hi { v.clamp(lo, hi) } else { v }
}

/// The nearest the encoder takes as `opts.encoding`: its size if listed,
/// else the largest listed no bigger, else the smallest listed; its frame
/// rate and bit rate within the ranges; a keyframe interval of the same
/// time (two seconds when it didn't say); High, then Main, then what's
/// listed first.
pub fn target(p: &Profile, opts: &CodecOptions) -> Target {
    let (mut width, mut height) = (p.width, p.height);
    if !opts.resolutions.is_empty() && !opts.resolutions.contains(&(width, height)) {
        let px = |(w, h): (u32, u32)| u64::from(w) * u64::from(h);
        let mut sizes = opts.resolutions.clone();
        sizes.sort_by_key(|s| std::cmp::Reverse(px(*s)));
        let fits = sizes.iter().copied().find(|s| px(*s) <= p.pixels());
        (width, height) = fits.unwrap_or(*sizes.last().expect("not empty"));
    }
    let mut fps = if p.fps == 0 { 15 } else { p.fps };
    if let Some(r) = opts.fps_range {
        fps = clamp(fps, r);
    }
    if !opts.fps_list.is_empty() && !opts.fps_list.contains(&fps) {
        // The nearest it lists, the lower one on a tie.
        fps = *opts.fps_list.iter().min_by_key(|f| (f.abs_diff(fps), **f)).expect("not empty");
    }
    let seconds = match (p.encoder.as_ref().and_then(|e| e.gov_length), p.fps) {
        (Some(g), f) if g > 0 && f > 0 => f64::from(g) / f64::from(f),
        _ => 2.0,
    };
    let mut gov_length = (seconds * f64::from(fps)).round().max(1.0) as u32;
    if let Some(r) = opts.gov_range {
        gov_length = clamp(gov_length, r);
    }
    let profile = ["High", "Main"]
        .into_iter()
        .find(|want| opts.profiles.iter().any(|p| p.eq_ignore_ascii_case(want)))
        .map(str::to_string)
        .or_else(|| opts.profiles.first().cloned());
    let mut bitrate_kbps = p.bitrate_kbps;
    if let Some(r) = opts.bitrate_range
        && bitrate_kbps > 0
    {
        bitrate_kbps = clamp(bitrate_kbps, r);
    }
    Target {
        width,
        height,
        fps,
        gov_length,
        profile,
        bitrate_kbps,
    }
}

fn multicast_xml(m: Option<&Multicast>) -> String {
    let d = Multicast {
        kind: "IPv4".into(),
        address: "0.0.0.0".into(),
        port: "0".into(),
        ttl: "0".into(),
        auto_start: "false".into(),
    };
    let m = m.unwrap_or(&d);
    let addr = if m.kind.eq_ignore_ascii_case("IPv6") {
        format!(
            "<tt:Type>IPv6</tt:Type><tt:IPv6Address>{}</tt:IPv6Address>",
            soap::escape(&m.address)
        )
    } else {
        format!(
            "<tt:Type>IPv4</tt:Type><tt:IPv4Address>{}</tt:IPv4Address>",
            soap::escape(&m.address)
        )
    };
    format!(
        "<tt:Multicast><tt:Address>{addr}</tt:Address><tt:Port>{}</tt:Port><tt:TTL>{}</tt:TTL><tt:AutoStart>{}</tt:AutoStart></tt:Multicast>",
        soap::escape(&m.port),
        soap::escape(&m.ttl),
        soap::escape(&m.auto_start)
    )
}

/// `SetVideoEncoderConfiguration` for `p`'s encoder as H.264 at `t`, the
/// rest as read. Media 1's element order and required parts (Multicast,
/// SessionTimeout); Media 2's attributes.
pub fn set_h264_body(p: &Profile, t: &Target, version: Version) -> Option<String> {
    let e = p.encoder.as_ref().filter(|e| !e.token.is_empty())?;
    let esc = soap::escape;
    let head = format!(
        "<tt:Name>{}</tt:Name><tt:UseCount>{}</tt:UseCount><tt:Encoding>H264</tt:Encoding>\
         <tt:Resolution><tt:Width>{}</tt:Width><tt:Height>{}</tt:Height></tt:Resolution>",
        esc(&e.name),
        esc(&e.use_count),
        t.width,
        t.height
    );
    Some(match version {
        Version::V1 => {
            let guaranteed = e
                .guaranteed_frame_rate
                .as_ref()
                .map(|g| format!(" GuaranteedFrameRate=\"{}\"", esc(g)))
                .unwrap_or_default();
            format!(
                "<SetVideoEncoderConfiguration xmlns=\"{MEDIA}\"><Configuration token=\"{token}\"{guaranteed} xmlns:tt=\"{SCHEMA}\">\
                 {head}<tt:Quality>{quality}</tt:Quality>\
                 <tt:RateControl><tt:FrameRateLimit>{fps}</tt:FrameRateLimit><tt:EncodingInterval>{interval}</tt:EncodingInterval>\
                 <tt:BitrateLimit>{bitrate}</tt:BitrateLimit></tt:RateControl>\
                 <tt:H264><tt:GovLength>{gov}</tt:GovLength><tt:H264Profile>{profile}</tt:H264Profile></tt:H264>\
                 {multicast}<tt:SessionTimeout>{timeout}</tt:SessionTimeout></Configuration>\
                 <ForcePersistence>true</ForcePersistence></SetVideoEncoderConfiguration>",
                token = esc(&e.token),
                quality = esc(&e.quality),
                fps = t.fps,
                interval = esc(e.encoding_interval.as_deref().unwrap_or("1")),
                bitrate = t.bitrate_kbps,
                gov = t.gov_length,
                profile = esc(t.profile.as_deref().unwrap_or("Main")),
                multicast = multicast_xml(e.multicast.as_ref()),
                timeout = esc(e.session_timeout.as_deref().unwrap_or("PT60S")),
            )
        }
        Version::V2 => {
            let profile = t.profile.as_ref().map(|p| format!(" Profile=\"{}\"", esc(p))).unwrap_or_default();
            let cbr = e
                .constant_bitrate
                .as_ref()
                .map(|c| format!(" ConstantBitRate=\"{}\"", esc(c)))
                .unwrap_or_default();
            format!(
                "<SetVideoEncoderConfiguration xmlns=\"{MEDIA2}\"><Configuration token=\"{token}\" GovLength=\"{gov}\"{profile} xmlns:tt=\"{SCHEMA}\">\
                 {head}<tt:RateControl{cbr}><tt:FrameRateLimit>{fps}</tt:FrameRateLimit><tt:BitrateLimit>{bitrate}</tt:BitrateLimit></tt:RateControl>\
                 {multicast}<tt:Quality>{quality}</tt:Quality></Configuration></SetVideoEncoderConfiguration>",
                token = esc(&e.token),
                gov = t.gov_length,
                fps = t.fps,
                bitrate = t.bitrate_kbps,
                multicast = multicast_xml(e.multicast.as_ref()),
                quality = esc(&e.quality),
            )
        }
    })
}

pub async fn set_h264(client: &Client, media: &str, p: &Profile, t: &Target, version: Version) -> Result<(), SoapError> {
    let body = set_h264_body(p, t, version).ok_or_else(|| SoapError::Invalid("no encoder to switch".into()))?;
    client.call(media, &body).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The test E1 Pro (fw 3.1.0.4417), trimmed to what's read.
    const PROFILES: &str = include_str!("../tests/fixtures/e1_pro_profiles.xml");
    /// Media 2 profiles in the shape ONVIF's Media 2 spec gives (a 4 MP
    /// camera sending H.265 on main and H.264 on sub; made-up tokens).
    const PROFILES_V2: &str = include_str!("../tests/fixtures/media2_profiles_h265.xml");
    const OPTIONS_V1: &str = include_str!("../tests/fixtures/media1_encoder_options.xml");
    const OPTIONS_V2: &str = include_str!("../tests/fixtures/media2_encoder_options.xml");

    #[test]
    fn the_largest_h264_profile_is_main_and_the_smallest_is_sub() {
        let profiles = parse_profiles(PROFILES, Version::V1).unwrap();
        assert_eq!(profiles.len(), 2);
        let (main, sub) = pick(&profiles).unwrap();
        assert_eq!((main.token.as_str(), main.width, main.height, main.fps), ("000", 2880, 1616, 20));
        assert!(main.ptz);
        let sub = sub.unwrap();
        assert_eq!(
            (sub.token.as_str(), sub.width, sub.height, sub.bitrate_kbps),
            ("001", 896, 512, 1024)
        );
        assert_eq!(sub.info(StreamId::Sub).codec, "h264");
        // One profile: no separate live stream.
        assert_eq!(pick(&profiles[..1]).unwrap().1, None);
        // H.265 only: still a stream, said to be H.265 (a switch offers H.264).
        let h265: Vec<Profile> = profiles
            .iter()
            .cloned()
            .map(|p| Profile {
                encoding: "H265".into(),
                ..p
            })
            .collect();
        let (main, sub) = pick(&h265).unwrap();
        assert_eq!(main.info(StreamId::Main).codec, "h265");
        assert!(sub.is_some());
        // JPEG never.
        let jpeg: Vec<Profile> = profiles
            .iter()
            .cloned()
            .map(|p| Profile {
                encoding: "JPEG".into(),
                ..p
            })
            .collect();
        assert!(pick(&jpeg).is_none());
    }

    #[test]
    fn a_real_tapo_c100_s_jpeg_profile_is_neither_stream() {
        let real = include_str!("../tests/fixtures/tapo_c100_profiles.xml");
        let profiles = parse_profiles(real, Version::V1).unwrap();
        assert_eq!(profiles.len(), 3);
        let (main, sub) = pick(&profiles).unwrap();
        assert_eq!(
            (main.token.as_str(), main.width, main.height, main.fps),
            ("profile_1", 1920, 1080, 15)
        );
        assert!(!main.ptz);
        let sub = sub.unwrap();
        assert_eq!(
            (sub.token.as_str(), sub.width, sub.height, sub.encoding.as_str()),
            ("profile_2", 1280, 720, "H264")
        );
    }

    #[test]
    fn an_h265_main_keeps_its_h264_sub() {
        let profiles = parse_profiles(PROFILES_V2, Version::V2).unwrap();
        assert_eq!(profiles.len(), 2);
        let main265 = &profiles[0];
        assert_eq!(
            (main265.encoding.as_str(), main265.width, main265.height, main265.fps),
            ("H265", 2560, 1440, 25)
        );
        let enc = main265.encoder.as_ref().unwrap();
        assert_eq!(
            (enc.token.as_str(), enc.gov_length, enc.profile.as_deref()),
            ("VideoEncoder_1", Some(50), Some("Main"))
        );
        assert_eq!(enc.multicast.as_ref().unwrap().port, "8860");
        assert!(main265.ptz);
        // Main stays the largest (ADR 0049); the small H.264 one is sub.
        let (main, sub) = pick(&profiles).unwrap();
        assert_eq!(
            (main.token.as_str(), main.info(StreamId::Main).codec.as_str()),
            ("Profile_1", "h265")
        );
        assert_eq!(sub.unwrap().token, "Profile_2");
    }

    /// A camera that sends H.265 by default (Hikvision, Dahua): main
    /// H.265, a small H.264 and a small H.265 profile. Main stays the
    /// largest; of the small ones H.264 goes first (ADR 0049's case).
    #[test]
    fn of_the_small_profiles_h264_goes_first() {
        let p = |token: &str, encoding: &str, width: u32, height: u32| Profile {
            token: token.into(),
            encoding: normalize(encoding),
            width,
            height,
            fps: 15,
            ..Default::default()
        };
        let profiles = [
            p("sub265", "HEVC", 640, 360),
            p("main", "H265", 2688, 1520),
            p("mjpeg", "JPEG", 640, 360),
            p("sub264", "H264", 640, 360),
            p("main264", "H264", 1280, 720),
        ];
        let (main, sub) = pick(&profiles).unwrap();
        assert_eq!(main.token, "main");
        assert_eq!(sub.as_ref().unwrap().token, "sub264");
        // At the same size as main, H.264 is main.
        let same = [p("a265", "H265", 1920, 1080), p("a264", "H264", 1920, 1080)];
        assert_eq!(pick(&same).unwrap().0.token, "a264");
    }

    #[test]
    fn codec_names_as_cameras_write_them() {
        assert_eq!(normalize("H.264"), "H264");
        assert_eq!(normalize("hevc"), "H265");
        assert_eq!(normalize("H265"), "H265");
        assert_eq!(normalize("MPV4-ES"), "MPEG4");
        assert_eq!(normalize(""), "");
        assert_eq!(wire_codec(""), "unknown");
        assert_eq!(wire_codec("H.265"), "h265");
        assert_eq!(number(Some("25.000000")), 25);
        assert_eq!(number(Some("x")), 0);
        // A profile that doesn't say only when none does.
        let unset = Profile {
            token: "a".into(),
            width: 1920,
            height: 1080,
            ..Default::default()
        };
        let h265 = Profile {
            token: "b".into(),
            encoding: "H265".into(),
            width: 3840,
            height: 2160,
            ..Default::default()
        };
        assert_eq!(pick(&[h265, unset.clone()]).unwrap().0.token, "b");
        assert_eq!(pick(&[unset]).unwrap().0.token, "a");
    }

    #[test]
    fn stream_addresses_lose_any_credentials() {
        let xml = "<Envelope><Body><GetStreamUriResponse><MediaUri><Uri>rtsp://admin:secret@192.0.2.157:554/Preview_01_main</Uri></MediaUri></GetStreamUriResponse></Body></Envelope>";
        assert_eq!(without_userinfo(&parse_uri(xml).unwrap()), "rtsp://192.0.2.157:554/Preview_01_main");
        assert_eq!(without_userinfo("rtsp://10.0.0.2/live"), "rtsp://10.0.0.2/live");
        assert!(stream_uri_body("a&b", Version::V1).contains("<ProfileToken>a&amp;b</ProfileToken>"));
        let v2 = stream_uri_body("p", Version::V2);
        assert!(v2.contains(MEDIA2) && v2.contains("<Protocol>RTSP</Protocol>"), "{v2}");
        assert!(profiles_body(Version::V2).contains("<Type>All</Type>"));
        // Media 2's answer: `Uri` straight under the response.
        let xml2 = "<Envelope><Body><GetStreamUriResponse><Uri>rtsp://192.0.2.10:554/Streaming/Channels/101</Uri></GetStreamUriResponse></Body></Envelope>";
        assert_eq!(parse_uri(xml2).unwrap(), "rtsp://192.0.2.10:554/Streaming/Channels/101");
    }

    #[test]
    fn options_say_what_each_codec_takes() {
        let v1 = parse_options(OPTIONS_V1, Version::V1).unwrap();
        let h264 = v1.iter().find(|o| o.encoding == "H264").unwrap();
        assert_eq!(h264.resolutions, vec![(1920, 1080), (1280, 720), (640, 360)]);
        assert_eq!((h264.fps_range, h264.gov_range), (Some((1, 25)), Some((1, 400))));
        assert_eq!(h264.profiles, vec!["Baseline", "Main", "High"]);
        assert_eq!(h264.bitrate_range, Some((32, 8192)));
        assert!(v1.iter().any(|o| o.encoding == "JPEG"));
        let v2 = parse_options(OPTIONS_V2, Version::V2).unwrap();
        assert_eq!(v2.iter().map(|o| o.encoding.as_str()).collect::<Vec<_>>(), ["H264", "H265"]);
        let h264 = &v2[0];
        assert_eq!(h264.fps_list, vec![1, 5, 10, 15, 20, 25]);
        assert_eq!(h264.gov_range, Some((1, 250)));
        assert_eq!(h264.profiles, vec!["Main", "High"]);
        assert_eq!(h264.resolutions[0], (2560, 1440));
    }

    #[test]
    fn an_h265_encoder_becomes_the_nearest_h264_it_takes() {
        let profiles = parse_profiles(PROFILES_V2, Version::V2).unwrap();
        let p = &profiles[0];
        let v2 = parse_options(OPTIONS_V2, Version::V2).unwrap();
        let t = target(p, &v2[0]);
        // Same size and rate, the same 2 s between keyframes, High.
        assert_eq!(
            t,
            Target {
                width: 2560,
                height: 1440,
                fps: 25,
                gov_length: 50,
                profile: Some("High".into()),
                bitrate_kbps: 4096,
            }
        );
        // An H.264 encoder that stops at 1080p: the largest that fits, the
        // nearest frame rate it lists.
        let small = CodecOptions {
            encoding: "H264".into(),
            resolutions: vec![(640, 360), (1920, 1080), (1280, 720)],
            fps_list: vec![10, 20],
            gov_range: Some((1, 30)),
            profiles: vec!["Baseline".into()],
            bitrate_range: Some((64, 2048)),
            ..Default::default()
        };
        let t = target(p, &small);
        assert_eq!((t.width, t.height, t.fps, t.gov_length, t.bitrate_kbps), (1920, 1080, 20, 30, 2048));
        assert_eq!(t.profile.as_deref(), Some("Baseline"));
        let body = set_h264_body(p, &target(p, &v2[0]), Version::V2).unwrap();
        assert!(
            body.starts_with(&format!("<SetVideoEncoderConfiguration xmlns=\"{MEDIA2}\">")),
            "{body}"
        );
        assert!(
            body.contains(r#"<Configuration token="VideoEncoder_1" GovLength="50" Profile="High""#),
            "{body}"
        );
        assert!(body.contains("<tt:Encoding>H264</tt:Encoding>") && body.contains("<tt:Port>8860</tt:Port>"));
        assert!(
            body.contains(r#"<tt:RateControl ConstantBitRate="false"><tt:FrameRateLimit>25</tt:FrameRateLimit>"#),
            "{body}"
        );
        // Media 1: the schema's order, Multicast and SessionTimeout always.
        let v1 = parse_profiles(PROFILES, Version::V1).unwrap();
        let body = set_h264_body(
            &v1[0],
            &target(&v1[0], &parse_options(OPTIONS_V1, Version::V1).unwrap()[0]),
            Version::V1,
        )
        .unwrap();
        let order = [
            "<tt:Name>",
            "<tt:Encoding>H264",
            "<tt:Resolution>",
            "<tt:Quality>",
            "<tt:RateControl>",
            "<tt:H264>",
            "<tt:Multicast>",
            "<tt:SessionTimeout>",
            "<ForcePersistence>true",
        ];
        let at: Vec<usize> = order
            .iter()
            .map(|o| body.find(o).unwrap_or_else(|| panic!("{o} in {body}")))
            .collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{body}");
        // A profile without an encoder token can't be switched.
        assert!(set_h264_body(&Profile::default(), &t, Version::V1).is_none());
    }
}
