# Reolink interface surface for camlink

Date: 2026-10-04. Part of the camlink research set; the synthesis is in
[`2026-10-camlink-research.md`](2026-10-camlink-research.md). The webhook
model list and NVR exclusion, and the reolink-cli claims, were re-checked
against the primary pages on 2026-10-04.

## Summary

- **Nothing reaches a camera from the internet without a device on the user's
  network.** Every supported control and streaming interface is LAN-only:
  HTTP/CGI API, RTSP, RTMP, HTTP-FLV, ONVIF, Baichuan. Remote access in
  Reolink's app uses a proprietary UID/P2P relay that Reolink keeps to itself;
  even Reolink's new official CLI leaves it out of public builds.
- **Only three paths go from the camera straight to a cloud server:** HTTP
  webhooks (newer models and firmware), FTP/FTPS upload of clips and
  snapshots, and SMTP email. All are alert or storage paths; none gives live
  view or control.
- **New in July 2026:** Reolink published an official, LAN-only `reolink-cli`
  with a local HTTP gateway and an MCP server, speaking the native protocol on
  port 9000. The binaries are proprietary and the EULA forbids bundling them
  in a commercial product without written consent
  ([repo](https://github.com/reolink/reolink-cli)). It shows that Reolink
  accepts LAN integrations.
- **Home/Away arming exists in Reolink's own system only on Home Hubs (and
  NVRs), only through Baichuan.** For standalone cameras camlink builds arming
  itself by toggling push, recording, siren, FTP and email over the HTTP API.
- **Connection budgets are tight:** officially 2 Clear + 10 Fluent viewers per
  device; login sessions capped device-wide (Reolink says this is
  intentional); tokens last 3600 s. Plan one pooled session and one restreamer
  per site.

## 1. Official HTTP/CGI JSON API (`/cgi-bin/api.cgi`)

**Document.** The latest public guide is "Camera HTTP API User Guide
**Version 8 (2023-4)**", announced on the forum
([topic 4196](https://community.reolink.com/topic/4196/reolink-camera-api-user-guide_v8-updated-in-april-2023/18));
its bit.ly/Google Drive link now 404s; mirrors exist
([mnpg/Reolink_api_documentations](https://github.com/mnpg/Reolink_api_documentations)).
No v9 found. Many commands used in the field are missing from v8; reolink_aio
uses them, so it's the best catalogue
([api.py](https://github.com/starkillerOG/reolink_aio/blob/master/reolink_aio/api.py)):
`GetEvents`; `GetWebHook`/`SetWebHook`/`TestWebHook`; `Get3DPos`/`Set3DPos`;
`QuickReplyPlay`, `GetAudioFileList`; `DingDongOpt`, `GetDingDongCfg` (chime);
`GetBatteryInfo`, `GetPirInfo`; `GetManualRec`/`SetManualRec`.

**Transport and auth** (v8 §2):

- POST only, JSON body `[{cmd, action, param}]`.
- "By default, http is turned off." RTSP and RTMP ports are "closed by
  default". Since firmware v3.1.0764/0804 many models ship with HTTP, HTTPS,
  RTSP, RTMP and ONVIF all disabled
  ([forum](https://community.reolink.com/topic/3183/),
  [ports](https://support.reolink.com/articles/900000621783-How-to-Configure-Reolink-Ports-Settings/)).
- Long session: `Login` (userName/password in the body) returns a `Token`
  with `leaseTime: 3600`; send `&token=` afterwards. Short session:
  `?cmd=X&user=..&password=..` per request.
- The password travels in plaintext in the body or query, so use HTTPS. The
  certificate is self-signed (reolink_aio uses `CERT_NONE`); pin it on first
  use.

**Capability discovery.** `GetAbility` returns `{permit, ver}` per feature,
device-wide and per channel (`abilityChn`); `ver=0` means unsupported.
Examples: `supportAiPeople`, `supportAiVehicle`, `supportAiDogCat`,
`supportAiFace`, `supportFtpsEncrypt`, `supportRtspEnable`,
`supportOnvifEnable`, `scheduleVersion`, `Talk`, `ledControl`,
`supportFLswitch`. With `scheduleVersion.ver=1` use the `*V20` variants
(RecV20, PushV20, FtpV20, EmailV20). `GetDevInfo` gives model, firmware and
channel count. Drive feature flags from `GetAbility` and error −9.

**Key commands (v8):**

| Area | Commands |
|---|---|
| System | GetAbility, GetDevInfo, Reboot, Upgrade/UpgradePrepare, CheckFirmware, UpgradeOnline, UpgradeStatus, GetHddInfo, Format, GetChannelstatus |
| Security | Login, Logout, GetUser, AddUser, DelUser, ModifyUser, **GetOnline** / **Disconnect** (list and kick sessions) |
| Network | **GetNetPort/SetNetPort** (`httpEnable`, `httpsEnable`, `rtspEnable`, `rtmpEnable`, `onvifEnable`, `mediaPort` 9000), GetP2p/SetP2p (UID), GetRtspUrl, Email/EmailV20, Ftp/FtpV20, TestFtp, Push/PushV20, PushCfg, Wifi, Ntp, DDNS |
| Video | GetImage/SetImage, GetIsp/SetIsp, GetOsd/SetOsd, GetMask/SetMask, GetEnc/SetEnc |
| Record | GetRec/SetRec, RecV20, **Search** (calendar + file list), **Download** / **Playback** (MP4 by `source=`), NvrDownload, **Snap** (`cmd=Snap&channel=0&rs=<random>` → JPEG) |
| PTZ | **PtzCtrl** (`op`: directions, ZoomInc/Dec, FocusInc/Dec, Auto, StartPatrol/StopPatrol, ToPos+id, Stop; `speed`), Get/SetPtzPreset, Get/SetPtzPatrol, Get/SetPtzGuard, PtzCheck, ZoomFocus, AutoFocus |
| Alarm/AI | Get/SetMdAlarm, **GetMdState**, Get/SetAlarm (legacy), Get/SetAiCfg, **GetAiState**, Get/SetAiAlarm, **AudioAlarmPlay** (siren), AudioAlarmV20, BuzzerAlarmV20 (NVR) |
| LED | Get/SetIrLights, Get/SetWhiteLed (spotlight), Get/SetPowerLed |

**Error codes to handle:** −5 "max session", −6 "please login first", −105
"frequent logins", −500 "number of IP addresses reaches the upper limit",
−506 "login locked", −507 "login reach max", −9 "not support".

## 2. Streaming

| Protocol | URL | Channels |
|---|---|---|
| RTSP (554) | `rtsp://user:pass@ip:554/Preview_01_main` / `_sub` | 1-based |
| RTSP, older | `h264Preview_01_main`, `h265Preview_01_main` | 1-based |
| RTSP, extra | `Preview_01_autotrack` (dual-lens / TrackMix) | 1-based |
| RTMP (1935) | `rtmp://ip/bcs/channel0_main.bcs?channel=0&stream=0&user=..&password=..` (`_ext`, `_sub` with stream=1) | 0-based |
| HTTP-FLV | `https://ip/flv?port=1935&app=bcs&stream=channel0_main.bcs&user=..&password=..` | 0-based |

Sources: v8 §2.7,
[Reolink RTSP article](https://support.reolink.com/hc/en-us/articles/900000630706-Introduction-to-RTSP/).
The guide says RTMP and FLV are H.264 only; Frigate reports the newest models
(Duo 3, CX-8xx) do "http-flv-enhanced over H265" with ffmpeg 8. Home Hubs list
channels from 0 but the RTSP URL is channel+1.

**What integrators recommend:**

- **Frigate** ([docs](https://docs.frigate.video/configuration/camera_specific/)):
  ≤5 MP → http-flv; ≥6 MP newest models → http-flv (ffmpeg 8) or RTSP; older
  6 MP+ (RLC-8xx) → RTSP. Camera settings: "fluency first" (CBR), I-frame
  interval 1x.
- **go2rtc:** "Reolink users may want NOT to use RTSP protocol at all, some
  camera models have a very awful, unusable stream implementation"
  ([README](https://github.com/AlexxIT/go2rtc/blob/master/internal/rtsp/README.md)).
- **Home Assistant:** only RTSP carries 4K H.265; FLV is lightest on the
  camera. Clear/main is mostly H.265 (many browsers and phones can't play
  it); Fluent/sub is always H.264
  ([HA](https://www.home-assistant.io/integrations/reolink/)).

**SD playback:** `/flv?...&stream=playback.bcs&start=<file>`,
`rtmp://ip/vod/<file>`, `cmd=Playback` / `cmd=Download` for MP4. reolink_aio
notes NVRs don't support RTMP VOD.

**Two-way audio:**

- The official app talks over **Baichuan** (cmd 201 open, cmd 202 PCM/ADPCM
  stream), as do [neolink](https://github.com/QuantumEntangledAndy/neolink)
  and reolink-cli.
- Many newer wired models and doorbells also expose an **ONVIF/RTSP
  backchannel**, G.711 only, used by Frigate/go2rtc. It's buggy: PCMA→PCMU
  codec changes across firmware, D340W stuck in talk mode
  ([go2rtc #1860](https://github.com/AlexxIT/go2rtc/issues/1860)), idle
  sessions drop
  ([gist](https://gist.github.com/mayerwin/19f6090595d4f7ce05f264e0b10b0c42)).
- The HTTP API has no live talk: only `QuickReplyPlay` (canned) and the siren.

## 3. Baichuan (TCP 9000, the "media" port)

- Proprietary binary + XML protocol used by the app, NVRs and Hubs; header
  magic `f0 de bc 0a`
  ([protocol.md](https://github.com/QuantumEntangledAndy/neolink/blob/master/dissector/protocol.md)).
- Encryption
  ([crypto.rs](https://github.com/QuantumEntangledAndy/neolink/blob/master/crates/core/src/bc/crypto.rs)):
  old firmware none or "BCEncrypt" (XOR, hard-coded key); since ~2021
  AES-128-CFB with a key from password + nonce and a fixed IV; "FullAes" also
  encrypts media.
- **Two generations:** reolink-cli distinguishes v20 and v30 devices ("A v30
  camera declares `protocol = "v30"`"). Battery cams use a BC3.0 UDP wake on
  port 2026. Open-source libraries may not fully cover the newer generation.
- **reolink_aio (MIT):** holds a TCP session and subscribes to pushes
  (`cmd_id=31`, keepalive every 9–30 s); parses cmd 33 for motion, AI, visitor
  and day/night
  ([baichuan.py](https://github.com/starkillerOG/reolink_aio/blob/master/reolink_aio/baichuan/baichuan.py)).
  HA calls this "TCP push" and ranks it fastest. Also uses Baichuan for scene
  modes (cmd 601–604), privacy mode, and re-enabling HTTP(S)/RTMP ports when
  HTTP login fails (an onboarding trick). Since 0.20.0 (May 2026) it has a
  **UDP Baichuan** transport for battery cams ([PR
  #171](https://github.com/starkillerOG/reolink_aio/pull/171)), and a
  "baichuan_only" fallback with some bugs
  ([#202](https://github.com/starkillerOG/reolink_aio/issues/202),
  [#205](https://github.com/starkillerOG/reolink_aio/issues/205)).
- **neolink (AGPL-3.0):** re-serves RTSP for non-RTSP cameras (B800, battery
  cams) plus MQTT, talk and PIR. Dormant: last commit 2025-01-30, last release
  v0.6.3.rc.2 (Aug 2024).
- **Legal:** Reolink's T&C (29 Jan 2024) prohibit "decompilation or reverse
  engineering… of any portion of Reolink Services"
  ([T&C](https://reolink.com/terms-conditions/)). So the hub speaks Baichuan
  only on the LAN, to hardware its user owns, as Reolink's own reolink-cli and
  the "officially authorized" HA integration do.

## 4. P2P / UID remote access

- The UID lets the app reach devices without port forwarding using "P2P
  technology and random UDP ports"
  ([UID](https://support.reolink.com/articles/360013481134-How-to-Enable-UID-for-Reolink-Products/)).
  Battery cams can't turn UID off.
- Infrastructure: `p2p*.reolink.com:9999`, registration on 58200, relay on
  58100, TLS key exchange on 9996
  ([Kaspars Dambis](https://kaspars.net/blog/reolink-battery-camera-remote-protocol),
  [discovery.rs](https://github.com/QuantumEntangledAndy/neolink/blob/master/crates/core/src/bc_protocol/connection/discovery.rs)).
- **No legitimate third-party access:** no SDK or terms. reolink-cli public
  builds say "Remote access via Reolink's P2P relay is not included".
- Security history: CISA (2021) flagged hard-coded P2P keys and cleartext
  transmission (CVE-2020-25173, CVE-2020-25169)
  ([ICSA-21-019-02](https://www.cisa.gov/news-events/ics-advisories/icsa-21-019-02)).
- Risks: ToS violation, protocol churn (BC3.0), server-side blocking, relay
  bandwidth that belongs to Reolink.

## 5. Events and notifications

| Method | Direction | Needs a LAN box? | Notes |
|---|---|---|---|
| Baichuan TCP push | client holds TCP to :9000 | yes | Fastest. Motion, AI types, visitor, siren. Works for NVR/Hub channels. |
| ONVIF basic notification | camera POSTs to subscriber | for subscribe/renew | **"Reolink products cannot push ONVIF motion events to an HTTPS address"** (HA). ~15-min subscriptions to renew. |
| ONVIF PullPoint | client polls | yes | AI topics (`PeopleDetect`, `VehicleDetect`, `DogCatDetect`, `FaceDetect`, `Package`, `Visitor`) need firmware ≥3.1.0.951 ([cam2mqtt](https://github.com/berfenger/cam2mqtt)) |
| HTTP polling (`GetMdState`, `GetAiState`, `GetEvents`) | client polls | yes | HA's last resort, every 5 s |
| **Webhook** | camera POSTs JSON to any http(s) URL | **no**, after setup | See below |
| FTP/FTPS upload | camera pushes MP4/JPG | no | Explicit FTPS only; "Reolink cameras do not support SFTP" ([Reolink](https://support.reolink.com/hc/en-us/articles/16877901019417-Introduction-to-FTPS-and-SFTP/)). Per-type schedules (MD, AI_PEOPLE, AI_VEHICLE, AI_DOG_CAT, TIMING). |
| Email (SMTP) | camera sends mail with picture/video | no | `interval` minimum 30 s |
| Reolink push | camera → Reolink → FCM/APNs → Reolink app | no | Only reaches the Reolink app; not usable |

**Webhook (verified on Reolink's page):**

- [Overview of Webhook](https://support.reolink.com/articles/46238508855193-Overview-of-Webhook-in-Reolink-Cameras/):
  latest Download Center firmware on RLC-510A/520A/810A/811A/820A,
  RLC-510WA/511WA/523WA/542WA/810WA/811WA, CX810/CX820, Video Doorbell
  PoE/WiFi, D340W/D340P, Battery Doorbell 2nd Gen, TrackMix, Duo 2/3/3V, Duo
  Floodlight, Elite XPro PoE.
- "Currently, NVRs do not support webhooks. If a camera is connected to an
  NVR, webhook functionality will not be available." Home Hubs: unknown.
- HTTP **POST**, `application/json`; custom body ≤750 bytes; http or https.
- First firmware per a community changelog analysis
  ([forum](https://community.reolink.com/topic/15205/)): RLC-510A
  v3.0.0.3486 (May 2024), RLC-810A v3.1.0.4054 (Sep 2024); D340W v2410211119
  ([Node-RED](https://discourse.nodered.org/t/reolink-doorbell-finally-supports-webhooks/93834?page=5)).
- Configure in the web UI (Surveillance → Push → Webhook) or via `SetWebHook`
  (index, `hookUrl`, `bCustom`, `hookBody`) and `TestWebHook`. Fires on motion
  or AI person/vehicle/animal "only if push is on, the corresponding type is on
  and the schedule… is enabled" (reolink_aio).
- Battery cams have a separate Baichuan webhook (cmd 806/807) that HA uses for
  directly connected battery cams.

**Doorbell press:** ONVIF `Visitor`, Baichuan cmd 33 "visitor",
`GetAiState.visitor`, webhook (type "VISITOR" per community code).

## 6. Battery, standalone Wi-Fi, LTE, Hubs and doorbells

- Support matrix
  ([Reolink](https://support.reolink.com/articles/900000617826-Which-Reolink-Products-Support-CGI-RTSP-ONVIF/)):
  battery Wi-Fi cams (Argus, Altas, D340B) "Must connect to Reolink Home Hub"
  for CGI/RTSP/ONVIF; NVR-kit cams need the NVR; E1, E320/E321 and some Lumus
  need a Hub or NVR; **4G/LTE (Go, TrackMix LTE, Duo 2 LTE): no CGI, RTSP or
  ONVIF at all.**
- Hubs and NVRs re-expose battery cams as channels. A battery preview session
  lasts ≤5 min; use an RTSP timeout ≥20 s; every snapshot or settings change
  wakes the camera for 10–30 s.
- Hub capacity: Home Hub 8; Hub Pro 12–24; Hub Mini and Hub 2 8 each; no 2 MP
  battery or 4G cams
  ([compatibility](https://support.reolink.com/hc/en-us/articles/32379509281561-Reolink-Home-Hub-Compatibility/)).
- **Direct battery-cam support is new (2026):** reolink_aio 0.20.0 and HA
  2026.6 over Baichuan UDP
  ([HA PR #171836](https://github.com/home-assistant/core/pull/171836)), events
  via webhook push. Work in progress: snapshots and settings, **no live
  stream**, Hub still recommended
  ([HA forum](https://community.home-assistant.io/t/support-for-reolink-battery-devices-as-of-2026-6/1012766/2)).
  Battery Doorbell visitor events arrive 10–30 s late or not at all
  ([#182759](https://github.com/home-assistant/core/issues/182759)).
- PoE and Wi-Fi doorbells have the full HTTP API, RTSP, ONVIF, webhook, chime
  commands, quick replies and visitor events.

## 7. NVR channel model

- One host and login cover N channels. HTTP `channel` is 0-based; RTSP
  1-based (`Preview_03_main` = third); RTMP/FLV 0-based. `GetChannelstatus`
  lists channels and online state.
- Model as one parent device with per-channel children (as HA and reolink-cli
  do). NVRs have global and per-channel Record/Push/Email/FTP switches; both
  must be on.
- Baichuan carries the channel in each message, so one connection serves all
  channels. reolink-cli warns an NVR that caps connections "would start
  refusing".

## 8. Official third-party stance

- **No developer program, open cloud API, SDK or published integration
  terms.** The CGI guide v8 (2023) is the only official API document.
- **Home Assistant:** "officially authorized by Reolink… built with the
  support of Reolink's official resources"; Reolink joined "Works with Home
  Assistant" at Platinum tier on 2025-04-17 ([HA
  blog](https://www.home-assistant.io/blog/2025/04/17/reolink-joins-works-with-home-assistant/)).
- **reolink-cli (July 2026)**, verified Reolink org: LAN-only; gateway, MCP,
  events, talk, VOD. Repo files Apache-2.0; binaries proprietary under an EULA
  forbidding reverse engineering, "use the Software to develop a competing
  product", and bundling in a sold product without written consent. A
  reference, not a component.
- **Alexa / Google Home:** Reolink cloud-to-cloud, tied to a Reolink account;
  live view ≤5 min
  ([Alexa](https://support.reolink.com/articles/360037976953-How-to-Add-Reolink-Cameras-to-Amazon-Alexa/)).
- **ONVIF:** "some Reolink cameras support profile T" ([ONVIF
  article](https://support.reolink.com/hc/en-us/articles/360008718893-Introduction-to-ONVIF-Protocol/));
  the onvif.org conformance database couldn't be queried.

## 9. Security and reliability

**CVEs and research:**

- 2022 Talos, RLC-410W: auth bypass, RCE via SetDdns and TestEmail, a
  netserver (Baichuan) DoS, hard-coded TLS key (CVE-2022-21199)
  ([Talos](https://blog.talosintelligence.com/vuln-spotlight-reolink-cameras/)).
- CVE-2024-48644: account enumeration on Duo 2.
- 2025 Smart 2K+ doorbell: CVE-2025-55637 command injection, CVE-2025-55634
  RTMP DoS, CVE-2025-55629 password change for other users.
- CVE-2025-55631: system-wide session limit; "Supplier reports that the
  system-wide limit is intentional"
  ([CVE](https://www.cve.org/CVERecord?id=CVE-2025-55631)).
- CVE-2025-60855/60856/60858: Video Doorbell Wi-Fi firmware signature bypass,
  UART root shell, plaintext DDNS credentials. CVE-2025-55619: hard-coded key
  in the Reolink app.
- **CVE-2026-57473 (June 2026):** Home Hub ↔ camera credentials brute-forceable
  on the LAN; fixed in v3.3.0.456_26031911
  ([CVE](https://www.cve.org/CVERecord?id=CVE-2026-57473)).
- Full list: [OpenCVE](https://app.opencve.io/cve/?vendor=reolink).
- **Never expose camera ports to the internet; treat the LAN as hostile.**

**Concurrency (important):**

- Official: **2 Clear + 10 Fluent = 12 viewers** per NVR or PoE/Wi-Fi camera;
  E1, E1 Pro, Lumus 4 total; battery 8–12
  ([Reolink](https://support.reolink.com/articles/360008742233-How-Many-Online-Users-can-Live-View-the-Camera-at-the-Same-Time/)).
- HTTP sessions are capped globally, lease 3600 s; leaked tokens produce "max
  session" ([scrypted #1873](https://github.com/koush/scrypted/issues/1873)).
  A Logout without a token breaks later commands, so stuck sessions can block
  logins for up to an hour (reolink_aio comments).
- HA warns Frigate, Blue Iris or ONVIF alongside "can cause the camera to drop
  connections", especially from the same IP. FLV loads the camera least.
- Exact token/session maximum not found.

## 10. Reolink app features relevant to camlink

- **Scene modes:** the app-level "Scene Mode" (2019) is now "Shortcut",
  applied manually across cameras. Hub-level scenes (Disarmed/Home/Away +
  custom, ≤6) on Home Hub, Hub Pro, Hub Mini, Hub 2; schedules on Hub Mini and
  Hub 2 only
  ([Reolink](https://support.reolink.com/articles/37479538798105-Introduction-to-Scene-Mode-for-Reolink-Home-Hub/)).
  Each scene is per-channel task bits: record, ftp, email, push, siren,
  linkage, speaker, track. Plain IPCs answer 405. HA added hub scenes in
  2025.4.
- **Geofencing:** not supported
  ([Reolink](https://support.reolink.com/hc/en-us/articles/900000691626-Do-Reolink-Cameras-Support-Geofencing/)).
- **Sharing:** account-based to ≤5 users with Advanced/Standard/Basic
  permissions on supported models
  ([Reolink](https://support.reolink.com/articles/54927480973593-How-to-Share-Devices-Using-Your-Reolink-Account/));
  devices also hold local users (Hub: 1 admin + 10).
- **Detection types:** person, vehicle, pet/animal, visitor, package
  (doorbells), crying, face on some models
  ([Reolink](https://support.reolink.com/articles/900002812826-Introduction-to-Reolink-Smart-Detection/)).
  ReoNeura (IFA, Sep 2025) adds natural-language search and captions
  ([PCWorld](https://www.pcworld.com/article/2899514/reolink-jumps-on-the-ai-home-security-train-at-the-ifa-trade-show.html)).
- **Reolink Cloud pricing** conflicts across sources; treat as unverified.

## 11. ONVIF for generalising beyond Reolink

- On PoE and plug-in Wi-Fi models and through Hubs/NVRs; port 8000, often off
  by default.
- **Can:** media profiles and RTSP URIs, PTZ (continuous, presets), motion and
  AI events (newer firmware), WS-Discovery, G.711 backchannel.
- **Can't (on Reolink):** siren, spotlight modes, push/FTP/email/webhook
  settings, scenes, AI zones, battery state, SD search/playback (no Profile G
  evidence), push events to HTTPS.
- ONVIF announced the end of **Profile S** on 2025-10-09 and recommends
  Profile T ([ONVIF](https://www.onvif.org/?post_type=pressrelease&p=8621)).
  Build cross-vendor support on Profile T, with vendor drivers for the rest.

## Implications for camlink

1. **Ship an on-site hub (Rust):** Docker on a Pi/NAS, an HA add-on, or a
   mini-PC. Without it, the only internet-facing features are alerts and
   uploads. Optional "lite mode": the phone talks to cameras directly on the
   LAN.
2. **HTTPS CGI API as the main control plane:** enable HTTPS, pin the cert on
   first use, **one pooled token per device** with lease-aware refresh, always
   Logout, `GetOnline` to watch sessions, `GetAbility` for feature flags.
   Implement in Rust with reolink_aio (MIT) as the behavioural reference;
   **don't copy neolink (AGPL)**.
3. **Baichuan selectively, hub only:** TCP push for low-latency events (HTTP
   polling fallback), Hub scenes, talk, battery cams over UDP (experimental),
   re-enabling ports during onboarding. Behind its own module: v20 vs v30 churn
   is likely.
4. **Streaming:** the hub pulls one stream per camera (FLV for ≤5 MP, RTSP for
   H.265 4K) and fans it out over WebRTC. Never open per-viewer camera
   connections; default phones to the H.264 sub stream.
5. **Alerts without a hub:** webhook → our endpoint (per-camera secret in the
   custom body, https); FTPS → any FTPS server for clips/snapshots (TLS
   session-resumption compatibility untested); email as a last resort.
   Models without webhook, and anything behind an NVR, need the hub.
6. **Home/Away is camlink's own feature:** standalone cameras toggle
   `SetPushV20`, `SetRecV20`, `SetAudioAlarm*`, `SetFtpV20`, `SetEmailV20`
   and webhook enable; Hubs map to Baichuan scenes; geofencing in the app.
7. **Avoid:** Reolink P2P/relay; port forwarding or DDNS; impersonating
   Reolink's FCM sender; bundling reolink-cli; promising LTE support;
   promising live view on directly connected battery cams.
8. **Firmware:** track it via the Download Center as HA does.

### Capability matrix

| Feature | HTTP API | RTSP / FLV / RTMP | Baichuan (LAN) | ONVIF | FTP / Email | Webhook | Notes |
|---|---|---|---|---|---|---|---|
| Device info / capabilities | ✅ GetDevInfo, GetAbility | – | ✅ | ✅ partial | – | – | Drive UI from GetAbility |
| Live view main/sub | URL helper | ✅ RTSP (H.264/H.265), FLV/RTMP (H.264; newer enhanced FLV) | ✅ | ✅ via RTSP URI | – | – | 2+10 cap; restream in the hub |
| Snapshot | ✅ Snap | frame grab | ✅ | ✅ snapshot URI | ✅ JPG | ❌ | |
| PTZ, presets, patrol, guard | ✅ PtzCtrl etc. | – | ✅ | ✅ basic | – | – | PtzCheck to calibrate |
| Two-way audio | ❌ (QuickReply only) | ⚠️ RTSP backchannel, G.711, buggy | ✅ cmd 201/202 | ⚠️ backchannel | – | – | |
| Siren / spotlight / IR | ✅ | – | ✅ | ❌ | – | – | |
| Motion/AI events | ⚠️ polling | – | ✅ TCP push | ✅ push (HTTP only), PullPoint | ⚠️ upload as signal | ✅ POST JSON (select models, not behind NVR) | Only FTP, email, webhook reach a server with no hub |
| Doorbell press | ⚠️ GetAiState | – | ✅ | ✅ Visitor | – | ✅ | |
| Arm/disarm | ✅ toggle Push/Rec/siren/FTP/email | – | ✅ Hub scenes | ❌ | – | – | camlink's own scene engine |
| SD search / playback / download | ✅ | ✅ FLV/RTMP VOD | ✅ | ❌ | – | – | |
| Clip upload to custom server | config via SetFtpV20/EmailV20 | – | – | – | ✅ FTPS (explicit), SMTP | – | |
| Ports, users, firmware, reboot | ✅ | – | ✅ (can re-open ports) | ⚠️ some | – | – | |
| Battery cams | via Hub/NVR | via Hub (5-min sessions) | ⚠️ direct UDP (2026, experimental) | via Hub | ✅ | ✅ (Battery Doorbell 2nd Gen) | |
| LTE cams | ❌ | ❌ | ❌ (P2P only) | ❌ | ? | ? | Don't support |
| WAN access without a hub | ❌ | ❌ | ❌ | ❌ | ✅ outbound | ✅ outbound | |

### Could not verify

An API guide newer than v8; exact HTTP session/token limits; the default
webhook JSON schema and `type` values (community code shows
`alarm{type,...}` with "TEST" and "VISITOR"); webhook on Home Hubs; whether
the webhook validates HTTPS certificates; ONVIF conformance listings for
Reolink; Home Hub Pro stream limits; Reolink Cloud pricing; whether
reolink-cli public builds contain any P2P path; FTPS compatibility with AWS
Transfer Family (TLS session reuse).
