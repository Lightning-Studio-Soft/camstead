//! A virtual Matter camera (feature `fake`) for tests and QA: an rs-matter
//! device with the Matter 1.5 Camera device type (0x0142) that streams a
//! test pattern over WebRTC, as rs-matter's own `webrtc_camera` example does
//! (Apache-2.0, Project CHIP Authors; see NOTICE), ported to str0m 0.24 and
//! tokio, with Opus sound, motion (Zone Management's `ZoneTriggered` and
//! `ZoneStopped`) and a doorbell button (a Generic Switch's
//! `InitialPress`), on demand.
//!
//! It listens on one address only (loopback by default) and announces
//! nothing over mDNS. Like a real camera that's already in another
//! ecosystem, it can start with another admin's fabric ([`Options::other_admin`]),
//! and its commissioning window opens at start and again on
//! [`FakeCamera::open_window`] (the owner's "share" in the other app).
//!
//! Never a camera's picture: the pattern is ffmpeg's `testsrc2` from
//! `camstead-cloudkeys`' fixtures.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_io::Async;
use bytes::Bytes;
use embassy_futures::select::{select, select4};
use rs_matter::BasicCommData;
use rs_matter::crypto::backend::rustcrypto::RustCrypto;
use rs_matter::dm::clusters::app::cam_av_stream::{
    CamAvError, CameraAvStreamConfig, CameraAvStreamHandler, CameraAvStreamHooks, RateDistortionPoint, StreamUsageEnum, VideoCodecEnum,
    VideoSensorParams, VideoStream,
};
use rs_matter::dm::clusters::app::webrtc_prov::{
    AnswerOutcome, HandlerAsyncAdaptor as WebRtcAdaptor, IceCandidateSink, OfferParams, OutboundWork, SolicitOutcome, WebRtcError,
    WebRtcHooks, WebRtcProvHandler,
};
use rs_matter::dm::clusters::app::zone_mgmt::{
    HandlerAsyncAdaptor as ZoneAdaptor, Trigger, Zone, ZoneError, ZoneMgmtConfig, ZoneMgmtHandler, ZoneMgmtHooks,
};
use rs_matter::dm::clusters::decl::globals::{ICECandidateStruct, WebRTCEndReasonEnum};
use rs_matter::dm::clusters::decl::switch;
use rs_matter::dm::clusters::desc::{self, ClusterHandler as _};
use rs_matter::dm::devices::test::{DAC_PRIVKEY, TEST_DEV_ATT};
use rs_matter::dm::endpoints;
use rs_matter::dm::networks::eth::EthNetwork;
use rs_matter::dm::{Async as DmAsync, Cluster, DataModel, Dataver, DeviceType, Endpoint, HandlerContext, Node as DmNode, ReadContext};
use rs_matter::error::Error;
use rs_matter::im::{EthInteractionModelState, EventPriority, InteractionModel};
use rs_matter::pairing::DiscoveryCapabilities;
use rs_matter::pairing::qr::{CommFlowType, QrPayload, no_optional_data};
use rs_matter::persist::DummyKvBlobStore;
use rs_matter::respond::DefaultResponder;
use rs_matter::sc::pase::{CommWindowState, MAX_COMM_WINDOW_TIMEOUT_SECS};
use rs_matter::tlv::{TLVArray, TLVTag, TLVWrite};
use rs_matter::transport::exchange::MatterBuffers;
use rs_matter::transport::network::tcp::TcpNetwork;
use rs_matter::transport::network::{Address, ChainedNetwork, NoNetwork};
use rs_matter::utils::init::InitMaybeUninit;
use rs_matter::utils::select::Coalesce;
use rs_matter::{Matter, clusters, devices, root_endpoint, with};
use str0m::change::SdpOffer;
use str0m::format::Codec;
use str0m::media::{MediaKind, MediaTime, Mid, Pt};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, RtcConfig};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot};
use tracing::{debug, info, warn};

use crate::fabric::Fabric;

/// The test patterns' and sound's makers.
use camstead_cloudkeys::testing;

const DEV_TYPE_CAMERA: DeviceType = DeviceType { dtype: 0x0142, drev: 2 };
const DEV_TYPE_GENERIC_SWITCH: DeviceType = DeviceType { dtype: 0x000F, drev: 3 };
const CAMERA_ENDPOINT: u16 = 1;
const SWITCH_ENDPOINT: u16 = 2;
/// The motion zone the fake reports.
pub const ZONE: u16 = 1;

/// How the fake camera runs.
#[derive(Debug, Clone)]
pub struct Options {
    /// The one address it listens on (UDP and TCP).
    pub bind: IpAddr,
    pub port: u16,
    pub passcode: u32,
    pub discriminator: u16,
    /// It's in another ecosystem already: one fabric labelled "Other app".
    pub other_admin: bool,
    /// Its own WebRTC address for media (the bind address by default).
    pub media: Option<IpAddr>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            bind: IpAddr::from([127, 0, 0, 1]),
            port: 0,
            passcode: 20202021,
            discriminator: 3840,
            other_admin: true,
            media: None,
        }
    }
}

/// What the fake saw and did.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    /// Fabrics on the camera, by label (the other app's, Camstead's).
    pub fabrics: Vec<String>,
    pub window_open: bool,
    pub offers: u64,
    pub sessions_now: u64,
    pub sessions_ended: u64,
    pub frames_sent: u64,
    pub sound_sent: u64,
    pub events: u64,
}

enum Control {
    Motion(bool),
    Ring,
    OpenWindow,
}

/// A running fake camera; it stops when dropped.
pub struct FakeCamera {
    addr: SocketAddr,
    comm: (u32, u16),
    control: async_channel::Sender<Control>,
    state: Arc<Mutex<State>>,
    _stop: async_channel::Sender<()>,
}

/// UDP and TCP on the same port. With port 0 the first try is the
/// system's pick for UDP, and that number can be taken for TCP by another
/// program (a busy test run), or be in a range Windows keeps out of TCP's
/// reach only (Hyper-V and WSL reserve TCP ranges inside UDP's dynamic
/// ports; the bind then fails with WSAEACCES, 10013). Windows hands out UDP
/// ports in sequence, so the next picks fall in the same range: the other
/// tries are random ports in the dynamic range (49152-65535).
fn bind_pair(ip: IpAddr, port: u16) -> std::io::Result<(std::net::UdpSocket, std::net::TcpListener)> {
    let retry = |e: &std::io::Error| port == 0 && matches!(e.kind(), std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied);
    let mut last = None;
    for attempt in 0..64 {
        let want = if port != 0 || attempt == 0 {
            port
        } else {
            rand::random_range(49152..=65535)
        };
        let udp = match camstead_udp::bind_std(SocketAddr::new(ip, want)) {
            Ok(u) => u,
            Err(e) if retry(&e) => {
                last = Some(e);
                continue;
            }
            Err(e) => return Err(e),
        };
        match std::net::TcpListener::bind(udp.local_addr()?) {
            Ok(tcp) => return Ok((udp, tcp)),
            Err(e) if retry(&e) => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("no free port for UDP and TCP")))
}

impl FakeCamera {
    /// Starts it (inside a tokio runtime: its media runs there).
    pub fn start(opts: Options) -> std::io::Result<Self> {
        let (udp, tcp) = bind_pair(opts.bind, opts.port)?;
        let addr = udp.local_addr()?;
        let (control, control_rx) = async_channel::unbounded();
        let (stop, stop_rx) = async_channel::bounded(1);
        let state = Arc::new(Mutex::new(State::default()));
        let shared = Arc::clone(&state);
        let runtime = tokio::runtime::Handle::current();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let o = opts.clone();
        std::thread::Builder::new()
            .name("fake-matter-camera".into())
            .stack_size(32 * 1024 * 1024)
            .spawn(move || run(o, udp, tcp, control_rx, stop_rx, shared, runtime, ready_tx))?;
        ready_rx
            .recv()
            .map_err(|_| std::io::Error::other("the fake camera stopped"))?
            .map_err(std::io::Error::other)?;
        Ok(Self {
            addr,
            comm: (opts.passcode, opts.discriminator),
            control,
            state,
            _stop: stop,
        })
    }

    /// Where it listens.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Its 11-digit manual pairing code.
    pub fn manual_code(&self) -> String {
        comm_data(self.comm.0, self.comm.1).compute_pairing_code().to_string()
    }

    /// Its QR code's text.
    pub fn qr_text(&self) -> String {
        let payload = QrPayload::new_from_basic_info(
            DiscoveryCapabilities::IP,
            CommFlowType::Standard,
            comm_data(self.comm.0, self.comm.1),
            &FAKE_INFO,
            no_optional_data,
        );
        let mut buf = [0u8; 256];
        payload.as_str(&mut buf).map(|(s, _)| s.to_string()).unwrap_or_default()
    }

    pub fn state(&self) -> State {
        self.state.lock().expect("poisoned").clone()
    }

    /// Someone in view (`true`) or gone (`false`).
    pub fn motion(&self, on: bool) {
        let _ = self.control.try_send(Control::Motion(on));
    }

    /// The doorbell's button.
    pub fn ring(&self) {
        let _ = self.control.try_send(Control::Ring);
    }

    /// Opens the commissioning window again (the other app's "share").
    pub fn open_window(&self) {
        let _ = self.control.try_send(Control::OpenWindow);
    }
}

fn comm_data(passcode: u32, discriminator: u16) -> BasicCommData {
    BasicCommData {
        password: passcode.to_le_bytes().into(),
        discriminator,
    }
}

const FAKE_INFO: rs_matter::dm::clusters::basic_info::BasicInfoConfig<'static> = rs_matter::dm::clusters::basic_info::BasicInfoConfig {
    vid: 0xFFF1,
    pid: 0x8042,
    hw_ver: 1,
    hw_ver_str: "1",
    sw_ver: 3,
    sw_ver_str: "1.5-fake",
    serial_no: "FAKE-MATTER-0001",
    unique_id: "fake-matter-camera-0001",
    manufacturing_date: "20260901",
    product_name: "Virtual Camera",
    vendor_name: "Camstead QA",
    device_name: "Virtual Camera",
    tcp_supported: true,
    ..rs_matter::dm::clusters::basic_info::BasicInfoConfig::new()
};

type Crypto = RustCrypto<'static, rand::rngs::ThreadRng>;

#[allow(clippy::too_many_arguments)]
fn run(
    opts: Options,
    udp: std::net::UdpSocket,
    tcp: std::net::TcpListener,
    control: async_channel::Receiver<Control>,
    stop: async_channel::Receiver<()>,
    state: Arc<Mutex<State>>,
    runtime: tokio::runtime::Handle,
    ready: std::sync::mpsc::Sender<Result<(), String>>,
) {
    let crypto: Crypto = RustCrypto::new(rand::rng(), DAC_PRIVKEY);
    let mut matter_slot = Box::<Matter<'_>>::new_uninit();
    let matter: &Matter<'_> = matter_slot.init_with(Matter::init(
        &FAKE_INFO,
        comm_data(opts.passcode, opts.discriminator),
        &TEST_DEV_ATT,
        opts.port,
    ));
    let mut buffers_slot = Box::<MatterBuffers>::new_uninit();
    let buffers: &MatterBuffers = buffers_slot.init_with(MatterBuffers::init());
    let im_state: Box<EthInteractionModelState> = Box::new(EthInteractionModelState::new(EthNetwork::new_default()));
    let kv = matter.kv(DummyKvBlobStore);
    let Ok((udp, tcp)) = (|| Ok::<_, std::io::Error>((Async::new_nonblocking(udp)?, Async::new_nonblocking(tcp)?)))() else {
        let _ = ready.send(Err("the fake camera's sockets".into()));
        return;
    };
    let tcp = TcpNetwork::<8>::new(tcp);

    if opts.other_admin {
        // The ecosystem the camera was set up with first.
        let other = Fabric::create(&crypto);
        let added = other.map_err(|e| e.to_string()).and_then(|f| {
            let key = f.hub_secret();
            let mut ipk = rs_matter::crypto::CanonAeadKey::new();
            ipk.access_mut().copy_from_slice(&f.ipk);
            matter
                .with_state(|s| {
                    let idx = s
                        .fabrics
                        .add(
                            &crypto,
                            key.reference(),
                            &f.root_cert,
                            &f.hub_cert,
                            &[],
                            Some(ipk.reference()),
                            0xFFF2,
                            1,
                        )?
                        .fab_idx();
                    s.fabrics.update_label(idx, "Other app").map(|_| ())
                })
                .map_err(|e| e.to_string())
        });
        if let Err(e) = added {
            let _ = ready.send(Err(format!("the other admin's fabric: {e}")));
            return;
        }
    }

    let media_ip = opts.media.unwrap_or(opts.bind);
    let shared = Arc::new(Shared {
        sessions: Mutex::new(HashMap::new()),
        outbound: async_channel::unbounded(),
        state: Arc::clone(&state),
        runtime,
        media_ip,
        aus: Arc::new(testing::pattern(camstead_cloudkeys::VideoCodec::H264)),
    });
    let mut rand = match rs_matter::crypto::Crypto::rand(&crypto) {
        Ok(r) => r,
        Err(e) => {
            let _ = ready.send(Err(e.to_string()));
            return;
        }
    };
    let webrtc: WebRtc = WebRtcProvHandler::new(Dataver::new_rand(&mut rand), CAMERA_ENDPOINT, Hooks(Arc::clone(&shared)));
    let cam_av = CameraAvStreamHandler::new(
        Dataver::new_rand(&mut rand),
        CAMERA_ENDPOINT,
        CameraAvStreamConfig {
            max_concurrent_encoders: 1,
            max_encoded_pixel_rate: 320 * 180 * 10,
            sensor: VideoSensorParams {
                sensor_width: 320,
                sensor_height: 180,
                max_fps: 10,
                max_hdrfps: None,
            },
            min_viewport: (320, 180),
            max_content_buffer_size: 1_048_576,
            max_network_bandwidth: 10_000,
            supported_stream_usages: USAGES,
            default_stream_usage_priorities: USAGES,
            rate_distortion_points: RATE_DISTORTION,
            mic_capabilities: None,
        },
        rs_matter::dm::clusters::app::cam_av_stream::Feature::VIDEO.bits(),
        NoHooks,
    );
    let _ = cam_av.add_preallocated_video(VideoStream {
        video_stream_id: 0,
        stream_usage: StreamUsageEnum::LiveView,
        video_codec: VideoCodecEnum::H264,
        min_frame_rate: 1,
        max_frame_rate: 10,
        min_width: 320,
        min_height: 180,
        max_width: 320,
        max_height: 180,
        min_bit_rate: 100_000,
        max_bit_rate: 1_000_000,
        key_frame_interval: 1000,
        watermark_enabled: None,
        osd_enabled: None,
        reference_count: 0,
    });
    let zones = ZoneMgmtHandler::new(
        Dataver::new_rand(&mut rand),
        CAMERA_ENDPOINT,
        ZoneMgmtConfig {
            max_zones: 2,
            max_user_defined_zones: 2,
            sensitivity_max: 0,
            default_sensitivity: 0,
            two_d_cartesian_max: (320, 180),
        },
        rs_matter::dm::clusters::app::zone_mgmt::Feature::TWO_DIMENSIONAL_CARTESIAN_ZONE.bits()
            | rs_matter::dm::clusters::app::zone_mgmt::Feature::USER_DEFINED.bits(),
        NoZones,
    );
    let button = Button {
        dataver: Dataver::new_rand(&mut rand),
        control,
        state: Arc::clone(&state),
    };
    let dm = data_model(&mut rand, &webrtc, &cam_av, &zones, &button);
    let im = InteractionModel::new(matter, &crypto, buffers, dm, &kv, &*im_state);
    if let Err(e) = futures_lite::future::block_on(im.startup()) {
        let _ = ready.send(Err(e.to_string()));
        return;
    }
    if let Err(e) = matter.open_basic_comm_window(MAX_COMM_WINDOW_TIMEOUT_SECS, &crypto, &()) {
        let _ = ready.send(Err(e.to_string()));
        return;
    }
    let responder = DefaultResponder::new(&im);
    let _ = ready.send(Ok(()));
    info!(port = matter_port(&udp), "the fake Matter camera runs");

    let mut send = ChainedNetwork::new(|a: &Address| a.is_tcp(), &tcp, &udp);
    let mut recv = ChainedNetwork::new(|a: &Address| a.is_tcp(), &tcp, &udp);
    let transport = pin!(matter.run(&crypto, &mut send, &mut recv, NoNetwork));
    let respond = pin!(responder.run::<4, 4>());
    let im_job = pin!(im.run());
    let watch = pin!(watch_state(matter, &state));
    let core = select4(transport, respond, im_job, watch).coalesce();
    let stopped = pin!(async {
        let _ = stop.recv().await;
        Ok::<(), Error>(())
    });
    if let embassy_futures::select::Either::First(Err(e)) = futures_lite::future::block_on(select(pin!(core), stopped)) {
        warn!("the fake Matter camera stopped: {e}");
    }
    for (_, s) in shared.sessions.lock().expect("poisoned").drain() {
        drop(s.stop);
    }
}

fn matter_port(udp: &Async<std::net::UdpSocket>) -> u16 {
    udp.get_ref().local_addr().map(|a| a.port()).unwrap_or(0)
}

/// Keeps [`State::fabrics`] and the window's state current.
async fn watch_state(matter: &Matter<'_>, state: &Mutex<State>) -> Result<(), Error> {
    loop {
        let labels: Vec<String> = matter.with_state(|s| s.fabrics.iter().map(|f| f.label().to_string()).collect::<Vec<_>>());
        let open = matches!(matter.comm_window_state(), CommWindowState::Open { .. });
        {
            let mut st = state.lock().expect("poisoned");
            st.fabrics = labels;
            st.window_open = open;
        }
        async_io::Timer::after(Duration::from_millis(200)).await;
    }
}

const USAGES: &[StreamUsageEnum] = &[StreamUsageEnum::LiveView];
const RATE_DISTORTION: &[RateDistortionPoint] = &[RateDistortionPoint {
    codec: VideoCodecEnum::H264,
    min_resolution: (320, 180),
    min_bit_rate: 100_000,
}];

struct NoHooks;

impl CameraAvStreamHooks for NoHooks {
    async fn allocate_video(&self, _stream: &VideoStream) -> Result<(), CamAvError> {
        Ok(())
    }

    async fn modify_video(&self, _id: u16, _watermark: Option<bool>, _osd: Option<bool>) -> Result<(), CamAvError> {
        Ok(())
    }

    async fn deallocate_video(&self, _id: u16) -> Result<(), CamAvError> {
        Ok(())
    }
}

const ZONE_NV: usize = 8;

struct NoZones;

impl ZoneMgmtHooks<ZONE_NV> for NoZones {
    async fn zone_created(&self, _zone: &Zone<ZONE_NV>) -> Result<(), ZoneError> {
        Ok(())
    }

    async fn zone_removed(&self, _id: u16) -> Result<(), ZoneError> {
        Ok(())
    }

    async fn trigger_set(&self, _t: &Trigger) -> Result<(), ZoneError> {
        Ok(())
    }
}

/// A 16×9 picture of one colour (made with ffmpeg's `color` source): what
/// `CaptureSnapshot` answers.
pub const PICTURE: &[u8] = &[
    0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46, 0x00, 0x01, 0x02, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0xff, 0xfe,
    0x00, 0x0f, 0x4c, 0x61, 0x76, 0x63, 0x36, 0x33, 0x2e, 0x31, 0x2e, 0x31, 0x30, 0x31, 0x00, 0xff, 0xdb, 0x00, 0x43, 0x00, 0x08, 0x14,
    0x14, 0x17, 0x14, 0x17, 0x1b, 0x1b, 0x1b, 0x1b, 0x1b, 0x1b, 0x20, 0x1e, 0x20, 0x21, 0x21, 0x21, 0x20, 0x20, 0x20, 0x20, 0x21, 0x21,
    0x21, 0x24, 0x24, 0x24, 0x2a, 0x2a, 0x2a, 0x24, 0x24, 0x24, 0x21, 0x21, 0x24, 0x24, 0x28, 0x28, 0x2a, 0x2a, 0x2e, 0x2f, 0x2e, 0x2b,
    0x2b, 0x2a, 0x2b, 0x2f, 0x2f, 0x32, 0x32, 0x32, 0x3c, 0x3c, 0x39, 0x39, 0x46, 0x46, 0x48, 0x56, 0x56, 0x67, 0xff, 0xc4, 0x00, 0x4c,
    0x00, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x01, 0x01, 0x01,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x06, 0x10, 0x01, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x00, 0x09, 0x00, 0x10, 0x03, 0x01, 0x22, 0x00, 0x02,
    0x11, 0x00, 0x03, 0x11, 0x00, 0xff, 0xda, 0x00, 0x0c, 0x03, 0x01, 0x00, 0x02, 0x11, 0x03, 0x11, 0x00, 0x3f, 0x00, 0x80, 0x06, 0x21,
    0x9f, 0xff, 0xd9,
];

/// Camera AV Stream Management with the Snapshot feature (mandatory for the
/// Camera device type): rs-matter 0.4.1's handler has Video only, so
/// `CaptureSnapshot` is answered here and everything else goes to it.
struct Snapshots<H>(H);

const CAPTURE_SNAPSHOT: u32 = 12;
const CAPTURE_SNAPSHOT_RESPONSE: u32 = 13;

impl<H: rs_matter::dm::AsyncHandler> rs_matter::dm::AsyncHandler for Snapshots<H> {
    fn read_awaits(&self, ctx: impl ReadContext) -> bool {
        self.0.read_awaits(ctx)
    }

    fn write_awaits(&self, ctx: impl rs_matter::dm::WriteContext) -> bool {
        self.0.write_awaits(ctx)
    }

    fn invoke_awaits(&self, ctx: impl rs_matter::dm::InvokeContext) -> bool {
        self.0.invoke_awaits(ctx)
    }

    async fn read(&self, ctx: impl ReadContext, reply: impl rs_matter::dm::ReadReply) -> Result<(), Error> {
        self.0.read(ctx, reply).await
    }

    async fn write(&self, ctx: impl rs_matter::dm::WriteContext) -> Result<(), Error> {
        self.0.write(ctx).await
    }

    async fn invoke(&self, ctx: impl rs_matter::dm::InvokeContext, reply: impl rs_matter::dm::InvokeReply) -> Result<(), Error> {
        use rs_matter::dm::Reply;
        if ctx.cmd().cmd_id != CAPTURE_SNAPSHOT {
            return self.0.invoke(ctx, reply).await;
        }
        let mut w = reply.with_command(CAPTURE_SNAPSHOT_RESPONSE)?;
        let tag: &TLVTag = Reply::tag(&w);
        {
            let mut tw = w.writer();
            tw.start_struct(tag)?;
            tw.str(&TLVTag::Context(0), PICTURE)?;
            // JPEG
            tw.u8(&TLVTag::Context(1), 0)?;
            tw.start_struct(&TLVTag::Context(2))?;
            tw.u16(&TLVTag::Context(0), 16)?;
            tw.u16(&TLVTag::Context(1), 9)?;
            tw.end_container()?;
            tw.end_container()?;
        }
        w.complete()
    }

    fn bump_dataver(&self, ctx: impl rs_matter::dm::MatchContext) {
        self.0.bump_dataver(ctx)
    }

    fn lifecycle(&self, ctx: impl HandlerContext, op: rs_matter::dm::LifecycleOp) -> Result<(), Error> {
        self.0.lifecycle(ctx, op)
    }

    fn run(&self, ctx: impl HandlerContext) -> impl std::future::Future<Output = Result<(), Error>> {
        self.0.run(ctx)
    }
}

/// rs-matter's Video-only metadata with the Snapshot feature and
/// `CaptureSnapshot` added.
const CAM_AV_CLUSTER: Cluster<'static> = {
    use rs_matter::dm::clusters::decl::camera_av_stream_management as cam;
    cam::FULL_CLUSTER
        .with_revision(1)
        .with_features(cam::Feature::VIDEO.bits() | cam::Feature::SNAPSHOT.bits())
        .with_attrs(with!(
            required;
            cam::AttributeId::MaxConcurrentEncoders
                | cam::AttributeId::MaxEncodedPixelRate
                | cam::AttributeId::VideoSensorParams
                | cam::AttributeId::MinViewportResolution
                | cam::AttributeId::RateDistortionTradeOffPoints
                | cam::AttributeId::AllocatedVideoStreams
        ))
        .with_cmds(with!(
            cam::CommandId::VideoStreamAllocate
                | cam::CommandId::VideoStreamModify
                | cam::CommandId::VideoStreamDeallocate
                | cam::CommandId::SetStreamPriorities
                | cam::CommandId::CaptureSnapshot
        ))
};

type WebRtc = WebRtcProvHandler<Hooks, 4, 8192, 9216, 256, 16>;
type CamAv = CameraAvStreamHandler<'static, NoHooks, 2>;
type Zones = ZoneMgmtHandler<NoZones, 2, ZONE_NV, 2>;

const FAKE_ENDPOINTS: DmNode<'static> = DmNode {
    endpoints: &[
        root_endpoint!(eth),
        Endpoint::new(
            CAMERA_ENDPOINT,
            devices!(DEV_TYPE_CAMERA),
            clusters!(desc::DescHandler::CLUSTER, CAM_AV_CLUSTER, Zones::CLUSTER, WebRtc::CLUSTER),
        ),
        Endpoint::new(
            SWITCH_ENDPOINT,
            devices!(DEV_TYPE_GENERIC_SWITCH),
            clusters!(desc::DescHandler::CLUSTER, Button::CLUSTER),
        ),
    ],
};

fn data_model<'a>(
    rand: &mut (impl rand::Rng + Copy),
    webrtc: &'a WebRtc,
    cam_av: &'a CamAv,
    zones: &'a Zones,
    button: &'a Button,
) -> impl DataModel + 'a {
    let mut r = *rand;
    (
        FAKE_ENDPOINTS,
        endpoints::EthSysHandlerBuilder::new()
            .build(*rand)
            .chain(
                |e, c| e == CAMERA_ENDPOINT && c == desc::DescHandler::CLUSTER.id,
                DmAsync(desc::DescHandler::new(Dataver::new_rand(&mut r)).adapt()),
            )
            .chain(
                |e, c| e == SWITCH_ENDPOINT && c == desc::DescHandler::CLUSTER.id,
                DmAsync(desc::DescHandler::new(Dataver::new_rand(&mut r)).adapt()),
            )
            .chain(
                |e, c| e == CAMERA_ENDPOINT && c == CamAv::CLUSTER.id,
                Snapshots(rs_matter::dm::clusters::app::cam_av_stream::HandlerAsyncAdaptor(cam_av)),
            )
            .chain(|e, c| e == CAMERA_ENDPOINT && c == Zones::CLUSTER.id, ZoneAdaptor(zones))
            .chain(|e, c| e == CAMERA_ENDPOINT && c == WebRtc::CLUSTER.id, WebRtcAdaptor(webrtc))
            .chain(
                |e, c| e == SWITCH_ENDPOINT && c == Button::CLUSTER.id,
                switch::HandlerAsyncAdaptor(button),
            ),
    )
}

/// The doorbell's button (a momentary Generic Switch), whose task also
/// reports the fake's motion and opens its window.
struct Button {
    dataver: Dataver,
    control: async_channel::Receiver<Control>,
    state: Arc<Mutex<State>>,
}

impl Button {
    const CLUSTER: Cluster<'static> = switch::FULL_CLUSTER
        .with_revision(2)
        .with_features(switch::Feature::MOMENTARY_SWITCH.bits() | switch::Feature::MOMENTARY_SWITCH_RELEASE.bits())
        .with_attrs(with!(required))
        .with_cmds(with!());
}

/// A struct of `u64` fields by context tag, as an event's data.
fn event_data(fields: &[(u8, u64)]) -> impl FnOnce(rs_matter::im::events::EventTLVWrite<'_>) -> Result<(), Error> + '_ {
    move |mut w| {
        w.start_struct(&rs_matter::im::events::EVENT_DATA_TAG)?;
        for (tag, v) in fields {
            w.u64(&TLVTag::Context(*tag), *v)?;
        }
        w.end_container()
    }
}

impl switch::ClusterAsyncHandler for Button {
    const CLUSTER: Cluster<'static> = Self::CLUSTER;

    fn dataver(&self) -> u32 {
        self.dataver.get()
    }

    fn dataver_changed(&self) {
        self.dataver.changed();
    }

    async fn run(&self, ctx: impl HandlerContext) -> Result<(), Error> {
        while let Ok(c) = self.control.recv().await {
            let emitted = match c {
                Control::Ring => ctx
                    .emit_event(SWITCH_ENDPOINT, Self::CLUSTER.id, 1, EventPriority::Info, event_data(&[(0, 1)]))
                    .and_then(|_| ctx.emit_event(SWITCH_ENDPOINT, Self::CLUSTER.id, 3, EventPriority::Info, event_data(&[(0, 1)])))
                    .map(|_| true),
                Control::Motion(on) => {
                    let (event, reason) = if on { (0, 0) } else { (1, 0) };
                    ctx.emit_event(
                        CAMERA_ENDPOINT,
                        Zones::CLUSTER.id,
                        event,
                        EventPriority::Info,
                        event_data(&[(0, u64::from(ZONE)), (1, reason)]),
                    )
                    .map(|_| true)
                }
                Control::OpenWindow => ctx
                    .matter()
                    .open_basic_comm_window(MAX_COMM_WINDOW_TIMEOUT_SECS, ctx.crypto(), &())
                    .map(|_| false),
            };
            match emitted {
                Ok(true) => self.state.lock().expect("poisoned").events += 1,
                Ok(false) => {}
                Err(e) => warn!("the fake camera's control: {e}"),
            }
        }
        core::future::pending().await
    }

    async fn number_of_positions(&self, _ctx: impl ReadContext) -> Result<u8, Error> {
        Ok(2)
    }

    async fn current_position(&self, _ctx: impl ReadContext) -> Result<u8, Error> {
        Ok(0)
    }
}

/// What the WebRTC hooks share with the sessions' tasks.
struct Shared {
    sessions: Mutex<HashMap<u16, SessionCtrl>>,
    outbound: (async_channel::Sender<OutboundWork>, async_channel::Receiver<OutboundWork>),
    state: Arc<Mutex<State>>,
    runtime: tokio::runtime::Handle,
    media_ip: IpAddr,
    aus: Arc<Vec<Bytes>>,
}

struct SessionCtrl {
    candidates: mpsc::UnboundedSender<Candidate>,
    stop: oneshot::Sender<()>,
    answer: Option<String>,
    local: Vec<String>,
}

#[derive(Clone)]
struct Hooks(Arc<Shared>);

impl WebRtcHooks for Hooks {
    async fn on_solicit_offer(&self, _session_id: u16, _params: &OfferParams) -> Result<SolicitOutcome, WebRtcError> {
        Err(WebRtcError::Failure)
    }

    async fn on_offer(&self, session_id: u16, sdp: &str, _params: &OfferParams) -> Result<AnswerOutcome, WebRtcError> {
        let offer = SdpOffer::from_sdp_string(sdp).map_err(|_| WebRtcError::DynamicConstraint)?;
        let socket = camstead_udp::bind_std(SocketAddr::new(self.0.media_ip, 0)).map_err(|_| WebRtcError::Failure)?;
        socket.set_nonblocking(true).map_err(|_| WebRtcError::Failure)?;
        let local = socket.local_addr().map_err(|_| WebRtcError::Failure)?;
        let mut rtc = RtcConfig::new()
            .clear_codecs()
            .enable_h264(true)
            .enable_opus(true, false)
            .build(std::time::Instant::now());
        let cand = Candidate::host(local, "udp").map_err(|_| WebRtcError::Failure)?;
        let cand_sdp = cand.to_sdp_string();
        rtc.add_local_candidate(cand);
        let answer = rtc.sdp_api().accept_offer(offer).map_err(|_| WebRtcError::DynamicConstraint)?;
        let (cand_tx, cand_rx) = mpsc::unbounded_channel();
        let (stop_tx, stop_rx) = oneshot::channel();
        self.0.sessions.lock().expect("poisoned").insert(
            session_id,
            SessionCtrl {
                candidates: cand_tx,
                stop: stop_tx,
                answer: Some(answer.to_sdp_string()),
                local: vec![cand_sdp],
            },
        );
        {
            let mut st = self.0.state.lock().expect("poisoned");
            st.offers += 1;
            st.sessions_now += 1;
        }
        let shared = Arc::clone(&self.0);
        let rt = self.0.runtime.clone();
        rt.spawn(async move {
            let reason = match camstead_udp::from_std(socket) {
                Ok(s) => sender(&shared, rtc, s, local, cand_rx, stop_rx).await,
                Err(_) => Some(WebRTCEndReasonEnum::ICEFailed),
            };
            {
                let mut st = shared.state.lock().expect("poisoned");
                st.sessions_now = st.sessions_now.saturating_sub(1);
                st.sessions_ended += 1;
            }
            if let Some(reason) = reason {
                let _ = shared.outbound.0.send(OutboundWork::End { session_id, reason }).await;
            }
            shared.sessions.lock().expect("poisoned").remove(&session_id);
        });
        let _ = self.0.outbound.0.send(OutboundWork::Answer { session_id }).await;
        let _ = self.0.outbound.0.send(OutboundWork::IceCandidates { session_id }).await;
        debug!(session_id, "the fake camera answered an offer");
        Ok(AnswerOutcome {
            video_stream_id: Some(1),
            audio_stream_id: None,
        })
    }

    async fn on_answer(&self, _session_id: u16, _sdp: &str) -> Result<(), WebRtcError> {
        Err(WebRtcError::InvalidInState)
    }

    async fn on_ice_candidates(&self, session_id: u16, candidates: &TLVArray<'_, ICECandidateStruct<'_>>) -> Result<(), WebRtcError> {
        let sessions = self.0.sessions.lock().expect("poisoned");
        let s = sessions.get(&session_id).ok_or(WebRtcError::InvalidInState)?;
        for c in candidates.iter().flatten() {
            if let Ok(line) = c.candidate()
                && let Ok(c) = Candidate::from_sdp_string(line.trim_start_matches("a="))
            {
                let _ = s.candidates.send(c);
            }
        }
        Ok(())
    }

    async fn on_end_session(&self, session_id: u16, _reason: WebRTCEndReasonEnum) -> Result<(), WebRtcError> {
        // Dropping its stop ends the session's task.
        self.0.sessions.lock().expect("poisoned").remove(&session_id);
        Ok(())
    }

    async fn next_outbound(&self) -> OutboundWork {
        match self.0.outbound.1.recv().await {
            Ok(w) => w,
            Err(_) => core::future::pending().await,
        }
    }

    async fn take_ice_candidates(&self, session_id: u16, out: &mut dyn IceCandidateSink) -> Result<(), WebRtcError> {
        let local = {
            let mut sessions = self.0.sessions.lock().expect("poisoned");
            sessions
                .get_mut(&session_id)
                .map(|s| std::mem::take(&mut s.local))
                .unwrap_or_default()
        };
        for c in &local {
            out.push(c)?;
        }
        Ok(())
    }

    async fn take_answer_sdp(&self, session_id: u16, sdp_out: &mut [u8]) -> Result<usize, WebRtcError> {
        let sdp = self
            .0
            .sessions
            .lock()
            .expect("poisoned")
            .get_mut(&session_id)
            .and_then(|s| s.answer.take())
            .ok_or(WebRtcError::InvalidInState)?;
        let out = sdp_out.get_mut(..sdp.len()).ok_or(WebRtcError::ResourceExhausted)?;
        out.copy_from_slice(sdp.as_bytes());
        Ok(sdp.len())
    }
}

/// One session's media: the pattern at its frame rate and a 1 kHz tone as
/// Opus, until the hub ends it (`None`) or the connection goes (the reason
/// to tell the hub).
async fn sender(
    shared: &Shared,
    mut rtc: str0m::Rtc,
    socket: UdpSocket,
    local: SocketAddr,
    mut candidates: mpsc::UnboundedReceiver<Candidate>,
    mut stop: oneshot::Receiver<()>,
) -> Option<WebRTCEndReasonEnum> {
    let mut video: Option<(Mid, Pt)> = None;
    let mut audio: Option<(Mid, Pt)> = None;
    let mut connected = false;
    let fps = u64::from(testing::FPS);
    let mut frame_tick = tokio::time::interval(Duration::from_millis(1000 / fps));
    let mut audio_tick = tokio::time::interval(Duration::from_millis(20));
    let mut frame = 0usize;
    let mut sent = 0u64;
    let mut tone = 0u64;
    let mut opus = opus::Encoder::new(48000, opus::Channels::Mono, opus::Application::Voip).ok();
    let mut buf = vec![0u8; 2048];
    let started = Instant::now();
    loop {
        let wait = loop {
            match rtc.poll_output() {
                Ok(Output::Timeout(t)) => {
                    break t
                        .saturating_duration_since(std::time::Instant::now())
                        .min(Duration::from_millis(200));
                }
                Ok(Output::Transmit(t)) => {
                    let _ = socket.send_to(&t.contents, t.destination).await;
                }
                Ok(Output::Event(e)) => match e {
                    Event::Connected => connected = true,
                    Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                        return Some(WebRTCEndReasonEnum::ICEFailed);
                    }
                    Event::MediaAdded(m) => {
                        let want = if m.kind == MediaKind::Video { Codec::H264 } else { Codec::Opus };
                        let pt = rtc
                            .writer(m.mid)
                            .and_then(|w| w.payload_params().find(|p| p.spec().codec == want).map(|p| p.pt()));
                        if let Some(pt) = pt {
                            if m.kind == MediaKind::Video {
                                video = Some((m.mid, pt));
                            } else {
                                audio = Some((m.mid, pt));
                            }
                        }
                    }
                    Event::KeyframeRequest(_) => {
                        while !camstead_cloudkeys::feed::is_keyframe(
                            camstead_cloudkeys::VideoCodec::H264,
                            &shared.aus[frame % shared.aus.len()],
                        ) {
                            frame += 1;
                        }
                    }
                    _ => {}
                },
                Err(_) => return Some(WebRTCEndReasonEnum::UnknownReason),
            }
        };
        tokio::select! {
            _ = &mut stop => return None,
            c = candidates.recv() => match c {
                Some(c) => rtc.add_remote_candidate(c),
                None => return None,
            },
            r = socket.recv_from(&mut buf) => {
                let Ok((n, source)) = r else { return Some(WebRTCEndReasonEnum::ICEFailed) };
                let Ok(contents) = buf[..n].try_into() else { continue };
                let _ = rtc.handle_input(Input::Receive(std::time::Instant::now(), Receive { proto: Protocol::Udp, source, destination: local, contents }));
            }
            _ = tokio::time::sleep(wait) => {
                let _ = rtc.handle_input(Input::Timeout(std::time::Instant::now()));
                if !connected && started.elapsed() > Duration::from_secs(30) {
                    return Some(WebRTCEndReasonEnum::ICEFailed);
                }
            }
            _ = frame_tick.tick() => {
                if let (true, Some((mid, pt))) = (connected, video)
                    && let Some(w) = rtc.writer(mid)
                {
                    let au = shared.aus[frame % shared.aus.len()].clone();
                    let ts = frame as u64 * 90_000 / fps;
                    if w.write(pt, std::time::Instant::now(), MediaTime::from_90khz(ts), au.to_vec()).is_ok() {
                        sent += 1;
                        if sent.is_multiple_of(10) {
                            shared.state.lock().expect("poisoned").frames_sent += 10;
                        }
                    }
                    frame += 1;
                }
            }
            _ = audio_tick.tick() => {
                if let (true, Some((mid, pt)), Some(enc)) = (connected, audio, opus.as_mut())
                    && let Some(w) = rtc.writer(mid)
                {
                    let pcm = testing::tone(48000, 20, tone);
                    let mut out = [0u8; 400];
                    if let Ok(n) = enc.encode(&pcm, &mut out) {
                        let at = MediaTime::from_micros(tone * 1_000_000 / 48_000);
                        if w.write(pt, std::time::Instant::now(), at, out[..n].to_vec()).is_ok() {
                            shared.state.lock().expect("poisoned").sound_sent += 1;
                        }
                    }
                    tone += 960;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_fake_shows_its_codes() {
        let cam = FakeCamera::start(Options::default()).unwrap();
        assert_eq!(cam.manual_code(), "34970112332");
        assert!(cam.qr_text().starts_with("MT:"));
        tokio::time::sleep(Duration::from_millis(400)).await;
        let st = cam.state();
        assert_eq!(st.fabrics, vec!["Other app".to_string()]);
        assert!(st.window_open);
    }
}
