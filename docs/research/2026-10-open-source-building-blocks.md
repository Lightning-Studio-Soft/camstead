# Open-source and self-hosted building blocks for camlink

Date: 2026-10-04. Versions and dates were read from the GitHub, crates.io,
pub.dev and npm registry APIs on that date unless a page is cited.
Part of the camlink research set; the synthesis is in
[`2026-10-camlink-research.md`](2026-10-camlink-research.md).

## 1. Reolink-specific libraries

| Name | Lang | License | Last release / activity | Relevance |
|---|---|---|---|---|
| **reolink_aio** ([repo](https://github.com/starkillerOG/reolink_aio)) | Python ≥3.11 | **MIT** | 0.21.17 (2026-09-17); commits 2026-10-03 | **Best reference implementation.** Port its logic to Rust. |
| HA Reolink integration ([docs](https://www.home-assistant.io/integrations/reolink/)) | Python | Apache-2.0 | "Platinum" quality; in HA since 2023.1 | Feature-parity checklist |
| **neolink** ([QuantumEntangledAndy fork](https://github.com/QuantumEntangledAndy/neolink)) | Rust | **AGPL-3.0** | v0.6.2 (2023-09-25), rc v0.6.3.rc.2 (2024-08); last commit 2025-01-30 | Protocol reference only; effectively unmaintained |
| neolink original ([repo](https://github.com/thirtythreeforty/neolink)) | Rust | AGPL-3.0 | v0.4.0 (2024-04); "Development has moved" | Dead |
| bairelay ([repo](https://github.com/mgc8/bairelay)) | Rust | AGPL-3.0 | created 2026-04; pushed 2026-07 | Pure-Rust (no GStreamer) neolink descendant for battery cams |
| neolink.net ([repo](https://github.com/borexola/neolink.net)) | C# | AGPL-3.0 | very active (2026-10-02) | Baichuan bridge + mini NVR with two-way talk |
| **reolinkproxy** ([repo](https://github.com/Shareed2k/reolinkproxy)) | Go | **MIT** | v0.2.6 (2026-08-19); created 2026-04 | Baichuan → RTSP + ONVIF (PTZ, events, talkback); README credits no prior work, so **provenance is unclear** |
| reolink-aio-ts / reolink-api ([repo](https://github.com/verheesj/reolink-aio-ts)) | TypeScript | MIT | 2025-11 | TS port of reolink_aio (HTTP + Baichuan + VOD) |
| reolink_api_wrapper ([repo](https://github.com/mosleyit/reolink_api_wrapper)) | Go | MIT | 2025-10 | HTTP API SDK with an OpenAPI spec |
| reolinkapipy / reolinkapigo ([repo](https://github.com/ReolinkCameraAPI/reolinkapipy)) | Py / Go | **GPL-3.0** | 2025-01 / 2021 | Avoid |
| `reolink_api` crate ([crates.io](https://crates.io/crates/reolink_api)) | Rust | Apache-2.0 | 0.1.1 (2024-12), ~1.7k downloads | Too thin; **no serious Reolink crate exists in Rust** |
| **reolink-cli** ([repo](https://github.com/reolink/reolink-cli)) | closed | proprietary binaries; repo files Apache-2.0 | v0.19.1 (2026-09-22) | **Official Reolink**, LAN-only: VOD, talkback, events, an MCP server. "Remote access via Reolink's P2P relay is not included." |
| Scrypted Reolink plugin ([source](https://github.com/koush/scrypted/tree/main/plugins/reolink)) | TS | Apache | 0.0.111 (2025-11) | Prefers RTMP; "Reolink Two Way Audio is not supported… proprietary" (doorbells via ONVIF) |

**reolink_aio internals.** `api.py` (~350 KB) is the HTTP/CGI client.
`baichuan/` holds `baichuan.py` (~230 KB), TCP and UDP transports, and a
webhook server for ONVIF push. Baichuan methods cover PTZ guard/patrol,
privacy mode, floodlight, chime "DingDong" control, battery work modes,
pre-recording, **Home Hub scenes (`set_scene`)**, smart-AI rules and
`search_vod_type`. The UDP transport uses `UDP_CONNECT_PORT = 2015` with UID
lookup. Maintainer @starkillerOG wrote 1,211 of ~1,230 commits (bus factor
1). The README says the library is "officially authorized by Reolink".

**Home Assistant Reolink feature list** ([docs source](https://github.com/home-assistant/home-assistant.io/blob/current/source/_integrations/reolink.markdown)):

- Platforms: binary_sensor, button, camera, light, number, select, sensor,
  siren, switch, time, update, plus a media source.
- Streams: Fluent (H.264) / Balanced / Clear (often H.265) and snapshots, over
  RTSP, RTMP or FLV.
- Binary sensors: motion, visitor, AI person / vehicle / bicycle / pet /
  animal / face / package / baby-cry, AI crossline / intrusion / linger /
  item-forgotten / item-taken, tamper, IO input, sleep status.
- Events: "TCP push, ONVIF push, ONVIF long polling or fast polling (every
  5 seconds)", fastest working method first.
- Controls: PTZ buttons with speed, preset and patrol selects, auto-track,
  siren (volume, duration), floodlight and status-LED lights, IR, switches
  for record / push / email / FTP, privacy mode and mask, chime ringtones,
  and the **"Hub scene mode (Off, Disarmed, Home, Away)"**, which maps
  directly to camlink's arming feature.
- Firmware update checked every 24 h against the camera and Reolink's
  download centre. Media browser for SD/NVR/Hub recordings up to a month old.
  DHCP discovery. Ports 80/443/1935/554/8000/9000.
- Limits: "2-way audio or Text-to-speech is not available"; battery cams need
  a Home Hub or NVR; cameras "support a limited amount of simultaneous
  connections" (running Frigate, Blue Iris or Scrypted alongside causes
  drops), so **one agent that restreams must be the camera's only consumer**.

**neolink features:** RTSP bridge, MQTT with HA discovery, battery level and
idle disconnect, pause-on-motion, two-way audio, PTZ and presets, snapshots,
floodlight/IR. Connects by local IP, LAN broadcast or the Reolink P2P relay.
The original (1,016 stars) is dead; the fork has unmerged PRs from Sept–Oct
2026.

**Discovery and protocol facts (verified in source).**

- Legacy device discovery: UDP broadcast **to port 2000, reply on UDP 3000**
  ([ha_reolink_discovery](https://github.com/xannor/ha_reolink_discovery)).
- Baichuan UID discovery broadcasts to **UDP 2015 and 2018**; remote lookup
  goes to `p2p*.reolink.com:9999`
  ([neolink discovery.rs](https://github.com/QuantumEntangledAndy/neolink/blob/master/crates/core/src/bc_protocol/connection/discovery.rs)).
- Baichuan TCP runs on port 9000.
- Talkback on non-doorbell cameras is Baichuan ADPCM
  ([reolink_talk](https://github.com/joeblack2k/reolink_talk)).

## 2. Streaming and restreaming servers

| Name | Lang | License | Last release | Fit for "on-prem agent → cloud" |
|---|---|---|---|---|
| **go2rtc** ([repo](https://github.com/AlexxIT/go2rtc)) | Go (pion) | **MIT** | v1.9.14 (2026-01-19); master commits to 2026-07 | Best LAN-side media engine: P2P WebRTC to the phone, two-way audio, snapshots. Single maintainer. |
| **MediaMTX** ([repo](https://github.com/bluenviron/mediamtx)) | Go | **MIT** | v1.21.1 (2026-09-20) | Best for recording, plus a `forward:` path to a cloud server. More active. |
| Janus ([repo](https://github.com/meetecho/janus-gateway)) | C | **GPL-3.0** | v1.4.2 (2026-09-23) | Cloud-side only; don't distribute |
| LiveKit ([server](https://github.com/livekit/livekit), [ingress](https://github.com/livekit/ingress)) | Go | Apache-2.0 | v1.13.7 (2026-09-14) / ingress v1.5.0 | Cloud SFU for fan-out and cloud recording. Ingress takes RTMP, WHIP or URL pull, **not RTSP** ([docs](https://docs.livekit.io/home/ingress/overview/)) |

**go2rtc.**

- Sources: RTSP/RTMP/HTTP-FLV/ONVIF/HLS, many vendor P2P protocols (Tapo,
  Ring, Wyze, Xiaomi, Kinesis/WHEP), exec/ffmpeg.
- Outputs: WebRTC, MSE/MP4, HLS, MJPEG/JPEG, RTSP, RTMP, HomeKit, WebTorrent
  ([README](https://github.com/AlexxIT/go2rtc)).
- Reolink: no native Baichuan module. The README says Reolink "users may want
  NOT to use RTSP protocol at all"; documented sources are
  `http://IP/flv?port=1935&app=bcs&stream=channel0_main.bcs…`,
  `rtmp://…/bcs/channel0_main.bcs` and `onvif://…:8000`
  ([streams README](https://github.com/AlexxIT/go2rtc/blob/master/internal/streams/README.md)).
- Two-way audio over RTSP/ONVIF backchannel (Reolink doorbells), exec and
  vendor protocols; not Baichuan talk.
- NAT traversal: media goes P2P on one fixed TCP+UDP port (8555);
  `candidates: [stun:8555]` finds the public IP via STUN. Hole punching "will
  not work" for "about 20% of users" (symmetric NAT); the fallback is
  `ice_servers` with coturn
  ([webrtc README](https://github.com/AlexxIT/go2rtc/blob/master/internal/webrtc/README.md)).
  It also has ngrok/pinggy tunnel modules.
- Embedded in Home Assistant 2024.11+ and Frigate 0.12+. API:
  `/api/streams`, `/api/webrtc` (WHEP/WHIP), `/api/ws`, `/api/frame.jpeg`,
  optional `allow_paths` hardening.

**MediaMTX.** Publish/read over MoQ, SRT, WebRTC (WHIP/WHEP), RTSP, RTMP,
HLS, MPEG-TS, RTP. Records fMP4 or MPEG-TS (`recordSegmentDuration`,
`recordDeleteAfter`) with a playback server on `:9996`. Internal/HTTP/JWT
auth, a control API, Prometheus metrics and run-on hooks
([README](https://github.com/bluenviron/mediamtx),
[mediamtx.yml](https://github.com/bluenviron/mediamtx/blob/main/mediamtx.yml)).
A path can be forwarded to `whip(s)://`, `srt://`, `rtsp(s)://`,
`rtmp(s)://` or `moqt://` with a bearer token: the agent-to-cloud relay
primitive camlink needs.

**On AWS:** the KVS WebRTC C SDK (Apache-2.0, v1.20.0, 2026-08) gives managed
signaling and TURN
([repo](https://github.com/awslabs/amazon-kinesis-video-streams-webrtc-sdk-c)).
go2rtc can consume KVS but cannot act as the KVS "master".

## 3. NVRs and VMS

| Name | Lang | License | Last release | Standout | Multi-tenant / cloud remote |
|---|---|---|---|---|---|
| Frigate ([repo](https://github.com/blakeblackshear/frigate)) | Python + go2rtc | MIT | v0.18.0 (2026-09-12) | Object detection, LPR, face, GenAI review, WebPush; 0.18 adds full UI config and **Profiles** (switchable override sets, a Home/Away analogue) | No; notifications need the user's own reverse proxy ([docs](https://docs.frigate.video/configuration/notifications)) |
| Scrypted ([repo](https://github.com/koush/scrypted)) | TS/Python | server ISC, plugins Apache/MIT, **NVR closed** | v0.147.0 (2026-09-13) | HomeKit Secure Video, rebroadcast/prebuffer | Cloud plugin: home.scrypted.app via automatic Cloudflare quick tunnel or port forward ([npm](https://registry.npmjs.org/@scrypted/cloud)). NVR **$40/yr incl. 4 cams, +$10/cam** ([aicybr](https://aicybr.com/blog/scrypted-self-hosting-camera-platform-guide), [billing](https://billing.scrypted.app/)) |
| **Agent DVR** (iSpy) | .NET | closed; "free for private local use" | – | AI, huge camera DB | **Paid relay $7.95 / $14.95 / $19.95 per month**, "secure relay… without any router configuration" ([pricing](https://www.ispyconnect.com/pricing.aspx), [FAQ](https://www.ispyconnect.com/faq)). |
| **Kerberos.io** | Go agent | Agent **MIT** (v3.12.7, 2026-10-02); Vault closed but free ([doc](https://doc.kerberos.io/vault/license/)); **Hub proprietary** | – | Agent → Vault (S3/GCS/Storj/MinIO/Ceph) ([doc](https://doc.kerberos.io/vault/providers/)) → Hub. Live: SD as JPEG over MQTT, HD as WebRTC with MQTT signaling + STUN/TURN ([doc](https://doc.kerberos.io/hub/livestream/)) | **Yes.** Hub Free €0 (5 cams), Enterprise €999.99/mo, Private €1,999.99, Self-hosted €2,999.99 ([pricing](https://kerberos.io/product/hub/)). Closest architecture to camlink. |
| Moonfire NVR ([repo](https://github.com/scottlamb/moonfire-nvr)) | Rust | **GPL-3.0** (+OpenSSL exception) | v0.7.33 (2026-10-04) | No-transcode H.264 recording on retina | No; read `design/` docs only |
| Viseron ([repo](https://github.com/roflcoopter/viseron)) | Python | MIT | v3.7.0 (2026-09-17) | Detection, face, LPR, go2rtc | No |
| Shinobi ([GitLab](https://gitlab.com/Shinobi-Systems/Shinobi)) | Node | custom EULA | commit 2026-08-20 | Multi-account, P2P | Paid licences, e.g. 5 cams $6/mo ([shop](https://shinobi.video/articles/2017-08-03-shinobi-ce-and-shinobi-pro)) |
| ZoneMinder ([repo](https://github.com/ZoneMinder/zoneminder)) | PHP/Perl/C++ | GPL-2.0 | 1.38.4 (2026-08-11) | Mature; zmNinjaNg app is Apache-2.0 | No |
| motionEye ([repo](https://github.com/motioneye-project/motioneye)) | Python | GPL-3.0 | 0.44.0 (2026-06-20) | Simple Motion front-end | No |
| Blue Iris ([site](https://blueirissoftware.com/)) | closed, Windows | proprietary | 6.0.1 (2025-12-16) | $99.95 (128 cams), AI, UI3 web, apps | Self-hosted web server only |

## 4. Rust building blocks

| Crate | License | Version / date | Notes |
|---|---|---|---|
| **retina** ([repo](https://github.com/scottlamb/retina)) | MIT/Apache | 0.4.21 (2026-10-04) | RTSP client: H.264, H.265, MJPEG, AAC, G.711, ONVIF metadata, TCP interleaved (UDP experimental). **No SRTP, ONVIF backchannel, replay or server**; API unstable. |
| **str0m** ([repo](https://github.com/algesten/str0m)) | MIT/Apache | 0.24.1 (2026-10-03) | Sans-IO WebRTC with H.264/H.265/H.266/AV1/VP8/VP9/Opus/G7xx packetizers; pluggable crypto. You do ICE gathering and TURN. |
| **webrtc** (webrtc-rs) ([repo](https://github.com/webrtc-rs/webrtc)) | MIT/Apache | 0.21.0 (2026-09-19) | Rewritten over the sans-IO `rtc` core; heading for 1.0 |
| gstreamer-rs | MIT/Apache (GStreamer LGPL) | 0.25.4 (2026-09-21) | Heavy; webrtcsink is MPL-2.0 |
| ffmpeg-next / rsmpeg | WTFPL / MIT | 9.0.0 (2026-08-05) / 0.18.0 | FFmpeg 8.1.3; licence depends on the build |
| onvif-rs ([repo](https://github.com/lumeohq/onvif-rs)) | MIT | git only; commit 2026-08 | Generated types, WS-Discovery, events; incomplete |
| mp4-atom / muxide / scuffle-mp4 / mp4 | MIT/Apache | 0.16.1 / 0.2.5 / 0.1.5 / 0.14.0 (2023, stale) | Use mp4-atom for fMP4/CMAF |
| hls_m3u8 / m3u8-rs | MIT/Apache, MIT | 0.7.0 / 6.0.1 | Playlists only. **No Rust fMP4/HLS segmenter exists**; build one on mp4-atom. |
| turn-server (turn-rs) / `turn` | MIT (v4.x) / MIT/Apache | 4.1.5 (2026-08) / 0.17.2 | coturn (C) is the battle-tested alternative |
| rumqttc / rumqttd | Apache-2.0 | 0.25.1 / 0.20.0 | If MQTT is used |
| livekit rust-sdks ([repo](https://github.com/livekit/rust-sdks)) | Apache-2.0 | active | Only with a LiveKit SFU |

## 5. Flutter building blocks

| Package | License | Version / date | Notes |
|---|---|---|---|
| **flutter_webrtc** | MIT | 1.6.2+hotfix.3 (2026-09-15) | Live view + two-way audio; **H.265 on Apple and Android since 1.1.0** ([changelog](https://github.com/flutter-webrtc/flutter-webrtc/blob/main/CHANGELOG.md)); no built-in PiP |
| **media_kit** (libmpv) | MIT; libmpv LGPL for playback builds ([build](https://github.com/media-kit/libmpv-darwin-build)) | 1.2.6 (2025-12-13) | RTSP/HLS everywhere; don't ship `encodersgpl` |
| **fvp** (libmdk) | BSD-3; libmdk free for Flutter incl. commercial ([mdk-sdk](https://github.com/wang-bin/mdk-sdk)) | 0.39.0 (2026-09-30) | `video_player` backend; RTSP, `lowLatency`, HW decode |
| video_player | BSD-3 | 2.14.1 (2026-10-02) | HLS/MP4 playback; no RTSP on iOS |
| flutter_vlc_player | BSD-3 (libVLC LGPL-2.1) | 7.4.4 (2025-09) | RTSP fallback |
| better_player(_plus) | Apache-2.0 | 1.22.0 / 1.4.1 | HLS/DASH only |
| PiP: floating, simple_pip_mode | MIT | 6.0.0 / 1.1.0 | **Android only**; iOS PiP for WebRTC needs native `AVPictureInPictureController` + `AVSampleBufferDisplayLayer` |
| firebase_messaging / flutter_local_notifications / flutter_callkit_incoming | BSD-3 / BSD-3 / MIT | 16.7.0 / 22.3.1 / 3.1.6 | iOS images need a Notification Service Extension with `mutable-content:1`; Android uses `notification.image`; images ≤1 MB ([FCM](https://firebase.google.com/docs/cloud-messaging/ios/send-image)). Callkit suits a doorbell "ring" (iOS VoIP push; SNS has APNS_VOIP). |
| **native_geofence** | MIT | 1.3.1 (2026-06) | OS region monitoring. Recommended. |
| geofence_service | MIT | 6.0.0+1 (2024-10, stale) | Foreground-service based |
| flutter_background_geolocation | wrapper Apache-2.0, **paid key** | 5.8.0 (2026-09-27) | $399 (1 app) … $999 (100), perpetual + 1 yr updates ([shop](https://shop.transistorsoft.com/)) |
| multicast_dns / bonsoir / nsd / easy_onvif | BSD-3 / MIT / MIT / MIT | 0.3.3+1 / 7.1.5 / 5.0.1 / 3.1.5 | easy_onvif has WS-Discovery |

**Local-network permissions.**

- iOS needs `NSLocalNetworkUsageDescription` (+ `NSBonjourServices`). Raw UDP
  broadcast/multicast, which both Reolink discovery schemes use, needs the
  Apple-approved `com.apple.developer.networking.multicast` entitlement
  ([TN3179](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy)).
  The entitlement requirement is from Apple's published guidance; TN3179
  itself could not be rendered.
- Android 17 (targetSdk 37) requires the runtime `ACCESS_LOCAL_NETWORK`
  permission (NEARBY_DEVICES group) for local TCP, UDP broadcast/multicast and
  mDNS; NsdManager's system picker avoids it
  ([docs](https://developer.android.com/privacy-and-security/local-network-permission)).
- So: **discovery runs on the agent, not the phone.**

## 6. License risk

| Component | License | Verdict for a closed app or distributed agent |
|---|---|---|
| neolink, bairelay, neolink.net | **AGPL-3.0** | **Do not embed or derive.** Protocol documentation only, ideally clean-room. |
| reolinkapipy, reolinkapigo, reolink-fw-archive | GPL-3.0 | Avoid code |
| Moonfire NVR, motionEye, ZoneMinder | GPL-3 / GPL-3 / GPL-2 | Don't embed |
| Janus | GPL-3.0 | Undistributed cloud service only |
| Shinobi | custom EULA | Avoid |
| Scrypted NVR, Kerberos Hub, Agent DVR, reolink-cli binaries | proprietary | Can't embed |
| Scrypted core/plugins | ISC/Apache/MIT per directory | Check each file; repo warns of GPL dependencies |
| FFmpeg | LGPL-2.1+, GPL with `--enable-gpl` ([legal](https://ffmpeg.org/legal.html)) | Ship an LGPL, dynamically linked build. go2rtc/Frigate Docker images bundle FFmpeg. |
| libmpv, libVLC | LGPL | OK dynamically linked; avoid GPL encoder builds |
| go2rtc, MediaMTX, Frigate, Viseron, Kerberos Agent, pion, reolink_aio, str0m, retina, webrtc-rs, LiveKit, turn-rs v4, mp4-atom, flutter_webrtc, fvp | MIT / Apache / BSD | Safe |
| reolinkproxy | MIT | Clean on paper; **audit provenance before copying** |

## Implications for camlink

1. **An on-prem agent is unavoidable.** Reolink devices are LAN-only; the only
   alternative is the reverse-engineered P2P relay (`p2p*.reolink.com:9999`),
   which is fragile and a ToS risk. Ship a Rust `camlink-agent` (arm64/amd64
   binary, Docker, Synology/QNAP packages) that holds one outbound connection
   to the cloud: command bus, WebRTC signaling and event uplink.
2. **Media, phase A (MVP): go2rtc (MIT) as a supervised sidecar.** The agent
   writes its config and calls its API. Ingest HTTP-FLV for ≤5 MP cameras and
   RTSP for H.265 ≥6 MP, per [Frigate's Reolink
   guide](https://docs.frigate.video/configuration/camera_specific/). The
   agent relays the phone's SDP to `/api/webrtc`; doorbell talkback uses the
   RTSP backchannel; snapshots use `/api/frame.jpeg`. Add **MediaMTX** for
   fMP4 segment recording, a playback API and `forward: whips://…` to a cloud
   relay. go2rtc has a bus factor of 1 and last released in January.
3. **Media, phase B: native Rust** (retina + str0m + mp4-atom + our own FLV
   demuxer and Baichuan client): one small binary and Baichuan talkback for
   non-doorbell cameras, which go2rtc can't do. Gaps to fill: retina has no
   backchannel, FLV/RTMP client or SRTP; str0m leaves ICE and TURN to us.
4. **NAT traversal:** P2P WebRTC with STUN first; TURN fallback (coturn or
   turn-rs on Graviton) for the ~20% behind symmetric NAT, with short-lived
   credentials from a Lambda. Defer an SFU until cloud fan-out or cloud
   recording needs it.
5. **Reolink control:** port reolink_aio (MIT) to Rust: HTTP API + Baichuan
   TCP push on 9000, VOD search/download, Hub scenes, siren, PTZ, chime. Use
   the HA entity list as the parity checklist. Map Home/Away onto the Hub
   scene mode where present, otherwise per-camera push/record switches. The
   agent must be the camera's only consumer and restream.
6. **Flutter:** flutter_webrtc for live view and talk; fvp (or media_kit with
   LGPL builds) for recordings and LAN RTSP fallback; native iOS PiP,
   `floating` on Android; rich push via APNs `mutable-content` + NSE fetching
   a signed CloudFront URL and FCM `image`; native_geofence.
7. **Do not use:** neolink-family code (AGPL), GPL Reolink libraries,
   Moonfire/ZoneMinder/motionEye code, GPL FFmpeg builds, media_kit
   `encodersgpl`, Scrypted NVR or Kerberos Hub components.
8. **Nothing open covers these; we build them:** the multi-tenant control
   plane (claim/pairing, ACLs, sharing, credential custody); the agent↔cloud
   tunnel, signaling broker and TURN credential service; a Rust Reolink SDK
   (HTTP + Baichuan incl. ADPCM talkback and battery wake/sleep via Hub); the
   event pipeline (push → snapshot → S3 → push, cooldowns, dedupe, gated by
   arming); recording to arbitrary destinations with a segmenter, retention,
   index, HLS playlists and SD-card VOD backfill; the mobile timeline, PTZ and
   talk UX; later, a brand abstraction (onvif-rs).
