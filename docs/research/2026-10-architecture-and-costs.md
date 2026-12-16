# Remote-access architecture and infrastructure costs for camlink

Date: 2026-10-04. All prices were read that day, for us-east-1. AWS numbers
come from the official machine-readable price lists
(`https://pricing.us-east-1.amazonaws.com/offers/v1.0/aws/<Service>/current/us-east-1/index.json`,
published 2026-09-11 to 2026-10-03); other vendors from their official pricing
pages. 1 GB = 10^9 bytes; a month is 30 days. The Cloudflare Realtime price
($0.05/GB, first 1,000 GB/month free, shared by SFU and TURN) was re-checked
on [the pricing page](https://developers.cloudflare.com/realtime/pricing/).

This report was written before the choice of **open source with no
subscription for the core** (2026-10-04). The cost numbers still hold; how the
synthesis applies them to the self-hosted-first model is in
[`2026-10-camlink-research.md`](2026-10-camlink-research.md).

## TL;DR

1. **Primary path:** a Rust agent/hub on the user's network dials out. Control
   over **AWS IoT Core MQTT**; media as **peer-to-peer WebRTC** between hub and
   phone, with **Cloudflare Realtime TURN** as the fallback relay. "LAN mode"
   falls out of WebRTC's path selection for free. **Agent-free tier:** camera
   webhook + FTPS upload (alerts and clips, no live view).
2. **Control channel:** IoT Core and API Gateway WebSocket cost about the same
   (~$31/mo at 1k agents, ~$310 at 10k). IoT Core wins on features: per-device
   X.509 identity, no 2-hour disconnect, shadows, presence events, temporary
   AWS credentials for uploads.
3. **Live video:** relaying all video through a cloud SFU costs 5–15× more
   than P2P. Cloudflare is the cheapest TURN by far. KVS TURN has a **5 Mbps
   hard cap** and also bills AWS data transfer.
4. **Recording:** for ≤30-day retention, S3 Standard (7-day) or S3
   Standard-IA uploaded directly (30-day). B2 or R2 roughly halve storage and
   remove egress fees. **Don't upload small segments:** 2-s segments cost
   ~$6.50 per stream per month in PUTs alone vs $0.22 for 1-minute chunks.
   Cloud 24/7 *main-stream* recording doesn't make sense (~$46/camera/month on
   S3 at 30 days, plus ~2 TB/month of home upload).
5. **Never** use Reolink's P2P/UID relay or port forwarding.

## 1. Reaching cameras behind NAT

| Option | Verdict | Key facts |
|---|---|---|
| **(a) Outbound agent** (Docker on Pi/NAS/PC, our own box, an old Android phone) | **Primary** | The industry-standard pattern. Outbound connections only. Talks HTTP API, RTSP, HTTP-FLV and ONVIF on the LAN and holds camera credentials. **The Pi 5 has no hardware H.264/H.265 encoder** ([RPi forum](https://forums.raspberrypi.com/viewtopic.php?t=364180)), so pass video through; never transcode. |
| (b) Reolink P2P/UID via neolink-style code | **Reject** | Reolink's T&C (2024-01-29) forbid reverse engineering, "incorporating any portion of Reolink Services into other... products", and non-personal use ([terms](https://reolink.com/us/terms-conditions/)). CISA ICSA-21-019-02: hard-coded key and **cleartext relay of video** (CVE-2020-25169/25173) ([CISA](https://www.cisa.gov/news-events/ics-advisories/icsa-21-019-02)). Breaks when firmware changes ([neolink](https://github.com/thirtythreeforty/neolink), [reoling](https://github.com/derSobi/reoling)). |
| (c) Port forwarding / DDNS / UPnP | **Reject** (expert mode at most) | Exposes the web UI, RTSP and port 9000. Impossible behind carrier-grade NAT, which is widespread ([IMC'16](https://arxiv.org/pdf/1605.05606)). |
| (d) Mesh VPN | Optional "bring your own Tailscale" | **Tailscale** ([pricing](https://tailscale.com/pricing)): Personal free ≤6 users; OEM via "Multiple tailnets"/Tailnets API through sales ([blog](https://tailscale.com/blog/easier-building-with-tailscale)); tsnet is BSD-3 but Go; `tailscale-rs` pre-alpha. iOS allows one active VPN ([tunnelless](https://github.com/indiagrams/tunnelless)). **ZeroTier** controller BSL 1.1, agent MPL. **Headscale** BSD-3. **NetBird** clients BSD-3, management/signal/relay AGPL-3.0 ([NetBird](https://netbird.io/knowledge-hub/zerotier-vs-netbird)). WebRTC already traverses NAT for media, so a VPN adds UX and licensing cost for no gain. |
| (e) Cloudflare Tunnel | Admin UI only | 1,000 tunnels per account ([limits](https://developers.cloudflare.com/cloudflare-one/account-limits/)); HTTP-oriented; CDN terms restrict video without Stream/R2/Images ([terms](https://www.cloudflare.com/service-specific-terms-application-services/)). A user's *own* tunnel is a fine power-user option. |
| (f) Phone-only LAN mode | **Built in** | On the same network WebRTC picks the local route. With the internet down, the hub accepts local connections (mDNS, cert pinned at pairing). Route through the hub so camera passwords never sit on phones. iOS shows a Local Network prompt. |

**How competitors do it:**

- **Angelcam:** Arrow client in **Rust (Apache-2.0)** on cameras, AngelBox or
  a Pi; outbound TLS to `arr-rs.angelcam.com:8900`; scans the LAN for
  RTSP/HTTP; the cloud pulls streams through the tunnel
  ([repo](https://github.com/angelcam/arrow-client)). A good reference design.
- **Eagle Eye:** on-site bridge, outbound-only, records locally, encrypts and
  syncs
  ([EEN](https://www.een.com/wp-content/uploads/2024/09/EE-AN062-Essential-Firewall-Configuration-Guide-for-Securing-Eagle-Eye-Cloud-VMS.pdf)).
- **Camcloud:** native integrations, port forwarding or an on-site "Secure
  Tunnel Manager" ([docs](https://support.camcloud.com/help/secure-tunnel-manager)).
- **Scrypted:** Cloud plugin auto-creates a Cloudflare tunnel at
  home.scrypted.app; users log in twice
  ([docs](https://docs.scrypted.app/maintenance/access.html)).
- **Agent DVR:** WebRTC with STUN/TURN/relay from ispyconnect under a
  subscription, plus a built-in TURN server
  ([docs](https://www.ispyconnect.com/docs/agent/remoteaccess)).
- **Kerberos.io:** records locally, MQTT to its Hub, WebRTC with STUN/TURN for
  HD live, S3-compatible upload ([repo](https://github.com/kerberos-io/agent)).

## 2. Cloud-to-hub control channel

**Assumptions per hub per month:** always connected (43,200
connection-minutes); ~20,000 messages (8,640 heartbeats at one per 5 min,
3,600 events, 3,000 commands/acks, 4,500 WebRTC setup messages); 12,000
through an IoT rule to Lambda; 1,000 shadow ops.

**Prices:** IoT Core $0.08/M connection-minutes, $1.00/M messages (per 5 KB;
keepalive pings free), $0.15/M rules + $0.15/M actions, $1.25/M shadow ops
([pricing](https://aws.amazon.com/iot-core/pricing/)). API Gateway WebSocket
$0.25/M connection-minutes, $1.00/M messages (per 32 KB), **2-hour maximum
connection and 10-minute idle timeout**
([quotas](https://docs.aws.amazon.com/apigateway/latest/developerguide/apigateway-execution-service-websocket-limits-table.html)).

| | Formula per hub | 1,000 hubs | 10,000 hubs |
|---|---|---|---|
| **IoT Core** | 43,200×0.08e-6 + 20k×1e-6 + 12k×0.30e-6 + 1k×1.25e-6 = $0.028 + Lambda | **$31** | **$309** |
| API Gateway WebSocket | 43,200×0.25e-6 + 20k×1e-6 = $0.031 + Lambda/DynamoDB for 360 forced reconnects/mo | $34 | $340 |
| Self-hosted on Fargate ARM | 2 × (1 vCPU/2 GB) $58 + NLB ~$20 + 2 IPv4 $7; NATS (Apache-2.0) or EMQX (BSL since 5.9; [EMQX](https://github.com/emqx/emqx/discussions/15163)) | ~$85 + ops | ~$145 + ops |

IoT Core extras: per-device X.509 with policies locked to the thing name;
shadows for desired vs actual arming state; presence events; the credentials
provider for S3 uploads; fleet provisioning; OTA via Jobs ($0.003 per device
per rollout) or our own signed-manifest OTA from S3
([Device Mgmt pricing](https://aws.amazon.com/iot-device-management/pricing/)).
Keep API Gateway WebSocket for phones.

## 3. Live video delivery

**Workload modelled:** 1,000 users × 30 days × (2 Mbps × 1,800 s + 8 Mbps ×
300 s) / 8 = **22,500 GB/month** (13,500 sub + 9,000 main), 1.05M
viewer-minutes; 225 TB at 10k users.

**How often TURN is needed:** callstats.io saw 22% of calls relayed
([webrtcHacks](https://webrtchacks.com/usage-stats/)); Tailscale gets a direct
path in >90% of cases
([Tailscale](https://tailscale.com/blog/how-nat-traversal-works)); AWS's KVS
example assumes 20–40%; mobile carrier NAT pushes it up. Modelled at **20%
(10–30%)**.

| Option | 1k users | 10k users |
|---|---|---|
| **P2P + Cloudflare TURN** ($0.05/GB, 1 TB/mo free; [pricing](https://developers.cloudflare.com/realtime/pricing/)): (4,500−1,000)×0.05 | **$175** ($63–288) | **$2,200** ($1,075–3,325) |
| P2P + Twilio TURN ($0.40/GB; [pricing](https://www.twilio.com/en-us/stun-turn/pricing)) | $1,800 | $18,000 |
| P2P + Xirsys Elite ($499 incl. 2 TB, then $0.09/GB; [pricing](https://xirsys.com/pricing/)) | $724 | $4,369 |
| P2P + Metered Enterprise ($499 incl. 2 TB, then $0.10/GB; [pricing](https://www.metered.ca/stun-turn)) | $749 | $4,799 |
| P2P + self-hosted coturn (2× c7gn.medium + IPv4 + data-out $0.09→0.085/GB) | $494 | $3,966 |
| P2P + **KVS TURN** ($0.12/1,000 TURN min + AWS data transfer + $0.03/channel; [pricing](https://aws.amazon.com/kinesis/video-streams/pricing/)) | ~$286 + another TURN for 4K | ~$2,850+ |
| Relay all: **Cloudflare Realtime SFU** | $1,075 | $11,200 |
| Relay all: **LiveKit Cloud Scale** ($500 incl. 1.5M min + 3 TB; [pricing](https://livekit.com/pricing)) | $2,690 | $30,500 |
| KVS stream + HLS | $2,414 | $19,726 |
| LL-HLS via S3 + CloudFront pay-as-you-go | $2,179 | $17,201 |
| Same on **CloudFront flat-rate Business** ($200/mo, 50 TB; [docs](https://docs.aws.amazon.com/AmazonCloudFront/latest/DeveloperGuide/flat-rate-pricing-plan.html)) | ~$515 | needs Premium |

P2P signaling: ~150k sessions × 30 messages = 4.5M messages ≈ $5/mo. STUN is
free.

**Notes:**

- **KVS limits** ([quotas](https://docs.aws.amazon.com/kinesisvideostreams-webrtc-dg/latest/devguide/kvswebrtc-limits.html)):
  TURN capped at **5 Mbps**, so 8 Mbps 4K can't be relayed; signaling
  connection ≤1 h; 10 viewers per channel; 10,000 channels per account.
- **The modelled bitrate is high.** Reolink spec sheets: sub-stream default
  **256 kbps (64–512)**, main **6,144 kbps default (≤8,192)**
  ([RLC-810A](https://reolink.com/product/rlc-810a/),
  [CX810](https://reolink.com/product/cx810/),
  [RLC-520A](https://reolink.com/product/rlc-520a/)). Real sub-stream traffic
  is 4–8× below 2 Mbps, so the 4K main stream dominates relay cost. Make HD an
  explicit tap; relayed sessions fall back to sub-stream unless overridden.
- **H.265:** Chrome 136+ and Safari support HEVC over WebRTC
  ([bloggeek](https://bloggeek.me/webrtcglossary/h-265/)); flutter_webrtc since
  1.1.0 (2025-08-20), latest 1.6.2 (2026-09-15)
  ([changelog](https://pub.dev/packages/flutter_webrtc/changelog)). Phone
  decoder support varies; keep an H.264 fallback where the camera offers it.

## 4. Recording storage

GB/day = kbps × 1000/8 × 86,400 / 10^9
([Reolink](https://reolink.com/blog/nvr-storage-calculator/)):

| Recording | GB/day |
|---|---|
| 24/7 main, 6,144k | 66.4 |
| 24/7 main, 8,192k | 88.5 |
| 24/7 1080p, 4,096k | 44.2 |
| 24/7 sub, 512k | 5.53 |
| 24/7 sub, 256k | 2.76 |
| Events (60 × 20 s/day), main | 0.92 |
| Events, sub | 0.077 |

Frigate recommends CBR and a keyframe every second for Reolink
([Frigate](https://docs.frigate.video/configuration/camera_specific/)).

**Prices:** S3 Standard $0.023/GB-mo; Standard-IA $0.0125 (30-day minimum,
128 KB minimum object, $0.01/GB retrieval); Glacier IR $0.004 (90-day
minimum); Intelligent-Tiering no gain ≤30 days; Express One Zone $0.11 +
$0.0032/GB upload. R2 $0.015 / $0.01 IA, egress $0
([R2](https://developers.cloudflare.com/r2/pricing/)). B2 $6.95/TB, egress free
to 3× stored, no minimum duration
([B2](https://www.backblaze.com/cloud-storage/pricing)). Wasabi $7.99/TB,
**90-day and 1 TB minimums** ([FAQ](https://wasabi.com/pricing/faq)).

**Storage only, $/camera/month:**

| Scenario | S3 Std | S3 IA | Glacier IR | Express 1Z | R2 | B2 | Wasabi |
|---|---|---|---|---|---|---|---|
| 7-day events, main | 0.15 | 0.35 | 0.33 | 0.80 | 0.10 | 0.04 | 0.66 |
| 7-day 24/7 sub 512k | 0.89 | 2.07 | 1.99 | 4.79 | 0.58 | 0.27 | 3.98 |
| 7-day 24/7 1080p | 7.12 | 17 | 16 | 38 | 4.64 | 2.15 | 32 |
| 7-day 24/7 main 6M | 10.68 | 25 | 24 | 57 | 6.97 | 3.23 | 48 |
| 30-day events, main | 0.64 | **0.35** | 0.33 | 3.13 | 0.41 | 0.19 | 0.66 |
| 30-day 24/7 sub 512k | 3.82 | **2.07** | 1.99 | 19 | 2.49 | 1.15 | 3.98 |
| 30-day 24/7 1080p | 31 | 17 | 16 | 150 | 20 | 9.22 | 32 |
| 30-day 24/7 main 6M | 46 | 25 | 24 | 225 | 30 | 14 | 48 |

**PUT requests per 24/7 stream per month:**

| Segment | Objects/mo | S3 Std | R2 | S3 IA | Express 1Z | B2 / Wasabi |
|---|---|---|---|---|---|---|
| 2 s | 1.296M | **$6.48** | $5.83 | $12.96 | $1.46 | $0 |
| 6 s | 432k | $2.16 | $1.94 | $4.32 | $0.49 | $0 |
| 60 s | 43,200 | **$0.22** | $0.19 | $0.43 | $0.05 | $0 |

Buffer and upload **1-minute fMP4 chunks** with a small index per chunk;
generate HLS playlists on the fly from a time index. Event-only recording is
~3,600 objects per camera per month (~$0.02).

**Lifecycle:** household/day prefixes with lifecycle *expiration* (free). For
30-day retention upload straight into Standard-IA.

**Egress:** inbound to AWS is free. Playback: S3 direct $0.09/GB after
100 GB/mo free; CloudFront $0.085/GB after 1 TB free, or flat-rate Pro $15/mo
for 50 TB; R2 $0; B2 free to 3× stored.

**KVS as a store:** ingest $0.0085/GB, hot $0.023/GB-mo, warm $0.0125 + $0.00001
per fragment (~$13/mo for 24/7 at 2-s fragments). Only worth it for its
playback APIs.

**Physical limit:** 24/7 main-stream cloud recording needs 6.1 Mbps of
continuous upload, ~2 TB/month per camera; that saturates many home uplinks
and exceeds legacy ISP caps (e.g., Xfinity's 1.2 TB;
[Xfinity](https://www.xfinity.com/support/articles/data-usage-plan)). Offer
cloud 24/7 only on the sub-stream; keep main locally and upload event clips.

## 5. Bring-your-own storage

- **S3-compatible** (S3, R2, B2, Wasabi, MinIO, Synology C2): one SigV4 path
  in the hub (`aws-sdk-s3` with a custom endpoint). Synology C2 moved to
  "OneStorage" at $7.99/TB-mo on 2026-06-22
  ([Synology KB](https://kb.synology.com/en-nz/C2/tutorial/Plan_Change_2026_C2_Storage)).
  **Credentials stay on the hub.** For playback the phone asks the hub, which
  returns a short-lived presigned GET URL. If cloud-side access is ever
  needed, use KMS envelope encryption (one key $1/mo, a data key per
  household, AES-256-GCM, encryption context `{household_id, bucket}`).
- **NAS over SMB/NFS:** a mount on the hub with rolling retention.
- **Google Drive / Dropbox / OneDrive:** event clips only, not 24/7. Drive:
  **750 GB/day upload per user**
  ([limits](https://developers.google.com/workspace/drive/api/guides/limits));
  Dropbox: undocumented per-user limits
  ([Dropbox](https://www.dropbox.com/developers/reference/data-transport-limit));
  OneDrive: dynamic 429 + Retry-After, fragments <60 MiB
  ([Graph](https://learn.microsoft.com/en-us/graph/throttling-limits)). All
  need OAuth refresh tokens.
- **Zero-hub option:** the camera's native FTP upload. Reolink supports
  **FTPS but not SFTP, and silently falls back to plain FTP** unless "FTPS
  only" is set
  ([Reolink FTP](https://support.reolink.com/hc/en-us/articles/360020081034-How-to-Set-up-FTP-for-Reolink-Products/)).
  Pair with the camera **webhook** (`SetWebHook`; only fires while push is
  enabled). Hosted ingest: AWS Transfer Family FTPS $0.30/h (~$219/mo) +
  $0.04/GB, or our own FTPS on Fargate (~$40/mo).

## 6. Push notification pipeline

| Stage | Typical time |
|---|---|
| Detection on the camera | 0.3–1 s |
| Event to hub via Baichuan TCP push (fastest), ONVIF push, ONVIF long-poll or 5-s polling | 0.05–0.2 s |
| Snapshot from the sub-stream | 0.2–0.8 s |
| Hub → cloud | 0.1 s |
| Lambda → APNs/FCM | 0.05–0.2 s |
| APNs/FCM delivery | 0.2–1 s |
| iOS extension downloads the image | 0.2–0.6 s |
| **Total** | **~1.5–4 s** |

Send the push *before* the snapshot upload finishes; the extension fetches a
URL for the known key and retries for a few seconds.

**iOS:** `mutable-content: 1`; the Notification Service Extension gets ~30 s
and runs only for alert pushes
([Apple](https://developer.apple.com/documentation/usernotifications/modifying-content-in-newly-delivered-notifications));
JPEGs ≤200 KB. **Time Sensitive** needs only a capability. **Critical Alerts**
need Apple approval; home-security intrusion qualifies (Home Assistant has it)
([entitlement](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.usernotifications.critical-alerts)).
Reserve for Away-mode intrusions.

**Android:** FCM HTTP v1 high priority wakes from Doze; if it doesn't produce
visible notifications FCM **deprioritizes based on 7 days of behaviour**
([FCM](https://firebase.google.com/docs/cloud-messaging/android-message-priority)).
High-importance channel with BigPictureStyle.

**SNS vs direct:** SNS is $0.50/M pushes plus endpoint management. APNs (.p8,
HTTP/2) and FCM v1 called directly from Rust are free, expose per-request
headers (push type, interruption level, collapse id) and return immediate
410/UNREGISTERED for pruning. **Go direct.**

## 7. Home/Away

**Geofencing limits:**

- **iOS:** ≤**20 regions** per app
  ([CLMonitor](https://developer.apple.com/documentation/corelocation/monitoring-the-user-s-proximity-to-geographic-regions));
  Apple's example uses 200 m; needs "Always".
- **Android:** 100 geofences per app per user; 100–150 m minimum radius
  recommended; typically <2 min to fire, 2–3 min under background limits, up
  to 6 min when stationary
  ([Android](https://developer.android.com/develop/sensors-and-location/location/geofencing)).
  `ACCESS_BACKGROUND_LOCATION` needs a Play declaration, a **≤30 s video**, an
  in-app disclosure, and only one location-dependent feature
  ([Play](https://support.google.com/googleplay/android-developer/answer/9799150)).
  Minimum-scope location policy enforced from 2027-01-27
  ([Play](https://support.google.com/googleplay/android-developer/answer/17033915)).

**Household logic:** a state machine with conditional writes. **Away when
every member is out** (last state "exit", or stale past a timeout); **Home
when any member arrives**; 2–5 min debounce; manual overrides that expire;
schedules for members without phones; notify everyone on each change.

**Alternatives:** the hub spots members' phones on the home Wi-Fi (stable
per-network private MAC); Wi-Fi SSID (needs location permission); iOS
Shortcuts arrive/leave automations calling App Intents (avoids "Always");
widgets, Control Center / Quick Settings tiles, NFC tags, a Live Activity
showing the armed state.

**What arming does (hybrid):** events are always filtered against the current
mode (works on every model, instant); the hub also reconciles camera settings
toward the desired state: `SetPushV20` (which also gates the webhook),
`SetAudioAlarmV20`/`SetBuzzerAlarmV20`, `SetRecV20`, `SetMdAlarm`/`SetAiAlarm`,
`SetWhiteLed`, `SetEmailV20`, `SetFtpV20`
([reolink_aio](https://github.com/starkillerOG/reolink_aio)). So siren and
spotlight deter only when Away and keep working if the hub is offline. Expect
firmware differences
([forum](https://community.reolink.com/topic/4386/some-reolink-api-commands-not-working-after-upgrading-nvr-to-v3-1-0-211_22102413)).

## 8. Security architecture

- **Claiming a hub:** the hub generates its key pair; shows a QR with its
  public-key fingerprint and a one-time claim code (10 min, single use, bound
  to the key); the phone posts it; the backend signs the hub's CSR
  (`CreateCertificateFromCsr`). A sold box: factory cert plus a label QR whose
  claim-secret hash we store.
- **Hub identity:** X.509, policies scoped to the device; temporary
  credentials for its `households/{id}/` prefix.
- **Camera credentials:** only on the hub, encrypted at rest (TPM/keystore
  where available). If relayed during setup, the app seals them to the hub's
  public key.
- **End-to-end video:** P2P WebRTC (DTLS-SRTP) is end-to-end even through
  TURN, but a compromised signaling server could swap certificate
  fingerprints. **Sign the fingerprints with keys pinned at pairing.** Through
  an SFU the server sees plaintext unless SFrame-style encryption is added
  (flutter_webrtc has FrameCryptor). Recordings: encrypt per segment on the
  hub with a per-household key wrapped to each member device; rotate on
  member removal; recovery key. Rules out cloud-side AI on recordings.
- **Tenant isolation:** partition key `HOUSEHOLD#id`, a secondary index from
  user to households, authorization on *every* read, **never cache the
  user↔device mapping** (Wyze 2024: ~13,000 users saw others' events during a
  reconnect storm;
  [The Register](https://www.theregister.com/security/2024/02/20/wyze-admits-13k-users-couldve-seen-strangers-camera-feeds/1011225)).
  Short-lived signed URLs by household prefix.
- **Roles:** Owner / Admin / Member / Viewer (live only) / Guest (time-boxed,
  per camera). Append-only audit log of live views, plays, mode and sharing
  changes, visible to the owner.
- **Lessons:** Ring, blanket staff access → FTC $5.8M
  ([FTC](https://www.ftc.gov/news-events/news/press-releases/2023/05/ftc-says-ring-employees-illegally-surveilled-customers-failed-stop-hackers-taking-control-users)):
  no staff access, MFA/passkeys. Eufy, claimed E2EE with unauthenticated web
  streams → NY AG $450k
  ([Hunton](https://www.hunton.com/privacy-and-cybersecurity-law-blog/ny-attorney-general-secures-450-000-settlement-over-eufy-home-security-camera-security-concerns)):
  never claim encryption we don't have.

## 9. Rust/Lambda fit

**Serverless** (arm64 Lambda $0.0000133/GB-s, $0.20/M requests): API (HTTP
API $1/M), auth, phone signaling over WebSocket, IoT rule handlers, push
fan-out, metadata, presigned URLs, the presence/arming state machine,
schedules (EventBridge Scheduler), retention via lifecycle.

**Long-running, and how to avoid it:** TURN → Cloudflare; recording ingest →
the hub uploads straight to storage; transcoding → don't; cloud-side RTSP
pulling → impossible behind NAT anyway.

| Real need | Option | Monthly |
|---|---|---|
| Zero-hub FTPS ingest | Fargate 0.5 vCPU/1 GB ($14) + NLB (~$21) + IPv4 | ~$40 |
| LL-HLS relay packager (blocked networks) | Fargate 1–2 vCPU | $29–58 |
| Self-hosted coturn | t4g.small $12 / c7g.medium $26 / c7gn.medium $46 + data-out | + $0.085–0.09/GB |

## 10. Reference architecture (hosted model)

```
 Home LAN                                   AWS us-east-1                       Edge
┌──────────────────────────┐   MQTT/TLS 443 (X.509)  ┌───────────────────────┐
│ Reolink cams ──HTTP API, │ ──────────────────────▶ │ IoT Core (shadow,     │──rules──▶ Lambda (Rust)
│ RTSP/FLV, ONVIF, webhook │ ◀─ commands/shadow ──── │ presence, jobs, creds)│            │  │  │
│        │                 │                         └───────────────────────┘            │  │  └─▶ APNs / FCM v1 (direct)
│  camlink hub (Rust)      │ ── presigned PUT, 1-min fMP4 + JPEG ──▶ S3 (Std/IA) ◀─ CloudFront (signed URLs)
│  - event bus, snapshots  │                                          DynamoDB (PK=HOUSEHOLD#)   KMS (BYO creds)
│  - local buffer / NAS    │ ── or BYO S3/R2/B2/NAS (creds stay on hub)
│  - WebRTC peer ──────────┼────────────── P2P SRTP (≈80%) ───────────────────────┐
└──────────────────────────┘          └── relay via Cloudflare TURN (≈20%) ───────┤
                                    API GW HTTP + WebSocket (signaling, REST) ◀───┤
                                                                         Flutter app (iOS/Android)
```

## 11. Growing (hosted model)

Recordings on R2 or B2 (no playback egress); regional coturn beside
Cloudflare TURN; IoT regional endpoints; DynamoDB global tables; CloudFront
flat-rate for the HLS fallback; an Android "old phone" hub.

## 12. Top risks

1. **TURN share × 4K bitrate drives cost.** Default remote to sub-stream; HD
   explicit; watch relay % and GB/user.
2. **H.265 varies across WebRTC stacks**, and the Pi 5 can't encode. Never
   transcode; H.264 fallback on the camera.
3. **Reolink firmware/API drift**; Baichuan is proprietary. Prefer HTTP API,
   ONVIF and webhooks.
4. **Hub install friction:** Docker is too hard for many consumers; a box,
   an HA add-on and an Android hub app matter.
5. **Home upload bandwidth and ISP caps** limit cloud recording.
6. **Tenant-isolation bugs** (Wyze) and signaling tampering. Per-read
   authorization; signed fingerprints.
7. **Store gates:** Play background-location review, Critical Alerts
   approval, the iOS Local Network prompt.
8. **Vendor terms/pricing:** Cloudflare free tier, CloudFront flat-rate
   reviews, EMQX's BSL.
9. **Trust and claims:** no false E2EE claims (Eufy); no staff video access
   (Ring).
