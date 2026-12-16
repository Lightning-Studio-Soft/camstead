**Roles** (2026-10-09): owner, admin, member, viewer and guest (with an end date and set hours), each with a scope; owners change them any time; enforced by the hub, logged (ADR 0009). # camlink — research: existing solutions and what we'd build

Date: 2026-10-04. Research only; no code yet. Prices and versions are as of
that date.

**The goal (2026-10-04):** an app where anyone can register their own cameras
(Reolink first) and control them from their phone: live view, PTZ, Home/Away,
snapshots, recordings, custom storage servers. **Open source, cleanly built,
and easy to extend to other devices. No subscription.** Paid cloud features
come later and only as an option, e.g. linking an account in Settings to save
camera setups.

**Updated 2026-10-09 (ADR 0017):** only the **hub** is to be open source, with
every camera driver and all camera-compatibility code. The app and Camstead
cloud stay closed. *Since ADR 0026 (2026-10-12) all of it is open again; where
this document says the app or the cloud is closed, ADR 0026 and ADR 0105 win.*

| Detailed report | What it covers |
|---|---|
| [Reolink interfaces](2026-10-reolink-interfaces.md) | Every way to talk to a Reolink device (HTTP API, RTSP/FLV, Baichuan, ONVIF, webhook, FTP), limits, battery/LTE/NVR/Hub specifics, CVEs, a capability matrix |
| [Open-source building blocks](2026-10-open-source-building-blocks.md) | reolink_aio, neolink, go2rtc, MediaMTX, Frigate, Scrypted, Kerberos, Rust crates, Flutter packages, licences |
| [Architecture and costs](2026-10-architecture-and-costs.md) | NAT traversal, control channel, WebRTC/TURN, storage math, push, geofencing, security, AWS costs |

---

## 1. The short answer

1. **A box in the home is unavoidable.** Every Reolink control and video
   interface is LAN-only. Reolink's app gets in from outside through a
   proprietary P2P relay that its terms forbid others to use, which has had
   cleartext-video CVEs, and which even Reolink's own new CLI leaves out. The
   only things a camera can send to an outside server are webhooks (newer
   models, not behind an NVR), FTPS uploads and email: alerts and files, never
   live view or control. Every competitor has the same constraint: Angelcam's
   box, Eagle Eye's bridge, Scrypted's server, Agent DVR, Kerberos' agent.
2. **So camlink is two programs plus a phone app:**
   - a **hub**: a small Rust program on anything always-on at home (Pi, NAS,
     PC, Home Assistant box, later an old Android phone or a box we sell);
   - the **Flutter app**, which pairs with the hub;
   - tiny **hosted helpers** that only connect the two.

   The hub talks to cameras through pluggable **drivers** (Reolink first,
   then ONVIF and generic RTSP), streams to phones over WebRTC, runs Home/Away,
   records to the user's own storage and sends alerts.
3. **That fits an open-source hub with no subscription:**
   - Everything that touches video runs on the user's hardware, so a free user
     needs little from us: a push relay and a connection broker that carry no
     video. Both have an open, self-hosted
     version (ADR 0017).
   - Bitwarden's self-hosted push relay and Home Assistant's companion-app
     relay (500 pushes per device per day) are working precedents.

4. **The model to copy is Home Assistant + Nabu Casa:** a free, open-source
   core (our hub), plus an optional paid cloud that adds convenience and
   funds the project.
5. **The gap is real.**
   - Reolink's app has **no geofencing**, which Reolink confirms and a forum
     moderator has requested for four years. Its Home/Away scenes work **only
     with a Reolink Home Hub**. Its P2P remote access is its top complaint.
   - NVR setups get no rich alerts, no snooze, and no jump to the event.
   - There is no open-source, mobile-first, multi-brand camera app with family
     Home/Away and your-own-storage.
   - Home Assistant + Frigate get closest, but they are a home-automation
     platform and an NVR, not a camera app for a family.

---

## 2. Existing solutions at a glance

| Solution | What it is | Open source? | Remote access | Price | Why it isn't camlink |
|---|---|---|---|---|---|
| **Reolink app + Reolink Cloud** | Official app | No | Reolink P2P (flaky) | App free; cloud events only, ~$3.49–6.99/mo | No geofence; scenes need a Home Hub; no BYO storage; Reolink-only; trackers in Android app |
| **Home Assistant + Reolink integration** | Home-automation platform; Reolink is a "Platinum" partner | Yes (Apache-2.0) | DIY, or Nabu Casa $6.50/mo | Free | Powerful but not a camera app; no 2-way audio; a platform to run and configure |
| **Frigate** | NVR with object detection | Yes (MIT) | DIY reverse proxy | Free (Frigate+ models paid) | Recording/detection box with a web UI; no mobile app, households or modes (0.18 adds "Profiles") |
| **Scrypted** | Camera hub/NVR; HomeKit Secure Video bridge | Core yes; NVR closed | Cloudflare quick tunnel | NVR $40/yr (4 cams) + $10/cam | Closed NVR; HomeKit-centric |
| **Agent DVR (iSpy)** | Windows/Linux VMS | No | Paid relay | Free local; remote $7.95–19.95/mo | Closed; desktop-first; subscription for remote |
| **Kerberos.io** | Agent + Vault + Hub | Agent MIT; Hub proprietary | WebRTC + MQTT | Hub €0 (5 cams) to €999+/mo | Aimed at enterprise; Hub closed |
| **Reolens** | Apple-only Reolink viewer | No | LAN/VPN only | Free | iOS 26+ only; no hub, alerts, modes or recording |
| **tinyCam / IPCams / Onvier** | Generic viewer apps | No | LAN, own hub (IPCams) | $4 once to ~$5/mo | Viewers; no households, modes or managed storage |
| **Angelcam / Camcloud / Ivideon** | BYO-camera clouds | No | Box or connector | $6–30/camera/mo | Subscription per camera, SMB-focused |
| **Synology Surveillance / UniFi Protect / Blue Iris** | NAS or console NVRs | No | Vendor relay / VPN | Licences or hardware | Tied to their hardware/OS |
| **Ring / Arlo / Eufy / Wyze / Nest** | Closed ecosystems | No | Their cloud | $3–20/mo | Their cameras only; benchmarks for features and pricing |

**Pieces we can reuse (all permissive licences):**

- **go2rtc (MIT):** a LAN media engine that turns Reolink FLV/RTSP into
  WebRTC for phones, with two-way audio on doorbells and snapshots. Embedded
  in Home Assistant and Frigate.
- **reolink_aio (MIT, Python):** the most complete Reolink implementation,
  "officially authorized by Reolink". Use it as the reference to port to Rust;
  no serious Rust crate exists.
- **MediaMTX (MIT):** recording and relaying.
- **Rust:** retina (RTSP), str0m / webrtc-rs (WebRTC), mp4-atom (fMP4).
- **Flutter:** flutter_webrtc (live view and talk, H.265 since 1.1.0), fvp
  (playback), native_geofence.

**Avoid:**

- **neolink and its forks:** AGPL-3.0 and dormant since Jan 2025.
- **GPL Reolink libraries** and **GPL FFmpeg builds**.
- **Bundling Reolink's `reolink-cli`:** its EULA forbids it without consent.

---

## 3. Product shape

### Principles

1. **Your hardware does the work.** Video goes camera → hub → phone and never
   through our servers, except when the user opts into relay.
2. **Our servers are never needed at home.** On the home network the app
   talks to the hub directly. If camlink's servers disappeared, LAN use would
   keep working, and a self-hosted relay would restore remote use.
3. **No account for the core.** Identity is the hub plus paired phones, with
   keys exchanged at pairing (QR on the LAN, invite links for family). The hub
   holds members and roles. An account is only for the optional cloud.
4. **Capabilities, not brands.** The app renders whatever a device declares it
   can do (PTZ, siren, talk, playback). No Reolink-specific screens, so a new
   driver lights up the UI without app changes.
5. **The hub is open source; the app and Camstead cloud are not**
   (ADR 0017).
   - Every camera driver and all camera-compatibility code lives in the
     open hub, and the app and cloud stay camera-agnostic.
   - The protocols are public, and the open self-hosted helper can replace
     our cloud for remote access and alerts.
   - People pay us for running the cloud and for the app's paid features.

### What's free and what's paid

Decided 2026-10-09 in ADR 0015 (free relay) and ADR 0016 (plans); today's
plans, limits and prices are in `contracts/plans.md`.

**How others do it** (checked 2026-10-09):

- **Reolink:** remote live view is free, with no published cap. When P2P
  fails, Reolink's servers relay the video. A Reolink moderator says relayed
  streams start in Fluent (low quality); Clear can be picked but falls back to
  Fluent ([forum](https://community.reolink.com/post/24934)).
- **Ring:** live view, alerts and two-way talk work without a plan; history
  needs one
  ([Ring](https://ring.com/support/articles/lw54x/comparing-ring-home-plans)).
- **Nest, Arlo, Eufy and Wyze:** live view is free too. Their plans sell
  history, AI and retention.

**So remote live view has to feel free.** Everything local is free, and so are
P2P video and push alerts through Camstead cloud. Plans sell what costs money
every month: relay beyond the free allowance, backups, history and cloud
recording. People who run their own helper, TURN server or VPN need no plan.

**What a relay allowance buys** (Standard 0.5–1 Mbps, HD 3–6 Mbps). Only
phones whose network blocks P2P (about 1 in 5) use it; everyone else never
touches it.

| Allowance | Standard | HD |
|---|---|---|
| Free, 1 GB | 2–4 h (about 130–270 one-minute looks) | 20–45 min |
| Lifetime Plus, 5 GB | 11–22 h | 2–4 h |
| Plus, 20 GB | 44–89 h | 7–15 h |
| Extra relay, +25 GB | 55–110 h | 9–18 h |

**What a plan can't include:** unlimited HD relay (watching HD over the relay
an hour a day is 40–80 GB a month), or relaying all video by default through
an SFU, which costs 5–15 times what P2P does.

**What cloud recording stores** (one camera, 30 days, at the test E1 Pro's
bitrates: main 3 Mbps, sub 1 Mbps; clips of 25 s):

| Plan | Stored |
|---|---|
| Sub-stream event clips, 50 a day | ~5 GB |
| Main-stream event clips, 50 a day | ~14 GB |
| Main-stream event clips, 200 a day (busy street) | ~56 GB |
| Sub 24/7 plus main-stream event clips | ~340 GB |
| Main 24/7 | ~1 TB, and as much home upload a month |

**Later, where store rules allow:** a web checkout. ADR 0110 (2026-10-26)
decides it: Stripe Checkout for the desktop app and the website; phones keep
store billing.

### Why the hosted helpers are needed even for free users

- **Push notifications.**
  - iOS pushes can only be sent with the App Store app's APNs key, and FCM
    with its Firebase project. Neither can ship inside an open-source hub.
  - So the official apps get pushes through a **push relay** we run. The hub
    registers once and gets a relay token. The payload is end-to-end encrypted
    to the phone and decrypted in the Notification Service Extension, so we
    never see event contents.
  - Bitwarden (self-hosted servers use "Installation ID + key" against its
    relay) and Home Assistant (free relay, 500 pushes per device per day) work
    exactly this way.
  - The app is closed (ADR 0017), so self-builders can't swap in their own
    APNs/FCM keys. The official app also takes UnifiedPush/ntfy on Android.
- **Remote connection setup (rendezvous).**
  - To reach the hub from outside, the phone and hub swap WebRTC offers
    through a broker. The hub keeps one idle outbound connection to it.
  - The broker carries ~30 small messages per session and no video. API
    Gateway forces a reconnect every 2 hours.
  - Messages are signed with the keys pinned at pairing. A compromised broker
    therefore can't swap in its own WebRTC fingerprints and intercept video.
  - It's self-hostable.

---

## 4. Architecture

```
 HOME NETWORK                                              CAMLINK HELPERS (free; self-hostable)
┌──────────────────────────────────────────────┐          ┌─────────────────────────────────────┐
│ Reolink cams / NVR / Home Hub, ONVIF cams    │          │ rendezvous: signaling broker        │
│   ▲ HTTP API, RTSP/FLV, Baichuan, ONVIF      │  outbound│   (pairing keys sign every message) │
│   │                                          │ ◀──WSS──▶│ push relay → APNs / FCM             │
│ camlink-hub (Rust, MPL-2.0, open source)     │          │   (E2E-encrypted payloads)          │
│  ├ drivers: reolink · onvif · rtsp · ext/*   │          │ STUN                                │
│  ├ media engine (native Rust)                │          └─────────────────────────────────────┘
│  ├ event bus → rules → mode engine           │          CAMLINK CLOUD (closed, optional)
│  ├ recorder → storage sinks:                 │          ┌─────────────────────────────────────┐
│  │   disk · NAS · S3/R2/B2/MinIO · SD index  │          │ accounts · encrypted config sync    │
│  ├ local API (HTTPS + WS, OpenAPI)           │          │ TURN credentials (Cloudflare)       │
│  ├ MQTT bridge (Home Assistant discovery)    │          │ notification history / thumbnails   │
│  └ members, roles, audit log, pairing keys   │          │ Rust Lambdas · DynamoDB · S3        │
└───────────────┬──────────────────────────────┘          └─────────────────────────────────────┘
                │ WebRTC: LAN direct │ P2P via STUN (~80%) │ TURN relay (cloud or BYO) │ BYO VPN
                ▼
        camlink app (Flutter, iOS + Android; closed): grid · live · PTZ · talk · timeline · modes · geofence
```

### What we'd have to build

| # | Component | What's in it | Reuse | Size |
|---|---|---|---|---|
| 1 | **Hub core** (Rust) | Device registry, capability model, event bus, rules and mode engine, scheduler, members/roles/audit, pairing and keys, config store (SQLite), local HTTPS + WebSocket API, LAN discovery | Rust, axum | L |
| 2 | **Reolink driver** | HTTP API client: pooled token, `GetAbility`, PTZ, snapshot, siren, lights, arming toggles, SD search/download. Stream URLs (FLV ≤5 MP, RTSP for H.265 4K). Events: Baichuan TCP push, falling back to polling. Hub scenes. NVR/Hub channel model. Firmware quirks table | reolink_aio as the behavioural reference (MIT; no copying of AGPL neolink) | L |
| 3 | **ONVIF + generic RTSP drivers** | Profile T media/PTZ/events, WS-Discovery; "RTSP URL only" for anything else | onvif-rs (MIT), easy_onvif | M |
| 4 | **Media engine** (native Rust, decided 2026-10-04) | One binary, no go2rtc sidecar: RTSP ingest (retina), WebRTC out (str0m), one camera connection per stream shared by all viewers and the recorder. Keeps the last GOP in memory so a new viewer gets a picture in ~0.3 s. Reconnects on camera reboots and Wi-Fi drops; marks timestamp jumps so the recorder starts a new segment. Snapshots, ONVIF backchannel talk; Baichuan video later as a fallback for cameras whose RTSP is poor | go2rtc (MIT) as a behaviour reference only | L |
| 5 | **Recorder + storage sinks** | Event clips with pre-roll; optional 24/7. 1-minute fMP4 chunks (copy, no transcode). Retention; time index; HLS playlists for playback; SD-card backfill. Sinks: disk, SMB/NFS mount, S3-compatible, WebDAV/SFTP | ffmpeg (LGPL build) or MediaMTX at first; mp4-atom later | L |
| 6 | **Hosted helpers** | Rendezvous (WebSocket, signed messages), push relay (direct APNs HTTP/2 + FCM v1, rate limits, E2E payloads). One Rust codebase that runs as Lambdas *and* as a single self-host binary/Docker image | `make local` (all routes on one port); call APNs/FCM directly instead of SNS | M |
| 7 | **Flutter app** | Pairing (QR/invite); multi-home; capability-driven grid and camera view; WebRTC live (sub default, HD tap); PTZ; talk; snapshots; event list and timeline playback; modes; geofencing; members/roles; storage and driver settings; rich notifications (iOS Notification Service Extension, Android BigPicture); widgets; quick tiles | The app architecture (BLoC, go_router, drift, design tokens, golden tests, Patrol e2e) | XL |
| 8 | **Home/Away** | Household state machine on the hub (Away when everyone's out, Home when anyone arrives, debounce, expiring overrides, schedules). Geofence events from phones; Wi-Fi presence (the hub sees phones on the LAN); iOS Shortcuts. Per-camera mode actions: push, record, siren, spotlight, privacy mask / PTZ privacy position, Reolink Hub scenes | — | M |
| 9 | **camlink cloud** (optional) | Accounts; end-to-end encrypted config backup (ciphertext only, so we can never read camera passwords); account-based sharing; TURN credentials; notification history; IAP verification | Our own auth (ADR 0002) and purchase verification | M |
| 10 | **Packaging and ops** | Docker (amd64/arm64), Home Assistant add-on, Synology/Unraid templates, Windows/macOS/Linux binaries, signed releases and auto-update, SBOM. Later an Android "old phone" hub and a pre-flashed box | Codemagic for iOS | M |
| 11 | **contracts/** | Hub API (OpenAPI), driver protocol, signaling and push payload schemas, with fixtures tested in Rust and Dart | `contracts/` + fixtures | S |

Sizes are relative (S < M < L < XL), not estimates. The app and the Reolink
driver are the long poles.

### Key technical decisions this research supports

| Area | Decision | Why |
|---|---|---|
| Reaching cameras | Hub on the LAN, outbound only | The only legal, reliable option ([interfaces §4](2026-10-reolink-interfaces.md#4-p2p--uid-remote-access)) |
| Reolink control | HTTPS CGI API first; Baichuan in the hub only for push events, scenes, talk and battery cams | Documented API; Baichuan is proprietary and changing (v20 → v30) |
| Camera connections | Hub is the camera's **only** client and restreams | Cameras allow 2 Clear + 10 Fluent viewers and a capped number of logins; Home Assistant warns of dropouts |
| Live video | WebRTC; sub-stream (H.264) by default, HD on tap; P2P first, then TURN | Video costs us nothing when P2P works, little when relayed; H.265 support varies by phone |
| Control and signaling | One outbound WebSocket from hub to rendezvous; the LAN API when at home | Simple, self-hostable. Revisit IoT Core (X.509 identity, no 2-hour drop) if the hosted fleet grows |
| Push | Direct APNs/FCM from our relay, payloads E2E-encrypted to the phone | Free, immediate dead-token feedback; we never see event contents |
| Recording | On the user's storage; 1-minute fMP4 chunks; no transcoding | 2-second segments cost ~30× more in S3 PUTs; a Pi 5 has no hardware encoder |
| Arming | Hub filters events by mode **and** reconciles camera settings (push, siren, record, light) | Works on every model; deterrence works even if the hub is offline |
| Discovery | On the hub (Reolink UDP 2000/3000, ONVIF WS-Discovery, DHCP), never the phone | iOS needs Apple's multicast entitlement; Android 17 adds ACCESS_LOCAL_NETWORK |
| Home Assistant | MQTT bridge with HA discovery; hub can use an existing go2rtc/Frigate restream as its source | Many Reolink owners already run HA/Frigate; avoids fighting over camera connections |

---

## 5. Making it easy to add other devices

This is what lets the community extend camlink.

### The capability model

A driver exposes **devices**. A device has **channels** (an NVR or Home Hub
has many; a camera has one). Each channel declares capabilities at runtime,
as Reolink's `GetAbility` does:

| Capability | Methods (sketch) |
|---|---|
| `Streams` | `list() -> [StreamProfile {id, codec, resolution, bitrate}]`, `source(id) -> MediaSource` |
| `Snapshot` | `jpeg(size)` |
| `Ptz` | `move(dir, speed)`, `zoom`, `stop`, `presets()`, `goto(preset)`, `patrol(on)` |
| `Talk` | `open() -> AudioSink {codec}` |
| `Siren`, `Light`, `Ir`, `PrivacyMask` | `set(state)` |
| `Events` | `subscribe() -> stream<Event {kind: motion/person/vehicle/animal/package/visitor/..., zone, ts}>` |
| `Recordings` | `search(range)`, `source(clip) -> MediaSource`, `download(clip)` (SD/NVR playback) |
| `Arming` | `apply(ModeActions)`: device-side switches (push, record, siren, FTP) |
| `Battery`, `Doorbell`, `Chime` | status and controls |

**`MediaSource` is the boundary that keeps drivers simple:**

- A driver returns either a URL (`rtsp://`, `rtmp://`, `http-flv://`, `http://` MJPEG)
  or a packet stream for proprietary protocols.
- The media engine handles restreaming, WebRTC, snapshots from video, and
  recording.
- So driver authors never touch WebRTC, recording or the app.

### Three ways to add a device

1. **No code: generic ONVIF / RTSP.** Enter a URL or let ONVIF discovery fill
   it in. Covers most cameras for live view, snapshots and basic PTZ/events on
   day one.
2. **Built-in Rust driver.** A crate in `hub/drivers/<brand>/` implementing
   the traits, behind a Cargo feature, with a fixtures-based test kit (recorded
   HTTP/RTSP exchanges, as Home Assistant's tests do). Best performance, ships
   in the release.
3. **External driver process.** The hub launches or connects to a process
   that speaks the **camlink driver protocol** (JSON-RPC over stdio or a
   WebSocket, specified in `contracts/`), in the style of LSP or Terraform
   providers.
   - Authors can use any language; e.g. a 200-line Python driver around an
     existing Tapo, Wyze-bridge or Hikvision library.
   - Crashes stay isolated, and drivers can be versioned and shipped
     independently.
   - **WebAssembly plugins** were considered and deferred: WASI sockets are
     still immature for RTSP, raw TCP protocols and media throughput.

Sequence: (1) and the built-in Reolink driver in the MVP; the external
protocol by v1.0, once the trait surface has settled against two real drivers
(Reolink, ONVIF).

### The same idea for storage and notifications

- **`StorageSink`** (`put_segment`, `list`, `url_for`, `delete`, `usage`):
  local disk, mounted SMB/NFS, S3-compatible (S3, R2, B2, Wasabi, MinIO,
  Synology C2), WebDAV, SFTP. Credentials stay on the hub.
- **`Notifier`:** the camlink push relay, UnifiedPush/ntfy, MQTT, webhook,
  email.
- **Automation:** an MQTT bridge with Home Assistant discovery, plus outbound
  webhooks, so people can wire camlink into anything without forking it.

---

## 6. Open source: licence, name and project hygiene

- **Licence (since 2026-10-25, ADR 0105): MPL-2.0 for the hub and the
  app, AGPL-3.0-only for the cloud**, sign-off only (no CLA); the driver
  SDK, driver kit, sample driver and contracts stay Apache-2.0. ADR 0104
  (AGPL everywhere with a CLA) lasted a day. The reasons below are the
  earlier choice, Apache-2.0 (ADR 0001, 0017, 0026); ADR 0105 answers
  them.
- **Earlier: Apache-2.0 for the hub** (its drivers, the contracts, the
  driver SDK and the self-hosted helper). The app and Camstead cloud are
  closed (ADR 0017, replacing "Apache-2.0 for everything").
  - It includes a patent grant.
  - It's friendly to companies, and camera makers might contribute drivers.
  - It sits well with the App Store. GPL clashes with Apple's terms; VLC was
    pulled from the App Store in 2011 over exactly this.
  - All the components we plan to reuse are MIT/Apache/BSD.
  - **Rejected alternative: AGPL.** It would stop closed hosted forks, and
    would technically let us reuse neolink's Baichuan code. But it scares off
    contributors and companies, complicates App Store distribution, and
    neolink is dormant anyway.
  - Use DCO sign-offs (no CLA needed with Apache-2.0).
- **Keep the brand as a trademark** while the code stays open, as Home
  Assistant/Nabu Casa and Bitwarden do. Forks that ship to stores must rename.
  Only builds we publish use the official push relay and cloud.
- **Name: "camlink" is risky as a public brand.**
  - Elgato (Corsair) sells the well-known **Cam Link** camera capture line
    ([Cam Link 4K](https://www.elgato.com/us/en/p/cam-link-4k)).
  - "Camera Link" is an industrial camera interface standard.
  - Several GitHub projects are already called CamLink.
  - We couldn't confirm the USPTO registration details. Run a proper trademark
    search before naming the store listing, and keep `camlink` as the
    codename until then.
- **Reolink's name:** never in the app name or icon (App Store 4.1/5.2.1).
  Use "Works with Reolink cameras" in plain text plus "not affiliated with
  Reolink".

  - Precedents for LAN integrations: Home Assistant's Platinum partnership
    (Apr 2025), reolink_aio
    being "officially authorized", and Reolink's own LAN `reolink-cli` with an
    MCP server (Jul 2026).
- **Security for an open-source camera project:**
  - `SECURITY.md` and a disclosure address; signed releases with an SBOM;
    `cargo deny` / `cargo audit` in CI.
  - Treat the LAN as hostile: Reolink has a long CVE history, so never ask
    users to forward ports.
  - The **EU Cyber Resilience Act** requires reporting actively exploited
    vulnerabilities from 2026-09-11, with full obligations from 2027-12-11.
    Open source supplied outside a commercial activity is exempt, but selling
    a cloud tier may bring the hub into scope.
- **Repo layout:** one monorepo while the repo is private
  (`hub/`, `app/`, `cloud/`, `contracts/`, `docs/`). Before the first
  public push it splits (ADR 0017): a public hub repo (`hub/`,
  `contracts/`, the self-hosted helper and its crates) and a private repo
  for the app, the cloud and the plan.

---

## 7. Legal and store must-dos

1. **Never use Reolink's P2P relay or cloud.** Reolink's terms forbid it, and
   App Store 5.2.2 requires authorization for third-party services. Talking
   locally to cameras the user owns is the safe path.
2. **No face recognition in v1.**
   - Illinois BIPA damages are $1,000–5,000 per person.
   - Ring blocks Familiar Faces in IL, TX and Portland.
   - 2026 class actions target bystander face scanning.
3. **Audio off by default**, with a notice for the ~11 states that require
   all-party consent to record.
4. **Geofencing.**
   - Treat precise location as sensitive (CCPA/CPRA).
   - Apple: "Always" location must be justified (5.1.5).
   - Google Play: background location needs a declaration and a ≤30 s video.
   - Geofencing is no longer a valid reason for a location foreground
     service (announced 2026-04-15, at least 30 days to comply, so already in
     force), so use the Geofence API
     ([Play policy](https://support.google.com/googleplay/android-developer/answer/16926792?hl=en)).
   - Geofence events go phone → hub (or the rendezvous). In the free tier our
     servers keep no location history.
5. **iOS:** keep discovery on the hub to avoid needing the multicast
   entitlement; one Local Network prompt for LAN mode. Request **Critical
   Alerts** (home-security intrusion qualifies; Home Assistant has it) for
   Away-mode alarms; use **Time Sensitive** otherwise.
6. **Terms:** not a monitored alarm or life-safety service; no guarantee of
   delivery. Never claim "end-to-end encrypted" unless it literally is: NY's
   attorney general fined Eufy $450k over false encryption claims.
7. **Lessons from Ring and Wyze for the hosted pieces:**
   - Ring's FTC order followed staff access to customer video. Our design
     leaves staff no access because video never reaches us.
   - Wyze leaked thumbnails across accounts through a cache. So: authorization
     on every read, and per-household keys in the cloud tier.

---

## 8. Phased plan

| Phase | Ships | Done when |
|---|---|---|
| **0. Spike (with the test camera)** | Identify the model and firmware; open HTTPS/RTSP/ONVIF over Baichuan (or by hand in the Reolink app as a shortcut); test the HTTP API (Snap, PtzCtrl, GetAbility, SetPushV20), the webhook, Baichuan push (reading reolink_aio), and RTSP → WebRTC on the LAN (done with go2rtc as a stand-in on 2026-10-04) | A phone shows live sub-stream video in under 2 s and fires the siren; a motion event reaches a test script in under 1 s |
| **1. MVP: LAN + remote P2P** | Hub core + Reolink driver + native Rust media engine; pairing; app grid/live/PTZ/snapshot/siren/light; events list with snapshots on the hub; push via relay; rendezvous; manual Home/Away; Docker + HA add-on | It can be used daily instead of the Reolink app, at home and away, on iOS and Android |
| **2. Family & recording** | Members/roles/invites, audit log; geofenced Home/Away with household logic + schedules + Wi-Fi presence; recorder with disk/NAS/S3 sinks; timeline playback; SD-card playback; multi-home | Two phones arm and disarm automatically by presence; a week of event clips plays back from a NAS or bucket |
| **2b. Self-hosted remote access** (2026-10-08) | Remote use without the paid cloud, two ways: **(a) own VPN**: the hub advertises extra addresses (Tailscale/WireGuard) in pairing links, the app tries them like LAN addresses, no helpers involved; **(b) self-hosted helpers**: the cloud's rendezvous + push relay + TURN (coturn) as one Docker image / binary with no AWS, accounts or billing, push through the self-hoster's own FCM/APNs keys or UnifiedPush/ntfy; the hub and the app take the helper URL as a runtime setting (today a build-time flag). Docs for a VPS, a home machine behind a tunnel, and a Raspberry Pi; never a router port forward by default | A phone on cellular sees live video and gets alerts through helpers the owner runs, with Camstead's servers unreachable; another through Tailscale alone |
| **2c. Shared cameras & app lock** (2026-10-08) | **Camera groups**: named groups like folders ("Outside", "Garage"); a camera can sit in several; the grid shows them as sections. **Scoped sharing**: an invite (one-time link or QR, expires, works away from home through the rendezvous or route 2b) gives a role and a scope (every camera, some groups, or some cameras); the hub enforces it on every camera route, live session, event, clip and push; the owner edits or revokes a member's access at any time, and a camera added to a shared group is shared with it. **App lock**: PIN, pattern (Android) or Face ID / Touch ID / fingerprint; locks after a chosen time in the background, blurs the app switcher, can hide snapshots on the lock screen; on-device only, the PIN kept hashed in secure storage | A second phone invited to "Outside" sees only those cameras in live view, events and alerts, and loses them the moment access is revoked; the app opens only after Face ID or the PIN |
| **2d. Easy start** (2026-10-09) | **First run asks "Hub" or "Cloud"** (ADR 0014). "Hub" (recommended) is pairing a hub; **"Cloud"** is the no-hub setup ("Just this phone" + Camstead cloud, account required): the app talks to the cameras itself through the hub's open driver crates, embedded as a native library (Rust through FFI; no drivers in Dart, ADR 0017); passwords stay in the phone's Keychain or Keystore; live view, PTZ, siren, light, settings and SD playback work at home; remote viewing is an opt-in through the camera's own Reolink UID/P2P, labelled "uses Reolink's servers"; **alerts and clips through the Camstead cloud**: the app sets the camera to send its webhook (newer models), email (any model) or FTPS uploads straight to a per-camera cloud address, which pushes to the phone, with no camera password in the cloud; moving to a hub later is one tap. **New cameras:** scan the sticker QR (UID) or tap a camera found on the network; Wi-Fi over Bluetooth where the model supports it, else a Wi-Fi QR shown to the lens, or Ethernet; a generated strong password; cloud features turned off unless remote-by-UID was chosen. **Discovery:** Reolink LAN broadcast, port scans, ONVIF WS-Discovery; hubs over mDNS and Bluetooth. Protocols implemented clean-room from our own captures, never from neolink's (AGPL) code or docs (ADR 0012). All of this camera code (setup, discovery, event parsing for webhooks, emails and FTPS) lives in the hub crates; the cloud's hubless ingest calls them (ADR 0017) | A non-technical tester sets up a factory-reset camera in under 2 minutes, typing only the Wi-Fi password; a phone-only setup shows live video over cellular through the UID opt-in and gets a person alert with the app closed |
| **2e. Camstead cloud by default** (2026-10-09) | Deploy the hosted helpers at **mycamstead.com** (rendezvous + push relay; Lambda + API Gateway + DynamoDB). A fresh hub stays local until its owner's first setup in the app, whose "Away from home" step preselects **Camstead cloud** (free remote video and alerts, no account) over "Home only"; "Your own helper" under Advanced; changeable in Settings → Hub; `--cloud-url`/`--no-cloud`/add-on options override. One helper URL serves both APIs (`GET /v1/helper` names the rendezvous). Free relay allowance: decided, built in 2f (ADR 0015) | A fresh hub and phone: the owner taps through setup without typing a URL, then on cellular gets live video and an alert through mycamstead.com |
| **2f. Free relay allowance** (2026-10-09) | Camstead cloud issues Cloudflare TURN credentials tagged with the hub's id, only for sessions the hub accepted. Free homes get **1 GB a month** of relay (Standard by default; HD allowed, counting against the same 1 GB). Usage is read from Cloudflare's analytics at least hourly, with a warning at 80%. At the cap, live video over the relay pauses until the 1st, while alerts, events, snapshots and controls keep working within a small control budget; the app says "Relay limit reached". A monthly budget guard in SSM pauses free relay for everyone. The quota logic takes per-home and per-account allowances, so phase 4a only adds paid ones (ADR 0015) | A phone on a network that blocks P2P gets live video through the relay; a hub past 1 GB gets the limit message, not a spinner, and can still switch modes from away, while home use keeps working |
| **3. Open the ecosystem** | ONVIF + RTSP drivers; external driver protocol + SDK + docs; MQTT/Home Assistant bridge; doorbell talk; NVR + Home Hub channels; **split the repo and publish the hub** (superseded by ADR 0026: the whole repo goes public after the security audit, via `tools/publish_history.sh`; the plan was ADR 0017: a public hub repo with `hub/`, `contracts/` and the self-hosted helper with its crates (`domain`, `platform`, `rendezvous`, `relay`), history filtered and privacy-checked; app and cloud in a private repo that depends on the public crates); contributor guide | A non-Reolink camera works without code; a sample external driver passes the driver test kit; the public repo builds and passes `make check` alone, and the private repo builds against it. **Since ADR 0026 (2026-10-12) everything is open: one public repo, so the last two become "the published history passes `make check` from a fresh clone".** **Met 2026-10-12** (`docs/STATUS.md`) |
| **4a. Accounts and Plus** | Accounts (Apple, Google, email code; optional for local and free remote, required for purchases, the no-hub Cloud setup and restore), hubs linked to the owner's account (rejoin as owner from the home network after a reinstall), camera claims (a camera belongs to one home: ask the owner, or take over after a factory reset with the previous owner emailed) (ADR 0014). **Plans (ADR 0016):** Plus (monthly, yearly, one free month) and Lifetime Plus (one-time, 5 GB of relay a month, Founder price at launch) with 20 GB of relay per account for Plus, encrypted hub backup and restore, settings sync, cloud alert history (30 days) and higher alert limits; Extra relay (25/50/100 GB a month); relay top-ups (10 GB, never expire). IAP with the account id on every purchase, server checks and store notifications, grace period and account hold, "Restore purchases", "Get more" at the relay limit, and the downgrade rules for when a plan ends | A new phone restores all homes and the subscription from a login after a reinstall; a second account can't add a claimed camera without the owner's approval or a factory reset; buying Plus or a top-up at the relay limit restores live video within a minute; a refunded purchase drops back to Free with nothing local lost |
| **4b. Cloud recording** | The per-camera plan builder (main, sub or both; 24/7, events or a schedule by hours, days or Home/Away mode; retention per stream) with the price shown live from the recorder's real bitrates; one store product per price point, edits as upgrades or downgrades; the hub uploads to our bucket like any S3 target; hubless cameras upload over FTPS; clips stay 30 days after a plan ends (ADR 0016) | Changing a camera's plan changes the price before purchase and the stored bytes after; a lapsed plan stops uploads and the hub returns to its own storage, with old clips still downloadable |
| **Later** | Native Rust media engine (talk on all models, single binary); Android hub app; pre-flashed box; event-clip cloud backup; local AI search (or a Frigate integration); Apple TV/Watch/widgets; HomeKit or Matter 1.5 bridge | — |

---

## 9. Risks

| Risk | Mitigation |
|---|---|
| Reolink firmware/API drift; Baichuan v20→v30 | Driver behind traits, per-model quirks table, GetAbility-driven features, track reolink_aio releases |
| Camera connection limits (2+10 viewers, capped logins) | Hub is the only client, one pooled token, always Logout, consume an existing Frigate/go2rtc restream when present |
| Hub install friction | HA add-on and Docker first (where Reolink enthusiasts already are); desktop binaries; later the Android hub and a box |
| Building our own media engine (WebRTC, RTSP quirks, reconnects) | Mature Rust crates (retina, str0m); go2rtc and reolink_aio as behaviour references; a soak-test harness from day one |
| H.265 playback on phones | Sub-stream H.264 by default; HD tap uses H.265 only where the device decodes it |
| Battery and LTE cameras | Battery via Home Hub/NVR (supported); direct battery = snapshots only for now; LTE unsupported (no local interfaces) |
| Free-tier hosting cost at scale | Helpers carry no video; rate limits; self-host option; funded by cloud subscribers |
| Store review (background location, Critical Alerts, Local Network) | Geofence API, honest disclosures, discovery on the hub, apply for entitlements early |
| Name/trademark conflict | Trademark search before public launch; codename until then |
| Security reputation (it's a camera product) | No port forwarding, keys pinned at pairing, E2E push payloads, signed releases, SECURITY.md, an audit before 1.0 |

---

## 10. Answers and open questions

### Answered (2026-10-04)

| Question | Answer | What it means |
|---|---|---|
| Camera | **Reolink E1 Pro**, 5 MP indoor Wi-Fi pan/tilt ([Amazon B07THQDSBD](https://www.amazon.com/dp/B07THQDSBD), [specs](https://reolink.com/product/e1-pro/)) | See "The test camera" below |
| Hub hardware | A desktop PC now, maybe a Raspberry Pi | Develop the hub on the PC. A Pi 4/5 is the always-on target: fine for passthrough video, but no transcoding (the Pi 5 has no hardware encoder). Remote use and alerts only work while the hub machine is on. |
| Working with Reolink | **LAN only** | Stick to LAN interfaces the user owns (HTTP API, RTSP/FLV, ONVIF, Baichuan in the hub only); never the P2P relay. Keep "Reolink" out of the name. |
| Media engine | **Our own, in Rust, from the start; no go2rtc** | go2rtc was only a stand-in for the Phase 0 tests. Our engine must do what go2rtc doesn't: keep the last GOP so live view starts at once, and treat camera reboots and Wi-Fi drops as normal. The test E1 Pro sub stream was set to a keyframe every 1 s (was 4 s), which caps the freeze after packet loss at 1 s, because RTSP cameras can't send a keyframe on request. Main stays at 2 s, because it's the recording stream. See module 4 in §5. |
| Cloud recording plans | **Fully customizable, not fixed tiers** | Each camera gets its own plan: main stream, sub stream or both; 24/7, events only, or a schedule (which hours or days, and by Home/Away mode); retention per stream (for example, main 7 days and sub 30 days); storage backend. The app shows the monthly price live as the user changes options. The price comes from bytes stored and uploaded, so the recorder must report real per-stream bitrates. Measured on the test E1 Pro (main 3 Mbps, sub 1 Mbps), 30 days: sub 24/7 plus main-stream event clips ≈ 346 GB; main 24/7 ≈ 1 TB. |
| Free relay (2026-10-09) | **Yes, a small allowance; more with a plan** | Free homes on Camstead cloud get 1 GB a month of relay for networks that block P2P (Standard by default, HD allowed). Plus includes 20 GB, Lifetime Plus 5 GB, and Extra relay and top-ups sell more (ADR 0015, ADR 0016). |
| Plans and prices (2026-10-09) | **As in ADR 0016** | Plus $1.99/mo or $19.99/yr with one free month and 20 GB of relay; Lifetime Plus $79.99 ($59.99 for Founders: the first 1,000 buyers or 90 days) with 5 GB of relay and no recording; Extra relay (25/50/100 GB for $2.49/$4.99/$9.99); top-ups 10 GB for $0.99; cloud recording from $1.29 a camera (§3, ADR 0016). |

### The test camera: Reolink E1 Pro

- **Standalone CGI (HTTP API), RTSP and ONVIF all supported**, no Hub or NVR
  needed. The plain E1 and E320/E321 need a Hub; the E1 Pro doesn't
  ([Reolink matrix](https://support.reolink.com/articles/900000617826-Which-Reolink-Products-Support-CGI-RTSP-ONVIF/)).
  It's in Home Assistant's tested models list.
- **Only 4 viewers at once** (2 Clear + 2 Fluent), versus 12 on most models
  ([Reolink](https://support.reolink.com/articles/360008742233-How-Many-Online-Users-can-Live-View-the-Camera-at-the-Same-Time/)).
  The hub must hold one connection per stream and restream it. While testing,
  the Reolink app, a browser tab and the hub together can use up the limit.
- **Streams:** 5 MP main at 20 fps, 2,048–5,120 kbps (default 3,072); sub at
  10 fps, 128–1,024 kbps (default 1,024). The Amazon listing says 3K
  2560×1920 and Reolink's page 2880×1616, so the resolution depends on the
  hardware revision. At ≤5 MP, Frigate recommends HTTP-FLV as the source.
  Check which codec it uses (likely H.264) in Phase 0.
- **Controls:** pan 355°, tilt 50° (PTZ without zoom), pan-only auto
  tracking, two-way audio, microSD up to 512 GB (SD playback through the
  API), person/pet/baby-cry detection.
- **No webhook:** the E1 Pro isn't on Reolink's webhook list, so events come
  through the hub (Baichuan TCP push, ONVIF, or polling `GetMdState` /
  `GetAiState`).
- **Two-way audio** probably needs Baichuan (Reolink's app path); check
  whether it exposes an ONVIF/RTSP audio backchannel. If not, talk moves after
  the MVP.
- **New firmware often ships with HTTP/RTSP/ONVIF switched off.** The user
  doesn't need the Reolink app to fix this:
  - Port 9000 (Baichuan) is always on, because it's how Reolink's own app
    connects.
  - reolink_aio logs in there with the camera password, reads the port
    states (Baichuan cmd 37), and switches HTTPS, RTSP and ONVIF on (cmd 36)
    when they're off. It then waits ~5 s for the HTTP server to start
    (`api.py` login fallback and `baichuan.py` `get_ports` /
    `set_port_enabled`, read 2026-10-04).
  - The hub's onboarding does the same: find the camera on the LAN, ask for
    its password once, open the ports, and continue over HTTPS.
  - The only Reolink-app step left is the camera's first Wi-Fi setup, which
    needs a person.

### Still open

1. **Licence of the hub:** Apache-2.0. ADR 0017 needs it: the closed app
   embeds the hub's crates, which AGPL would forbid without a CLA. *Answered
   by ADR 0105 (2026-10-25): MPL-2.0 for the hub and the app, AGPL-3.0-only
   for the cloud, the driver kit and contracts Apache-2.0, no CLA.*
2. **Name:** "mycam" was the first idea (2026-10-04). It is taken in the same
   category on both stores: "MyCam View" (a camera-monitor viewer on iOS and
   Google Play), "Mycam" by Hsmartlink (an IP-camera app) and "MyCam Pro" (an
   IP-camera viewer) ([App
   Store](https://apps.apple.com/us/app/mycam-view/id884063251), [Google
   Play](https://play.google.com/store/apps/details?id=com.rdi.mycamview&hl=en_US)).
   Either "camlink" or "mycam" works as an internal codename; the store brand
   needs a distinctive, searched name.

   Names checked 2026-10-04 with quick web and store searches (not a
   trademark search):

   | Name | Result |
   |---|---|
   | FreeCam | Taken: iSpring's Free Cam screen recorder, the open-source "Free Camera" Android app, a FreeCam set-top-box tool. "Free cam(s)" is also a dominant adult-webcam search term, which is bad for store search and for a family security product. |
   | Nightjar | Taken: a camera-alert platform (Nightjar IQ + TrailGuard cameras) |
   | Ocelli | Too close: Sony OCELLUS (camera tracking), Ocelli CCTV distributor |
   | Hearthcam | Too close: the Hearth Display family app |
   | **Camstead** ("cam" + "homestead") | No camera or app conflict found; a UK housebuilder (Camstead Homes) and a video-editing app spelled "Camsted" |
   | **OwnCam** ("own your cameras") | No exact app found; near "OpenCam" (a privacy security-camera app on iOS) and "OurCam" |
3. **Web checkout** where store rules allow. *Answered by ADR 0110
   (2026-10-26): Stripe Checkout on the desktop and the website, phones on
   store billing.*
4. **Open-source scope:** *answered by ADR 0026 (2026-10-12): all of it is open.*
