//! Live video from Nest cameras that stream over WebRTC (the newer ones:
//! Nest Cam with battery, Nest Doorbell, Nest Cam with floodlight, Nest
//! Cam indoor wired 2nd gen).
//!
//! The hub is the WebRTC client (str0m): its offer, with every candidate
//! in it (the SDM API has no trickle), goes to `GenerateWebRtcStream`, and
//! Google's answer comes back in the reply. The offer's media are in the
//! order Google asks for: audio (receive only), video (receive only), then
//! a data channel. Google sends H.264 and Opus; the stream lasts five
//! minutes, extended with `ExtendWebRtcStream` before that, and
//! `StopWebRtcStream` ends it. The SDM API has no talk-back: the hub never
//! sends audio.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use camstead_core::driver::DriverError;
use str0m::change::SdpAnswer;
use str0m::format::Codec;
use str0m::media::{Direction, KeyframeRequestKind, MediaKind, Mid};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc, RtcConfig};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot, watch};
use tracing::{debug, info};

use crate::api::{self, Lease};
use crate::auth::Account;
use crate::live::{Call, Params, Sample, Sound};

/// Google's public STUN server, for the hub's public address.
pub const GOOGLE_STUN: &[&str] = &["stun.l.google.com:19302"];
const KEYFRAME_EVERY: Duration = Duration::from_secs(4);
const STUN_WAIT: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone)]
pub struct CallConfig {
    /// STUN servers (`host:port`) for the hub's public address; none on the
    /// loopback.
    pub stun: Vec<String>,
    /// How long the first picture may take (Google wakes a battery
    /// camera). Under the 20 s the media engine gives a frame source to
    /// open.
    pub first_frame: Duration,
}

impl Default for CallConfig {
    fn default() -> Self {
        Self {
            stun: GOOGLE_STUN.iter().map(|s| s.to_string()).collect(),
            first_frame: Duration::from_secs(18),
        }
    }
}

/// Starts a WebRTC stream from Google for `device`.
pub async fn start(account: Arc<Account>, device: String, cfg: &CallConfig) -> Result<Call, DriverError> {
    // The loopback when Google is on the loopback (the fake).
    let loopback = account
        .endpoints()
        .sdm
        .host_str()
        .is_some_and(|h| h == "localhost" || h.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()));
    let local_ip = if loopback {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        outbound_ip().await
    };
    let socket = camstead_udp::bind(SocketAddr::new(local_ip, 0))
        .await
        .map_err(|e| DriverError::Other(format!("a UDP socket for live view: {e}")))?;
    let local = socket.local_addr().map_err(|e| DriverError::Other(e.to_string()))?;
    let mut rtc = RtcConfig::new()
        .clear_codecs()
        .enable_h264(true)
        .enable_opus(true, false)
        .build(Instant::now());
    if let Ok(c) = Candidate::host(local, "udp") {
        rtc.add_local_candidate(c);
    }
    if !loopback {
        for server in &cfg.stun {
            if let Some(public) = stun_public(&socket, server).await {
                if public != local
                    && let Ok(c) = Candidate::server_reflexive(public, local, "udp")
                {
                    rtc.add_local_candidate(c);
                }
                break;
            }
        }
    }
    let mut change = rtc.sdp_api();
    let audio = change.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None);
    let video = change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
    change.add_channel("dataSendChannel".to_string());
    let (offer, pending) = change.apply().ok_or_else(|| DriverError::Other("no offer to make".into()))?;
    let (lease, answer) = api::generate_webrtc(&account, &device, &offer.to_sdp_string()).await?;
    let answer = match SdpAnswer::from_sdp_string(&fix_answer(&answer)) {
        Ok(a) => a,
        Err(e) => {
            let _ = api::stop(&account, &device, &lease).await;
            return Err(DriverError::Other(format!("Google's answer didn't read: {e}")));
        }
    };
    if let Err(e) = rtc.sdp_api().accept_answer(pending, answer) {
        let _ = api::stop(&account, &device, &lease).await;
        return Err(DriverError::Other(format!("Google's answer: {e}")));
    }
    info!(device = %api::short(&device), local = %local, "live view through Google's cloud: WebRTC");

    let (tx, rx) = mpsc::channel(256);
    let (ended_tx, ended_rx) = watch::channel(None);
    let (stop_tx, stop_rx) = oneshot::channel();
    let run = Run {
        rtc,
        socket,
        local,
        video,
        audio,
        tx,
        params: Params::default(),
        first_frame: cfg.first_frame,
        video_base: None,
        audio_base: None,
        waiting_keyframe: true,
    };
    tokio::spawn(async move {
        let (reason, lease) = run.drive(stop_rx, &account, &device, lease).await;
        if let Err(e) = api::stop(&account, &device, &lease).await {
            debug!(device = %api::short(&device), "Google's stream wasn't stopped: {e}");
        }
        info!(device = %api::short(&device), %reason, "live view through Google's cloud ended");
        let _ = ended_tx.send(Some(reason));
    });
    Ok(Call {
        samples: rx,
        ended: ended_rx,
        stop: stop_tx,
    })
}

/// Google's answer as str0m reads it (python-google-nest-sdm's
/// `fix_sdp_answer` and Home Assistant do the same):
/// - its candidates have no foundation (`a=candidate: 1 udp …`): each gets
///   one;
/// - its audio and video say `sendrecv` to an offer that receives only:
///   `sendonly`, as Google sends;
/// - TCP candidates (`tcp`, `ssltcp`) are left out: the hub speaks UDP.
pub fn fix_answer(sdp: &str) -> String {
    let mut out = String::with_capacity(sdp.len() + 64);
    let mut n = 0;
    for line in sdp.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("a=candidate:") {
            let fields: Vec<&str> = rest.split_whitespace().collect();
            // foundation component transport priority address port typ …,
            // the foundation missing: one field fewer.
            let missing = fields.first().is_some_and(|f| f.parse::<u32>().is_ok()) && rest.starts_with(' ');
            let transport = if missing { fields.get(1) } else { fields.get(2) };
            if !transport.is_some_and(|t| t.eq_ignore_ascii_case("udp")) {
                continue;
            }
            n += 1;
            if missing {
                out.push_str(&format!("a=candidate:{n}{rest}\r\n"));
                continue;
            }
        } else if line == "a=sendrecv" {
            out.push_str("a=sendonly\r\n");
            continue;
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    out
}

/// The address the hub reaches the internet from (no packet is sent).
async fn outbound_ip() -> IpAddr {
    let probe = async {
        let s = camstead_udp::bind("0.0.0.0:0").await.ok()?;
        s.connect("192.0.2.1:9").await.ok()?;
        s.local_addr().ok().map(|a| a.ip())
    };
    probe.await.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
}

/// The public address a STUN server sees (RFC 5389 binding, XOR-MAPPED-ADDRESS).
async fn stun_public(socket: &UdpSocket, server: &str) -> Option<SocketAddr> {
    let addr = tokio::time::timeout(STUN_WAIT, tokio::net::lookup_host(server))
        .await
        .ok()?
        .ok()?
        .find(SocketAddr::is_ipv4)?;
    let mut req = [0u8; 20];
    req[0..2].copy_from_slice(&1u16.to_be_bytes());
    req[4..8].copy_from_slice(&0x2112_A442u32.to_be_bytes());
    let id: [u8; 12] = rand::random();
    req[8..20].copy_from_slice(&id);
    socket.send_to(&req, addr).await.ok()?;
    let mut buf = [0u8; 512];
    let deadline = tokio::time::Instant::now() + STUN_WAIT;
    loop {
        let (n, from) = tokio::time::timeout_at(deadline, socket.recv_from(&mut buf)).await.ok()?.ok()?;
        if from != addr || n < 20 || buf[8..20] != id {
            continue;
        }
        return parse_xor_mapped(&buf[..n]);
    }
}

fn parse_xor_mapped(msg: &[u8]) -> Option<SocketAddr> {
    let mut at = 20;
    while at + 4 <= msg.len() {
        let kind = u16::from_be_bytes([msg[at], msg[at + 1]]);
        let len = usize::from(u16::from_be_bytes([msg[at + 2], msg[at + 3]]));
        let value = msg.get(at + 4..at + 4 + len)?;
        if kind == 0x0020 && value.len() >= 8 && value[1] == 1 {
            let port = u16::from_be_bytes([value[2], value[3]]) ^ 0x2112;
            let ip = u32::from_be_bytes([value[4], value[5], value[6], value[7]]) ^ 0x2112_A442;
            return Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::from(ip)), port));
        }
        at += 4 + len.div_ceil(4) * 4;
    }
    None
}

struct Run {
    rtc: Rtc,
    socket: UdpSocket,
    local: SocketAddr,
    video: Mid,
    audio: Mid,
    tx: mpsc::Sender<Sample>,
    params: Params,
    first_frame: Duration,
    video_base: Option<u64>,
    audio_base: Option<u64>,
    waiting_keyframe: bool,
}

impl Run {
    /// Runs the call until it ends; why, and the stream's last lease (to
    /// stop it with).
    async fn drive(mut self, mut stop: oneshot::Receiver<()>, account: &Account, device: &str, mut lease: Lease) -> (String, Lease) {
        let started = tokio::time::Instant::now();
        let mut keyframes = tokio::time::interval(KEYFRAME_EVERY);
        let mut buf = vec![0u8; 2048];
        let mut got_video = false;
        let reason = loop {
            let wait = match self.flush().await {
                Ok(w) => w,
                Err(why) => break why,
            };
            tokio::select! {
                _ = &mut stop => break "nobody watches".to_string(),
                () = tokio::time::sleep_until(lease.renew_at) => match api::extend(account, device, &lease).await {
                    Ok(next) => {
                        debug!(device = %api::short(device), "Google's stream extended");
                        lease = next;
                    }
                    // Battery cameras and doorbells can't extend: the
                    // stream plays until Google ends it, and the next
                    // viewer's open starts a new one.
                    Err(e) => {
                        debug!(device = %api::short(device), "Google's stream won't extend ({e}); it plays until it ends");
                        lease.renew_at = tokio::time::Instant::now() + Duration::from_secs(24 * 3600);
                    }
                },
                r = self.socket.recv_from(&mut buf) => match r {
                    Ok((n, source)) => {
                        let Ok(contents) = buf[..n].try_into() else { continue };
                        let input = Input::Receive(Instant::now(), Receive {
                            proto: Protocol::Udp,
                            source,
                            destination: self.local,
                            contents,
                        });
                        if let Err(e) = self.rtc.handle_input(input) {
                            debug!(device = %api::short(device), "rtc input: {e}");
                        }
                    }
                    Err(e) => break format!("the UDP socket: {e}"),
                },
                _ = tokio::time::sleep(wait) => {
                    if let Err(e) = self.rtc.handle_input(Input::Timeout(Instant::now())) {
                        break format!("rtc: {e}");
                    }
                }
                _ = keyframes.tick() => {
                    if got_video {
                        self.ask_keyframe();
                    } else if started.elapsed() > self.first_frame {
                        break "no picture came".into();
                    }
                }
            }
            if !got_video && self.video_base.is_some() {
                got_video = true;
            }
            if self.tx.is_closed() {
                break "nobody watches".into();
            }
        };
        self.rtc.disconnect();
        (reason, lease)
    }

    async fn flush(&mut self) -> Result<Duration, String> {
        loop {
            match self.rtc.poll_output() {
                Ok(Output::Timeout(t)) => return Ok(t.saturating_duration_since(Instant::now()).min(Duration::from_millis(500))),
                Ok(Output::Transmit(t)) => {
                    let _ = self.socket.send_to(&t.contents, t.destination).await;
                }
                Ok(Output::Event(e)) => self.event(e)?,
                Err(e) => return Err(format!("rtc: {e}")),
            }
        }
    }

    fn event(&mut self, e: Event) -> Result<(), String> {
        match e {
            Event::Connected => debug!("connected to Google's media server"),
            Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                return Err("the connection to Google's media server was lost".into());
            }
            Event::MediaData(d) if d.mid == self.video => {
                if !d.contiguous && !self.waiting_keyframe {
                    self.waiting_keyframe = true;
                    self.ask_keyframe();
                }
                let (data, keyframe) = self.params.with_params(&d.data);
                if self.waiting_keyframe && !keyframe {
                    return Ok(());
                }
                self.waiting_keyframe = false;
                let t = d.time.numer();
                let base = *self.video_base.get_or_insert(t);
                let _ = self.tx.try_send(Sample::Video {
                    data,
                    keyframe,
                    ts90k: t.wrapping_sub(base),
                });
            }
            Event::MediaData(d) if d.mid == self.audio => {
                if d.params.spec().codec != Codec::Opus || self.video_base.is_none() {
                    return Ok(());
                }
                let channels = d.params.spec().channels.unwrap_or(2);
                let t = d.time.numer();
                let base = *self.audio_base.get_or_insert(t);
                let _ = self.tx.try_send(Sample::Audio {
                    sound: Sound::Opus { channels },
                    data: Arc::clone(&d.data),
                    ts_ms: t.wrapping_sub(base) / 48,
                });
            }
            _ => {}
        }
        Ok(())
    }

    /// A keyframe: FIR first (Google's keyframes for a FIR carry their SPS
    /// and PPS, for a PLI they don't; homebridge's notes), else PLI.
    fn ask_keyframe(&mut self) {
        if let Some(mut w) = self.rtc.writer(self.video) {
            for kind in [KeyframeRequestKind::Fir, KeyframeRequestKind::Pli] {
                if w.is_request_keyframe_possible(kind) {
                    let _ = w.request_keyframe(None, kind);
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stun_answer_reads() {
        let mut msg = vec![0x01, 0x01, 0, 12, 0x21, 0x12, 0xA4, 0x42];
        msg.extend_from_slice(&[0; 12]);
        let port = 40000u16 ^ 0x2112;
        let ip = u32::from(Ipv4Addr::new(192, 0, 2, 10)) ^ 0x2112_A442;
        msg.extend_from_slice(&[0x00, 0x20, 0, 8, 0, 1]);
        msg.extend_from_slice(&port.to_be_bytes());
        msg.extend_from_slice(&ip.to_be_bytes());
        assert_eq!(parse_xor_mapped(&msg), Some("192.0.2.10:40000".parse().unwrap()));
    }

    #[test]
    fn google_s_answer_is_fixed_for_str0m() {
        // The shape of a real answer (Home Assistant issue 135785, 2025-01).
        let google = "v=0\r\no=- 0 2 IN IP4 127.0.0.1\r\ns=-\r\nt=0 0\r\na=group:BUNDLE 0 2 1\r\na=msid-semantic: WMS virtual-6666\r\na=ice-lite\r\n\
m=audio 19305 UDP/TLS/RTP/SAVPF 111\r\nc=IN IP4 74.125.247.118\r\na=rtcp:9 IN IP4 0.0.0.0\r\n\
a=candidate: 1 udp 2113939711 2001:4860:4864:4::118 19305 typ host generation 0\r\n\
a=candidate: 1 tcp 2113939710 2001:4860:4864:4::118 19305 typ host tcptype passive generation 0\r\n\
a=candidate: 1 ssltcp 2113939709 2001:4860:4864:4::118 443 typ host generation 0\r\n\
a=candidate: 1 udp 2113932031 74.125.247.118 19305 typ host generation 0\r\n\
a=ice-ufrag:UVDO1MCNJL7XOL6V\r\na=ice-pwd:BzoHrfDbwfkyk2ix4eE4fWiN\r\na=setup:passive\r\na=mid:0\r\na=sendrecv\r\na=rtcp-mux\r\n\
a=rtpmap:111 opus/48000/2\r\nm=video 9 UDP/TLS/RTP/SAVPF 106\r\na=mid:1\r\na=sendrecv\r\na=rtpmap:106 H264/90000\r\n\
m=application 9 DTLS/SCTP 5000\r\na=mid:2\r\na=sctpmap:5000 webrtc-datachannel 1024\r\n";
        let fixed = fix_answer(google);
        let candidates: Vec<&str> = fixed.lines().filter(|l| l.starts_with("a=candidate")).collect();
        assert_eq!(
            candidates,
            [
                "a=candidate:1 1 udp 2113939711 2001:4860:4864:4::118 19305 typ host generation 0",
                "a=candidate:2 1 udp 2113932031 74.125.247.118 19305 typ host generation 0",
            ]
        );
        assert!(!fixed.contains("a=sendrecv") && fixed.matches("a=sendonly").count() == 2);
        assert!(fixed.contains("a=sctpmap:5000 webrtc-datachannel 1024\r\n") && fixed.ends_with("\r\n"));
        // A candidate that has its foundation stays as it was.
        let ours = "a=candidate:abc 1 udp 2130706431 127.0.0.1 40000 typ host\r\n";
        assert_eq!(fix_answer(ours), ours);
    }

    #[test]
    fn the_offer_has_audio_video_and_a_data_channel_in_that_order() {
        let mut rtc = RtcConfig::new()
            .clear_codecs()
            .enable_h264(true)
            .enable_opus(true, false)
            .build(Instant::now());
        rtc.add_local_candidate(Candidate::host("127.0.0.1:40000".parse().unwrap(), "udp").unwrap());
        let mut change = rtc.sdp_api();
        change.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None);
        change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
        change.add_channel("dataSendChannel".to_string());
        let sdp = change.apply().unwrap().0.to_sdp_string();
        let lines: Vec<&str> = sdp.lines().filter(|l| l.starts_with("m=")).collect();
        assert_eq!(lines.len(), 3, "{sdp}");
        assert!(lines[0].starts_with("m=audio") && lines[1].starts_with("m=video") && lines[2].starts_with("m=application"));
        assert!(sdp.contains("a=candidate"), "the candidates are in the offer (no trickle)");
        assert!(sdp.contains("a=recvonly"));
    }
}
