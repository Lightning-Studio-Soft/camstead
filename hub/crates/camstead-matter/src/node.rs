//! The hub's Matter node: rs-matter on a thread of its own, as a
//! controller (commissioner, CASE initiator, interaction-model client) and
//! as a server with one endpoint, a Camera Controller (device type 0x0147)
//! hosting the WebRTC Transport Requestor cluster (0x0554), where cameras
//! send their SDP answers, ICE candidates and session ends.
//!
//! rs-matter is `no_std`-first: its futures aren't `Send`, borrow one
//! `Matter` for their whole life and run on any executor. So the node runs
//! them on one thread (`futures_lite`'s `block_on`, async-io's sockets,
//! embassy's timers), and the hub's tokio side hands it jobs: closures that
//! get the node's [`Ctx`] and return a local future ([`Node::call`]). Jobs
//! run side by side on the thread's local executor, so a camera being
//! commissioned doesn't hold up another's live view.
//!
//! Addresses: the hub tells the node where each camera is
//! ([`Ctx::set_peer`]); the node answers rs-matter's own operational mDNS
//! resolve with them, so a new CASE session goes where the hub said, never
//! to an address mDNS on the LAN made up. Cameras are reached over TCP
//! (Matter's large-payload transport, which SDP needs) when they take it,
//! else UDP.
//!
//! The node holds nothing on disk: the fabrics it runs are installed from
//! the cameras' kept logins ([`crate::fabric::Login`]) when they're added or
//! restored. It starts on the first Matter camera and ends when the last
//! handle goes.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;

use std::net::{IpAddr, Ipv6Addr, SocketAddr, SocketAddrV6};
use std::num::NonZeroU8;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_io::Async;
use embassy_futures::select::{select, select4};
use futures::future::LocalBoxFuture;
use rs_matter::acl::{AclEntry, AuthMode, Target};
use rs_matter::crypto::backend::rustcrypto::RustCrypto;
use rs_matter::dm::clusters::app::webrtc_req;
use rs_matter::dm::clusters::decl::globals::{WebRTCSessionStructArrayBuilder, WebRTCSessionStructBuilder};
use rs_matter::dm::clusters::desc::{self, ClusterHandler as _};
use rs_matter::dm::devices::test::{DAC_PRIVKEY, TEST_DEV_ATT, TEST_DEV_COMM};
use rs_matter::dm::endpoints;
use rs_matter::dm::networks::eth::EthNetwork;
use rs_matter::dm::{
    ArrayAttributeRead, Async as DmAsync, Cluster, DataModel, Dataver, DeviceType, Endpoint, InvokeContext, Node as DmNode, Privilege,
    ReadContext,
};
use rs_matter::error::{Error, ErrorCode};
use rs_matter::im::{EthInteractionModelState, InteractionModel};
use rs_matter::persist::DummyKvBlobStore;
use rs_matter::respond::DefaultResponder;
use rs_matter::tlv::TLVBuilderParent;
use rs_matter::transport::TransportPreference;
use rs_matter::transport::exchange::{Exchange, MatterBuffers};
use rs_matter::transport::network::mdns::{DottedName, MdnsRemoteService};
use rs_matter::transport::network::tcp::TcpNetwork;
use rs_matter::transport::network::{Address, ChainedNetwork, MatterRemoteService, NetworkReceive, NetworkSend, NoNetwork};
use rs_matter::utils::init::InitMaybeUninit;
use rs_matter::utils::select::Coalesce;
use rs_matter::{Matter, clusters, devices, root_endpoint, with};
use tokio::sync::{mpsc, oneshot};
use tracing::{debug, info, warn};

use crate::fabric::Fabric;

/// The crypto the node runs with. Its "singleton" key is the device
/// attestation key a commissionable device answers with; the hub is never
/// commissioned, so the test key stands in, unused.
pub type NodeCrypto = RustCrypto<'static, rand::rngs::ThreadRng>;

/// Matter 1.5's Camera Controller device type.
const DEV_TYPE_CAMERA_CONTROLLER: DeviceType = DeviceType { dtype: 0x0147, drev: 1 };

/// The hub's endpoint for cameras' WebRTC signals.
pub const REQUESTOR_ENDPOINT: u16 = 1;

/// The WebRTC Transport Requestor cluster.
pub const REQUESTOR_CLUSTER: u32 = 0x0554;

/// How long a camera's signal for a session the hub hasn't heard of yet is
/// kept (an answer can arrive before `ProvideOfferResponse` is read).
const EARLY_KEPT: Duration = Duration::from_secs(30);

/// What the node's identity says in its Basic Information.
const HUB_INFO: rs_matter::dm::clusters::basic_info::BasicInfoConfig<'static> = rs_matter::dm::clusters::basic_info::BasicInfoConfig {
    vid: crate::fabric::ADMIN_VENDOR_ID,
    pid: 0x8000,
    hw_ver: 1,
    hw_ver_str: "1",
    sw_ver: 1,
    sw_ver_str: env!("CARGO_PKG_VERSION"),
    product_name: "Camstead hub",
    vendor_name: "Lightning Studio LLC",
    device_name: "Camstead hub",
    tcp_supported: true,
    ..rs_matter::dm::clusters::basic_info::BasicInfoConfig::new()
};

/// A failed node operation. Never carries a passcode or key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NodeError {
    /// The camera didn't answer (or not in time).
    #[error("the camera didn't answer: {0}")]
    Unreachable(String),
    /// The camera answered and refused.
    #[error("the camera refused: {0}")]
    Refused(String),
    #[error("{0}")]
    Failed(String),
    /// The node's thread is gone.
    #[error("the hub's Matter node stopped")]
    Stopped,
}

impl NodeError {
    /// An rs-matter error, by what it means here.
    pub fn of(what: &str, e: &Error) -> Self {
        if e.is_peer_unresponsive()
            || matches!(
                e.code(),
                ErrorCode::RxTimeout | ErrorCode::NotFound | ErrorCode::NoNetworkInterface | ErrorCode::StdIoError
            )
        {
            Self::Unreachable(format!("{what}: {e}"))
        } else {
            Self::Failed(format!("{what}: {e}"))
        }
    }
}

/// Where a camera is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Peer {
    pub addr: SocketAddr,
    /// Whether it takes TCP (Matter's large-payload transport).
    pub tcp: bool,
}

/// What a camera sent to the hub's WebRTC Transport Requestor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    Answer(String),
    Candidates(Vec<String>),
    /// The camera ended the session (`WebRTCEndReasonEnum`).
    End(u8),
}

/// Which session a signal is for: the fabric's index on the hub's node, the
/// camera's node ID and the camera's session ID.
pub type SessionKey = (u8, u64, u16);

enum Slot {
    Listening(mpsc::UnboundedSender<Signal>),
    Early(Vec<Signal>, Instant),
}

/// Signals from cameras, to the hub's live sessions.
#[derive(Default)]
pub struct Inbound {
    slots: Mutex<HashMap<SessionKey, Slot>>,
}

impl Inbound {
    /// Signals for `key` from now on (and those that came before).
    pub fn listen(&self, key: SessionKey) -> mpsc::UnboundedReceiver<Signal> {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut slots = self.slots.lock().expect("poisoned");
        if let Some(Slot::Early(early, _)) = slots.remove(&key) {
            for s in early {
                let _ = tx.send(s);
            }
        }
        slots.insert(key, Slot::Listening(tx));
        rx
    }

    /// No more signals for `key`.
    pub fn forget(&self, key: SessionKey) {
        self.slots.lock().expect("poisoned").remove(&key);
    }

    fn deliver(&self, key: SessionKey, signal: Signal) {
        let mut slots = self.slots.lock().expect("poisoned");
        slots.retain(|_, s| !matches!(s, Slot::Early(_, at) if at.elapsed() > EARLY_KEPT));
        match slots.get_mut(&key) {
            Some(Slot::Listening(tx)) => {
                if tx.send(signal).is_err() {
                    slots.remove(&key);
                }
            }
            Some(Slot::Early(early, _)) => early.push(signal),
            None => {
                slots.insert(key, Slot::Early(vec![signal], Instant::now()));
            }
        }
    }
}

/// What a job gets on the node's thread.
pub struct Ctx<'a> {
    pub matter: &'a Matter<'a>,
    pub crypto: &'a NodeCrypto,
    peers: RefCell<HashMap<u64, Peer>>,
    fabrics: RefCell<HashMap<u64, NonZeroU8>>,
}

impl<'a> Ctx<'a> {
    /// Where camera `node` is.
    pub fn set_peer(&self, node: u64, peer: Peer) {
        self.peers.borrow_mut().insert(node, peer);
    }

    pub fn peer(&self, node: u64) -> Option<Peer> {
        self.peers.borrow().get(&node).copied()
    }

    /// The node's index for `fabric`, installed on first use.
    pub fn install(&self, fabric: &Fabric) -> Result<NonZeroU8, NodeError> {
        if let Some(i) = self.fabrics.borrow().get(&fabric.fabric_id) {
            return Ok(*i);
        }
        let hub = fabric.hub_secret();
        let mut ipk = rs_matter::crypto::CanonAeadKey::new();
        if fabric.ipk.len() != ipk.access().len() {
            return Err(NodeError::Failed("the hub's fabric has no IPK".into()));
        }
        ipk.access_mut().copy_from_slice(&fabric.ipk);
        // Cameras on the fabric may send WebRTC signals to the hub's
        // Camera Controller endpoint; nothing else of the hub's.
        let mut entry = AclEntry::new(None, Privilege::OPERATE, AuthMode::Case);
        entry
            .add_target(Target::new(Some(REQUESTOR_ENDPOINT), Some(REQUESTOR_CLUSTER), None))
            .map_err(|e| NodeError::of("the fabric's access list", &e))?;
        let index = self
            .matter
            .with_state(|state| {
                state
                    .fabrics
                    .add_with_acl(
                        self.crypto,
                        hub.reference(),
                        &fabric.root_cert,
                        &fabric.hub_cert,
                        &[],
                        Some(ipk.reference()),
                        fabric.vendor_id,
                        [Ok(entry)],
                    )
                    .map(|f| f.fab_idx())
            })
            .map_err(|e| NodeError::of("installing the hub's fabric", &e))?;
        info!(fabric = %format_args!("{:016X}", fabric.fabric_id), index = index.get(), "Matter fabric installed on the hub's node");
        self.fabrics.borrow_mut().insert(fabric.fabric_id, index);
        Ok(index)
    }

    /// An exchange with camera `node` over an operational (CASE) session:
    /// the one open, or a new one to where the hub said it is, over TCP
    /// when it takes TCP.
    pub async fn exchange(&self, fabric: NonZeroU8, node: u64) -> Result<Exchange<'a>, NodeError> {
        let peer = self
            .peer(node)
            .ok_or_else(|| NodeError::Unreachable("the camera's address isn't known".into()))?;
        let transport = if peer.tcp {
            TransportPreference::LargePayload
        } else {
            TransportPreference::Mrp
        };
        match Exchange::initiate_with_transport(self.matter, self.crypto, fabric, node, transport).await {
            Ok(e) => Ok(e),
            Err(e) if peer.tcp && !matches!(e.code(), ErrorCode::NoSpace) => {
                debug!(node = %format_args!("{node:016X}"), "CASE over TCP failed ({e}); UDP");
                self.set_peer(node, Peer { tcp: false, ..peer });
                Exchange::initiate_with_transport(self.matter, self.crypto, fabric, node, TransportPreference::Mrp)
                    .await
                    .map_err(|e| NodeError::of("a session with the camera", &e))
            }
            Err(e) => Err(NodeError::of("a session with the camera", &e)),
        }
    }
}

/// A job for the node's thread.
type Job = Box<dyn for<'a> FnOnce(&'a Ctx<'a>) -> LocalBoxFuture<'a, ()> + Send>;

/// The hub's handle on its Matter node. Cheap to clone; the node ends when
/// the last clone goes.
#[derive(Clone)]
pub struct Node {
    jobs: async_channel::Sender<Job>,
    inbound: Arc<Inbound>,
}

impl Node {
    /// Starts the node's thread.
    pub fn start() -> Result<Self, NodeError> {
        let (jobs, rx) = async_channel::unbounded::<Job>();
        let inbound = Arc::new(Inbound::default());
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let theirs = Arc::clone(&inbound);
        std::thread::Builder::new()
            .name("matter".into())
            .stack_size(32 * 1024 * 1024)
            .spawn(move || run_thread(rx, theirs, ready_tx))
            .map_err(|e| NodeError::Failed(format!("the Matter node's thread: {e}")))?;
        match ready_rx.recv() {
            Ok(Ok(local)) => {
                info!(%local, "the hub's Matter node runs");
                Ok(Self { jobs, inbound })
            }
            Ok(Err(e)) => Err(NodeError::Failed(e)),
            Err(_) => Err(NodeError::Stopped),
        }
    }

    pub fn inbound(&self) -> &Arc<Inbound> {
        &self.inbound
    }

    /// Runs `f` on the node's thread and returns what its future gives.
    pub async fn call<T, F>(&self, f: F) -> Result<T, NodeError>
    where
        T: Send + 'static,
        F: for<'a> FnOnce(&'a Ctx<'a>) -> LocalBoxFuture<'a, T> + Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        let job: Job = Box::new(move |ctx| {
            let fut = f(ctx);
            Box::pin(async move {
                let _ = tx.send(fut.await);
            })
        });
        self.jobs.send(job).await.map_err(|_| NodeError::Stopped)?;
        rx.await.map_err(|_| NodeError::Stopped)
    }
}

/// The node's thread: builds the stack, then runs it with the jobs until
/// every handle is gone.
fn run_thread(rx: async_channel::Receiver<Job>, inbound: Arc<Inbound>, ready: std::sync::mpsc::Sender<Result<SocketAddr, String>>) {
    let crypto: NodeCrypto = RustCrypto::new(rand::rng(), DAC_PRIVKEY);
    let mut matter_slot = Box::<Matter<'_>>::new_uninit();
    let matter: &Matter<'_> = matter_slot.init_with(Matter::init(&HUB_INFO, TEST_DEV_COMM, &TEST_DEV_ATT, 0));
    let mut buffers_slot = Box::<MatterBuffers>::new_uninit();
    let buffers: &MatterBuffers = buffers_slot.init_with(MatterBuffers::init());
    let state: Box<EthInteractionModelState> = Box::new(EthInteractionModelState::new(EthNetwork::new_default()));
    let kv = matter.kv(DummyKvBlobStore);

    let sockets = (|| -> std::io::Result<_> {
        let udp = dual_stack_udp()?;
        let local = udp.get_ref().local_addr()?;
        let tcp = dual_stack_tcp()?;
        Ok((udp, tcp, local))
    })();
    let (udp, tcp, local) = match sockets {
        Ok(s) => s,
        Err(e) => {
            let _ = ready.send(Err(format!("the Matter node's sockets: {e}")));
            return;
        }
    };
    let tcp = TcpNetwork::<16>::new(tcp);

    let requestor = Requestor {
        dataver: Dataver::new_rand(&mut rand::rng()),
        inbound,
    };
    let mut rand = match rs_matter::crypto::Crypto::rand(&crypto) {
        Ok(r) => r,
        Err(e) => {
            let _ = ready.send(Err(format!("the Matter node's randomness: {e}")));
            return;
        }
    };
    let dm = data_model(&mut rand, &requestor);
    let im = InteractionModel::new(matter, &crypto, buffers, dm, &kv, &*state);
    if let Err(e) = futures_lite::future::block_on(im.startup()) {
        let _ = ready.send(Err(format!("the Matter node's data model: {e}")));
        return;
    }
    let responder = DefaultResponder::new(&im);
    let ctx = Ctx {
        matter,
        crypto: &crypto,
        peers: RefCell::new(HashMap::new()),
        fabrics: RefCell::new(HashMap::new()),
    };
    let _ = ready.send(Ok(local));

    let ex = async_executor::LocalExecutor::new();
    let jobs = async {
        while let Ok(job) = rx.recv().await {
            ex.spawn(job(&ctx)).detach();
        }
    };
    let mut send = ChainedNetwork::new(|a: &Address| a.is_tcp(), PlainTcp(&tcp), &udp);
    let mut recv = ChainedNetwork::new(|a: &Address| a.is_tcp(), PlainTcp(&tcp), &udp);
    let transport = pin!(matter.run(&crypto, &mut send, &mut recv, NoNetwork));
    let respond = pin!(responder.run::<4, 4>());
    let im_job = pin!(im.run());
    let resolve = pin!(resolver(&ctx));
    let core = select4(transport, respond, im_job, resolve).coalesce();
    let result = futures_lite::future::block_on(select(pin!(core), pin!(ex.run(jobs))));
    match result {
        embassy_futures::select::Either::First(Err(e)) => warn!("the hub's Matter node stopped: {e}"),
        _ => debug!("the hub's Matter node ended"),
    }
}

/// A UDP socket on every IPv6 and IPv4 address (IPv4 peers as mapped
/// addresses), or IPv4 alone where the system has no dual stack.
fn dual_stack_udp() -> std::io::Result<Async<std::net::UdpSocket>> {
    use socket2::{Domain, Protocol, Socket, Type};
    let v6 = (|| {
        let s = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP))?;
        s.set_only_v6(false)?;
        s.bind(&SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0).into())?;
        Ok::<_, std::io::Error>(std::net::UdpSocket::from(s))
    })();
    let socket = match v6 {
        Ok(s) => s,
        Err(_) => camstead_udp::bind_std(SocketAddr::from(([0, 0, 0, 0], 0)))?,
    };
    camstead_udp::ignore_resets(&socket)?;
    Async::new_nonblocking(socket)
}

/// A TCP listener on every IPv6 and IPv4 address, or IPv4 alone where the
/// system has no dual stack. (Windows makes IPv6 sockets IPv6-only unless
/// told otherwise.)
fn dual_stack_tcp() -> std::io::Result<Async<std::net::TcpListener>> {
    use socket2::{Domain, Protocol, Socket, Type};
    let v6 = (|| {
        let s = Socket::new(Domain::IPV6, Type::STREAM, Some(Protocol::TCP))?;
        s.set_only_v6(false)?;
        s.bind(&SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0).into())?;
        s.listen(128)?;
        Ok::<_, std::io::Error>(std::net::TcpListener::from(s))
    })();
    match v6 {
        Ok(s) => Async::new(s),
        Err(_) => Async::<std::net::TcpListener>::bind(SocketAddr::from(([0, 0, 0, 0], 0))),
    }
}

/// rs-matter's TCP, with IPv4 peers connected to as plain IPv4. The node's
/// addresses are IPv6 (IPv4 as mapped ones, which the dual-stack UDP socket
/// takes), but rs-matter connects with a socket of the address's family,
/// and on Windows an IPv6 socket is IPv6-only: a connect to a mapped
/// address fails there, and commissioning waited 90 s for UDP. Out: mapped
/// becomes plain; in: plain becomes mapped again, as the node knows it.
#[derive(Clone, Copy)]
struct PlainTcp<'a, const N: usize>(&'a TcpNetwork<N>);

impl<const N: usize> NetworkSend for PlainTcp<'_, N> {
    async fn send_to(&mut self, data: &[u8], addr: Address) -> Result<(), Error> {
        let addr = match addr {
            Address::Tcp(a) => Address::Tcp(plain(a)),
            other => other,
        };
        let mut net = self.0;
        net.send_to(data, addr).await
    }
}

impl<const N: usize> NetworkReceive for PlainTcp<'_, N> {
    async fn wait_available(&mut self) -> Result<(), Error> {
        let mut net = self.0;
        net.wait_available().await
    }

    async fn recv_from(&mut self, buffer: &mut [u8]) -> Result<(usize, Address), Error> {
        let mut net = self.0;
        let (n, addr) = net.recv_from(buffer).await?;
        let addr = match addr {
            Address::Tcp(a) => Address::Tcp(node_addr(a)),
            other => other,
        };
        Ok((n, addr))
    }
}

/// An IPv4-mapped address as plain IPv4; others as they are.
fn plain(addr: SocketAddr) -> SocketAddr {
    match addr {
        SocketAddr::V6(v6) => v6
            .ip()
            .to_ipv4_mapped()
            .map_or(addr, |v4| SocketAddr::new(IpAddr::V4(v4), v6.port())),
        v4 => v4,
    }
}

/// `addr` as the node's sockets take it: IPv4 as IPv4-mapped IPv6.
pub fn node_addr(addr: SocketAddr) -> SocketAddr {
    match addr {
        SocketAddr::V4(v4) => SocketAddr::V6(SocketAddrV6::new(v4.ip().to_ipv6_mapped(), v4.port(), 0, 0)),
        v6 => v6,
    }
}

/// Answers rs-matter's operational resolves from the addresses the hub
/// gave: no multicast DNS on the LAN.
async fn resolver(ctx: &Ctx<'_>) -> Result<(), Error> {
    loop {
        let service = ctx.matter.transport().wait_mdns_resolve_request().await;
        let MatterRemoteService::Operational { node_id, .. } = &service else {
            continue;
        };
        let Some(peer) = ctx.peer(*node_id) else {
            debug!(node = %format_args!("{node_id:016X}"), "no address for this node");
            continue;
        };
        let mut name = heapless::String::<128>::new();
        service.instance_name(&mut name);
        let addr = node_addr(peer.addr);
        ctx.matter.transport().try_deposit_mdns_resolve(
            &MdnsRemoteService {
                instance_name: DottedName(name.as_str()),
                port: Some(addr.port()),
                addrs: std::iter::once(addr.ip()),
                txt: peer.tcp.then_some(("T", "6")).into_iter(),
                scope_id: 0,
            },
            &[],
        );
    }
}

const HUB_ENDPOINTS: DmNode<'static> = DmNode {
    endpoints: &[
        root_endpoint!(eth),
        Endpoint::new(
            REQUESTOR_ENDPOINT,
            devices!(DEV_TYPE_CAMERA_CONTROLLER),
            clusters!(desc::DescHandler::CLUSTER, Requestor::CLUSTER),
        ),
    ],
};

fn data_model<'a>(rand: &mut (impl rand::Rng + Copy), requestor: &'a Requestor) -> impl DataModel + 'a {
    let mut r = *rand;
    (
        HUB_ENDPOINTS,
        endpoints::EthSysHandlerBuilder::new()
            .build(*rand)
            .chain(
                |e, c| e == REQUESTOR_ENDPOINT && c == desc::DescHandler::CLUSTER.id,
                DmAsync(desc::DescHandler::new(Dataver::new_rand(&mut r)).adapt()),
            )
            .chain(
                |e, c| e == REQUESTOR_ENDPOINT && c == REQUESTOR_CLUSTER,
                webrtc_req::HandlerAsyncAdaptor(requestor),
            ),
    )
}

/// The hub's WebRTC Transport Requestor: hands each camera's signals to the
/// session they're for.
struct Requestor {
    dataver: Dataver,
    inbound: Arc<Inbound>,
}

impl Requestor {
    const CLUSTER: Cluster<'static> = webrtc_req::FULL_CLUSTER
        .with_revision(1)
        .with_attrs(with!(required))
        .with_cmds(with!(
            webrtc_req::CommandId::Offer
                | webrtc_req::CommandId::Answer
                | webrtc_req::CommandId::ICECandidates
                | webrtc_req::CommandId::End
        ));

    fn key(ctx: &impl InvokeContext, session: u16) -> Result<SessionKey, Error> {
        let peer = ctx.accessor()?.peer_node_id().ok_or(ErrorCode::UnsupportedAccess)?;
        Ok((ctx.cmd().fab_idx, peer, session))
    }
}

impl webrtc_req::ClusterAsyncHandler for Requestor {
    const CLUSTER: Cluster<'static> = Self::CLUSTER;

    fn dataver(&self) -> u32 {
        self.dataver.get()
    }

    fn dataver_changed(&self) {
        self.dataver.changed();
    }

    async fn current_sessions<P: TLVBuilderParent>(
        &self,
        _ctx: impl ReadContext,
        builder: ArrayAttributeRead<WebRTCSessionStructArrayBuilder<P>, WebRTCSessionStructBuilder<P>>,
    ) -> Result<P, Error> {
        match builder {
            ArrayAttributeRead::ReadAll(arr) => arr.end(),
            ArrayAttributeRead::ReadOne(_, _) => Err(ErrorCode::ConstraintError.into()),
            ArrayAttributeRead::ReadNone(b) => b.end(),
        }
    }

    async fn handle_offer(&self, _ctx: impl InvokeContext, _request: webrtc_req::OfferRequest<'_>) -> Result<(), Error> {
        // The hub always makes the offer (ProvideOffer); it never solicits one.
        Err(ErrorCode::InvalidAction.into())
    }

    async fn handle_answer(&self, ctx: impl InvokeContext, request: webrtc_req::AnswerRequest<'_>) -> Result<(), Error> {
        let key = Self::key(&ctx, request.web_rtc_session_id()?)?;
        self.inbound.deliver(key, Signal::Answer(request.sdp()?.to_string()));
        Ok(())
    }

    async fn handle_ice_candidates(&self, ctx: impl InvokeContext, request: webrtc_req::ICECandidatesRequest<'_>) -> Result<(), Error> {
        let key = Self::key(&ctx, request.web_rtc_session_id()?)?;
        let mut candidates = Vec::new();
        for c in request.ice_candidates()?.iter() {
            candidates.push(c?.candidate()?.to_string());
        }
        self.inbound.deliver(key, Signal::Candidates(candidates));
        Ok(())
    }

    async fn handle_end(&self, ctx: impl InvokeContext, request: webrtc_req::EndRequest<'_>) -> Result<(), Error> {
        let key = Self::key(&ctx, request.web_rtc_session_id()?)?;
        self.inbound.deliver(key, Signal::End(request.reason()? as u8));
        Ok(())
    }
}

/// Runs `fut` with a limit, as rs-matter's own operations can wait long.
pub async fn within<T>(limit: Duration, fut: impl Future<Output = Result<T, NodeError>>) -> Result<T, NodeError> {
    let timer = async_io::Timer::after(limit);
    match select(pin!(fut), pin!(timer)).await {
        embassy_futures::select::Either::First(r) => r,
        embassy_futures::select::Either::Second(_) => Err(NodeError::Unreachable("no answer in time".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn early_signals_wait_for_their_session() {
        let inbound = Inbound::default();
        inbound.deliver((1, 7, 3), Signal::Answer("v=0".into()));
        inbound.deliver((1, 8, 3), Signal::End(1));
        let mut rx = inbound.listen((1, 7, 3));
        assert_eq!(rx.try_recv().unwrap(), Signal::Answer("v=0".into()));
        inbound.deliver((1, 7, 3), Signal::Candidates(vec!["candidate:1".into()]));
        assert_eq!(rx.try_recv().unwrap(), Signal::Candidates(vec!["candidate:1".into()]));
        inbound.forget((1, 7, 3));
        inbound.deliver((1, 7, 3), Signal::End(0));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn ipv4_peers_are_mapped() {
        let a = node_addr("10.0.0.2:5540".parse().unwrap());
        assert_eq!(a, "[::ffff:10.0.0.2]:5540".parse().unwrap());
        let b: SocketAddr = "[fd00::1]:5540".parse().unwrap();
        assert_eq!(node_addr(b), b);
        assert_eq!(plain(a), "10.0.0.2:5540".parse().unwrap());
        assert_eq!(plain(b), b);
    }
}
