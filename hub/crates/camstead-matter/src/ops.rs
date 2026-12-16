//! What the hub asks a Matter camera, as jobs on the node's thread
//! ([`crate::node::Node::call`]): commissioning, reading what it is, the
//! WebRTC Transport Provider's commands, snapshots, events and leaving.
//!
//! Each one is an interaction-model transaction over the camera's CASE
//! session (rs-matter's generated cluster clients), with a time limit.

use std::net::SocketAddr;
use std::num::NonZeroU8;
use std::time::Duration;

use rs_matter::cert::MAX_CERT_TLV_AND_ASN1_LEN;
use rs_matter::cert::r#gen::VALID_FOREVER;
use rs_matter::dm::clusters::decl::basic_information::BasicInformationClient;
use rs_matter::dm::clusters::decl::camera_av_stream_management::{CameraAvStreamManagementClient, ImageCodecEnum};
use rs_matter::dm::clusters::decl::descriptor::DescriptorClient;
use rs_matter::dm::clusters::decl::globals::{StreamUsageEnum, WebRTCEndReasonEnum};
use rs_matter::dm::clusters::decl::operational_credentials::{NodeOperationalCertStatusEnum, OperationalCredentialsClient};
use rs_matter::dm::clusters::decl::web_rtc_transport_provider::WebRtcTransportProviderClient;
use rs_matter::im::client::ImClient;
use rs_matter::im::{EventFilter, EventPath, EventResp};
use rs_matter::onboard::noc::NocGenerator;
use rs_matter::onboard::{CommissionOptions, CommissionResult, Commissioner};
use rs_matter::tlv::{FromTLV, Nullable, TLVElement};
use rs_matter::transport::TransportPreference;
use rs_matter::transport::exchange::Exchange;
use rs_matter::transport::network::Address;
use tracing::{debug, info, warn};

use crate::fabric::{FABRIC_LABEL, Fabric};
use crate::node::{Ctx, NodeError, Peer, REQUESTOR_ENDPOINT, node_addr, within};

/// How long one transaction may take.
const STEP: Duration = Duration::from_secs(20);
/// How long commissioning may take, PASE to `CommissioningComplete`.
const COMMISSIONING: Duration = Duration::from_secs(90);

pub const CLUSTER_SWITCH: u32 = 0x003B;
pub const CLUSTER_OCCUPANCY: u32 = 0x0406;
pub const CLUSTER_ZONES: u32 = 0x0550;
pub const CLUSTER_CAMERA_AV: u32 = 0x0551;
pub const CLUSTER_PTZ: u32 = 0x0552;
pub const CLUSTER_WEBRTC_PROVIDER: u32 = 0x0553;

/// Camera AV Stream Management's features.
pub const FEATURE_AUDIO: u32 = 0x1;
pub const FEATURE_SNAPSHOT: u32 = 0x4;
pub const FEATURE_SPEAKER: u32 = 0x10;

/// The node's index for `fabric`, with camera `node` known to be at `addr`
/// (over TCP until it turns out it doesn't take it).
pub fn prepare(ctx: &Ctx<'_>, fabric: &Fabric, node: u64, addr: SocketAddr) -> Result<NonZeroU8, NodeError> {
    let index = ctx.install(fabric)?;
    match ctx.peer(node) {
        Some(p) if p.addr == addr => {}
        _ => ctx.set_peer(node, Peer { addr, tcp: true }),
    }
    Ok(index)
}

/// What commissioning's first half leaves for its second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Joined {
    /// The camera's node ID on the hub's fabric.
    pub node: u64,
    /// The index the camera gave the hub's fabric.
    pub index: u8,
}

/// Commissions the camera at `addr` with `passcode` onto `fabric` as `node`
/// on one node: [`commission_pase`], then [`commission_case`]. Answers the
/// index the camera gave the hub's fabric.
pub async fn commission(ctx: &Ctx<'_>, fabric: &Fabric, addr: SocketAddr, passcode: u32, node: u64) -> Result<u8, NodeError> {
    let joined = commission_pase(ctx, fabric, addr, passcode, node).await?;
    commission_case(ctx, fabric, addr, joined).await
}

/// Commissioning's first half, over PASE with `passcode`: the fail-safe,
/// the CSR, the hub's root and the camera's NOC (AddNOC). rs-matter 0.4.1
/// keeps the PASE session afterwards and reuses it for the next camera at
/// the same address (fixed after 0.4.1), so the driver runs this half on a
/// node of its own that goes with it.
pub async fn commission_pase(ctx: &Ctx<'_>, fabric: &Fabric, addr: SocketAddr, passcode: u32, node: u64) -> Result<Joined, NodeError> {
    let index = ctx.install(fabric)?;
    let root = fabric.root_secret();
    let mut noc_buf = vec![0u8; MAX_CERT_TLV_AND_ASN1_LEN];
    let mut nocs =
        NocGenerator::create(root.reference(), &fabric.root_cert, &[], &mut noc_buf).map_err(|e| NodeError::of("the hub's signer", &e))?;
    let mut buf = vec![0u8; MAX_CERT_TLV_AND_ASN1_LEN];
    // Device attestation isn't checked: the camera's own ecosystem did
    // when the owner set it up, and rs-matter 0.4.1 has no DCL check yet
    // (ADR 0063).
    let opts = CommissionOptions {
        fail_safe_secs: 120,
        allow_test_attestation: true,
    };
    let mut commissioner = Commissioner::new(ctx.matter, ctx.crypto, index, &mut nocs, &mut buf);
    let phase1 = within(COMMISSIONING, async {
        commissioner
            .commission(Address::Udp(node_addr(addr)), passcode, &opts, node, VALID_FOREVER)
            .await
            .map_err(|e| pase_error(&e))
    })
    .await?;
    info!(node = %format_args!("{node:016X}"), index = phase1.fabric_index.get(), "the camera took the hub's fabric");
    Ok(Joined {
        node,
        index: phase1.fabric_index.get(),
    })
}

/// Commissioning's second half, on the hub's own node: CASE with the
/// camera's new operational identity and `CommissioningComplete`, over TCP
/// when the camera takes it (WebRTC's SDP needs it, so the operational
/// session the hub keeps is a TCP one), else UDP; then the fabric's label.
pub async fn commission_case(ctx: &Ctx<'_>, fabric: &Fabric, addr: SocketAddr, joined: Joined) -> Result<u8, NodeError> {
    let index = ctx.install(fabric)?;
    let node = joined.node;
    let phase1 = CommissionResult {
        fabric_index: NonZeroU8::new(joined.index).ok_or_else(|| NodeError::Failed("the camera gave no fabric index".into()))?,
        device_node_id: node,
    };
    let root = fabric.root_secret();
    for tcp in [true, false] {
        ctx.set_peer(node, Peer { addr, tcp });
        // A commissioner holds its signer for good: one per try.
        let mut noc_buf = vec![0u8; MAX_CERT_TLV_AND_ASN1_LEN];
        let mut nocs = NocGenerator::create(root.reference(), &fabric.root_cert, &[], &mut noc_buf)
            .map_err(|e| NodeError::of("the hub's signer", &e))?;
        let mut buf = vec![0u8; MAX_CERT_TLV_AND_ASN1_LEN];
        let commissioner = Commissioner::new(ctx.matter, ctx.crypto, index, &mut nocs, &mut buf);
        let mut commissioner = commissioner.with_transport(if tcp {
            TransportPreference::LargePayload
        } else {
            TransportPreference::Mrp
        });
        let done = within(COMMISSIONING, async {
            commissioner
                .complete_via_case(&phase1)
                .await
                .map_err(|e| NodeError::of("CommissioningComplete", &e))
        })
        .await;
        match done {
            Ok(()) => break,
            Err(e) if tcp => debug!(node = %format_args!("{node:016X}"), "{e} over TCP; over UDP"),
            Err(e) => return Err(e),
        }
    }
    // The camera's other app lists its admins; the hub's says Camstead.
    if let Err(e) = label(ctx, index, node).await {
        warn!(node = %format_args!("{node:016X}"), "the fabric's label wasn't set: {e}");
    }
    Ok(joined.index)
}

/// A refused PASE is the code (or a window that closed); the rest by kind.
fn pase_error(e: &rs_matter::error::Error) -> NodeError {
    let err = NodeError::of("commissioning", e);
    match err {
        NodeError::Unreachable(_) => err,
        _ => NodeError::Refused(format!("the setup code or the camera's window: {e}")),
    }
}

async fn label(ctx: &Ctx<'_>, index: NonZeroU8, node: u64) -> Result<(), NodeError> {
    within(STEP, async {
        let x = ctx.exchange(index, node).await?;
        let handle = x
            .operational_credentials()
            .update_fabric_label(0, |r| r.label(FABRIC_LABEL)?.end())
            .await
            .map_err(|e| NodeError::of("UpdateFabricLabel", &e))?;
        handle.complete().await.map_err(|e| NodeError::of("UpdateFabricLabel", &e))
    })
    .await
}

/// What the camera says it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Described {
    pub vendor: Option<String>,
    pub product: Option<String>,
    pub vendor_id: Option<u16>,
    pub product_id: Option<u16>,
    pub serial: Option<String>,
    pub unique_id: Option<String>,
    pub firmware: Option<String>,
    pub label: Option<String>,
    /// The endpoint with the camera's streams (Camera AV Stream Management
    /// and the WebRTC Transport Provider).
    pub camera: Option<u16>,
    /// Camera AV Stream Management's features there.
    pub features: u32,
    /// Endpoints with a Switch (a doorbell's button).
    pub switches: Vec<u16>,
    /// Endpoints with Occupancy Sensing.
    pub occupancy: Vec<u16>,
    /// Whether the camera endpoint has Zone Management (motion zones).
    pub zones: bool,
    /// Whether the camera endpoint has pan, tilt or zoom.
    pub ptz: bool,
}

async fn read_string(ctx: &Ctx<'_>, index: NonZeroU8, node: u64, which: &'static str) -> Result<Option<String>, NodeError> {
    let x = ctx.exchange(index, node).await?;
    let b = x.basic_information();
    let to = |v: Result<rs_matter::tlv::Utf8Str<'_>, rs_matter::error::Error>| v.ok().map(|s| s.trim().to_string());
    let r = match which {
        "vendor" => b.vendor_name_read_with(0, to).await,
        "product" => b.product_name_read_with(0, to).await,
        "serial" => b.serial_number_read_with(0, to).await,
        "unique" => b.unique_id_read_with(0, to).await,
        "firmware" => b.software_version_string_read_with(0, to).await,
        _ => b.node_label_read_with(0, to).await,
    };
    match r {
        Ok(v) => Ok(v.filter(|s| !s.is_empty())),
        Err(e) if e.is_peer_unresponsive() => Err(NodeError::of(which, &e)),
        Err(_) => Ok(None),
    }
}

async fn read_list(ctx: &Ctx<'_>, index: NonZeroU8, node: u64, endpoint: u16, parts: bool) -> Result<Vec<u32>, NodeError> {
    let x = ctx.exchange(index, node).await?;
    let d = x.descriptor();
    let r = if parts {
        d.parts_list_read_with(endpoint, |v| {
            v.map(|a| a.iter().filter_map(Result::ok).map(u32::from).collect::<Vec<_>>())
        })
        .await
    } else {
        d.server_list_read_with(endpoint, |v| v.map(|a| a.iter().filter_map(Result::ok).collect::<Vec<_>>()))
            .await
    };
    r.map_err(|e| NodeError::of("the camera's descriptor", &e))?
        .map_err(|e| NodeError::of("the camera's descriptor", &e))
}

/// Reads what the camera is: its identity, which endpoint streams, its
/// doorbell button and sensors.
pub async fn describe(ctx: &Ctx<'_>, index: NonZeroU8, node: u64) -> Result<Described, NodeError> {
    within(STEP * 3, async {
        let mut d = Described {
            vendor: read_string(ctx, index, node, "vendor").await?,
            product: read_string(ctx, index, node, "product").await?,
            serial: read_string(ctx, index, node, "serial").await?,
            unique_id: read_string(ctx, index, node, "unique").await?,
            firmware: read_string(ctx, index, node, "firmware").await?,
            label: read_string(ctx, index, node, "label").await?,
            ..Described::default()
        };
        let x = ctx.exchange(index, node).await?;
        d.vendor_id = x.basic_information().vendor_id_read(0).await.ok();
        let x = ctx.exchange(index, node).await?;
        d.product_id = x.basic_information().product_id_read(0).await.ok();
        for endpoint in read_list(ctx, index, node, 0, true).await? {
            let Ok(endpoint) = u16::try_from(endpoint) else { continue };
            let servers = read_list(ctx, index, node, endpoint, false).await?;
            if d.camera.is_none() && servers.contains(&CLUSTER_CAMERA_AV) && servers.contains(&CLUSTER_WEBRTC_PROVIDER) {
                d.camera = Some(endpoint);
                d.zones = servers.contains(&CLUSTER_ZONES);
                d.ptz = servers.contains(&CLUSTER_PTZ);
            }
            if servers.contains(&CLUSTER_SWITCH) {
                d.switches.push(endpoint);
            }
            if servers.contains(&CLUSTER_OCCUPANCY) {
                d.occupancy.push(endpoint);
            }
        }
        if let Some(endpoint) = d.camera {
            let x = ctx.exchange(index, node).await?;
            d.features = x.camera_av_stream_management().feature_map_read(endpoint).await.unwrap_or(0);
        }
        Ok(d)
    })
    .await
}

/// What `ProvideOffer` answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offered {
    pub session: u16,
    pub video: Option<u16>,
    pub audio: Option<u16>,
}

/// `ProvideOffer` for live view: the hub's SDP offer, the camera to pick
/// (or use) its live-view streams. The answer comes to the hub's requestor.
pub async fn provide_offer(
    ctx: &Ctx<'_>,
    index: NonZeroU8,
    node: u64,
    endpoint: u16,
    sdp: &str,
    video: Option<u16>,
    audio: Option<u16>,
) -> Result<Offered, NodeError> {
    within(STEP, async {
        let x = ctx.exchange(index, node).await?;
        let handle = x
            .web_rtc_transport_provider()
            .provide_offer(endpoint, |r| {
                r.web_rtc_session_id(Nullable::none())?
                    .sdp(sdp)?
                    .stream_usage(StreamUsageEnum::LiveView)?
                    .originating_endpoint_id(REQUESTOR_ENDPOINT)?
                    .video_stream_id(Some(nullable(video)))?
                    .audio_stream_id(Some(nullable(audio)))?
                    .ice_servers()?
                    .none()
                    .ice_transport_policy(None)?
                    .metadata_enabled(None)?
                    .s_frame_config()?
                    .none()
                    .video_streams()?
                    .none()
                    .audio_streams()?
                    .none()
                    .end()
            })
            .await
            .map_err(|e| NodeError::of("ProvideOffer", &e))?;
        let offered = {
            let r = handle.response().map_err(|e| NodeError::of("ProvideOffer", &e))?;
            Offered {
                session: r.web_rtc_session_id().map_err(|e| NodeError::of("ProvideOffer", &e))?,
                video: r.video_stream_id().ok().flatten().and_then(|v| v.into_option()),
                audio: r.audio_stream_id().ok().flatten().and_then(|v| v.into_option()),
            }
        };
        handle.complete().await.map_err(|e| NodeError::of("ProvideOffer", &e))?;
        Ok(offered)
    })
    .await
}

fn nullable(v: Option<u16>) -> Nullable<u16> {
    match v {
        Some(v) => Nullable::some(v),
        None => Nullable::none(),
    }
}

/// `ProvideICECandidates`: the hub's candidates found after the offer.
pub async fn provide_candidates(
    ctx: &Ctx<'_>,
    index: NonZeroU8,
    node: u64,
    endpoint: u16,
    session: u16,
    candidates: &[String],
) -> Result<(), NodeError> {
    within(STEP, async {
        let x = ctx.exchange(index, node).await?;
        x.web_rtc_transport_provider()
            .provide_ice_candidates(endpoint, |r| {
                let mut arr = r.web_rtc_session_id(session)?.ice_candidates()?;
                for c in candidates {
                    arr = arr
                        .push()?
                        .candidate(c.as_str())?
                        .sdp_mid(Nullable::none())?
                        .sdpm_line_index(Nullable::none())?
                        .end()?;
                }
                arr.end()?.end()
            })
            .await
            .map_err(|e| NodeError::of("ProvideICECandidates", &e))
    })
    .await
}

/// `EndSession`: nobody watches any more.
pub async fn end_session(ctx: &Ctx<'_>, index: NonZeroU8, node: u64, endpoint: u16, session: u16) -> Result<(), NodeError> {
    within(STEP, async {
        let x = ctx.exchange(index, node).await?;
        x.web_rtc_transport_provider()
            .end_session(endpoint, |r| {
                r.web_rtc_session_id(session)?.reason(WebRTCEndReasonEnum::UserHangup)?.end()
            })
            .await
            .map_err(|e| NodeError::of("EndSession", &e))
    })
    .await
}

/// `CaptureSnapshot` (Camera AV Stream Management's Snapshot feature): a
/// JPEG at about `width`×`height`, from any snapshot stream the camera has.
pub async fn capture_snapshot(
    ctx: &Ctx<'_>,
    index: NonZeroU8,
    node: u64,
    endpoint: u16,
    width: u16,
    height: u16,
) -> Result<Vec<u8>, NodeError> {
    within(STEP, async {
        let x = ctx.exchange(index, node).await?;
        let handle = x
            .camera_av_stream_management()
            .capture_snapshot(endpoint, |r| {
                r.snapshot_stream_id(Nullable::none())?
                    .requested_resolution()?
                    .width(width)?
                    .height(height)?
                    .end()?
                    .end()
            })
            .await
            .map_err(|e| NodeError::of("CaptureSnapshot", &e))?;
        let picture = {
            let r = handle.response().map_err(|e| NodeError::of("CaptureSnapshot", &e))?;
            let codec = r.image_codec().map_err(|e| NodeError::of("CaptureSnapshot", &e))?;
            if codec != ImageCodecEnum::JPEG {
                return Err(NodeError::Failed("the camera's picture isn't a JPEG".into()));
            }
            r.data().map_err(|e| NodeError::of("CaptureSnapshot", &e))?.0.to_vec()
        };
        handle.complete().await.map_err(|e| NodeError::of("CaptureSnapshot", &e))?;
        Ok(picture)
    })
    .await
}

/// One event a camera reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawEvent {
    pub number: u64,
    pub endpoint: u16,
    pub cluster: u32,
    pub event: u32,
    /// The event's fields that matter here: context tag to an unsigned
    /// value.
    pub fields: Vec<(u8, u64)>,
}

/// The events of `paths` numbered `from` or later.
pub async fn read_events(ctx: &Ctx<'_>, index: NonZeroU8, node: u64, paths: &[(u16, u32)], from: u64) -> Result<Vec<RawEvent>, NodeError> {
    let paths: Vec<EventPath> = paths
        .iter()
        .map(|(endpoint, cluster)| EventPath {
            endpoint: Some(*endpoint),
            cluster: Some(*cluster),
            ..EventPath::default()
        })
        .collect();
    let filters = [EventFilter {
        node: None,
        event_min: Some(from),
    }];
    within(STEP, async {
        let x: Exchange<'_> = ctx.exchange(index, node).await?;
        let mut chunk = x
            .read_with(|b| {
                b.event_requests_from(&paths)?
                    .event_filters_from(&filters)?
                    .fabric_filtered(true)?
                    .end()
            })
            .await
            .map_err(|e| NodeError::of("reading events", &e))?;
        let mut out = Vec::new();
        loop {
            {
                let resp = chunk.response().map_err(|e| NodeError::of("reading events", &e))?;
                if let Some(reports) = &resp.event_reports {
                    for r in reports.iter() {
                        let Ok(EventResp::Data(d)) = r else { continue };
                        let (Some(endpoint), Some(cluster), Some(event)) = (d.path.endpoint, d.path.cluster, d.path.event) else {
                            continue;
                        };
                        out.push(RawEvent {
                            number: d.event_number,
                            endpoint,
                            cluster,
                            event,
                            fields: fields(&d.data),
                        });
                    }
                }
            }
            match chunk.complete().await.map_err(|e| NodeError::of("reading events", &e))? {
                Some(next) => chunk = next,
                None => break,
            }
        }
        Ok(out)
    })
    .await
}

/// A struct's unsigned fields by context tag.
fn fields(data: &TLVElement<'_>) -> Vec<(u8, u64)> {
    let mut out = Vec::new();
    let Ok(s) = data.structure() else { return out };
    for tag in 0..=4u8 {
        if let Ok(e) = s.ctx(tag)
            && let Ok(v) = u64::from_tlv(&e)
        {
            out.push((tag, v));
        }
    }
    out
}

/// `RemoveFabric`: the hub leaves the camera (it was removed here).
pub async fn remove_fabric(ctx: &Ctx<'_>, index: NonZeroU8, node: u64, camera_index: u8) -> Result<(), NodeError> {
    within(STEP, async {
        let x = ctx.exchange(index, node).await?;
        let handle = x
            .operational_credentials()
            .remove_fabric(0, |r| r.fabric_index(camera_index)?.end())
            .await
            .map_err(|e| NodeError::of("RemoveFabric", &e))?;
        let status = handle
            .response()
            .and_then(|r| r.status_code())
            .map_err(|e| NodeError::of("RemoveFabric", &e))?;
        // The camera drops the session with the fabric: the trailing ack
        // may find nobody.
        let _ = handle.complete().await;
        if status == NodeOperationalCertStatusEnum::OK {
            Ok(())
        } else {
            Err(NodeError::Refused(format!("RemoveFabric answered {status:?}")))
        }
    })
    .await
}
