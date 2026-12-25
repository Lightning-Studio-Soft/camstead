# Repository map
Read when looking for the crate or folder that holds something, and before starting any task ("Working rules"). Each workspace's own AGENTS.md (`hub/`, `app/`, `cloud/`, `site/`) says more.

## Crates and folders

```
AGENTS.md / CLAUDE.md     what every task needs (CLAUDE.md imports AGENTS.md)
LICENSE, NOTICE           MPL-2.0 for the hub, the app and the rest (ADR 0105); which folder has which licence, third-party attributions
agent-notes/              notes by area, read on demand (index in AGENTS.md)
docs/research/            research + plan (source of truth for scope)
docs/decisions/           ADRs: NNNN-short-title.md (Context / Decision / Consequences, ≤ 1 page)
docs/STATUS.md            what is built and verified where
docs/cameras.md           which camera brands work, through which driver, and what isn't reachable
docs/SECRETS.md           every secret: what it is, what uses it, how to rotate it (no values)
private/                  the maintainers' key files and notes (gitignored, refused by the privacy check)
contracts/                Apache-2.0 (ADR 0105): hub-api.md, signaling.md, push.md, alerts.md, driver-protocol.md, mqtt.md + fixtures/ (asserted from Rust and Dart; driver/ from Rust and Python; matter/ from Dart and Swift)
hub/                      Rust workspace: the home hub, MPL-2.0 but for the Apache-2.0 crates below — see hub/AGENTS.md
  crates/camstead-core      domain types, capability model, events, Clock; the driver protocol's types re-exported from camstead-driver-types
  crates/camstead-reolink   Reolink driver: HTTPS CGI API + Baichuan (port 9000)
  crates/camstead-reolink-ble  Reolink BLE Wi-Fi provisioning protocol (ADR 0031): isolated, vector-verified, MIT-attributed
  crates/camstead-onvif     ONVIF driver (any ONVIF camera: streams, snapshots, PTZ, events, WS-Discovery)
  crates/camstead-hikvision Hikvision driver over ISAPI (Hikvision and its OEM lines: cameras, NVRs, events, PTZ, talk; ADR 0053)
  crates/camstead-dahua     Dahua driver over its HTTP API (Dahua, Amcrest, Dahua-made Lorex, EmpireTech, IC Realtime, Imou with CGI; ADR 0054): one try per login, recorders' channels, events, PTZ presets, light, siren, talk
  crates/camstead-dvrip     Xiongmai driver over DVRIP, TCP 34567 (XMEye, iCSee, NETSurveillance boards and their OEMs; ADR 0057): one try per login, a kit's channels on one session, alarms, PTZ presets, OPSNAP, the codec switch; RTSP at Xiongmai's path, the login filled only for the client
  crates/camstead-unifi     UniFi Protect driver over the console's official Integration API and an API key (ADR 0056): the console's cameras as channels, RTSP aliases on 7447, events and rings from its WebSockets, snapshots, presets, talk-back
  crates/camstead-tapo      TP-Link Tapo driver with the TP-Link password (ADR 0059): the local API (secure, TPAP and plain logins; one try, then held), Tapo's encrypted 8800 stream as a frame source, H200/H500 cameras as channels, battery cameras, presets, privacy, light, siren, talk, doorbell presses; the Camera Account's RTSP and ONVIF
  crates/camstead-rtsp      generic RTSP driver (any H.264 camera, live + clips)
  crates/camstead-media     media engine: RTSP ingest (retina) or a driver's frame source (ADR 0059) → GOP cache → WebRTC (str0m), fMP4 clips
  crates/camstead-picture   a JPEG from one H.264 keyframe (OpenH264 built from source, jpeg-encoder) for cameras with no picture of their own (ADR 0106)
  crates/camstead-ai        the hub's free local AI on tract-onnx: detection, CLIP search, captions; pinned models, tiers (ADR 0113)
  crates/camstead-store     SQLite store (hub identity, cameras, devices, events, settings)
  crates/camstead-hub       the `camstead-hub` binary: API server, pairing, discovery, modes
  crates/camstead-embed     the hub inside the app ("Phone only", ADR 0018): a C interface the app calls
  crates/camstead-alerts    push v1 encryption, sealed alert pictures and cameras' own webhooks, shared with the cloud (ADR 0017, 0019)
  crates/camstead-ftps      FTPS ingest for cameras without a hub (cloud recording, ADR 0029): explicit TLS, per-camera logins, clips into the bucket layout
  crates/camstead-presets   brand presets (ADR 0052): the catalog (catalog.json), address templates, SADP/DHIP/port/banner/MAC fingerprints
  crates/camstead-clipseal  clips sealed to the owner's key (CSA1, ADR 0035): X25519 + HKDF + ChaCha20-Poly1305, shared by the ingest and the hub
  crates/camstead-extdriver external drivers: child processes speaking the driver protocol, as DriverFactory/CameraDriver (ADR 0021); its process client is the SDK's `client`
  crates/camstead-driver-types  the camera types the driver protocol carries (capabilities, streams, PTZ, light, detections, DriverError), shared by camstead-core and the SDK; Apache-2.0
  crates/camstead-driver-sdk  the driver protocol's messages + a Rust SDK for drivers (examples/sample.rs); feature `client`: the hub's side (process, JSON-RPC, time limits); Apache-2.0
  crates/camstead-driver-kit  the driver test kit (`camstead-driver-kit -- <driver>`), no hub crate linked (`tests/licences.rs`); Apache-2.0
  crates/camstead-mqtt      MQTT bridge with Home Assistant discovery (`--mqtt-url`, ADR 0022)
  crates/camstead-cloudkeys cameras whose keys come from the maker's cloud (ADR 0060): the opt-in, frames in, a driver's feeds as the camera's frame source; MPEG-TS and fMP4 into units, a live HLS reader (AES-128 too); feature `webrtc`: a maker's camera as a WebRTC peer (str0m, STUN, a TURN client, the Kinesis viewer; SimpliSafe and Wyze)
  crates/camstead-mpegts    MPEG-TS's demuxer and muxer (go2rtc port), shared by Tapo, Blink and HLS
  crates/camstead-xiaomi    Xiaomi's miss over CS2 or TUTK (ADR 0082), keys from Xiaomi's cloud (go2rtc port; opt-in, ADR 0060)
  crates/camstead-tutk      ThroughTek Kalay at home (ADR 0082; go2rtc's pkg/tutk, MIT): TransCode, XXTEA, IOTC (plain and CC51) to the camera's LAN address only, DTLS 1.2 of its own (0xCCAC client, PSK-AES-128-CBC server for talk), the AV layer, sessions 16 and 25, frames as units; fake devices (feature `fake`)
  crates/camstead-eufy      eufy's P2P, keys from eufy's account API (eufy-sdk port; opt-in, ADR 0060)
  crates/camstead-vivint    Vivint (vivintpy port, ADR 0072, ADR 0060's opt-in): the account's sign-in with its code (only the refresh token kept), the cameras' and panel's RTSP logins from Vivint's cloud, video and sound over RTSP on the LAN only (Opus as G.711), events from Vivint's PubNub channel; never the alarm
  crates/camstead-verkada   Verkada through its official API (ADR 0073): the organization's API key (kept) and its tokens, the cameras as channels, motion and people from its events, thumbnails, live HLS through Verkada's Streaming API only once the owner says
  crates/camstead-ivideon   Ivideon's cameras through Ivideon's cloud (ADR 0101; alexanderznamensky/Ivideon and go2rtc's ivideon, MIT): the email and password sign-in as Ivideon's web app, only the refresh token kept, the account's cameras as channels, live fMP4 over its WebSocket only once the owner says, previews; a fake Ivideon (feature `fake`)
  crates/camstead-matter    Matter 1.5 cameras, the hub as another admin (ADR 0063): rs-matter on its own thread, commissioning with the setup code, WebRTC Transport Provider video into the frame source, events, RemoveFabric; a virtual camera (feature fake)
  crates/camstead-ring      Ring through Ring's cloud (ring-client-api port, ADR 0061): sign-in with its code, devices as channels, dings and motion, live video and two-way talk over Ring's WebRTC only once the owner says
  crates/camstead-nest      Google Nest through Google's SDM API (ADR 0064): the owner's own project, OAuth client and Pub/Sub subscription, Google's consent page, devices as channels, motion, people and chimes, live video over Google's WebRTC or RTSPS (web PKI) only once the owner says; no talk-back
  crates/camstead-arlo      Arlo through Arlo's cloud (ha-eisenberg and go-arlo port, ADR 0065): sign-in with its code and the trusted browser (the password kept, sealed: no refresh token), a base station's cameras and doorbells as channels, MQTT events, live video over RTSPS (web roots and Arlo's domains) only once the owner says
  crates/camstead-blink     Blink through Blink's cloud (blinkpy port, ADR 0066): OAuth with PKCE and its PIN (only the refresh token kept), a Sync Module's cameras, Minis and doorbells as channels, clips polled as events, live video over immis (framed MPEG-TS; web roots and Blink's domains) only once the owner says
  crates/camstead-tuya      Tuya and Smart Life through Tuya's IoT Development Platform (ADR 0067): the owner's own cloud project (Access ID and Secret kept, sealed: every request is signed with it), its data center found, the linked account's cameras as channels, Tuya's message service (Pulsar over WebSocket, AES-GCM) for motion, people and presses, live video over the stream allocation's RTSPS (web roots and Tuya's domains, the link's Digest login) only once the owner says
  crates/camstead-simplisafe SimpliSafe through SimpliSafe's cloud (simplisafe-python, homebridge-simplisafe3, scrypted-simplisafe ports, ADR 0068): Auth0 with PKCE on SimpliSafe's own page (only the refresh token kept), every system's cameras as channels, events from its socket, the privacy shutter as privacy, live video over FLV, LiveKit (str0m, a TURN client of its own) or Kinesis only once the owner says; never the alarm
  crates/camstead-wyze      Wyze through Wyze's cloud (ADR 0070; go2rtc, wyze-api, ha-wyzeapi read): the owner's developer API key and Wyze's code (only the refresh token kept, never the password or the key), the account's cameras and doorbells as channels, the event list polled, thumbnails as pictures; at home over TUTK first (ADR 0082: keys from the device list, video, sound and talk on the LAN), live video over Kinesis WebRTC only once the owner says
  crates/camstead-bridge    what the bridges share (ADR 0074): the address as typed (HTTPS first, plain HTTP at home only), TLS (the web's roots, or a self-signed certificate pinned on first use), a refused login held, servers shared by their cameras, events as detections; a DESCRIBE-only RTSP server and self-signed HTTPS for fakes (feature `testing`)
  crates/camstead-homeassistant Home Assistant's cameras (ADR 0075): a long-lived token, the WebSocket API, its cameras as channels, live video over its WebRTC (str0m; its go2rtc), snapshots, detections from each camera's sensors; a fake Home Assistant (feature `fake`)
  crates/camstead-synology  a Synology's Surveillance Station (ADR 0076): its Web API with a DSM account (sent once), its cameras as channels, live video from its RTSP at a fresh live view path read by the driver, snapshots, motion from its recordings; a fake Surveillance Station (feature `fake`)
  crates/camstead-frigate   Frigate's cameras (ADR 0077): its HTTP API with a Frigate login (sent once; its JWT never kept), its cameras as channels, live video from go2rtc's restream read by the driver (go2rtc's login kept in memory), snapshots, objects, sounds and motion from its WebSocket; a fake Frigate (feature `fake`)
  crates/camstead-blueiris  Blue Iris's cameras (ADR 0078): its JSON interface's two-step login (an MD5 answer, sent once), its cameras as channels, live video from its RTSP server with the same user, snapshots, motion and AI alerts polled, PTZ presets; a fake Blue Iris (feature `fake`)
  crates/camstead-kasa      TP-Link Kasa cameras (ADR 0079; go2rtc's kasa, MIT): the HTTPS stream on 19443 with the TP-Link login (sent once), H.264 and µ-law as a frame source, `get_sysinfo` on 9999; a fake Kasa camera (feature `fake`)
  crates/camstead-doorbird  DoorBird door stations (ADR 0080; doorbirdpy, go2rtc read): its LAN API with a DoorBird user (sent once, a second between connections), RTSP's video with the API's sound as a frame source, presses that ring, motion, snapshots, talk; never the door's relays; a fake DoorBird (feature `fake`)
  crates/camstead-bubble    ESeeCloud and dvr163 devices (ADR 0081; go2rtc's bubble, MIT): the bubble stream over HTTP, a plain login sent once, a recorder's inputs as channels, H.264 or H.265 with A-law as a frame source; newer cameras' `/livestream` stream with Basic auth and their snapshots (ADR 0090); a fake device (feature `fake`)
  crates/camstead-gopro     GoPro cameras (ADR 0091; go2rtc's gopro, MIT, and the Open GoPro spec): the hub's USB or the camera's own Wi-Fi, no login, the webcam's (or preview's) MPEG-TS over UDP as a frame source, kept awake while watched; a fake GoPro (feature `fake`)
  crates/camstead-flussonic Flussonic Media Server (ADR 0092; go2rtc's flussonic, MIT): its HTTP API with a login, every stream as a channel, live over MSE-LD (fMP4 on a WebSocket) as a frame source, previews, episodes as events; a fake server (feature `fake`)
  crates/camstead-xprotect  Milestone XProtect (ADR 0098; its MIP VMS API, MIT samples and OpenAPI read for facts, MS-NLMP): the API Gateway's OAuth with a basic user or a Windows user (NTLMv2), its cameras as channels, live video and sound over its WebRTC (REST signalling, the gateway offers) as a frame source, events from its Events and State WebSocket, live JPEGs; a fake API Gateway (feature `fake`)
  crates/camstead-creality  Creality K2 printers' cameras (ADR 0093; go2rtc's creality, MIT): the printer's WebRTC on port 8000 with no login, its answer's quirks fixed, video only; a fake printer (feature `fake`)
  crates/camstead-roborock  Roborock vacuums' cameras (ADR 0094, ADR 0060's opt-in; go2rtc's roborock, MIT, and python-roborock, Apache-2.0): the account's emailed-code sign-in, the home's vacuums, the camera's commands only over Roborock's MQTT (an allowlist, never a move), WebRTC with home-network candidates only; a fake Roborock (feature `fake`)
  crates/camstead-homekit   HomeKit cameras (HAP on the LAN, ADR 0062): mDNS, pair-setup with the setup code, pair-verify, the encrypted session, SRTP streams into the frame source, motion and doorbell events, talk where it has a speaker; a fake HAP camera (feature `fake`)
  drivers/sample-python     a sample driver in Python, standard library only; Apache-2.0
  vendor/nix                nix 0.31.3 (MIT, its own LICENSE) with two macOS-only socket items limited to macOS, so rs-matter builds for iOS (vendor/README.md)
  vendor/async-io           async-io 2.6.0 (Apache-2.0 or MIT, its own LICENSE files) with a fix for sockets that stop reporting their data, so Matter cameras don't stall (vendor/README.md)
  release/                  the hub's downloads, built not published: release.sh (Linux x86_64 and arm64 in a bookworm container, macOS on a Mac, Windows on a Windows PC, the Docker images), SHA256SUMS and release.json into release/out/<version>/ (gitignored; release/README.md)
cloud/                    Rust workspace, AGPL-3.0-only (cloud/LICENSE): accounts, rendezvous, push relay, relay metering, purchases (commerce) — see cloud/AGENTS.md
  crates/homes              hub links and rejoin, camera claims, backups, settings sync, alert history (contracts/homes.md, ADR 0028)
  selfhost                  `camstead-helper`: rendezvous + push relay for self-hosters (Docker Compose with Caddy, coturn)
  crates/aws                every AWS-only piece (DynamoDB stores, SSM, Lambda adapters); the hub and helper never reach it (ADR 0026)
tools/                    privacy_check.sh + hooks/, check_aws_free.sh (aws-free-paths), scan_history.sh, publish_history.sh (ADR 0026)
app/                      Flutter app (iOS, Android; macOS, Windows, Linux as clients, ADR 0109) — see app/AGENTS.md
  packages/camstead_hub_native  bundles camstead-embed (build hook) and binds it (dart:ffi)
  ios/NotificationService   iOS push alerts (decryption, alert pictures; ADR 0019)
  ios/Matter                the CamsteadMatter extension: Apple's MatterSupport payload to the hub (ADR 0102)
  macos/ windows/ linux/    the desktop runners (ADR 0109): IDs, window, camstead:// links, one instance; linux/packaging the .desktop file
site/                     the website, mycamstead.com (static, S3 + CloudFront) — see site/AGENTS.md
```

## Working rules: every task, definition of done, conventions

- **An agent commits or pushes only when its user asks**, as Conventional
  Commits (`feat(hub): …`, `fix(app): …`), and every change reaches `main`
  as a squashed pull request (AGENTS.md rule 12).
- **A git worktree** has none of the gitignored files, and one made for an
  agent may start at the last pushed commit (`git-and-privacy.md` "Traps:
  worktrees").
- **Builds fill the disk.** `hub/target` and `cloud/target` each
  pass 50 GB: when the disk is nearly full delete `target/debug` and build
  with `CARGO_INCREMENTAL=0`. Where `/tmp` is a small tmpfs, run `make
  check` in `app/` with `TMPDIR=$PWD/build/tmp`, but not in `hub/`
  (`toolchain.md` "Traps: the dev machine").
- **In zsh, `$var` doesn't split into words** (write the commands out, or
  `${=j}`).
- **Ports**: the app's emulator is `emulator-5556`; QA scripts boot their
  own on the ports they name. QA hubs default to shared ports (`qa.md`).

Definition of done (`DoD`):

1. Logic has unit tests (Rust crate tests / Dart `test/`), including edge
   cases (reconnects, timeouts, DST and midnight for schedules).
2. App state has `bloc_test` coverage; screens have widget tests and golden
   tests (default light, default dark, one other theme; 1× and 2× text).
3. Cross-language payloads have a fixture in `contracts/fixtures/` asserted
   from both Rust and Dart.
4. `make check` passes in every workspace you touched. Paste the summary line
   of each suite in the hand-off message.
5. Hardware-facing changes are exercised against a real camera, with
   the command and its output in the hand-off; without one, say that only
   fakes were used.
6. Visible changes: before and after screenshots in the pull request (`qa.md`
   "Screenshots for visible changes").
7. Docs: the area's note (if a command or rule changed), `docs/STATUS.md`,
   and a Traps entry if you learned something non-obvious.

Conventions:

- **Names**: crates `camstead-*`, Dart package `camstead`, widget prefix `Cs`
  (`CsButton`, `CsCard`, `context.cs`).
- **IDs**: UUIDv7 for entities created on the hub or device.
- **Wire format**: JSON, `camelCase` fields, errors as
  `{"error":{"code","message"}}`.
- **Licences**: `git-and-privacy.md` "Licences by folder (ADR 0105)".
- **Camera code lives in the hub** (ADR 0017). Drivers, discovery, camera
  setup, event parsing (Baichuan, ONVIF, webhooks, alert emails, FTPS) and
  per-model quirks go in `hub/crates`. The app and the cloud stay
  camera-agnostic and call those crates: phone-only mode through a native
  library, hubless ingest as a dependency. Never write a driver in Dart or
  in a cloud crate.
- **Traps**: when something cost you time and the fix isn't obvious from the
  code, add a short entry to the Traps of the closest guide (`hub/`,
  `app/`, `cloud/` AGENTS.md, or the area's note).
