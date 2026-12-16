# v1 on Linux, final pass (2026-12-05)

The Linux part of the final v1 check, on NixOS (x86_64, 32 cores). Android
wasn't part of this pass.

No real camera was used. The cameras are the hub's fake
ONVIF camera (PTZ, presets, events) in front of test patterns
(`cameras.sh`: mediamtx + ffmpeg, H.264 1280x720 and 640x360):

| Camera | Port (ONVIF) | Picture and sound | For |
|---|---|---|---|
| `pattern` (named Backyard) | 18465 | testsrc2, a 1 kHz tone loud for 2 s every 15 s (G.711) | live, PTZ, sound alerts |
| `box` (Driveway) | 18466 | a white square moving in the left third, nothing else | motion zones |
| `ai` (Front Door) | 18467 | a still of `hub/crates/camstead-ai/tests/fixtures/person.jpg` | local AI |

## Results

| # | Check | How | Result | Evidence |
|---|---|---|---|---|
| 1 | Cloud on dev | `make validate`, `make deploy ENV=dev`, `make e2e ENV=dev` | `camstead-cloud-dev` UPDATE_COMPLETE; e2e **30 passed, 0 failed**. `/camstead/dev/ai/enabled` and `/camstead/dev/anthropic/api_key` are absent: Cloud AI stays off. The template's only additions read those two optional parameters | |
| 2 | The hub download in stock `ubuntu:24.04` (no `ca-certificates`) | `hub/release/release.sh linux` (x86_64 43.3 MB, arm64 40.9 MB), then `hub_run.sh` with `IMAGE=ubuntu:24.04 BIN=<unpacked>` | starts, pairs an owner, adds the pattern camera (online at once), snapshots sub and main, live in headless Chrome over WebRTC (sub 156 frames, main 152 in 15 s), a 10 s clip downloads and plays (ffprobe), SIGINT exit 0, no panics, owner-only key files | |
| 3 | The Docker image | `release.sh image` (amd64 52.6 MB, arm64 49.9 MB saved), `hub_run.sh` with `IMAGE=localhost/camstead-hub:0.1.0` | every step of 2 passes | |
| 4 | Desktop journey, run 1 | `journey.sh` → `desktop_journey_test.dart` | **All tests passed**: Get started → This computer (the hub in 3 to 6 s, sealed keys, login item, tray); Add camera by address; live sub 2.4 s, HD 6 s; joystick and a preset; a 12 s recording plays; events; Away/Home; a phone (`../../2026-12-04-v1/mac/phone.py`) asks, is approved, lists the camera, takes a snapshot; window closed, the hub keeps serving, the tray's Open brings it back | `shots/run1_*.jpg` |
| 5 | Desktop journey, run 2 (the app restarted) | `desktop_journeys_test.dart`, `RESTARTED=true REMOVE=true` | **All tests passed, no step failed**: the hub and camera back in 7.5 s, live, HD, joystick, a preset saved, recording, History's clip plays, Away/Home, three themes, an invite link, Notifications, the camera removed | `shots/run2_*.jpg` |
| 6 | A separate hub, at home | `separate_hub.sh lan` (`desktop_hub_test.dart`) | the app asks to join, approved as a member, first frame in 0.1 s | |
| 7 | Away through the dev cloud, the LAN path blocked | `separate_hub.sh away` (`remote_hub_test.dart`) | rendezvous on api-dev, ICE host → host, channel 1.0 s, 5/5 API calls (storage 403 for a member, as specified), live sub 0.7 s and main 0.9 s, a clip with the same checksum, reconnect | |
| 8 | Release AppImage, by hand | `app/release/desktop.sh linux` (72.9 MB), on Xvfb (`app_session.sh`, clicks with `x.sh`) | see the next table | `shots/appimage_*.jpg` |
| 9 | Runs 1 and 2 again after the last v1 merges (doorbell, ring sound) | `journey.sh … both` | **Both passed, unchanged tests**: run 1 the hub in 9.5 s, a phone approved (snapshot 200), window closed with the hub serving, the tray's Open; run 2 every step ok, none failed | |

The AppImage by hand:

| Feature | Result | Shot |
|---|---|---|
| Welcome, one Get started | This computer becomes the hub; the lock offer; **a new home starts in Away** | `appimage_01_first_open` |
| Empty state | "No cameras yet", what's found on the network, Other camera; the camera pane says "Pick a camera" | not kept |
| Add camera: Popular, Get it ready | Popular list (Reolink, Tapo, Wyze, eufy, Ring, Nest, Arlo, Blink); Wyze's Get it ready sheet with its steps | `appimage_06`, `appimage_07` |
| Add by address with a port, no brand | `127.0.0.1:18465` → password step → "Backyard is ready" (it failed in the 12-04 pass). Driveway and Front Door added the same way | `appimage_10` |
| The 3-step setup guide | "Finish setting up, 1 of 3": Add a camera done; "Alerts on your phone" opens Pair a phone (this computer is the hub); Watch away from home | `appimage_11` |
| Status line, Turn on, the alerts sheet | "1 camera watching · Alerts off · Turn on" → "Know when someone comes / We'll ask your computer first / Away turns alerts on" → Turn on → Away, "Alerts are on / They show while Camstead runs". Desktop notifications came at once ("Backyard saw a car", "Backyard saw movement"). **There's no test alert on a computer**: the sheet leaves it out there by design (`alerts_sheet.dart`); it's a phone's | `appimage_14`, `appimage_15` |
| What's on | Cameras 1 watching, Alerts On, Away from home Off | `appimage_16` |
| Home/Away cards | I'm home "Alerts off", I'm away "Alerts on"; switching changes the status line | `appimage_11`, `appimage_14` |
| Camera page tiles and Controls | Detection, Recording, Controls tiles; Controls opens the joystick and presets | `appimage_18`, `appimage_19` |
| Zoom | Ctrl + wheel zooms the live video and back (Xvfb can't make a pinch) | `appimage_20` |
| Events as sentences | "Backyard saw a car"; an ongoing one "Front Door sees someone" beside one "Now" chip | `appimage_21` |
| Motion zones (Driveway) | Motion on, whole picture: motion events. A zone painted on the right half: **no event in 107 s**. The zone moved to the left half: motion again within 10 s | `appimage_27`, `appimage_29`, `appimage_32` |
| Sound alerts (Backyard) | Loud sounds on: **4 sound events in 50 s** (the tone every 15 s), notifications "Backyard heard a loud sound" | `appimage_34` |
| Local AI | "AI on this hub": People, vehicles, pets and Smart search on (168 MB downloaded); Front Door's events got `person` from the hub's AI and person events of their own; History search "a person on the street": "Found by what they show", Front Door's events | `appimage_36` |
| Plans | No Cloud AI tab (AI off); Free tab "Free, always"; Unlimited 30 with Monthly/Yearly and Subscribe; Plus Subscribe; Cloud recording; more away viewing | `appimage_39` to `appimage_41` |
| Restart | the app closed and opened on the same home: the hub, the three cameras and the last camera's live view come back | `appimage_18` |

## Fixed

| Where | What |
|---|---|
| History | An ongoing event said "now" twice ("Front Door sees movement now" beside a "Now" chip): the sentence keeps the present tense, the chip says now. Tests in `event_sentence_test.dart` and `friendly_camera_test.dart`; History goldens and the store shot `03_phone_03_history.png` |
| Cameras | At 2x text, tile badges ran under the camera's name. One column now: the pill and badges on top, the name in what's left (a line fewer when two don't fit), badges icons only at large text. Two tests (grid and large tiles at 2x) fail on the old code and pass; 4 goldens |
| QA | The desktop journeys were stale against v1: Welcome's one Get started, the joystick under Controls, Add camera pushed so Done pops back |

## Found, not fixed in this run

- **The app aborts when it opens live view with no sound server.** With no
  PulseAudio reachable, libwebrtc stops the process (`adm_helpers.cc:39
  Check failed: 0 == adm->Init()`, exit 134), and since the app reopens the
  last camera it aborts again at every launch. Fixed right after:
  [`../linux-audio`](../linux-audio/README.md).
- Searching the brand list for "ONVIF" says "No brand by that name". A
  generic ONVIF camera is added by its address (that works now), but a
  person who searches for ONVIF isn't told so.
- Settings names the row "AI on this computer"; the page it opens, and the
  Detection sheet's row, say "AI on this hub".
- The setup guide's step reads "Alerts on your phone" on a computer that is
  the hub; it opens Pair a phone, which fits, but the computer's own alerts
  are set elsewhere (the status line's Turn on).
- The "Pick a camera" pane beside an empty or one-camera list.

## Limits

- "Away" is the app's LAN transport blackholed on this machine; ICE chose
  host → host, so no NAT or TURN path was tested.
- The separate hub of rows 6 and 7 is built from source; the downloaded build ran in rows 2 and 3.
- Pinch zoom was driven with Ctrl + wheel; Xvfb has no touch input.
- The test alert exists only on phones (above); the desktop's alerts were
  checked with real events.
- The first separate-hub run failed because something else held
  127.0.0.1:18474 for a moment (its pattern camera never started); the
  rerun passed. The Docker image refuses a bind-mounted host folder it
  can't write as its own user (`can't lock /data/hub.lock`); with a volume,
  as its README says, it runs.

## Reproduce

From the repository root, after `cargo build -p camstead-onvif --example
fake_onvif_camera` and `cargo build -p camstead-hub` in `hub/` (own
`CARGO_TARGET_DIR`) and `app/tool/build_native.sh linux`:

```sh
Q=docs/qa/2026-12-05-v1-final/linux
nix develop .#rust -c $Q/journey.sh $Q/private/journey-out both
nix develop .#rust -c $Q/separate_hub.sh $Q/private/separate-out both
hub/release/release.sh linux && hub/release/release.sh image
nix develop .#rust -c env IMAGE=ubuntu:24.04 BIN=<unpacked>/camstead-hub BRAND=onvif \
  CAM_USER=camstead CAM_PASS=fake-camera-pw PORT=18443 UDP=18444 DEV=127.0.0.1:18445 \
  $Q/hub_run.sh $Q/private/download-run 127.0.0.1:18465 10 35   # with cameras.sh running
(cd app && release/desktop.sh linux)
nix develop .#rust -c $Q/cameras.sh $Q/private/cams start
nix develop .#desktop -c env DISPLAY_MODE=xvfb SIZE=1440x900 $Q/app_session.sh $Q/private/appimage-home <AppImage>
```

`app_session.sh` here gives the app a PulseAudio on TCP 18499 (off the
outer session bus), which the 12-04 copy lacked. Ports: the desktop hub
8443/UDP 8555; test cameras 18454 to 18467 and 18474 to 18477; separate
hub 18431/18432; downloaded hub 18443 to 18445.
