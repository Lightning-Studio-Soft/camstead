//! A headless viewer playing the phone's part in live view (ADR 0049):
//! offers H.264 and H.265 (or H.264 only, like a phone that can't decode
//! H.265), asks a running hub for a camera's stream over the LAN, and
//! counts what arrives through str0m's own depacketizer. The video is
//! written as Annex B for ffprobe and ffmpeg to check.
//!
//! `cargo run -p camstead-hub --example live_probe -- https://127.0.0.1:8443 <owner token> <camera id> main 10 [h264|h265|both] [out.annexb]`
//! (`PROBE_IP=<this machine's LAN address>` for a hub on another device,
//! such as a phone's "Use as hub")
//!
//! Prints the hub's answer (`stream`, `codec`, or the error), then one
//! line: frames, keyframes, frames a second, bytes, first frame after, and
//! the Opus frames of its sound.
//!
//! Talk, as the app's Talk button does (`TALK_HZ=<tone> [TALK_SECS=<s>]`):
//! the offer's audio sends too; once the first frame is in, the probe asks
//! for the speaker (`POST /v1/live/{session}/talk`), sends a sine tone as
//! Opus (48 kHz mono, 20 ms a packet) on the session, renews every 500 ms
//! (`PUT`) and lets go (`DELETE`) after `TALK_SECS` (the run's length less
//! 3 s by default). One more line says how that went.

use std::io::Write;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use str0m::change::SdpAnswer;
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, MediaKind, MediaTime};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, Input, Output, RtcConfig};

/// The probe's talk, as the app's Talk button: ask, send, renew, let go.
enum Talk {
    Off,
    /// Waiting for the first frame.
    Ready,
    Asking(tokio::task::JoinHandle<u16>, Instant),
    Talking {
        until: Instant,
        next: Instant,
        renew: tokio::task::JoinHandle<()>,
    },
    Done,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let mut args = std::env::args().skip(1);
    let api = args.next().expect("hub API URL");
    let token = args.next().expect("owner token");
    let camera = args.next().expect("camera id");
    let stream = args.next().unwrap_or_else(|| "sub".into());
    let secs: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(10);
    let offers = args.next().unwrap_or_else(|| "both".into());
    let out = args.next();
    let talk_hz: Option<f64> = std::env::var("TALK_HZ").ok().and_then(|v| v.parse().ok());
    let talk_secs: u64 = std::env::var("TALK_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(secs.saturating_sub(3).max(1));

    let http = reqwest::Client::builder().tls_danger_accept_invalid_certs(true).build()?;
    let hub: Value = http.get(format!("{api}/v1/hub")).send().await?.json().await?;
    // The probe's candidate: `PROBE_IP` (this machine's LAN address, for a
    // hub on another device, as a phone's "Use as hub"), else the hub's
    // first LAN address (a hub on this machine).
    let ip: IpAddr = match std::env::var("PROBE_IP") {
        Ok(ip) => ip.parse()?,
        Err(_) => hub["lanAddresses"][0]
            .as_str()
            .and_then(|a| a.parse().ok())
            .unwrap_or(IpAddr::from([127, 0, 0, 1])),
    };
    let socket = camstead_udp::bind_std(SocketAddr::new(ip, 0))?;
    socket.set_nonblocking(true)?;
    let local = socket.local_addr()?;
    let mut rtc = RtcConfig::new()
        .clear_codecs()
        .enable_h264(offers != "h265")
        .enable_h265(offers != "h264")
        .enable_opus(true, false)
        .build(Instant::now());
    rtc.add_local_candidate(Candidate::host(local, "udp")?);
    let mut change = rtc.sdp_api();
    let video = change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
    let audio_dir = if talk_hz.is_some() {
        Direction::SendRecv
    } else {
        Direction::RecvOnly
    };
    let audio = change.add_media(MediaKind::Audio, audio_dir, None, None, None);
    let (offer, pending) = change.apply().expect("an offer");

    let t0 = Instant::now();
    let r = http
        .post(format!("{api}/v1/cameras/{camera}/live"))
        .bearer_auth(&token)
        .json(&json!({ "stream": stream, "sdp": offer.to_sdp_string() }))
        .send()
        .await?;
    let status = r.status();
    let answer: Value = r.json().await?;
    if !status.is_success() {
        println!("asked {stream} offering {offers}: HTTP {status} {}", answer["error"]);
        return Ok(());
    }
    println!(
        "asked {stream} offering {offers}: served {} in {} (answer in {:?})",
        answer["stream"].as_str().unwrap_or("?"),
        answer["codec"].as_str().unwrap_or("?"),
        t0.elapsed()
    );
    let session = answer["sessionId"].as_str().unwrap_or_default().to_string();
    rtc.sdp_api()
        .accept_answer(pending, SdpAnswer::from_sdp_string(answer["sdp"].as_str().unwrap_or_default())?)?;

    let mut file = match &out {
        Some(p) => Some(std::fs::File::create(p)?),
        None => None,
    };
    let (mut frames, mut keys, mut bytes, mut gaps, mut written) = (0u64, 0u64, 0u64, 0u64, 0u64);
    let mut decodable = false;
    // The sound (Opus) that arrived: frames and bytes.
    let (mut audio_frames, mut audio_bytes) = (0u64, 0u64);
    let (mut first, mut last) = (None::<Duration>, None::<Instant>);
    let mut codec = String::from("?");
    let mut buf = vec![0u8; 2000];
    let deadline = Instant::now() + Duration::from_secs(secs);
    // Talk: the tone's encoder and RTP time, what the hub answered.
    let mut talk = if talk_hz.is_some() { Talk::Ready } else { Talk::Off };
    let mut encoder = opus::Encoder::new(48_000, opus::Channels::Mono, opus::Application::Voip)?;
    let (mut tone_at, mut talk_frames, mut talk_started) = (0u64, 0u64, None::<Duration>);
    let mut talk_status = Vec::<String>::new();
    let renewals = Arc::new(AtomicU64::new(0));
    let refused = Arc::new(AtomicU64::new(0));
    let talk_url = format!("{api}/v1/live/{session}/talk");
    while Instant::now() < deadline {
        talk = match talk {
            Talk::Ready if frames > 0 => {
                let (http, url, token) = (http.clone(), talk_url.clone(), token.clone());
                let ask = tokio::spawn(async move {
                    match http.post(url).bearer_auth(token).send().await {
                        Ok(r) => r.status().as_u16(),
                        Err(_) => 0,
                    }
                });
                Talk::Asking(ask, Instant::now())
            }
            Talk::Asking(ask, at) if ask.is_finished() => {
                let status = ask.await.unwrap_or(0);
                talk_status.push(format!("POST {status} in {} ms", at.elapsed().as_millis()));
                if status == 204 {
                    talk_started = Some(t0.elapsed());
                    let (http, url, token) = (http.clone(), talk_url.clone(), token.clone());
                    let (renewals, refused) = (Arc::clone(&renewals), Arc::clone(&refused));
                    let renew = tokio::spawn(async move {
                        let mut tick = tokio::time::interval(Duration::from_millis(500));
                        tick.tick().await;
                        loop {
                            tick.tick().await;
                            let ok = http
                                .put(&url)
                                .bearer_auth(&token)
                                .send()
                                .await
                                .is_ok_and(|r| r.status().as_u16() == 204);
                            let n = if ok { &renewals } else { &refused };
                            n.fetch_add(1, Ordering::Relaxed);
                        }
                    });
                    let now = Instant::now();
                    Talk::Talking {
                        until: now + Duration::from_secs(talk_secs),
                        next: now,
                        renew,
                    }
                } else {
                    Talk::Done
                }
            }
            Talk::Talking { until, renew, .. } if Instant::now() >= until => {
                renew.abort();
                let status = match http.delete(&talk_url).bearer_auth(&token).send().await {
                    Ok(r) => r.status().as_u16(),
                    Err(_) => 0,
                };
                talk_status.push(format!("DELETE {status}"));
                Talk::Done
            }
            Talk::Talking { until, mut next, renew } => {
                // 20 ms of the tone per packet, on time.
                let hz = talk_hz.unwrap_or(600.0);
                let pt = rtc
                    .writer(audio)
                    .and_then(|w| w.payload_params().find(|p| p.spec().codec == Codec::Opus).map(|p| p.pt()));
                while let Some(pt) = pt
                    && next <= Instant::now()
                {
                    let pcm: Vec<i16> = (0..960u64)
                        .map(|i| {
                            let t = (tone_at + i) as f64 / 48_000.0;
                            (12_000.0 * (2.0 * std::f64::consts::PI * hz * t).sin()) as i16
                        })
                        .collect();
                    let mut packet = vec![0u8; 1275];
                    let n = encoder.encode(&pcm, &mut packet)?;
                    packet.truncate(n);
                    if let Some(w) = rtc.writer(audio) {
                        w.write(pt, Instant::now(), MediaTime::new(tone_at, Frequency::FORTY_EIGHT_KHZ), packet)?;
                        talk_frames += 1;
                    }
                    tone_at += 960;
                    next += Duration::from_millis(20);
                }
                Talk::Talking { until, next, renew }
            }
            other => other,
        };
        let timeout = loop {
            match rtc.poll_output()? {
                Output::Timeout(t) => break t,
                Output::Transmit(t) => {
                    let _ = socket.send_to(&t.contents, t.destination);
                }
                Output::Event(Event::MediaData(d)) if d.mid == video => {
                    let first_frame = frames == 0;
                    frames += 1;
                    bytes += d.data.len() as u64;
                    codec = d.params.spec().codec.to_string();
                    let key = is_keyframe(&codec, &d.data);
                    if key {
                        keys += 1;
                    }
                    if !d.contiguous {
                        gaps += 1;
                    }
                    if first_frame {
                        first = Some(t0.elapsed());
                    }
                    last = Some(Instant::now());
                    // A decoder starts at a keyframe (or the parameter sets
                    // in front of it: str0m's depacketizer can hand an
                    // aggregation packet over on its own), and after a gap
                    // waits for the next (as a phone does, asking with a PLI).
                    if key || has_parameter_sets(&codec, &d.data) {
                        decodable = true;
                    } else if !d.contiguous {
                        decodable = false;
                    }
                    if decodable && let Some(f) = file.as_mut() {
                        f.write_all(&d.data)?;
                        written += 1;
                    }
                }
                Output::Event(Event::MediaData(d)) if d.mid == audio => {
                    audio_frames += 1;
                    audio_bytes += d.data.len() as u64;
                }
                Output::Event(_) => {}
            }
        };
        let wait = timeout.saturating_duration_since(Instant::now()).min(Duration::from_millis(5));
        tokio::time::sleep(wait).await;
        loop {
            match socket.recv_from(&mut buf) {
                Ok((n, source)) => rtc.handle_input(Input::Receive(
                    Instant::now(),
                    Receive {
                        proto: Protocol::Udp,
                        source,
                        destination: local,
                        contents: buf[..n].try_into()?,
                    },
                ))?,
                Err(_) => {
                    rtc.handle_input(Input::Timeout(Instant::now()))?;
                    break;
                }
            }
        }
    }
    // Frames a second over the time they came in (the cached GOP's burst
    // at the start counts, as on a phone).
    let span = match (first, last) {
        (Some(f), Some(l)) => l.duration_since(t0).saturating_sub(f).as_secs_f64(),
        _ => 0.0,
    };
    println!(
        "received {codec}: {frames} frames, {keys} keyframes, {gaps} after a gap, {written} written from the first keyframe, {:.1} fps, {bytes} bytes, first frame after {} ms; sound: {audio_frames} Opus frames, {audio_bytes} bytes",
        if span > 0.0 {
            (frames.saturating_sub(1)) as f64 / span
        } else {
            0.0
        },
        first.map_or(0, |f| f.as_millis())
    );
    if let Some(hz) = talk_hz {
        if let Talk::Talking { renew, .. } = talk {
            renew.abort();
            let status = match http.delete(&talk_url).bearer_auth(&token).send().await {
                Ok(r) => r.status().as_u16(),
                Err(_) => 0,
            };
            talk_status.push(format!("DELETE {status} (at the end)"));
        }
        println!(
            "talk: {}; {talk_frames} Opus frames of a {hz} Hz tone ({:.1} s) from {} ms; {} renewals, {} refused",
            if talk_status.is_empty() {
                "never asked (no frame came)".to_string()
            } else {
                talk_status.join(", ")
            },
            talk_frames as f64 * 0.02,
            talk_started.map_or(0, |d| d.as_millis()),
            renewals.load(Ordering::Relaxed),
            refused.load(Ordering::Relaxed),
        );
    }
    let _ = http.delete(format!("{api}/v1/live/{session}")).bearer_auth(&token).send().await;
    Ok(())
}

/// An SPS (H.264) or a VPS (H.265) in an Annex B frame.
fn has_parameter_sets(codec: &str, data: &[u8]) -> bool {
    let nals = camstead_media::mp4::annexb_nals(data);
    if codec.eq_ignore_ascii_case("h265") {
        nals.iter()
            .any(|n| camstead_media::h265::nal_type(n) == camstead_media::h265::NAL_VPS)
    } else {
        nals.iter()
            .any(|n| camstead_media::h264::nal_type(n) == camstead_media::h264::NAL_SPS)
    }
}

/// An IDR (H.264) or an IRAP picture (H.265) in an Annex B frame.
fn is_keyframe(codec: &str, data: &[u8]) -> bool {
    let nals = camstead_media::mp4::annexb_nals(data);
    if codec.eq_ignore_ascii_case("h265") {
        nals.iter()
            .any(|n| camstead_media::h265::is_irap(camstead_media::h265::nal_type(n)))
    } else {
        nals.iter()
            .any(|n| camstead_media::h264::nal_type(n) == camstead_media::h264::NAL_IDR)
    }
}
