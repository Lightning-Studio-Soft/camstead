# Status

Last updated: 2026-12-29. What is true now, by area. Why it is so:
[`decisions/`](decisions/). What was run, and on what: [`qa/`](qa/). The exact
behaviour: [`../contracts/`](../contracts/).

"Fakes" below means a program of ours that answers like the device or the
service. Nothing checked only against fakes is claimed to work on the real one.

## Releases

| Version | Date | State |
|---|---|---|
| 1.0.13 (44) | 2026-12-29 | The iPhone app only, on TestFlight: 1.0.12 plus #51, #52 and #53. Built on a maintainer's Mac (GitHub had none free) from the code of `f71bdda`. Not tagged, no downloads, not on Google Play, not sent for review |
| 1.0.12 (43) | 2026-12-28 | Released: the desktop app, the Android APK and the hub on mycamstead.com and in the GitHub release v1.0.12 (tag `9e9e4df`), the first with no approval on the way (#44). On Google Play's internal track and TestFlight. In review at the App Store since 2026-12-28, in 1.0.10's place (released by hand after approval). Sent to Google Play for review the same day (live by itself when approved). The production cloud runs its code |
| 1.0.11 (42) | 2026-12-27 | Released: the desktop app, the Android APK and the hub on mycamstead.com and in the GitHub release v1.0.11 (tag `34c4c97`). On Google Play's internal track and TestFlight. Not sent for review at either store |
| 1.0.10 (41) | 2026-12-26 | Released: the desktop app, the Android APK and the hub on mycamstead.com and in the GitHub release v1.0.10 (tag `96057a1`). On Google Play's internal track and TestFlight. Not on the App Store: 1.0.12 took its place in App Review. On Google Play since 2026-12-26 |
| 1.0.9 (40) | 2026-12-26 | Released: the desktop app, the Android APK and the hub on mycamstead.com and in the GitHub release v1.0.9 (tag `818c7c2`). On Google Play's internal track and TestFlight. Not sent for review at either store |
| 1.0.8 (39) | 2026-12-25 | Released: the desktop app, the Android APK and the hub on mycamstead.com and in the GitHub release v1.0.8 (tag `6148f51`), the first release made start to finish on GitHub's machines. On Google Play's internal track and TestFlight. Not sent for review at either store |
| 1.0.7 (38) | 2026-12-20 | The phone app only: build 37 plus #19 (an alert opened once, never an old link), #20 (a quick link away from home, even after the phone slept) and #21 (an event's alert picture at once, a spinner wherever the app waits). On Google Play. Not on the App Store: 1.0.10 took its place in App Review |
| 1.0.7 (37) | 2026-12-18 | The phone app only: build 36 plus the doorbell fixes (#7 to #16). On Google Play since 2026-12-18. Not on the App Store: build 38 took its place in App Review. Play's "Sign in details" give its reviewers the review account |
| 1.0.7 (36) | 2026-12-16 | Released: the desktop app, the Android APK and the hub on mycamstead.com and in the GitHub release v1.0.7 (tag `5b02bd1`; the downloads' `release.json` and the images name `ed6a20f`, the same code before the history's authors were rewritten on 2026-12-17), the day the repository went public. Not in the stores: Google Play rejected it (its reviewer had no account to sign in with) and it left App Review for build 37. The production cloud runs its code |
| 1.0.7 (35) | 2026-12-16 | On Google Play since 2026-12-16, with Cloud AI Max. Not on the App Store: build 36 took its place in App Review |
| 1.0.6 (33) | 2026-12-15 | Released: hub and desktop downloads on mycamstead.com, and on Google Play since 2026-12-16 (the first production release). Not on the App Store: 1.0.7 took its place in App Review |
| 1.0.5 (29; iPhone 28) | 2026-12-10 | Downloads, Play internal testing, TestFlight |
| 1.0.4 (28) | 2026-12-10 | The same |
| 1.0.3 (27), 1.0.2 (26) | 2026-12-09 | The same |
| 1.0.1 (25) | 2026-12-08 | The same |
| 1.0.0 (24) | 2026-12-06 | First release, with the production cloud and the container images |

- **Store name:** "My Camstead: Home Cameras" in both stores since 2026-12-16
  (it was "Camstead: Home Cameras"). From 1.0.7 the phone's home screen says
  "My Camstead"; the app, the site and the code keep "Camstead".
- **Age:** the terms allow 13 and over, with a parent's permission under 18.
  Google Play's target audience stays 18 and over (decided 2026-12-16): adding
  13 to 15 would bring Google's Families policy, which isn't checked yet.
- **On main, not in a hub download yet:** a phone rejoins from anywhere on the hub's own
  home network, not only its /24 (eero and Deco networks). Checked with a
  /22 on a Linux adapter, not on a real phone.
- **Google Play** sent 1.0.6 back on 2026-12-16: the privacy policy didn't say
  how the app uses location. The policy now has a "Location" paragraph, and
  it went back for review the same day. Play approved it, and 1.0.6 has been
  live on Google Play since 2026-12-16.
- **1.0.13, on TestFlight only:** Restore looks for the home on the four /24s around
  the phone, not one (eero and Deco networks); an iPhone that finds nothing
  names its Local Network switch; a scanner refused the camera says so. Both
  open the phone's settings. Not checked on a real phone.
- **1.0.13, on TestFlight only (homes):** a phone with a hub can add another home:
  a second hub, or Phone only for a place with none, on iPhone and Android.
  Switch home lists them. 46 of 46 journeys passed. Not checked on a real phone.
- **1.0.12 fixes** an iPhone set up from a backup, stuck on Restore with its home
  "On this device" and no way on (#46). 1.0.10 still has it, so 1.0.12 took its
  place in App Review on 2026-12-28. 46 of 46 journeys passed, and signing in
  works again on the maintainer's phone. Not checked: an iPhone known to be set
  up from a backup, and installing it on a computer.
- **1.0.11 lets** someone the hub doesn't know yet ask its owner to join, from
  Restore on the home's Wi-Fi, and shows "Sign in" wherever the app opens (#42).
  44 of 44 journeys passed. Not checked: asking on real phones, and installing it
  on a real phone or computer.
- **1.0.10 puts** a full-width "Sign in" button on the first page, for someone
  coming back on a new phone (#39). 42 of 42 journeys passed. Not checked:
  installing it on a real phone or computer.
- **1.0.9 lets** everyone in a home come back on a new phone by signing in, and
  asks once at first run whether to sign in (#31). It also leaves room for a
  case on an iPhone Duo with "Shift Left Edge" on (#36). 42 of 42 journeys passed. Its
  TestFlight upload is the first that needed no Mac (#34). Not checked:
  installing it on a real phone or computer.
- **1.0.8 adds** Matter cameras that no longer stall when a socket stops
  reporting its data (#28), room for a case over the iPhone Duo's left edge
  (#24) and signed Windows files from the release itself (#26, #27). The
  computers and the hub also get what the phones had in 1.0.7 (37 and 38).
  Not checked: installing it on a real phone or computer.
- **1.0.7 adds** quick settings on the camera page, Cloud AI by scenes, "Tune
  this camera", Cloud AI Max and "My Camstead" on the home screen. On
  2026-12-16 it replaced 1.0.6 in App Review (the same version, renamed) and
  went to Google Play as an update, live there the same afternoon. Its full
  check passed (3,511 app tests); 37 of 38 journeys passed and the 38th,
  `history-open-clip`, froze the Linux app now and then (fixed for the
  downloads; the phones never run that code). Left for the downloads: Cloud
  AI Max in Stripe.
- **1.0.6 added** alerts per camera and kind for Home and Away, Snooze, the
  iPhone Duo layout, linking the hub where a plan needs it, plans that reach a
  linked hub in seconds, deletion of personal data when a plan or account ends,
  and alerts that open their own page first. It is one commit for the phones,
  the computers and the hub. Not checked: the released build on a real iPhone
  or Android phone, and the Intel Mac hub (signature only).
- **Countries:** 147. Not mainland China or the EU for now, France also for its
  encryption filing.
- **Signing:** the Mac downloads are signed by Lightning Studio LLC and
  notarized. The Windows installer, every program in it and the Windows hub are
  signed by Lightning Studio LLC since 2026-12-24 (Microsoft's Artifact Signing):
  1.0.7's files on mycamstead.com and in the GitHub release were replaced that
  day by the same build, signed. Checked on a Windows PC: a silent install, 27
  signatures, the uninstall. Not checked: what SmartScreen says after a browser
  download. The release workflow signs them itself since 1.0.8 (`RELEASING.md`
  "Windows signing"): a Windows PC reports its installer and hub as validly
  signed.
- **Container images** `camstead-hub` and `camstead-helper` 1.0.12 (and
  `latest`), linux/amd64 and linux/arm64, are on GHCR since 2026-12-28 (1.0.11
  since 2026-12-27, 1.0.10 and 1.0.9 since 2026-12-26, 1.0.8 since 2026-12-25,
  1.0.7 since 2026-12-16), built by the `images` workflow (arm64 on GitHub's ARM runner), public
  (`docker pull` needs no login) and linked to this repository. 1.0.1 to
  1.0.6 had none.
- How a release is made, and the gates before it: [`RELEASING.md`](RELEASING.md).

## The hub

- **Runs on** Linux (x86_64 and arm64), macOS, Windows, Docker, and inside the
  app on Android ("Use as hub"), on phones ("Phone only") and on desktops
  ([ADR 0018](decisions/0018-hub-inside-the-app.md),
  [ADR 0109](decisions/0109-desktop-apps.md),
  [QA](qa/2026-11-18-hub-platforms/README.md)). Checked on a Raspberry Pi 4 and
  a Moto G Play (armv7) as well as computers.
- **Pairing** by QR code with a pinned certificate; a link opened from outside
  the app asks first and never replaces a paired hub whose certificate differs.
  Android no longer takes an old link or alert again when the app restarts
  (2026-12-20, emulator, [QA](qa/2026-12-17-doorbell/README.md)).
  People can also ask to join ([ADR 0107](decisions/0107-access-requests.md)).
- **Live video** over WebRTC without transcoding, H.264 and H.265, sound from
  AAC and G.711, talk where the camera has it
  ([ADR 0049](decisions/0049-h265.md), [ADR 0050](decisions/0050-g711-audio.md)).
  Several cameras play at once ([ADR 0047](decisions/0047-live-grid.md)).
  Streams stop when nobody watches
  ([ADR 0099](decisions/0099-unwatched-streams-stop.md)).
- **Recording:** per camera off, events, 24/7 or a schedule; one timeline per
  day from the hub, the camera's card and the cloud; exports up to an hour;
  time lapse; a NAS folder or S3 bucket as storage
  ([ADR 0036](decisions/0036-recording-to-the-hub.md),
  [ADR 0010](decisions/0010-clip-storage-targets.md),
  [ADR 0039](decisions/0039-time-lapse.md),
  [ADR 0040](decisions/0040-sound-in-clips-and-exports.md)).
- **Home and Away** by hand, schedule, household presence and geofence;
  automations, MQTT, Home Assistant, email alerts and FTP uploads
  ([ADR 0022](decisions/0022-mqtt-home-assistant-bridge.md),
  [ADR 0037](decisions/0037-email-alerts-and-ftp-uploads.md),
  [ADR 0038](decisions/0038-automations.md)).
- **People:** roles, guests with dates and hours, groups, live view and history
  as separate permissions per camera
  ([ADR 0009](decisions/0009-camera-groups-scoped-sharing-app-lock.md),
  [ADR 0046](decisions/0046-per-camera-permissions.md)).
- **Motion and privacy zones on every camera**
  ([ADR 0112](decisions/0112-hub-zones.md)). Privacy zones black out pictures;
  video is not re-encoded, so streams and recordings still show those areas,
  and the page says so.
- **Local AI** (people, vehicles, cats and dogs; smart search; captions), off
  until switched on, per camera
  ([ADR 0113](decisions/0113-local-ai-on-the-hub.md)). A kind the camera reports
  itself is raised only by the camera. The fix for false person alerts was
  replayed over a doorbell's recorded event pictures: no false person left,
  no sure one lost.
- **Loud sounds and crying** heard by the hub, off by default
  ([ADR 0117](decisions/0117-sound-detection-on-the-hub.md)). Tuned on a Tapo
  C100 with talk, a TV and clapping; crying was checked with a CC0 recording.
- **Pictures for cameras without their own** come from one decoded keyframe
  ([ADR 0106](decisions/0106-pictures-from-a-keyframe.md)).
- **Home Assistant add-on:** the image runs as the Supervisor would and passes
  the add-on linter ([QA](qa/2026-10-08-ha-addon/README.md)).

Known, not fixed:
- The Windows firewall prompt names "Windows Command Processor", and the app
  doesn't say why first.
- A Windows hub needs the home network set to Private.
- A plan that only runs out, with no store notice, shows at the hub's next
  6-hour check.
- A placeholder serial that the cloud's samples don't spell out is refused only
  by an updated hub; external drivers' own brand ids aren't covered.
- The hub's identity keys (files) aren't sealed in the in-app hub; its database
  secrets are ([ADR 0044](decisions/0044-phone-only-secrets-in-the-keystore.md)).

Not checked or not measured:
- The Home Assistant add-on on a real Home Assistant.
- The false-person fix watched live on a hub (only replayed).
- Local AI's timing on a Raspberry Pi or a phone; the zone detector's and crying
  detection's cost on an armv7 phone (estimated only). Crying detection doesn't
  ignore the camera's own siren or talk.
- Real Dahua boxes in the hub's motion zones.
- The restart after a restore on Windows; a desktop hub's start at a real login,
  Keep awake on a real machine, and the tray on real GNOME with and without its
  extension ([QA](qa/2026-10-26-desktop-hub/README.md)).
- The running-a-hub guide was followed on Debian 12 and with Podman from a clean
  clone; not again on a Raspberry Pi, Windows, a Mac or Home Assistant.
- Use as hub on a 32-bit phone beyond the Moto G Play.

## Cameras

Brand by brand, with what each can do: [`cameras.md`](cameras.md). Notes for
drivers: [`../hub/agent-notes/lan-drivers.md`](../hub/agent-notes/lan-drivers.md),
[`cloud-drivers.md`](../hub/agent-notes/cloud-drivers.md),
[`bridges.md`](../hub/agent-notes/bridges.md).

### Checked on real hardware

| Camera | What was checked | Not checked or missing |
|---|---|---|
| Reolink E1 Pro (fw 3.1.0.4417) | Live, talk's back-channel, PTZ, presets, guard, events, clips, card, 24/7, settings, time zone, users ([parity](FEATURE_PARITY.md)) | Format (fakes only), a main-stream resolution change, patrol, floodlight, calibration; a person hearing talk; a southern-hemisphere time zone |
| Reolink Video Doorbell WiFi (D340W, fw v3.0.0.6460) with a Reolink Chime | Discovery, live with sound, recording, rings at Home and Away, people and vehicles, chime settings ([QA](qa/2026-12-05-v1/reolink-doorbell/README.md)) | Ringing a house's wired chime (the camera has no such setting), its status light |
| TP-Link Tapo C100 | ONVIF and RTSP with its Camera Account: live, sound, recording, an hour's soak, a reboot, motion and person ([QA](qa/2026-12-04-v1/tapo/README.md)) | The login with the TP-Link password, a Wi-Fi drop |
| RTSP and ONVIF, generic | With the E1 Pro standing in ([QA](qa/2026-10-21-other-drivers-real/README.md)) | Other makers' cameras |
| Home Assistant 2026.9.4 as a source | A real server with a `generic` camera ([QA](qa/2026-10-23-bridges/README.md)) | A remote (Nabu Casa) address, its own WebRTC cameras |

Traps of the E1 Pro (the HTTP siren wedges it, FLV and RTMP broken, a truncated
sub-stream SPS, Wi-Fi drops): `../agent-notes/owners-camera.md`.

### Checked against fakes only

No real device, account or server of these was tried:

- **On the home network:** Hikvision ([0053](decisions/0053-hikvision-driver.md)),
  Dahua ([0054](decisions/0054-dahua-driver.md)), Xiongmai
  ([0057](decisions/0057-dvrip-driver.md)), UniFi Protect
  ([0056](decisions/0056-unifi-protect.md)), RTSPS cameras
  ([0055](decisions/0055-rtsps.md)), Tapo's own protocol and its H200/H500 hubs
  ([0059](decisions/0059-tapo-driver.md)), Kasa
  ([0079](decisions/0079-kasa-cameras.md)), DoorBird
  ([0080](decisions/0080-doorbird.md)), ESeeCloud and dvr163
  ([0081](decisions/0081-bubble-recorders.md),
  [0090](decisions/0090-eseecloud-livestream.md)), HomeKit
  ([0062](decisions/0062-homekit-cameras.md)), Matter
  ([0063](decisions/0063-matter-cameras.md)), GoPro
  ([0091](decisions/0091-gopro.md)), Creality K2
  ([0093](decisions/0093-creality-cameras.md)), Reolink NVR and Home Hub
  channels ([0024](decisions/0024-reolink-channels.md)), and the 107 brand
  presets ([0052](decisions/0052-brand-presets.md)), whose addresses come from
  makers' documents and community sources.
- **Servers:** Synology Surveillance Station
  ([0076](decisions/0076-synology-surveillance-station.md)), Frigate
  ([0077](decisions/0077-frigate-cameras.md)), Blue Iris
  ([0078](decisions/0078-blue-iris-cameras.md)), Flussonic
  ([0092](decisions/0092-flussonic.md)), Milestone XProtect
  ([0098](decisions/0098-milestone-xprotect.md)).
- **With the maker's cloud, opt-in per camera or account:** Ring
  ([0061](decisions/0061-video-through-ring.md)), Nest
  ([0064](decisions/0064-nest-cameras.md)), Arlo
  ([0065](decisions/0065-arlo-cameras.md)), Blink
  ([0066](decisions/0066-blink-cameras.md)), Tuya and Smart Life
  ([0067](decisions/0067-tuya-cameras.md)), SimpliSafe
  ([0068](decisions/0068-simplisafe-cameras.md)), Wyze
  ([0070](decisions/0070-wyze-cameras.md),
  [at home: 0082](decisions/0082-tutk-at-home.md)), Vivint
  ([0072](decisions/0072-vivint-cameras.md)), Verkada
  ([0073](decisions/0073-verkada-cameras.md)), Xiaomi and eufy
  ([0060](decisions/0060-maker-cloud-keys.md)), Roborock
  ([0094](decisions/0094-roborock-cameras.md)), Ivideon
  ([0101](decisions/0101-ivideon-cameras.md)). Makers may change or block these,
  and some makers' terms don't allow other clients; each ADR says which.

Open points that only real hardware answers:
- Arlo's and Blink's media servers may use certificates that don't chain to a
  public root. Then live view fails: the check isn't relaxed.
- Matter: device attestation isn't checked. Cameras that need
  `VideoStreamAllocate` first, offer only `SolicitOffer` or lack TCP are
  untried, and so is finding Matter cameras from a phone.
- RTSPS cameras that speak only TLS 1.0/1.1 or RSA key exchange can't connect.
- Nest's battery cameras past five minutes, Wyze's sleeping cameras and its
  Gwell-made ones, Ring's and Blink's sound codecs.
- A real H.265 camera, a real phone decoding it, and a real G.711 camera.

### Not built

- Canary ([0069](decisions/0069-canary-not-built.md)), Furbo
  ([0071](decisions/0071-furbo-not-built.md)); Yandex was removed
  ([0096](decisions/0096-yandex-not-built.md)); SwitchBot's Kinesis cameras.
- HomeKit Secure Video, AAC-ELD sound, HAP over Bluetooth or Thread.
- XProtect's PTZ, its Open Network Bridge and playback.
- Switching Ezviz's RTSP on from the app.
- Time from the hub for ONVIF cameras and NVR channels; custom siren sounds.
- Reolink's own P2P relay: never, by rule 2.

## The app

- **iPhone, iPad, Android, macOS, Windows and Linux**, with layouts for phones,
  tablets, foldables, desktop windows and the iPhone Duo
  ([ADR 0108](decisions/0108-adaptive-layout.md),
  [ADR 0122](decisions/0122-iphone-duo.md)). Demo mode needs no hub.
- **With no hub** ("Phone only") the phone talks to the cameras itself and
  records while the app is open
  ([ADR 0012](decisions/0012-easy-start-phone-only-mode.md),
  [ADR 0033](decisions/0033-recording-without-a-hub.md)). It works beside a paired
  hub, as another home on the same phone. Away live view needs a hub
  ([ADR 0103](decisions/0103-hub-setup-and-email-link.md)).
- **Says how the hub is reached:** At home, Away, VPN, Connecting, Can't reach,
  Signed out, with the likely reason and Try again
  ([ADR 0121](decisions/0121-hub-connection-status.md)). Screens show what the
  phone kept at once ([ADR 0120](decisions/0120-hub-read-cache.md)).
- **Agreeing to the terms** (1.0.7: on Google Play since build 37, in review at the App Store with 1.0.12; the terms and
  privacy policy of 2026-12-16 are live on mycamstead.com): the
  line above the sign-in buttons, "Before you start" before the first setup,
  and "We've updated our terms" at home; alerts, live view and the hub never
  wait for it ([ADR 0124](decisions/0124-legal-lines.md),
  contracts/accounts.md "Accepting the terms").
- **Quick settings on the camera page** (1.0.7): Cloud recording, Alerts and Hub
  recording tiles with their state, for what each role may change
  ([pictures](qa/2026-12-15-camera-quick/)). Alerts "On" means any kind is on.
- **A camera's Wi-Fi** by QR code or Bluetooth, and moving cameras from the
  phone to a hub, also when they're turned off
  ([ADR 0030](decisions/0030-camera-wifi-qr.md),
  [ADR 0031](decisions/0031-camera-bluetooth-setup.md)).
- **App lock** with PIN, pattern or biometrics.
- **Linux with no sound server** plays live video, silent
  ([QA](qa/2026-12-05-v1-final/linux-audio/README.md)). With no PipeWire
  server, clips skip libmpv's PipeWire output, which could freeze the app
  (2026-12-16).

Known, not fixed:
- The recent-events strip under the video overflows by 12 px at 2x text.
- The app doesn't show `ownStorage`: a per-camera plan stopped for using too
  much storage shows as ended. The entitlement has no "Paused".
- Room chips in setup don't put the camera in a group.
- "Waiting for your hub" after Email me can't pair by itself.
- The clip player opened from live view plays under live view's open session
  (quiet on a phone).

Not checked:
- An alert that starts the app, on a real iPhone (filmed on the iOS Simulator
  and an Android emulator, [QA](qa/2026-12-15-answer-flash/)).
- The iPhone Duo open: goldens only; closed was checked on the Simulator
  ([QA](qa/2026-12-13-iphone-duo/)).
- A case on the iPhone Duo with iOS's "Shift Left Edge" on: the sizes are a real
  phone's, the app was seen on the Simulator only, and on its side nothing is
  measured ([ADR 0122](decisions/0122-iphone-duo.md)).
- iPad Split View and Stage Manager.
- Matter setup on iPhone through Apple's sheet
  ([ADR 0102](decisions/0102-ios-matter-support.md)).
- The live grid, saving to the phone and per-camera permissions on a real phone,
  iOS after a network change, and geofenced Home/Away on a real walk.
- Desktop: the AppImage on real GNOME, KDE and Wayland sessions, a click on a
  Windows alert opening the app, H.265 clips on Windows, macOS and Windows with
  no sound device, the Intel Mac app
  ([QA](qa/2026-10-27-desktop-release/README.md)).

## Cloud AI by scenes, and "Tune this camera"

**Cloud AI by scenes** ([ADR 0123](decisions/0123-ai-where-it-counts.md)). The
hub, cloud and app parts are all in 1.0.7, which is on TestFlight and not
released; 1.0.6 doesn't have them.
- **Hub:** one description a moment, not one an event. People, pets, rings and
  crying always (not twice in 30 s); cars, motion and sounds after 2 calm
  minutes, or every 15 minutes while it stays busy. The hub's owner chooses per
  camera: everything, people and vehicles, or people. `GET /v1/events/counts`
  counts events by camera and kind.
- **Cloud:** cars, motion and sounds use at most 60 % of a day's descriptions
  and spend, with older hubs too. The limits come from the plan. Events nobody
  described still count in summaries and in Ask.
- **Cloud AI Max** (2,000 descriptions and 200 questions a day, $24.99 a month
  or $249.99 a year) is on sale on Google Play since 2026-12-16 and in App
  Review with 1.0.12, and not in Stripe yet
  ([how](../cloud/agent-notes/purchases.md)). Apps up to 1.0.6 show it as
  Cloud AI.
- A sandbox purchase gets 20 descriptions a day.

**"Tune this camera"** ([ADR 0123](decisions/0123-ai-where-it-counts.md), in
1.0.7; tested against demo mode and the contract fixtures, not yet against a
real hub or cloud). A guide for what matters, the area and the sensitivity; each
step can be skipped and saves only when confirmed.
- Each kind picked (people, pets, vehicles, motion) keeps its own area; only
  what was painted is saved. It uses the camera's own settings, else the hub's
  motion zone, and leaves out what neither can do.
- Offered in Detection, at the end of Add camera, and for a camera with 300
  events or more in 24 hours.
- What older hubs and clouds don't answer is hidden.
- Pictures: [`qa/2026-12-15-ai-tune`](qa/2026-12-15-ai-tune/) (demo mode; the Max
  tab with test prices).

## Alerts

- **Sealed for the device**, through Camstead's relay to FCM and APNs, or
  straight to a UnifiedPush distributor
  ([contract](../contracts/push.md), [QA](qa/2026-12-15-ios-push/)).
- **Per camera, per kind, for Home and for Away**
  ([ADR 0019](decisions/0019-alert-controls-and-pictures.md)). At Home the
  defaults are rings, crying and people at a doorbell; in Away everything but
  plain motion where the camera tells kinds apart, and but vehicles at a
  doorbell.
- **Snooze** a camera from the app or the alert, also with the app closed; rings
  still come through. Checked on the iOS Simulator and an Android emulator with
  a real hub and fake cameras ([QA](qa/2026-12-13-alerts/)). Phone only has no
  Snooze.
- **One alert a moment per device**, the most specific kind it hears. Rings and
  crying aren't held.
- **Doorbell rings** with Answer ([ADR 0023](decisions/0023-doorbell-ring.md))
  and a ring sound per phone
  ([ADR 0119](decisions/0119-ring-sound-per-phone.md)). A tap on the ring
  shows the door first, the microphone off, with the ring's picture at once
  and Talk and Dismiss; Answer talks at once. Opened from a ring, the app
  tries home and the helper together and says "Connecting away from home"
  through the helper; iOS rings are Time Sensitive (2026-12-17,
  [QA](qa/2026-12-17-doorbell/README.md)). A person hearing talk isn't
  checked yet.
- **Phone only homes** get Away alerts through the camera's webhook and the
  cloud ([ADR 0013](decisions/0013-away-access-details.md),
  [QA](qa/2026-10-11-away-alerts/)).

Known: with a hub up to 1.0.5, Snooze under its alerts says "Couldn't snooze"
(the hub has no such call).

## Away from home

- Home network first, then a VPN, then the hub's own helper or Camstead's cloud;
  WebRTC directly, else through a relay
  ([ADR 0008](decisions/0008-self-hosted-remote-access.md),
  [ADR 0014](decisions/0014-cloud-default-accounts-ownership.md)).
- The relay has a free monthly allowance
  ([ADR 0015](decisions/0015-free-relay-allowance.md)); the app warns at 80 %
  and says when it resets.
- The self-hosted `camstead-helper` (rendezvous, push relay, Docker Compose with
  Caddy and coturn) does this without Camstead's cloud.
- Through the helper, up to 64 requests travel at once and the rest wait their
  turn, actions before pictures; opening an alert away from home no longer
  shows "Too many tries" (2026-12-17). The push registration uses the open
  connection, not a second session.
- A live view that failed because the hub was out of reach opens again by
  itself once the link is back, through the helper too: a ring tapped away
  from home, its video request sent home before the helper's session was
  up, no longer stays without video (2026-12-17).
- A live view opened while the link is down goes home and through the helper
  at once and keeps the first answer: a ring tapped away from home shows
  video as soon as the helper's session is up, not after home's 5 s timeout;
  at home the LAN answers first as before (2026-12-17).
- **Opened from any alert, launched or back in front, away from home** (ADR
  0125, 2026-12-20, 1.0.7 build 38): home and the helper are tried at once, a
  session the hub ended while the phone slept is replaced before anything
  waits on it, and a session opens with its steps side by side. On an
  emulator, a ring tapped after the app slept 30 s shows video in 1.9 to
  2.7 s, against 3.4 to 5.4 s before ([QA](qa/2026-12-17-doorbell/README.md));
  not timed on a phone.
- A ring tapped while that camera's page is already open (opened by the ring
  before, or by hand) tells that page instead of opening nothing or a second
  one: Talk and Dismiss come back even after Dismiss, the ring's picture
  shows while the video connects, and Answer talks (2026-12-17).
  Where the router is says which takes it: on a wide window the camera open
  beside the list gets the ring while the list is on top (no second page); a
  pane under a page, or a page under another, never does. It holds through App
  lock (a ring tapped while locked reaches the page after the unlock) and a
  ring while Back closes the page opens the page again; a dialog or sheet over
  a camera's page leaves it that camera's page, which takes the ring. A new ring's picture shows even when it is the same size as the one
  before (2026-12-17).
- Any event alert's picture shows at once on its page: the tap fetches it
  from the helper (first try immediate) and holds it in memory, the camera's
  name comes from the alert, and the hub's snapshot replaces it when it
  comes (2026-12-20, ADR 0023 amendment). The live view and the event page
  show a spinner wherever they wait (`CsSpinner`), the live view's with the
  words (a small pill near the bottom over a picture, also over a frozen video
  being opened again; a card in the middle with none), clear of a ring's Talk
  and Dismiss; the event page ends in "Can't reach your hub" when the hub
  can't be reached, not a wait with no end, and the hub's snapshot always
  wins over the alert's picture. Both pages log when their first picture
  showed (`[event] first picture in N ms, from the alert|hub`, `[live] alert
  picture in N ms`).
- A ring tapped while that camera's video is full screen (on a phone, or the
  pane's video over the whole window beside a list) shows the same Talk and
  Dismiss over the video, from the same state; Answer talks at once and the
  microphone button shows it; Talk and Stop talking work from full screen.
  Dismiss there only hides the bar: the video stays full screen, as the person
  had it, whatever page is under it (on the page itself Dismiss still leaves
  the camera). Looked at in goldens and tests only (2026-12-18).

Not checked: two phones on cellular with shared cameras; the live grid's relay
question on a device (unit tests only).

## The cloud

- **Production is live** at `api.mycamstead.com`, and a dev stack that CI
  deploys and runs its e2e tests on. Accounts by email code, Apple and Google,
  also in the browser for computers
  ([ADR 0111](decisions/0111-browser-sign-in.md)).
- **Plans:** Free, Plus, per-camera cloud recording, extra relay, and the bundles
  Unlimited 30, Unlimited 180, Cloud AI and Cloud AI Max
  ([ADR 0016](decisions/0016-plans-and-pricing.md),
  [ADR 0118](decisions/0118-cloud-bundles.md),
  [ADR 0123](decisions/0123-ai-where-it-counts.md)). Sold through the App Store and
  Google Play, and on computers through Stripe Checkout, live since
  2026-12-16 ([ADR 0110](decisions/0110-stripe-checkout.md); the 1.0.6
  desktop apps don't offer Cloud AI Max).
- **Cloud recording** with or without a hub, clips encrypted with your own key as
  a choice ([ADR 0029](decisions/0029-cloud-recording.md),
  [0034](decisions/0034-cloud-recording-without-a-hub.md),
  [0035](decisions/0035-clips-encrypted-with-your-key.md)).
- **Cloud AI** describes events, answers questions and writes a daily summary
  ([ADR 0116](decisions/0116-cloud-ai.md)). A picture goes only with the owner's
  yes on the hub, over TLS, and is never stored.
- **Hub backup, settings sync, camera claims**
  ([ADR 0028](decisions/0028-restore-and-claims.md),
  [contract](../contracts/homes.md)). Placeholder serials are never claimed.
- **Everyone in a home comes back by signing in**, not only its owner, as what
  their phone was, and new people are asked once whether to sign in
  ([ADR 0126](decisions/0126-everyone-comes-back-by-signing-in.md),
  in 1.0.9). Tested against a real hub and the local cloud, not on phones. The
  production cloud has it since 2026-12-26; it needs an updated hub and app.
  In 1.0.9 the first page's way in is a small "Restore" link; since 1.0.10 it
  is a "Sign in" button. Since 1.0.11: "Sign in" on the empty
  Cameras page too, for a phone where "Get started" was tapped first, "Your
  homes" and "Switch account" for one that is signed in already, and the button
  on screen at every text size.
- **A new iPhone set up from a backup gets its home back by signing in** (in
  1.0.12). Up to 1.0.11 Restore says "On this device"
  for it with no way on, and doesn't find it to ask its owner; deleting the app
  and installing it again gets past that.
- **Someone the hub doesn't know asks its owner to join**, from the home's Wi-Fi
  with one tap ([ADR 0127](decisions/0127-asking-to-join-a-home.md), in 1.0.11).
  Tested against a real hub and the local cloud, not
  on phones. It needs the production cloud and both people's apps updated, not
  the hub.
- **Deletion:** a backup goes 90 days after its plan ends or its hub is unlinked;
  deleting an account deletes its links, claims, backups, settings and Away
  alert channels at once and its alert history within the hour. Hub keys and
  relay use stay (no account in them).
- **Cost limits:** relay use is read for the whole account every 2 minutes;
  per-camera storage warns at 130 % and stops uploads at 200 %, with no clip
  deleted; sandbox purchases have small caps.

Not checked:
- A purchase on a Stripe Managed Payments page, and what its statement says
  after `LINK.COM*`.
- Browser sign-in on Safari, Firefox and Edge
  ([QA](qa/2026-10-27-browser-sign-in/)).

## Security, privacy and open source

- Everything is open source: MPL-2.0 for the hub and the app, AGPL-3.0-only for
  the cloud, Apache-2.0 for the driver kit and the contracts
  ([ADR 0026](decisions/0026-everything-open-source.md),
  [ADR 0105](decisions/0105-mpl-hub-app-agpl-cloud.md)).
- The code was audited on 2026-11-18 and reviewed again on 2026-12-10 (privacy,
  secrets, hub, cloud and app security, licences, CI); what they found was
  fixed.
- A pull request never runs on the studio's own machines. Deploys use
  GitHub's OIDC roles, limited to one environment each.
- `make deny` checks licences, `tools/privacy_check.sh` checks every commit.

## Tests

- Hub, cloud and app each have `make check`. Contract fixtures are asserted in
  Rust and Dart.
- **`make journeys`** runs the real app against a real hub process and the local
  cloud, 36 journeys on 2026-12-14; the store, iOS's alert permission and the
  share sheet are fakes. It gates the release workflow.
  [`qa/USER_FLOWS.md`](qa/USER_FLOWS.md) lists 114 flows: 45 had a journey that
  day, 69 didn't.
- Left: the sweeps' dead taps waiting for triage (`_toTriage` in `sweep.dart`).
- Reolink app features, area by area: [`FEATURE_PARITY.md`](FEATURE_PARITY.md).
