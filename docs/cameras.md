# Cameras Camstead works with

Camstead talks to cameras on your home network. A few brands can't work
without their maker's cloud; for those it's a choice you make per camera. This
page says which brands it reaches and how. **Short on time?** In the app, tap
**Add camera** and search for your brand: it says what that brand needs.

"The owner" below is whoever owns the hub. ADR numbers are the design notes in
[`decisions/`](decisions/). The research behind the list is [research/2026-10-18-camera-brands.md](research/2026-10-18-camera-brands.md);
the presets live in `hub/crates/camstead-presets/catalog.json` (141 entries,
94 brands; `GET /v1/catalog`).

**Contents:** [How a camera is reached](#how-a-camera-is-reached) ·
[Video and sound](#video-and-sound) ·
[Presets](#presets-by-how-they-connect) ·
[Keys from a maker's cloud](#with-the-makers-cloud-for-keys-as-an-opt-in-adr-0060) ·
[Video through a maker's cloud](#through-the-makers-cloud-as-an-opt-in-adr-0061) ·
[Bridges](#through-a-server-of-the-owners-bridges-adr-0074) ·
[Not reachable](#not-reachable-without-the-makers-cloud)

**Verified on hardware:** the Reolink driver, and the generic **ONVIF** and
**RTSP** drivers (live view on both streams with sound, a snapshot, a real
person event over ONVIF), all on a Reolink E1 Pro
([QA](qa/2026-10-21-other-drivers-real/README.md)); the Reolink driver on a
Reolink Video Doorbell WiFi (D340W, firmware v3.0.0.6460: live view with
sound, snapshots, events, pushes, recording, the chime's tune;
[QA](qa/2026-12-05-v1/reolink-doorbell/README.md)); and a TP-Link Tapo C100
(firmware 1.5.7) through its Camera Account over ONVIF and RTSP
([QA](qa/2026-12-04-v1/tapo/README.md)), both tested 2026-12-04 and 05. The
other brand drivers and presets below were built from vendor documentation
and permissively licensed code, and checked against fake devices and test
patterns, not real cameras of that brand. A real camera may differ in the
details each ADR lists.

## How a camera is reached

When a camera is added, the hub tries, in this order: the brand's own driver
(if its unauthenticated check answers), ONVIF, then the preset's RTSP paths.
The first refused login stops it: Hikvision and Dahua lock the client out
after a few failures, and the hub's stream waits 30 minutes after a refused
one.

| Driver | Brands | What it adds over plain video | ADR |
|---|---|---|---|
| Reolink (`reolink`) | Reolink cameras, recorders, Home Hub | everything in [FEATURE_PARITY.md](FEATURE_PARITY.md); verified on a Reolink E1 Pro and a Reolink Video Doorbell WiFi (D340W) | many (FEATURE_PARITY.md) |
| Hikvision (`hikvision`, ISAPI) | Hikvision, HiWatch, HiLook, Annke (Hikvision-made), LTS, Ezviz where ISAPI answers | events (motion, line, intrusion, person, vehicle, doorbell), snapshots, PTZ and presets, codec switch, talk, light, privacy, recorder channels | 0053 |
| Dahua (`dahua`, HTTP API) | Dahua, Amcrest, Lorex (2018–2025), EmpireTech, IC Realtime, Imou plug-ins, Honeywell equIP, Q-See | events (motion, person, vehicle, line, doorbell), snapshots, PTZ and presets, codec switch, talk, light, siren, privacy, recorder channels | 0054 |
| UniFi Protect (`unifi`, official Integration API) | UniFi Protect cameras through their console (an API key) | the console's cameras as channels, events (motion, person, vehicle, animal, doorbell), snapshots, talk, PTZ home and slots | 0056 |
| Home Assistant (`homeassistant`, its WebSocket API and WebRTC; a long-lived access token) | every camera the owner's Home Assistant streams, whatever its brand (a bridge, ADR 0074) | its cameras as channels, live video and sound over Home Assistant's WebRTC (its go2rtc), snapshots, motion, people, vehicles, pets and doorbell rings from each camera's sensors | 0075 |
| Synology Surveillance Station (`synology`, its Web API; a DSM account) | every camera a Synology NAS records (a bridge, ADR 0074) | its cameras as channels, live video and sound from Surveillance Station's RTSP at a fresh live view path, snapshots, motion from its event recordings | 0076 |
| Frigate (`frigate`, its HTTP API, go2rtc restream and WebSocket; a Frigate user, or none on port 5000) | every camera the owner's Frigate NVR watches (a bridge, ADR 0074) | its cameras as channels, live video and sound from go2rtc's restream (main and sub), snapshots, people, vehicles, pets, sounds and motion from Frigate's own detection | 0077 |
| Blue Iris (`blueiris`, its JSON interface and RTSP server; a Blue Iris user) | every camera the owner's Blue Iris records (a bridge, ADR 0074) | its cameras as channels, live video and sound from its RTSP server, snapshots, motion and its AI's alerts (people, vehicles, animals), PTZ presets | 0078 |
| Flussonic (`flussonic`, its HTTP API and MSE-LD; the login its config names) | every stream the owner's Flussonic Media Server serves (a bridge, ADR 0074) | its streams as channels, live video and sound over MSE-LD (H.264 or H.265, AAC), previews, motion, faces as people and vehicles from its episodes | 0092 |
| Milestone XProtect (`xprotect`, its API Gateway: OAuth, WebRTC, Events and State; an XProtect basic or Windows user) | every camera the owner's XProtect records (a bridge, ADR 0074) | its cameras as channels, live video (H.264) and its microphone's sound over the gateway's WebRTC, live pictures, motion, people, vehicles and animals from its events | 0098 |
| Xiongmai (`xiongmai`, DVRIP) | XMEye / iCSee / NETSurveillance boards and their OEMs (ANRAN, Hiseeu, Sricam, Floureon, many more) | events (motion, person), snapshots, PTZ and presets, codec switch, recorder channels | 0057 |
| TP-Link Tapo (`tapo`, local API and Tapo's own stream; the TP-Link password) | Tapo cameras and doorbells; battery cameras and doorbells behind an H200 or H500 hub, as its channels | with a Camera Account, RTSP and ONVIF's events (person, vehicle, pet; a real C100 checked: H.264 only, motion and person, no PTZ or talk over ONVIF); without one, Tapo's encrypted stream (H.264/H.265, G.711); presets and PTZ steps, privacy, light, siren, a picture, talk, doorbell presses | 0059 |
| TP-Link Kasa (`kasa`, its local HTTPS stream; the TP-Link account's email and password) | Kasa cameras and the KD110 doorbell (KC100 to KC420WS, EC60, EC70) | live video (H.264) and sound (µ-law) from the camera on the LAN, its name and model, pictures from its video (ADR 0106); no events or PTZ (Kasa keeps them in TP-Link's cloud) | 0079, 0106 |
| DoorBird (`doorbird`, its LAN API and RTSP; a DoorBird user) | DoorBird video door stations (D10x, D11x, D21x, D2101V, D1101V) | live video (H.264) with the door station's sound (µ-law), presses that ring, motion, snapshots, talk; never the door's relays | 0080 |
| ESeeCloud and dvr163 (`bubble`, their bubble stream over HTTP, or ESeeCloud's newer `/livestream`; the device's login) | DVRs, NVRs and cameras watched with the ESeeCloud or dvr163 apps (often JUAN boards), and newer ESeeCloud cameras | a recorder's inputs as channels, live video (H.264 or H.265) and sound (A-law); pictures (the newer cameras' own, else from an H.264 keyframe, ADR 0106); no events or PTZ | 0081, 0090, 0106 |
| GoPro (`gopro`, the Open GoPro HTTP API and its MPEG-TS over UDP; no login) | HERO9 to HERO13 Black plugged into the hub by USB (found by discovery), or the hub on the camera's own Wi-Fi | live video (H.264, or H.265 from HERO13's preview) while someone watches or records; no sound, pictures or events | 0091 |
| Creality (`creality`, its `webrtc_local` on port 8000; no login) | K2, K2 Plus and K2 Pro 3D printers' cameras | live video (H.264) over WebRTC on the home network, pictures from it; no sound or events | 0093, 0106 |
| Xiaomi (`xiaomi`, miss over CS2 or TUTK; opt-in) | Mi Home cameras whose video comes over CS2 (C200, C300, C400, C500, CW300, CW400, Mi 360 2K…) or the older TUTK (whichever vendor Xiaomi's cloud names for the camera; ADR 0082): the key comes from Xiaomi's cloud on every connect, video and sound from the camera on the LAN | H.265/H.264 with sound (Opus becomes G.711); no events, snapshots or PTZ | 0060, 0082 |
| eufy (`eufy`, eufy's P2P; opt-in) | eufy cameras and HomeBases through eufy's own app protocol: keys from eufy's account API, video and sound from the station on the LAN | H.264/H.265 with AAC; a HomeBase's cameras; no events (eufy's cloud push), snapshots or PTZ | 0060 |
| Vivint (`vivint`, RTSP on the LAN; opt-in) | Vivint cameras and doorbells (Doorbell Camera Pro, Outdoor and Indoor Camera Pro) on a Vivint panel, signed in with the Vivint account (email, password, Vivint's code; only the refresh token is kept): the RTSP logins come from Vivint's cloud, video and sound from the camera or the panel on the LAN | every system's cameras as channels, HD and SD with sound (Opus becomes G.711), Vivint's newest thumbnail, motion, a person, doorbell presses and the privacy switch from Vivint's event channel; no talk, PTZ or siren; never the alarm | 0072 |
| Roborock (`roborock`, its camera's commands through Roborock's cloud, WebRTC on the LAN; opt-in) | Roborock vacuums with a camera (S6 MaxV, S7 MaxV, S8 MaxV Ultra, Qrevo MaxV), signed in with the Roborock account (its email and emailed code) and the camera's pattern if set: the keys and the camera's commands go through Roborock's cloud, video and sound on the home network only | the account's vacuums as channels, live video (H.264) and sound (Opus becomes G.711) while someone watches or records; never a command that moves the vacuum; no events, pictures or PTZ | 0094 |
| Ring (`ring`, Ring's cloud; opt-in per camera) | Ring video doorbells and cameras (Doorbell, Battery Doorbell, Stick Up Cam, Spotlight Cam, Floodlight Cam, Indoor Cam…), signed in with the Ring account (email, password, Ring's code) | the account's devices as channels, snapshots, dings and motion (person where Ring says), siren and floodlight; live video, recording and two-way talk **through Ring's servers**, only once the owner turns it on for the camera (talk on every Ring-made camera and doorbell, not a third-party camera Ring shows) | 0061 |
| Arlo (`arlo`, Arlo's cloud; opt-in per camera) | Arlo cameras and video doorbells (Pro, Ultra, Essential, Go, Video Doorbell…), on a base station or on Wi-Fi alone, signed in with the Arlo account (email, password, Arlo's code when it asks; the hub keeps the password, sealed: Arlo gives no refresh token) | the account's cameras as channels (a base station's named with it), Arlo's last picture as the snapshot (nothing woken), motion, doorbell presses and Arlo's person, vehicle and animal from its event broker; live video, sound and recording **through Arlo's servers** (RTSPS, checked against the web's roots and Arlo's domains), only once the owner turns it on for the camera; no talk, siren or light. A base station's cameras also work without Arlo's cloud through HomeKit | 0065 |
| Blink (`blink`, Blink's cloud; opt-in per camera) | Blink cameras on a Sync Module (Outdoor, XT, Wired Floodlight), Minis and Video Doorbells, signed in with the Blink account (email, password, Blink's PIN; only the refresh token is kept) | the account's cameras as channels (a Sync Module's named with it), Blink's last thumbnail as the snapshot (nothing woken), motion and doorbell presses from the account's clips (polled every 30 s); live video and sound **through Blink's servers** (immis, checked against the web's roots and Blink's domains), only once the owner turns it on for the camera: no Blink plan needed, about 5 minutes a view, then the hub starts the next; no talk, siren or light | 0066 |
| SimpliSafe (`simplisafe`, SimpliSafe's cloud; opt-in per camera) | SimpliSafe cameras and doorbells (SimpliCam, Wireless Indoor Camera, Outdoor Camera, Video Doorbell Pro), signed in on SimpliSafe's own page on a computer (the email in the app; only the refresh token is kept) | every system's cameras as channels, motion and doorbell presses from SimpliSafe's event socket, the media server's picture for the older cameras (else an event's), the privacy shutter as privacy mode; live video and sound **through SimpliSafe's servers** (FLV, or WebRTC through its LiveKit servers or Kinesis), only once the owner turns it on for the camera: no plan needed; no talk, siren or light; never the alarm | 0068 |
| Wyze (`wyze`, Wyze's cloud; opt-in per camera) | Wyze cameras and doorbells (Cam v2, v3, v3 Pro, v4, Pan v2, v3, Pro, Floodlight, OG, Outdoor, Battery Cam Pro, Video Doorbell, Doorbell v2, Duo Cam Doorbell), signed in with the Wyze account (email, password, Wyze's code) and the owner's own developer API key from Wyze's console (only the refresh token is kept; never the password or the key) | the account's cameras as channels, motion, people, vehicles, pets and doorbell presses from Wyze's event list (polled every 10 s), an event's picture or Wyze's last thumbnail (nothing woken); **cameras on DTLS firmware play at home first** over TUTK (their keys from Wyze's device list, video and sound from the camera's LAN address, 2K where the model has it, talk when it sends G.711 or PCM; ADR 0082); otherwise, or when one isn't reachable at home, live video and sound **through Wyze's servers** (WebRTC over a Kinesis Video Streams channel Wyze signs), only once the owner turns it on for the camera; Wyze's rate limit held to; no PTZ, siren or light. The Pan v4 and Wyze's Gwell-made cameras (OG, Duo) can't be played at home; the Cam v3 and Pan v3 also work without Wyze's cloud on its RTSP firmware | 0070, 0082 |
| Verkada (`verkada`, Verkada's official API; opt-in per camera) | Verkada's business cameras (domes, bullets, minis, fisheyes, PTZ) in a Verkada organization, added with the organization's id and an API key its admin makes in Command (the cameras' read permission and live streaming; only the key is kept) | the cameras the key reaches as channels, motion, people and vehicles from Verkada's events (polled every 10 s, for the alert rules set in Command), Verkada's latest thumbnail; live video and sound **through Verkada's servers** (its Streaming API's HLS), only once the owner turns it on for the camera; Verkada's rate limit held to; no talk, PTZ or siren. Its Low-Latency RTSP on the LAN is turned on per camera in Command: unlisted for now (as Meraki's) | 0073 |
| Ivideon (`ivideon`, Ivideon's cloud as its web app signs in; opt-in per camera) | Ivideon's own cameras, partner cameras with its firmware and cameras on Ivideon Server, added with the Ivideon account's email and password (only Ivideon's refresh token is kept) | the account's cameras as channels, Ivideon's live preview as the picture; live video and sound **through Ivideon's servers** (fMP4 over its live-stream WebSocket), only once the owner turns it on for the camera; no events, talk, PTZ or siren | 0101 |
| HomeKit (`homekit`, Apple's HAP on the LAN; the setup code) | HomeKit cameras and doorbells paired by the hub itself, once removed from Apple Home: Eve Cam, Logitech Circle View (and its doorbell), Aqara G2H, G2H Pro, G3, Doorbell G4, Netatmo, ecobee SmartCamera, Onvis, Arlo through its base station (a bridge's cameras as channels) | found by mDNS; H.264 over SRTP from the camera, sound when it's G.711 or Opus (AAC-ELD: video only); snapshots, motion, doorbell presses, talk where it has a speaker; no PTZ or siren | 0062 |
| Matter (`matter`, Matter 1.5 over the home network; the setup code) | Matter 1.5 cameras and video doorbells already in Apple Home, Google Home or SmartThings, shared from there (Aqara G350; Tapo C260, C560WS, C660 and Ezviz C6c 4K certified mid-2026): the hub joins as another admin | live video over WebRTC (H.264, Opus), motion zones and occupancy as motion, a doorbell's button, snapshots where the camera has them; no PTZ or talk yet; **not yet tried on a real Matter camera** | 0063 |
| Google Nest (`nest`, Google's SDM API; opt-in per camera) | Nest Cam (battery, wired, with floodlight), Nest Doorbell (battery, wired), and the older Nest Cam IQ, Nest Cam Indoor and Outdoor, Nest Hello and Nest Hub Max, through the owner's own Device Access project, OAuth client and Pub/Sub subscription (Google's consent page) | the shared devices as channels, motion, people and chimes (from Pub/Sub), event pictures on the older cameras; live video and recording **through Google's servers** (WebRTC, or RTSPS on the older ones), only once the owner turns it on for the camera; no talk-back, PTZ, siren or live picture (the API has none); **not yet tried with a real Google account or Nest device** | 0064 |
| ONVIF (`onvif`) | any ONVIF Profile S/T camera: Axis, Hanwha, Bosch, Uniview, Milesight, i-PRO, Tapo, VIGI, Grandstream, D-Link and more | events (motion, person, vehicle, pet, line, intrusion), PTZ and presets, codec switch, talk | 0051 |
| RTSP (`rtsp`) | anything with an RTSP link, through a preset or a pasted link (`rtsp://` or `rtsps://`) | live view and recording; pictures from its preset's address, else from an H.264 keyframe | 0052, 0055, 0106 |
| External drivers | anyone's, over the driver protocol | what the driver offers | 0021 |

## Video and sound

- **Video:** H.264 and H.265. Both phones decode H.265 over WebRTC; a phone
  that can't is sent an H.264 stream, or told to switch the camera to H.264
  (a one-tap switch where the driver has one). MJPEG-only cameras (Mobotix
  Mx4/Mx5) aren't supported. ADR 0049.
- **Sound:** AAC and G.711 (A-law, µ-law), live as Opus, recorded as the
  camera sent it. G.726, L16 and other codecs stay silent. ADR 0050.
- **Sound alerts:** the hub hears loud sounds and crying in the sound of
  any camera whose stream it keeps open (AAC or G.711), off until chosen per camera
  (Camera settings → Sound alerts). Not battery cameras, video through a
  maker's cloud or streams opened on demand. ADR 0117.
- **Encrypted RTSP (RTSPS):** through a TLS bridge, the camera's certificate
  pinned when it's added. ADR 0055.
- **Pictures:** a camera's own where its driver takes them. A camera with
  none of its own (most RTSP presets, ONVIF cameras with no snapshot
  address, plain RTSP, Kasa, Creality) gets its thumbnails and event and
  alert pictures from one H.264 keyframe of its video, decoded by the hub
  when a picture is asked for (OpenH264). Not for H.265 streams, battery
  cameras, or video through a maker's cloud or opened only on demand.
  ADR 0106.

## Motion zones and privacy zones on any camera (ADR 0112)

A camera without its own zones or masks gets the hub's, under Camera
settings → Motion zones and Privacy zones.
- **Motion zones** (a 32 × 18 grid, sensitivity 1–10): detections outside
  the zone are dropped. Where the camera reports where it saw something
  (Dahua's IVS boxes), the hub places those; otherwise the hub watches
  the camera's H.264 sub stream itself, every frame when there's room and
  one picture every few seconds when not. H.265, battery and on-demand
  cameras can't be watched this way, and the page says why.
- **Privacy zones** (up to 8 rectangles) black out the hub's own pictures:
  snapshots and event pictures. The app covers them over
  live video. **Live streams and recordings still show these areas**: the
  hub doesn't re-encode video. A camera that needs them gone from its
  recordings needs its own privacy masks.

## Presets by how they connect

A preset fills the camera's RTSP paths and says the setup step its own app
needs first (e.g. Tapo: a Camera Account).

- **Native driver first:** Hikvision (cameras, older cameras, recorders),
  Dahua (cameras, doorbells, recorders), Amcrest, Lorex, EmpireTech, IC
  Realtime, Honeywell equIP, Q-See, Imou, Annke recorders, LTS, Ezviz,
  Xiongmai, UniFi Protect, TP-Link Tapo with the TP-Link password (battery
  cameras and hubs need it), TP-Link Kasa, DoorBird, ESeeCloud and dvr163
  (only their own drivers).
- **ONVIF on by default:** TP-Link Tapo without the TP-Link password
  (cameras, dual-lens, doorbells),
  TP-Link VIGI, Mercusys, Uniview, Milesight, Hanwha Vision, Bosch (incl.
  INTEOX), Axis (needs an ONVIF user), i-PRO / Panasonic, Grandstream GSC,
  Digital Watchdog MEGApix, D-Link DCS, Mobotix MOVE, Interlogix TruVision,
  OpenIPC and Thingino firmware, Yi with yi-hack.
- **RTSP preset only:** Aqara camera hubs, eufy (wired, HomeBase), Wyze
  (RTSP firmware; RTSPS first; else its cloud, ADR 0070), SwitchBot,
  Foscam, VStarcam, SV3C, Wansview, ZOSI, Swann and Night Owl recorders, Sunell, Avigilon, Cisco Meraki, ACTi,
  GeoVision, Pelco Sarix, Sony SNC, Vivotek, IDIS, Tiandy, IMILAB, CamHi,
  V380, Yoosee, Tuya with ONVIF firmware. Bosch Smart Home (RTSPS) plays
  but stays unlisted until Bosch's API terms are checked.

Entries marked `unverified` in the catalog (12) come from crowd-sourced lists
only; `community` (35) from community guides; `source` (92) from the makers'
own documents or code.

## With the maker's cloud for keys, as an opt-in (ADR 0060)

Some cameras stream on the home network but connect only with keys their
maker's cloud hands out. Camstead adds them only when the owner turns on
"Uses Xiaomi's servers to connect" (or eufy's) for that camera: the
maker account's login goes to the maker's login only, and video and sound
come from the camera's LAN address, never through the maker's relay.

- **Vivint** (`vivint` preset, ADR 0072): signed in to the Vivint account
  (its password, then the code Vivint texts or an authenticator's; only
  Vivint's refresh token is kept) for each camera's RTSP address and login
  on the home network, the camera's own stream or the panel's proxy. Video
  and sound come from there only (never Vivint's relay), and go on with
  Vivint's cloud down; motion, a person, doorbell presses and the privacy
  switch come from Vivint's event channel. Nothing ever arms, disarms or
  sounds the alarm. Vivint's terms don't allow unofficial integrations;
  Vivint may block this. Not yet tried with a real Vivint account.
- **Roborock** (`roborock` preset, ADR 0094): signed in to the Roborock
  account with the code Roborock emails (the camera's pattern, if the
  owner drew one, typed as its digits), for the vacuums' keys. The
  camera's commands go through Roborock's servers; its picture and sound
  come over WebRTC on the home network only, never Roborock's relay, and
  only while someone watches or records. Only the camera's commands are
  ever sent: nothing moves, docks or cleans the vacuum. The vacuum may
  say that remote viewing is on; the Roborock app's own view is never
  stopped. Not yet tried with a real Roborock account or vacuum.
- **Xiaomi** (`xiaomi` preset): CS2 cameras, and the cameras Xiaomi's
  cloud names TUTK for (miss over TUTK's older sessions 16 and 25, ADR
  0082). A key on every connect, so these cameras need the internet each
  time they connect. MTP, Agora and the older (pre-miss) models aren't
  spoken yet. The hub must be on the camera's subnet.
- **eufy** (`eufy-p2p` preset): best with a second eufy account shared
  from the owner's, since a login ends the eufy app's session on the same
  account. Wired cameras with "NAS (RTSP)" can still use the `eufy` link
  preset without any cloud.
- **Wyze at home** (`wyze-cloud` preset, ADR 0082): the Wyze sign-in the
  owner already gave (ADR 0070) hands out each camera's TUTK UID and ENR,
  and a camera on DTLS firmware plays from its LAN address over TUTK, with
  DTLS 1.2 of Camstead's own (go2rtc's protocol, MIT): no first-view
  question, nothing through Wyze's live view, talk at home. The keys are
  read from Wyze again each time and kept in memory only, so video goes on
  with Wyze's cloud down while the hub runs, but a hub that restarts with
  it down waits for it. "Video through Wyze" is then only for when the
  camera can't be reached at home. Cameras added before 2026-10-23 stay on
  Wyze's cloud until added again.

## Tapo with the TP-Link password (ADR 0059)

Tapo's local API and its encrypted stream log in with the owner's TP-Link
account password, which the camera checks itself on the home network; the hub
keeps it, sealed like a camera password. Nothing goes to TP-Link while
watching. A wrong password is tried once, then held 30 minutes. The camera
needs "Third-Party Compatibility" on in the Tapo app. Battery cameras stream
only while watched or recorded, and their detections stay in TP-Link's cloud
(doorbell presses work).

## TP-Link Kasa on the home network (ADR 0079)

Kasa cameras (KC100 to KC420WS, EC60, EC70, the KD110 doorbell) have no
RTSP or ONVIF. Add camera → TP-Link Kasa takes the camera's address and
the TP-Link account's email and password, which the camera checks itself;
nothing goes to TP-Link. Live video and sound only: Kasa's detections and
pictures stay in TP-Link's cloud. The camera streams to one client at a
time, so the Kasa app's live view waits while Camstead watches. Older
firmware that offers only RSA key exchange (the EC71) is refused. Checked
against a fake only.

## DoorBird door stations (ADR 0080)

Add camera → DoorBird takes the door station's address and a DoorBird
user made in the DoorBird app, with the rights to watch and the
API-Operator right (for presses and motion). Live video comes from its
RTSP with its microphone's sound, presses ring like any doorbell's, and
talk goes to its speaker. Camstead never opens the door: its relays stay
in DoorBird's app. Checked against a fake only.

## ESeeCloud and dvr163 devices (ADR 0081)

Add camera → ESeeCloud takes the device's address (and its port, when
it isn't 80 or 34567) and its own admin login. A recorder's inputs come
as channels to choose. Live video and sound come over the device's
"bubble" stream, whose login travels unencrypted on the home network, as
the device's own app sends it. No events or pictures: for motion, add it
with ONVIF where it has it. Checked against a fake only.

Newer ESeeCloud cameras that don't speak bubble play over their own
`/livestream` stream instead (ADR 0090): the same add, the same login
(as Basic auth), H.265 or H.264 with A-law, and their picture. Checked
against a fake only.

## GoPro and Creality printers, with no login (ADR 0091, 0093)

Add camera → GoPro takes the camera's address alone: plugged into the
hub by USB it is at `172.2X.1YZ.51:8080` (the hub finds it), or on the
camera's own Wi-Fi at `10.5.5.9:8080`. Its webcam (or, on HERO9 to
HERO11 over Wi-Fi, its preview) streams to the hub only while someone
watches or records, with no sound; the hub never presses its shutter or
changes a setting. Webcam needs Wired USB Control off; the camera on the
home network (COHN) isn't built. Add camera → Creality takes a K2
printer's address: its camera's WebRTC on port 8000, video only. Both
checked against fakes only.

## Matter cameras, beside their ecosystem (ADR 0063)

A Matter 1.5 camera can belong to several ecosystems at once. In its app
(Apple Home, Google Home, SmartThings), share it with another app: that
shows a setup code (11 digits and a QR code) for a few minutes. Add
camera → Matter takes the code, typed or scanned, and the camera's address
if you know it (else the hub finds it on the home network). The camera
stays in its ecosystem; Camstead is listed there as one more connected
service ("Camstead"), and removing the camera from Camstead removes it
from that list. Video comes straight from the camera on the home network,
over WebRTC; the hub opens it only while someone watches or records.
Built against rs-matter's own camera example and a fake; **no real Matter
camera has been tried yet**, and the camera's device attestation isn't
checked.

## Through the maker's cloud, as an opt-in (ADR 0061)

Ring has no local video at all. Camstead signs in to the Ring account (only
Ring's refresh token is kept) and gets snapshots, dings and motion from
Ring's cloud. **Live video comes through Ring's servers**, so the app asks
the first time the camera is opened (Turn on / Not now), per camera, and
the camera's settings have the switch. Talk goes back the same way, only
while that's on. Ring's terms don't sanction
third-party clients (as with Homebridge and Scrypted); Ring may change or
block it, and its end-to-end encrypted devices can't be reached. Not yet
tried with a real Ring account.

Google Nest (ADR 0064) works the same way, through Google's own Smart
Device Management API. Each owner sets up their own Device Access project
(Google charges US$5 once), an OAuth client and a Pub/Sub subscription in
their Google Cloud project, as Home Assistant's Nest integration asks;
Add camera takes them, opens Google's consent page in the phone's
browser, and takes back the address it ends on. Only the refresh token
with the client is kept. Events come from the owner's subscription; the
API has no talk-back and no picture on demand. Not yet tried with a real
Google account or Nest device.
**Arlo** (ADR 0065) works the same way: signed in to the Arlo account, the
account's cameras as channels, live video only once the owner says, per
camera. Arlo's tokens last two hours and Arlo gives no refresh token, so the
hub keeps the Arlo password (sealed like a camera password, sent only to
Arlo's sign-in). Snapshots are Arlo's last picture, so no battery camera is
woken for one. Arlo's terms forbid unapproved apps; Arlo may block this. A
base station's cameras also work locally through HomeKit (the
`arlo-homekit` preset). Not yet tried with a real Arlo account.

**Blink** (ADR 0066) too: signed in to the Blink account (only Blink's
refresh token is kept), live video only once the owner says, per camera.
Live view needs **no Blink plan**; each view lasts about five minutes (the
hub starts the next while someone watches, with a short gap) and wakes a
battery camera. Snapshots are Blink's last thumbnail; motion and doorbell
presses come from Blink's clips, polled every 30 s, so they arrive late.
Blink's terms forbid reverse engineering; Blink may block this. Not yet
tried with a real Blink account.

**Tuya and Smart Life** (ADR 0067) work the same way, through Tuya's
official IoT Development Platform: each owner makes their own Tuya cloud
project (free trial services that Tuya asks to extend every few months),
links their Smart Life or Tuya Smart account to it with the app's QR scan,
and gives Add camera the project's Access ID and Access Secret (the secret
is kept, sealed: every request to Tuya is signed with it). The linked
account's cameras and doorbells are channels; live video only once the
owner says, per camera, as an RTSPS link Tuya hands out for each view.
Motion, people and doorbell presses come from Tuya's message service, in
the data centers that have one. No snapshot, talk or PTZ through Tuya's
cloud. Cameras with ONVIF work without it (the `tuya` preset). Not yet
tried with a real Tuya project or camera.

**SimpliSafe** (ADR 0068) too, with its own sign-in: Add camera asks for
the account's email, then gives SimpliSafe's sign-in page to open on a
computer (a phone hands its last address to SimpliSafe's app). After
signing in there, the browser's console shows the address the page ended
on (`com.simplisafe.mobile://…`); paste it back. Only SimpliSafe's refresh
token is kept. Live view needs **no SimpliSafe plan**; it comes as FLV for
the older cameras and over WebRTC for the newer ones (SimpliSafe's LiveKit
sessions last ten minutes, then the hub opens the next). The privacy
shutter the owner set for the alarm's mode is privacy mode for Camstead,
and nothing ever arms, disarms or changes the system. SimpliSafe's terms
forbid reverse engineering its app; SimpliSafe may block this. Not yet
tried with a real SimpliSafe account.

**Wyze** (ADR 0070) too: each owner makes a developer API key on Wyze's
console (developer-api-console.wyze.com; one per account, valid a year),
and Add camera takes the account's email and password with the key and its
id, then Wyze's code when it asks. Only Wyze's refresh token is kept; the
password and the key never are, so signing in again asks for them. Live
video only once the owner says, per camera, over WebRTC through a Kinesis
Video Streams channel Wyze signs for the camera (as SimpliSafe's newer
cameras); Wyze's plans may limit live view outside its app. Events come
from Wyze's event list, polled every 10 s, so they arrive late; pictures
are an event's or Wyze's last thumbnail. Wyze's terms forbid apps it
hasn't approved; Wyze may block this. The Cam v3 and Pan v3 also work
without Wyze's cloud on its RTSP firmware (the `wyze` preset). Not yet
tried with a real Wyze account.

**Verkada** (ADR 0073) too, through Verkada's official API: an
organization admin makes an API key in Command (Admin, API & Integrations)
with the cameras' read permission and live streaming, and Add camera takes
the organization's id (at the top of that page) and the key; no code. The
key is kept (sealed in Phone only), and a new key given for one camera
serves the organization's other cameras. Live video only once the owner
says, per camera, as HLS through Verkada's Streaming API (a few seconds
behind); events come from Verkada's events, polled every 10 s, and only
for the alert rules the organization set in Command. Verkada's API Use
Policy allows integrations with the organization's own key; integration
partners need a separate agreement with Verkada. Its Low-Latency RTSP on the LAN needs a toggle in Command, so
it's left out for now, as Meraki's. Not yet tried with a
real Verkada organization.

**Ivideon** (ADR 0101) too, signed in as Ivideon's own web app signs in
(the account's email and password; only Ivideon's refresh token is
kept, sealed in Phone only). Every server's cameras are the account's
channels; live video only once the owner says, per camera, as fMP4 over
Ivideon's live-stream WebSocket; pictures from Ivideon's live preview; no
events (no open-source client reads them). Ivideon's terms forbid
automated tools, and its own route for apps is partner credentials; Ivideon may block this. A sign-in that asks
for a code isn't supported yet. Not yet tried with a real Ivideon
account: the account's token on the live stream is seen in no
open-source client.

## HomeKit cameras, paired by the hub (ADR 0062)

A HomeKit camera takes one controller: it must be **removed from Apple
Home** (or reset) before the hub can pair with it, and then it isn't in
Apple Home any more. Add camera finds it by mDNS (and says when it's still
in Apple Home); the owner types the 8-digit setup code or scans the QR code
on its label. The hub keeps its own pairing keys (sealed in Phone only),
never the code. A wrong code is tried once, then held 30 minutes (the
camera itself refuses pairing after 100 failed tries until it's reset).
Everything stays on the LAN. Removing the camera from Camstead removes the
hub's pairing from it. Checked against HAP-python and the hub's own fake,
not yet a real HomeKit camera; HomeKit Secure Video's recordings and
cameras that speak HAP only over Bluetooth or Thread aren't reached.

## Through a server of the owner's (bridges, ADR 0074)

A server on the home network that already holds cameras adds them all with
one login, each as a channel, the way a recorder's are added. Everything
stays between the hub and that server; it isn't a maker-cloud exception.

- **Home Assistant** (ADR 0075): its address (local, or the owner's own
  remote address such as Nabu Casa's) and a long-lived access token
  (profile, Security). Every camera Home Assistant can stream plays over
  its WebRTC, which needs Home Assistant's go2rtc (built in since 2024.11
  on HA OS and the container). Snapshots come from Home Assistant; events
  from each camera's sensors: motion, a person, a vehicle, a pet and a
  doorbell's ring, as the camera's integration names them. A camera Home
  Assistant itself reaches through its maker's cloud comes that way.
  Checked against a fake and a real Home Assistant 2026.9.4 with go2rtc,
  not yet against one in daily use.
- **Synology Surveillance Station** (ADR 0076): the NAS's address and a
  DSM account allowed in Surveillance Station, without 2-step
  verification. Every camera it records plays from Surveillance Station's
  own RTSP (a fresh link each time, as its stream keys expire); snapshots
  and motion come from Surveillance Station: motion only from cameras
  that record on motion, alarms or analytics, not continuously. Checked
  against a fake only.
- **Frigate** (ADR 0077): its address (8971 with a Frigate user, a viewer
  is enough, or 5000 on the home network without one). Every camera
  with a go2rtc restream plays from it, main and sub; events are
  Frigate's own detections (people, vehicles, animals, sounds, motion)
  from its WebSocket, no MQTT broker needed. Checked against a fake only.
- **Blue Iris** (ADR 0078): its web server's address (port 81) and a Blue
  Iris user. Every enabled camera plays from Blue Iris's own RTSP server;
  motion and its AI's alerts come every 2 s; PTZ cameras go to their
  presets 1 to 20. Checked against a fake only.
- **Flussonic Media Server** (ADR 0092): its address and the login its
  config names (`view_auth` is enough). Every stream it serves plays over
  MSE-LD; previews come from it (its thumbnails on), and motion, faces
  (people) and vehicles from its episodes. A stream behind a playback
  authorization backend needs a token the hub doesn't have. Checked
  against a fake only.
- **Milestone XProtect** (ADR 0098): the API Gateway's address (the
  management server) and an XProtect user: a basic user, or a Windows user
  typed as DOMAIN\name. Every camera it records plays over the gateway's
  WebRTC (H.264; its microphone's sound from 2025 R2), with live pictures,
  motion and the analytics events named for people, vehicles, animals or
  doorbells (2023 R3 and later). Checked against a fake only.

## Not reachable without the maker's cloud

ADT,
Canary, Furbo, SwitchBot's older cameras, Xiaomi's MTP and Agora models, Wyze's Cam Pan v4 (Agora
only), Wyze's Gwell-made cameras (OG, Duo Cam) and Wyze firmware without
DTLS (through Wyze's cloud, ADR 0070). Wyze's and Xiaomi's TUTK cameras are
reached at home since ADR 0082. Live view away from home without a hub
isn't offered for any brand (ADR 0103).

**Other TUTK (Kalay) brands** aren't added: go2rtc's TUTK serves only
Wyze and Xiaomi, and other makers' cameras need a UID and a per-camera
password or key that only their apps' private APIs or decompiled code give
(Furbo's open-source client, for one, uses keys taken from its app).

**Canary** isn't built (ADR 0069): its service runs, but its live view
answers nobody but Canary's own apps since 2026-08 (the one open-source
client's watch-live session gets `403`), off the phone it needs Canary's
Premium plan, and Arlo bought Canary's products in March 2026.

**Furbo** isn't built (ADR 0071): its dog and cat cameras have no API,
RTSP or ONVIF, and the only open-source live view (ha-furbo) runs
ThroughTek's closed TUTK library with a licence key and a protocol taken
from Furbo's decompiled app.

**SwitchBot's older cameras** (Indoor Cam, Pan/Tilt Cam, Pan/Tilt Cam
2K, Outdoor Spotlight Cam) run Tuya's SDK inside SwitchBot's app with no
RTSP and no documented way out; the newer ones (Pan/Tilt Cam Plus 2K and
3K, Outdoor Pan/Tilt Cam 3K, the Video Doorbell) play on the LAN through
their Camera Account (the `switchbot` presets). SwitchBot's cloud route
rests on values taken from its app (ADR 0097, "SwitchBot, re-checked").

**Yandex**'s cameras aren't offered (ADR 0096 has the findings).

The rest of go2rtc's sources (MJPEG, USB webcams and more): where each
stands is in ADR 0097. Milestone XProtect works through its own API
Gateway (ADR 0098); Ivideon (ADR 0101) through its cloud.

## Not built yet

- **Ezviz's RTSP switch** (turning local RTSP back on after a reboot): not
  built; the owner turns it on in the Ezviz app.
- **Matter**: talk, PTZ, siren and light (ADR 0063).
- **HomeKit**: HomeKit Secure Video, AAC-ELD sound.
- **Axis VAPIX**: Axis works through ONVIF.
- **GoPro on the home network** (COHN, its own certificate and login):
  GoPro works on the hub's USB or its own Wi-Fi (ADR 0091).
- **Milestone XProtect**: its PTZ, the Open Network Bridge's RTSP and
  H.265 cameras (its WebRTC sends H.264 only; ADR 0098).
- **Flussonic Watcher**: Flussonic Media Server works (ADR 0092).
