//! The fake camera's stream: the test pattern as H.264 over SRTP (single
//! NAL units and FU-A, RFC 6184), a 1 kHz tone as Opus or G.711, sender
//! reports each second; the hub's reports counted. Its encoder is already
//! running: a stream starts after a keyframe, and the first keyframe comes
//! only when the hub asks for one (a PLI or FIR), then every picture
//! group's. A stream shows nothing until the hub asks, however late its
//! first report goes out.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_cloudkeys::VideoCodec;
use camstead_cloudkeys::feed::{is_keyframe, nals};
use camstead_cloudkeys::testing;
use tokio::net::UdpSocket;

use super::{State, count};
use crate::rtp;
use crate::srtp::{self, Context};
use crate::stream_config::{AudioCodec, Endpoints, Selected};

pub(super) struct Session {
    pub selected: Selected,
    /// The hub's endpoints: where to send, its keys (for its reports).
    pub controller: Endpoints,
    /// The fake's own: its keys and SSRCs.
    pub accessory: Endpoints,
    pub video: Arc<UdpSocket>,
    pub audio: Arc<UdpSocket>,
    pub state: Arc<Mutex<State>>,
}

/// RTP payloads for one access unit, at most `mtu` bytes each.
pub fn packetize(au: &[u8], mtu: usize) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for nal in nals(au) {
        if nal.len() <= mtu {
            out.push(nal.to_vec());
            continue;
        }
        let (header, body) = (nal[0], &nal[1..]);
        let chunks: Vec<&[u8]> = body.chunks(mtu - 2).collect();
        for (i, chunk) in chunks.iter().enumerate() {
            let mut p = Vec::with_capacity(chunk.len() + 2);
            p.push((header & 0xe0) | 28);
            let mut fu = header & 0x1f;
            if i == 0 {
                fu |= 0x80;
            }
            if i + 1 == chunks.len() {
                fu |= 0x40;
            }
            p.push(fu);
            p.extend_from_slice(chunk);
            out.push(p);
        }
    }
    out
}

fn context(p: &crate::stream_config::SrtpParams) -> Option<Context> {
    Context::new(&p.key, &p.salt)
}

/// The fake's speaker: the hub's talk decoded at the session's rate, the
/// tone's cycles counted.
struct Speaker {
    codec: AudioCodec,
    rate: u32,
    opus: Option<opus::Decoder>,
    high: bool,
}

impl Speaker {
    fn new(choice: crate::stream_config::AudioChoice) -> Option<Self> {
        let opus = match choice.codec {
            AudioCodec::Opus => Some(opus::Decoder::new(choice.hz(), opus::Channels::Mono).ok()?),
            AudioCodec::Pcma | AudioCodec::Pcmu => None,
            _ => return None,
        };
        Some(Self {
            codec: choice.codec,
            rate: choice.hz(),
            opus,
            high: false,
        })
    }

    /// Samples played and the cycles that rose through them.
    fn play(&mut self, payload: &[u8]) -> (u64, u64) {
        let pcm: Vec<i16> = match self.opus.as_mut() {
            Some(dec) => {
                let mut out = vec![0i16; 5760];
                match dec.decode(payload, &mut out, false) {
                    Ok(n) => out[..n].to_vec(),
                    Err(_) => return (0, 0),
                }
            }
            None => payload
                .iter()
                .map(|b| match self.codec {
                    AudioCodec::Pcmu => ulaw_decode(*b),
                    _ => alaw_decode(*b),
                })
                .collect(),
        };
        let mut cycles = 0;
        for s in &pcm {
            if self.high && *s < -1000 {
                self.high = false;
            } else if !self.high && *s > 1000 {
                self.high = true;
                cycles += 1;
            }
        }
        (pcm.len() as u64, cycles)
    }
}

/// G.711 A-law to PCM (ITU-T G.711).
fn alaw_decode(b: u8) -> i16 {
    let a = b ^ 0x55;
    let (exponent, mantissa) = (i32::from((a >> 4) & 7), i32::from(a & 0x0f));
    let magnitude = if exponent == 0 {
        (mantissa << 4) + 8
    } else {
        ((mantissa << 4) + 0x108) << (exponent - 1)
    };
    (if a & 0x80 != 0 { magnitude } else { -magnitude }) as i16
}

/// G.711 µ-law to PCM (ITU-T G.711).
fn ulaw_decode(b: u8) -> i16 {
    let u = !b;
    let (exponent, mantissa) = (i32::from((u >> 4) & 7), i32::from(u & 0x0f));
    let magnitude = (((mantissa << 3) + 0x84) << exponent) - 0x84;
    (if u & 0x80 != 0 { -magnitude } else { magnitude }) as i16
}

pub(super) async fn send(s: Session) {
    let to_video = SocketAddr::new(s.controller.address, s.controller.video_port);
    let to_audio = SocketAddr::new(s.controller.address, s.controller.audio_port);
    let mut video_out = context(&s.accessory.video_srtp);
    let mut audio_out = context(&s.accessory.audio_srtp);
    let video_ssrc = s.accessory.video_ssrc.unwrap_or(1);
    let audio_ssrc = s.accessory.audio_ssrc.unwrap_or(2);
    let (pt, mtu) = s
        .selected
        .video
        .as_ref()
        .map_or((99, 1378), |v| (v.payload_type, usize::from(v.mtu)));
    // A keyframe the hub asked for: the next frame is one.
    let wanted = Arc::new(AtomicBool::new(false));
    // The hub's reports, decrypted with its own keys.
    let reports = {
        let (video, audio, state) = (Arc::clone(&s.video), Arc::clone(&s.audio), Arc::clone(&s.state));
        let wanted = Arc::clone(&wanted);
        let mut vin = context(&s.controller.video_srtp);
        let mut ain = context(&s.controller.audio_srtp);
        let mut speaker = s.selected.audio.as_ref().and_then(|a| Speaker::new(a.choice));
        tokio::spawn(async move {
            let mut a = vec![0u8; 2048];
            let mut b = vec![0u8; 2048];
            loop {
                let (n, video_side) = tokio::select! {
                    r = video.recv_from(&mut a) => match r { Ok((n, _)) => (n, true), Err(_) => return },
                    r = audio.recv_from(&mut b) => match r { Ok((n, _)) => (n, false), Err(_) => return },
                };
                let (buf, ctx) = if video_side {
                    (&a[..n], vin.as_mut())
                } else {
                    (&b[..n], ain.as_mut())
                };
                if !srtp::is_rtcp(buf) {
                    // The hub's sound for the speaker (talk), with its own keys.
                    let Some(plain) = ctx.filter(|_| !video_side).and_then(|c| c.unprotect_rtp(buf).ok()) else {
                        continue;
                    };
                    let played = rtp::Packet::parse(&plain).and_then(|p| speaker.as_mut().map(|sp| sp.play(p.payload)));
                    count(&state, |st| {
                        st.talk_packets += 1;
                        if let (Some((samples, cycles)), Some(sp)) = (played, speaker.as_ref()) {
                            st.talk_samples += samples;
                            st.talk_cycles += cycles;
                            st.talk_rate = sp.rate;
                        }
                    });
                    continue;
                }
                let plain = match ctx {
                    Some(c) => match c.unprotect_rtcp(buf) {
                        Ok(p) => p,
                        Err(_) => continue,
                    },
                    None => buf.to_vec(),
                };
                let types = rtp::rtcp_types(&plain);
                let keyframe = rtp::wants_keyframe(&plain);
                count(&state, |st| {
                    if types.contains(&201) {
                        st.receiver_reports += 1;
                    }
                    if keyframe {
                        st.keyframe_requests += 1;
                    }
                });
                if keyframe {
                    wanted.store(true, Ordering::SeqCst);
                }
            }
        })
    };
    let audio = s.selected.audio.clone();
    let sound = {
        let socket = Arc::clone(&s.audio);
        let state = Arc::clone(&s.state);
        tokio::spawn(async move {
            let Some(a) = audio else { return };
            let rate = a.choice.hz();
            let frame = (rate / 50) as usize;
            let mut opus = match a.choice.codec {
                AudioCodec::Opus => opus::Encoder::new(rate, opus::Channels::Mono, opus::Application::Voip).ok(),
                _ => None,
            };
            if a.choice.codec == AudioCodec::AacEld || matches!(a.choice.codec, AudioCodec::Other(_)) {
                return;
            }
            let mut tick = tokio::time::interval(Duration::from_millis(20));
            let (mut seq, mut ts, mut sample) = (1000u16, 7_000u32, 0u64);
            loop {
                tick.tick().await;
                let pcm = testing::tone(rate, 20, sample);
                sample += frame as u64;
                let payload = match opus.as_mut() {
                    Some(enc) => {
                        let mut out = vec![0u8; 400];
                        match enc.encode(&pcm, &mut out) {
                            Ok(n) => out[..n].to_vec(),
                            Err(_) => return,
                        }
                    }
                    None => pcm
                        .iter()
                        .map(|x| match a.choice.codec {
                            AudioCodec::Pcmu => crate::talk::mulaw(*x),
                            _ => camstead_cloudkeys::sound::alaw(*x),
                        })
                        .collect(),
                };
                let packet = rtp::packet(false, a.payload_type, seq, ts, audio_ssrc, &payload);
                let wire = match audio_out.as_mut() {
                    Some(c) => c.protect_rtp(&packet),
                    None => packet,
                };
                let _ = socket.send_to(&wire, to_audio).await;
                count(&state, |st| st.audio_sent += 1);
                seq = seq.wrapping_add(1);
                // Opus on RTP counts at 48 kHz (RFC 7587); G.711 at its rate.
                ts = ts.wrapping_add(if opus.is_some() { 960 } else { frame as u32 });
            }
        })
    };
    let units = testing::pattern(VideoCodec::H264);
    let key = |i: usize| is_keyframe(VideoCodec::H264, &units[i % units.len()]);
    let mut tick = tokio::time::interval(Duration::from_millis(u64::from(1000 / testing::FPS)));
    let (mut seq, mut ts) = (20_000u16, 123_456u32);
    // Just after the pattern's first keyframe.
    let mut frame = 1usize;
    let mut asked = false;
    let mut sent = 0u32;
    let mut last_report = tokio::time::Instant::now();
    loop {
        tick.tick().await;
        if wanted.swap(false, Ordering::SeqCst) {
            asked = true;
            while !key(frame) {
                frame += 1;
            }
        } else if !asked {
            while key(frame) {
                frame += 1;
            }
        }
        let au = &units[frame % units.len()];
        let packets = packetize(au, mtu - 12);
        let last = packets.len().saturating_sub(1);
        for (i, payload) in packets.iter().enumerate() {
            let packet = rtp::packet(i == last, pt, seq, ts, video_ssrc, payload);
            let wire = match video_out.as_mut() {
                Some(c) => c.protect_rtp(&packet),
                None => packet,
            };
            if s.video.send_to(&wire, to_video).await.is_err() {
                reports.abort();
                sound.abort();
                return;
            }
            seq = seq.wrapping_add(1);
            sent += 1;
        }
        count(&s.state, |st| st.frames_sent += 1);
        frame += 1;
        ts = ts.wrapping_add(90_000 / testing::FPS);
        if last_report.elapsed() >= Duration::from_secs(1) {
            last_report = tokio::time::Instant::now();
            let sr = rtp::sender_report(video_ssrc, 0, ts, sent, 0);
            let wire = match video_out.as_mut() {
                Some(c) => c.protect_rtcp(&sr),
                None => sr,
            };
            let _ = s.video.send_to(&wire, to_video).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camstead_media::h264::Depacketizer;

    #[test]
    fn g711_decodes_what_the_hub_encodes() {
        for x in [-30_000i16, -8000, -1000, -10, 0, 10, 1000, 8000, 30_000] {
            let a = alaw_decode(camstead_cloudkeys::sound::alaw(x));
            let u = ulaw_decode(crate::talk::mulaw(x));
            for (name, y) in [("A-law", a), ("µ-law", u)] {
                let err = (i32::from(x) - i32::from(y)).abs();
                assert!(err <= i32::from(x).abs() / 16 + 16, "{name} {x} → {y}");
            }
        }
    }

    #[test]
    fn the_pattern_packetizes_and_depacketizes_back() {
        let units = testing::pattern(VideoCodec::H264);
        let mut d = Depacketizer::new();
        let mut got = Vec::new();
        for (k, au) in units.iter().enumerate() {
            let packets = packetize(au, 400);
            assert!(packets.iter().all(|p| p.len() <= 400));
            let last = packets.len() - 1;
            for (i, p) in packets.iter().enumerate() {
                got.extend(d.push(p, k as u32 * 9000, i == last, false));
            }
        }
        assert_eq!(got.len(), units.len());
        assert!(got[0].keyframe && got[10].keyframe && !got[1].keyframe);
        for (a, b) in got.iter().zip(&units) {
            assert_eq!(nals(&a.data), nals(b));
        }
    }
}
