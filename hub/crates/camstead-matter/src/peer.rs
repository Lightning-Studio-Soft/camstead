//! The hub as the WebRTC peer of a Matter camera (str0m), the way Matter
//! 1.5's WebRTC Transport Provider cluster sets it up: the hub makes the
//! offer (H.264 video and Opus sound, both to receive), sends it with
//! `ProvideOffer`, and the camera's answer and ICE candidates come to the
//! hub's WebRTC Transport Requestor ([`crate::node::Inbound`]). The media
//! flows camera to hub on the home network, never through a relay: the
//! offer carries the hub's host candidate on the address it reaches the
//! camera from, and no STUN or TURN server.
//!
//! A keyframe is asked for every 4 s (PLI), so a viewer joining late waits
//! little. `EndSession` goes to the camera when the call is dropped.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use camstead_core::driver::DriverError;
use str0m::change::{SdpAnswer, SdpPendingOffer};
use str0m::format::Codec;
use str0m::media::{Direction, KeyframeRequestKind, MediaKind, Mid};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc, RtcConfig};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot, watch};
use tracing::{debug, info};

use crate::fabric::Fabric;
use crate::node::{Node, NodeError, Signal};
use crate::ops;

const KEYFRAME_EVERY: Duration = Duration::from_secs(4);

/// One sample of a call.
#[derive(Debug, Clone)]
pub enum Sample {
    /// One H.264 access unit, Annex B, its SPS and PPS before a keyframe.
    /// `ts90k` counts from the call's first picture.
    Video { data: Arc<[u8]>, keyframe: bool, ts90k: u64 },
    /// One Opus packet; `ts` on its 48 kHz clock from the call's first sound.
    Audio { data: Arc<[u8]>, ts: u64 },
}

/// Which camera to call.
#[derive(Clone)]
pub struct Callee {
    pub node: Node,
    pub fabric: Fabric,
    /// The camera's node ID.
    pub camera: u64,
    /// Its streaming endpoint.
    pub endpoint: u16,
    /// Where it is (the hub's own address toward it goes in the offer).
    pub addr: SocketAddr,
    /// How long the first picture may take.
    pub first_frame: Duration,
}

/// A call in progress: its samples until it ends. Dropping it ends it.
pub struct Call {
    pub samples: mpsc::Receiver<Sample>,
    /// Why it ended, once it has.
    pub ended: watch::Receiver<Option<String>>,
    /// True once the camera was told (`EndSession`), after it ended.
    pub closed: watch::Receiver<bool>,
    _stop: oneshot::Sender<()>,
}

/// The address this machine reaches `peer` from (no packet is sent).
async fn local_toward(peer: SocketAddr) -> IpAddr {
    let unspecified = if peer.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
    let probe = async {
        let s = camstead_udp::bind(unspecified).await.ok()?;
        s.connect(peer).await.ok()?;
        s.local_addr().ok().map(|a| a.ip())
    };
    probe.await.unwrap_or(peer.ip())
}

fn driver_error(e: NodeError) -> DriverError {
    match e {
        NodeError::Unreachable(m) => DriverError::Offline(m),
        NodeError::Refused(m) | NodeError::Failed(m) => DriverError::Other(m),
        NodeError::Stopped => DriverError::Other("the hub's Matter node stopped".into()),
    }
}

/// Starts a live call with the camera.
pub async fn start(callee: &Callee) -> Result<Call, DriverError> {
    let local_ip = local_toward(callee.addr).await;
    let socket = camstead_udp::bind(SocketAddr::new(local_ip, 0))
        .await
        .map_err(|e| DriverError::Other(format!("a UDP socket for live view: {e}")))?;
    let local = socket.local_addr().map_err(|e| DriverError::Other(e.to_string()))?;
    let mut rtc = RtcConfig::new()
        .clear_codecs()
        .enable_h264(true)
        .enable_opus(true, false)
        .build(Instant::now());
    let candidate = Candidate::host(local, "udp").map_err(|e| DriverError::Other(format!("a host candidate: {e}")))?;
    let candidate_line = candidate.to_sdp_string();
    rtc.add_local_candidate(candidate);
    let mut change = rtc.sdp_api();
    let audio = change.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None);
    let video = change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
    let (offer, pending) = change.apply().ok_or_else(|| DriverError::Other("no offer to make".into()))?;
    let sdp = offer.to_sdp_string();

    let (fabric, camera, endpoint, addr) = (callee.fabric.clone(), callee.camera, callee.endpoint, callee.addr);
    let (index, offered) = callee
        .node
        .call(move |ctx| {
            Box::pin(async move {
                let index = ops::prepare(ctx, &fabric, camera, addr)?;
                let offered = ops::provide_offer(ctx, index, camera, endpoint, &sdp, None, None).await?;
                Ok::<_, NodeError>((index.get(), offered))
            })
        })
        .await
        .and_then(|r| r)
        .map_err(driver_error)?;
    let key = (index, camera, offered.session);
    let signals = callee.node.inbound().listen(key);
    info!(camera = %format_args!("{camera:016X}"), session = offered.session, local = %local, "Matter live view: offer taken");
    // The candidate is in the offer; sent again for cameras that only take
    // trickled ones.
    {
        let (fabric, lines) = (callee.fabric.clone(), vec![candidate_line]);
        let node = callee.node.clone();
        tokio::spawn(async move {
            let r = node
                .call(move |ctx| {
                    Box::pin(async move {
                        let index = ops::prepare(ctx, &fabric, camera, addr)?;
                        ops::provide_candidates(ctx, index, camera, endpoint, offered.session, &lines).await
                    })
                })
                .await;
            if let Ok(Err(e)) | Err(e) = r.map(|r| r.map(|_| ())) {
                debug!("ProvideICECandidates: {e}");
            }
        });
    }

    let (tx, rx) = mpsc::channel(256);
    let (ended_tx, ended_rx) = watch::channel(None);
    let (closed_tx, closed_rx) = watch::channel(false);
    let (stop_tx, stop_rx) = oneshot::channel();
    let run = Run {
        rtc,
        socket,
        local,
        pending: Some(pending),
        video,
        audio,
        tx,
        params: Params::default(),
        video_base: None,
        audio_base: None,
        waiting_keyframe: true,
        first_frame: callee.first_frame,
    };
    let (node, fabric) = (callee.node.clone(), callee.fabric.clone());
    tokio::spawn(async move {
        let reason = run.drive(signals, stop_rx).await;
        node.inbound().forget(key);
        info!(camera = %format_args!("{camera:016X}"), %reason, "Matter live view ended");
        let _ = ended_tx.send(Some(reason));
        // The camera frees its encoder at once (a camera that ended it
        // itself answers NOT_FOUND, which is fine).
        let _ = node
            .call(move |ctx| {
                Box::pin(async move {
                    let index = ops::prepare(ctx, &fabric, camera, addr)?;
                    ops::end_session(ctx, index, camera, endpoint, offered.session).await
                })
            })
            .await;
        closed_tx.send_replace(true);
    });
    Ok(Call {
        samples: rx,
        ended: ended_rx,
        closed: closed_rx,
        _stop: stop_tx,
    })
}

#[derive(Default)]
struct Params {
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
}

struct Run {
    rtc: Rtc,
    socket: UdpSocket,
    local: SocketAddr,
    pending: Option<SdpPendingOffer>,
    video: Mid,
    audio: Mid,
    tx: mpsc::Sender<Sample>,
    params: Params,
    video_base: Option<u64>,
    audio_base: Option<u64>,
    waiting_keyframe: bool,
    first_frame: Duration,
}

impl Run {
    async fn drive(mut self, mut signals: mpsc::UnboundedReceiver<Signal>, mut stop: oneshot::Receiver<()>) -> String {
        let started = tokio::time::Instant::now();
        let mut keyframes = tokio::time::interval(KEYFRAME_EVERY);
        let mut buf = vec![0u8; 2048];
        let reason = loop {
            let wait = match self.flush().await {
                Ok(w) => w,
                Err(why) => break why,
            };
            tokio::select! {
                _ = &mut stop => break "nobody watches".to_string(),
                r = self.socket.recv_from(&mut buf) => match r {
                    Ok((n, source)) => {
                        let Ok(contents) = buf[..n].try_into() else { continue };
                        let input = Input::Receive(Instant::now(), Receive { proto: Protocol::Udp, source, destination: self.local, contents });
                        if let Err(e) = self.rtc.handle_input(input) {
                            debug!("rtc input: {e}");
                        }
                    }
                    Err(e) => break format!("the UDP socket: {e}"),
                },
                s = signals.recv() => match s {
                    Some(Signal::Answer(sdp)) => {
                        let Some(pending) = self.pending.take() else { continue };
                        let answer = match SdpAnswer::from_sdp_string(&sdp) {
                            Ok(a) => a,
                            Err(e) => break format!("the camera's answer didn't read: {e}"),
                        };
                        if let Err(e) = self.rtc.sdp_api().accept_answer(pending, answer) {
                            break format!("the camera's answer: {e}");
                        }
                        debug!("the camera answered the offer");
                    }
                    Some(Signal::Candidates(lines)) => {
                        for line in lines {
                            match Candidate::from_sdp_string(line.trim().trim_start_matches("a=")) {
                                Ok(c) => self.rtc.add_remote_candidate(c),
                                Err(e) => debug!("a candidate that didn't read: {e}"),
                            }
                        }
                    }
                    Some(Signal::End(reason)) => break format!("the camera ended the session ({reason})"),
                    None => break "the hub's Matter node stopped".into(),
                },
                _ = tokio::time::sleep(wait) => {
                    if let Err(e) = self.rtc.handle_input(Input::Timeout(Instant::now())) {
                        break format!("rtc: {e}");
                    }
                }
                _ = keyframes.tick() => {
                    if self.video_base.is_some() {
                        self.ask_keyframe();
                    } else if started.elapsed() > self.first_frame {
                        break "no picture came".into();
                    }
                }
            }
            if self.tx.is_closed() {
                break "nobody watches".into();
            }
        };
        self.rtc.disconnect();
        reason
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
            Event::Connected => debug!("connected to the Matter camera"),
            Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                return Err("the connection to the camera was lost".into());
            }
            Event::MediaData(d) if d.mid == self.video => {
                if !d.contiguous && !self.waiting_keyframe {
                    self.waiting_keyframe = true;
                    self.ask_keyframe();
                }
                let (data, keyframe) = self.with_params(&d.data);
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
                let t = d.time.numer();
                let base = *self.audio_base.get_or_insert(t);
                let _ = self.tx.try_send(Sample::Audio {
                    data: Arc::clone(&d.data),
                    ts: t.wrapping_sub(base),
                });
            }
            _ => {}
        }
        Ok(())
    }

    /// The access unit with the stream's SPS and PPS before a keyframe
    /// that came without them, and whether it's a keyframe.
    fn with_params(&mut self, au: &Arc<[u8]>) -> (Arc<[u8]>, bool) {
        let (mut idr, mut has_sps, mut has_pps) = (false, false, false);
        for nal in camstead_cloudkeys::feed::nals(au) {
            match nal.first().map(|b| b & 0x1f) {
                Some(5) => idr = true,
                Some(7) => {
                    has_sps = true;
                    self.params.sps = Some(nal.to_vec());
                }
                Some(8) => {
                    has_pps = true;
                    self.params.pps = Some(nal.to_vec());
                }
                _ => {}
            }
        }
        if !idr || (has_sps && has_pps) {
            return (Arc::clone(au), idr && has_sps && has_pps);
        }
        let (Some(sps), Some(pps)) = (&self.params.sps, &self.params.pps) else {
            return (Arc::clone(au), false);
        };
        let mut out = Vec::with_capacity(au.len() + sps.len() + pps.len() + 8);
        for p in [sps, pps] {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(p);
        }
        out.extend_from_slice(au);
        (out.into(), true)
    }

    fn ask_keyframe(&mut self) {
        if let Some(mut w) = self.rtc.writer(self.video)
            && w.is_request_keyframe_possible(KeyframeRequestKind::Pli)
        {
            let _ = w.request_keyframe(None, KeyframeRequestKind::Pli);
        }
    }
}
