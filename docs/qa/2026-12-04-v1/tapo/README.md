# QA: a real TP-Link Tapo C100 (2026-12-05)

The first real Tapo Camstead has met (every Tapo check before ran against
fakes: [2026-10-21-tapo](../../2026-10-21-tapo/README.md)). It was set up
in the Tapo app with a Camera Account and Third-Party Compatibility on,
and tested without its TP-Link password, so this is the path
`docs/cameras.md` gives a Tapo without one: ONVIF and RTSP with the Camera
Account. Never a siren or an alarm; no firmware, reset or setting changes
(one brightness change, put back and read back identical). Frames, clips,
logs and addresses are kept out of git.

- **Machine:** NixOS, the camera on the same LAN.
- **Build:** debug, with a Tapo without a TP-Link password going to ONVIF
  and RTSP.
- **Hub:** fresh, `--no-cloud`, ports 18643 (UDP 18644, console 18645), a
  UnifiedPush sink on 18646 standing in for a phone.
- **Login:** a file outside the repository, sourced inside `app/tool/lock.sh
  tapo`; it reaches curl and the tools on stdin or the environment only.

## How to run

```sh
# What the camera says (reads only; NUDGE=<s> moves the brightness and puts it back; REBOOT=1)
app/tool/lock.sh tapo bash -c 'set -a; . ~/.config/camstead/tapo.env; set +a; exec "$0" "$@"' \
  docs/qa/2026-12-04-v1/tapo/onvif_raw.sh <host> docs/qa/2026-12-04-v1/tapo/private/raw
# The Camera Account on the local API (443): one login per kind, getters only
app/tool/lock.sh tapo bash -c '…same…' hub/target/debug/examples/api_probe <host> <private dir>
# A fresh hub, step by step (start, discover, wrong, add, live, record, away, soak, events, clips, stop)
HOST=<host> HUB_BIN=hub/target/debug/camstead-hub nix develop .#rust -c docs/qa/2026-12-04-v1/tapo/tapo_hub_qa.sh <step>
#   wrong and add under the lock as above
# The Linux desktop app adding it (with the hub above running, the camera not on it)
HOST=<host> HUB_BIN=… app/tool/lock.sh tapo docs/qa/2026-12-04-v1/tapo/desktop.sh
```

## The camera

| | |
|---|---|
| Model | Tapo C100 (ONVIF: manufacturer `tp-link`, model `Tapo C100`), hardware 5.0 |
| Firmware | 1.5.7 Build 260709 Rel.28020n |
| ONVIF services | device, media (Media 1 only, no Media 2), events, analytics, imaging, deviceIO; **no PTZ** (`NoSuchService`) |
| Profiles | `mainStream` 1920×1080 H.264 Main 15 fps 1280 kbps (`stream1`); `minorStream` 1280×720 H.264 Main 15 fps 512 kbps (`stream2`); `jpegStream` 640×360 JPEG 1 fps (`stream8`); G.711 8 kHz on each |
| Video encoders offered | H.264 (Main) and JPEG: no H.265, so no codec switch |
| Frame rate measured | main 15 fps; sub about 11.3 to 12.1 fps indoors (24/7 segments read 11.3 to 11.8 by ffprobe) |
| Sound | G.711 A-law 8 kHz, mono, on both streams (the hub turns it into Opus for live view) |
| Snapshot | `GetSnapshotUri` refused (`ActionNotSupported`): the hub decodes a keyframe itself (ADR 0106) |
| Talk | no ONVIF audio output (`GetAudioOutputs` empty, `GetAudioSources` refused); the driver says `talk: false` |
| Events | `RuleEngine/CellMotionDetector/Motion` (IsMotion), `TamperDetector/Tamper`, `IntrusionDetector/Intrusion`, `LineCrossDetector/LineCross`, `PeopleDetector/People` (IsPeople), `TPSmartEventDetector/TPSmartEvent` (IsTPSmartEvent only); the driver offers motion and person |
| Clock | NTP; `TZ` reads `UTC-hh:mm` for a zone behind UTC (the opposite of POSIX's sign); the hub sets nothing on it |
| Viewers | Tapo allows 3 local streams; the hub kept 1 or 2 (sub always, main while watched) |

## C100 capabilities (the parity review's three questions)

1. **Does the Camera Account open the local API on 443? No.** The
   login's `discover` (no password) says TPAP (`pake: [2]`, `tls: 1`). With
   the Camera Account, TPAP's `pake_register` answered `-40209`, and the
   older plain login `-40211` (it wants TPAP): no session, so no getters
   (device information, last alarm, card, detection, privacy, night
   vision). No sign of a block (`sec_left`, `-40404`). One try per kind.
   SD playback, detection settings, privacy and night vision on a C100
   still need the TP-Link password (ADR 0059's driver). This
   firmware takes only TPAP, which the driver speaks (checked against
   pytapo's numbers, never yet a real camera).
2. **Which ONVIF events:** the topic set above, read from the camera:
   motion, a person, tamper, intrusion, line crossing and Tapo's smart
   event, with **no sound or baby-cry topic**. No event arrived during this
   run: nothing moved in view, and a brightness change (50 → 100 → 50
   through ONVIF's imaging service, read back identical) didn't count as
   motion. Real motion and person events came in the
   [doorbell run](../../2026-12-05-v1/reolink-doorbell/README.md). The hub's own
   sound detection (ADR 0117) hears the C100's microphone instead (below).
3. **Talk:** no ONVIF back-channel: Media 1 lists no audio output and no
   Media 2. Talk on a C100 needs the TP-Link password (Tapo's own stream).

## Results

| # | Check | Result |
|---|---|---|
| 1 | Camera Account over ONVIF (`onvif_raw.sh`) | logged in; model, firmware and services as above |
| 2 | Discovery (`GET /v1/discovery`) | found in 4 s: `brand: onvif`, name and model `C100`, `preset: tapo`, `brandName: TP-Link Tapo` |
| 3 | A wrong password, the `tapo` preset, no TP-Link password | `409 camera_auth_failed`, one signed request (`GetDeviceInformation`) and nothing after |
| 4 | The right one | `201` in 5 s through the ONVIF driver (port 2020): `TP-Link Tapo C100`, firmware 1.5.7, main 1920×1080 and sub 1280×720 H.264 15 fps, `audio: true`, motion and person, no PTZ, light, siren or talk; online 8 s later |
| 5 | Snapshot | sub 1280×720 JPEG in 345 ms, main 1920×1080 in 784 ms (the hub's keyframe decode) |
| 6 | Live, sub, 25 s (headless Chrome, WebRTC) | 273 frames, 11.3 fps steady, 2 dropped, connected; 1,220 Opus packets |
| 7 | Live, main, 25 s | 377 frames, 15.1 fps steady, 10 dropped, connected; 1,245 Opus packets |
| 8 | Codec switch | `unsupported` ("this camera has no codec switch"): it offers H.264 only |
| 9 | PTZ and presets | `unsupported` (a C100 doesn't pan) |
| 10 | 24/7 recording (sub) | one-minute segments, each H.264 1280×720 with A-law 8 kHz (ffprobe: 55.9 s and 61.7 s) |
| 11 | Event clips | clips of the hub's `sound` events, H.264 1280×720 with A-law (ffprobe), 18 to 57 s, with pre-roll |
| 12 | Events and pushes in Away | the camera's motion and person: none (nothing in view, see question 2). The hub's sound detection (loud and crying, turned on for the run): 84 `sound` events in about 50 minutes, each pushed to the sink (84 UnifiedPush posts, urgency high) |
| 13 | The soak: one viewer on sub | 3,448 s (57.5 minutes; the script stopped Chrome early, since fixed): 41,755 frames, 12.1 fps, **0 stalled seconds**, connected all along, 1280×720 throughout, 173,050 Opus packets |
| 14 | A camera reboot (ONVIF `SystemReboot`) | `Connecting` after 10 s, `online` and streaming after 26 s; the 24/7 recording logged a 25 s `no_video` gap and went on; the event subscription came back by itself; live sub after it: 11.7 fps |
| 15 | The hub's log | no ERROR line, no panic, no password |
| 16 | The Linux desktop app adds it | found in 3.3 s, one wrong password then added in 5.4 s, live in 1.3 s: "The desktop app" |

## The desktop app

`desktop.sh` (`tapo_desktop_test.dart`, headless Xvfb, the
debug Linux build): the app joined the hub above with a pairing link, the
hub's owner (curl) approved it as an admin, then Add camera like a user.
The journey passed; its screenshots are kept out of git.

| Step | What the app did | Right for a Tapo user? |
|---|---|---|
| Add a camera | the C100 listed under "On your network" after 3.3 s, as "C100 · TP-Link Tapo" | yes: brand named, one tap |
| Its form | "Camera password", "It stays on your hub", "TP-Link Tapo · <address>"; Username **prefilled `admin`**, Password, Optional name `C100`, Add camera | **no**: see Findings. Nothing says which of the Tapo's two logins to use; `admin` is the Camera Account's name only if the user happened to choose it; no step for the Camera Account or Third-Party Compatibility, which the Tapo form under Other camera shows |
| A wrong password | "Wrong camera password" under the password, the user kept, the password cleared; one request to the camera | yes |
| The Camera Account | added in 5.4 s; "C100 is ready", Watch live, Done | yes |
| Cameras | one tile, "C100", a picture from the camera, Away and "Alerts on" | yes |
| Live | "Live · Standard" in 1.3 s, HD to switch, muted with the sound button, Record "With sound · Up to 30 min", Snapshot; no PTZ, talk, light or siren controls | yes: only what a C100 has. The LIVE badge sits over the camera's own date stamp (cosmetic) |

## Findings

- **A discovered Tapo opens the generic camera login** (`pick` sends an
  ONVIF-found device to the login step, on purpose: ADR 0052, and
  `brand_presets_test.dart` "an ONVIF camera asks for its login and names
  its brand" uses a Tapo). The user field starts as `admin`, nothing says
  to use the Camera Account rather than the TP-Link login, and there is no
  TP-Link password field, which the Tapo form (Add camera → Other camera →
  TP-Link Tapo) shows with the Camera Account step. Not changed here: it
  reverses a tested decision.
- **84 "loud sound" alerts in about 50 minutes with nothing in view** at the
  sensitivity 60, then the default 50: each was a push in Away. The clips
  peak around −13 dBFS, so something was heard; for a C100 user that's a lot
  of pushes. Tuned since:
  [sound-tune](../../2026-12-05-v1/sound-tune/README.md).
- Not a bug: the sub stream runs about 11 to 12 fps although the camera
  says 15; main runs 15. The camera's own rate in this light.

## Not verified

- The camera's own motion and person events and their pushes, in this run
  (the doorbell run saw them).
- A Wi-Fi drop (only the reboot): the hub has no way to cut the camera's
  Wi-Fi without changing a setting.
- The TP-Link-password driver (ADR 0059) on a real camera: this one was
  tested without its TP-Link password.

## Gates

`cd hub && make check`: fmt and clippy `-D warnings` clean; `cargo test --workspace` stopped
at `camstead-hub --test matter` (`connecting`, not `online`, with the
machine's load near 60), which passed alone (1 passed, 12.6 s); the whole
suite again with `--no-fail-fast`: 1898 passed, 0 failed, 3 ignored in
227 test binaries; the Python sample driver: 4 tests OK.
