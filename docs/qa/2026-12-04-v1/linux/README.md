# v1 on Linux: the desktop app end to end (2026-12-04)

The Linux part of the v1 check, on NixOS (x86_64). No real camera was used.
The camera is the hub's fake ONVIF camera (PTZ, presets, an event every
30 s) in front of a test pattern (mediamtx + ffmpeg, H.264, 1280x720 main and
640x360 sub). Every app ran headless: its own Xvfb, D-Bus session, unlocked
GNOME Keyring and home (`docs/qa/2026-10-26-desktop-clients/linux/headless.sh`).
The release AppImage ran the same way (`app_session.sh`).

## Results

| Journey | How | Result | Evidence |
|---|---|---|---|
| First run: Welcome → This computer | run 1 (`desktop_journey_test.dart`) | the hub starts in the app in 0.9 to 4 s on 8443; sealed keys; login item and tray on | `shots/run1_01_welcome.jpg` |
| Add camera by its address | run 1 | **by address with a port and no brand: "Camera is offline"** (below). The test then adds it as ONVIF, the brand picked, as Add camera's ONVIF entry does | `shots/run1_04_camera_not_added.jpg` |
| Live view, Standard then HD | runs 1 and 2 | first frame 0.4 to 3 s; HD in 4 to 5 s | `shots/run1_07_live_hd.jpg` |
| PTZ: joystick, a preset, saving a preset | runs 1 and 2 | moves right and left; goes to the fake's preset; "Gate" saved and used | run 2 `09_joystick`, `11_preset_saved` |
| Recording from live, played back | runs 1 and 2 | 9.4 s, 4 MB, kept; plays | `shots/run1_10_clip_playing.jpg` |
| History: the fake's events, a clip plays | runs 1 and 2 | vehicle and motion events; event clip plays | `shots/run1_11_history.jpg` |
| Home / Away | runs 1 and 2 | mode reads back away, then home | run 1 `12_away` |
| Themes | run 1 (dark), run 2 (lagoon_night, sunrise, lagoon) | all render | `shots/run1_15_cameras_dark.jpg` |
| Pair a phone (an invite by request) | run 1 + `../mac/phone.py` on the LAN address | the phone checks the pinned certificate, asks, is approved as Viewer, lists the camera, gets a JPEG snapshot with its own token | `shots/run1_19_approve.jpg` |
| Invite link (Sharing) | run 2 | link and QR made (the shot isn't committed: it holds a live code) | private |
| Notifications page | run 2 | opens | run 2 `22_notifications` |
| Window closed, tray Open | run 1 + the SNI watcher | the window hides; the app and its hub keep answering on the LAN; the tray's Open brings the window back | the run's log |
| Restart (the app quit and opened on the same home) | run 2 (`desktop_journeys_test.dart`, `RESTARTED=true`) | the hub and the camera are back, online, in 7 s | `shots/run2_20_restarted.jpg` |
| Remove the camera | run 2 | **the camera stayed in the list**; with the fix it goes | `shots/run2_24_removed.jpg` |
| A separate hub, at home | `separate_hub.sh lan` | a hub built from source on 18431, with the dev cloud as its helper; the desktop app asks to join, the hub's owner approves it as a member, live in 0.7 s | the run's log |
| Away from home, dev cloud | `separate_hub.sh away` (`remote_hub_test.dart`) | with its LAN connections cut, the app goes through api-dev's rendezvous and WebRTC: channel in 1.0 s; 5 API calls (storage 403 for a member, as specified); live sub 0.7 s, main 1.3 s; a clip downloaded, same checksum as over HTTPS; reconnect | the run's log |
| Release AppImage | `app/release/desktop.sh linux` (51.4 MB), on Xvfb | Welcome; This computer works (the hub answers on 8443); killed as a reboot would, then opened again: the hub is back in about 4 s and the app opens on Cameras | `shots/appimage_*.jpg` |

Run 1 is the macOS run's `desktop_journey_test.dart`, run with
`KEEP_CAMERA=true`. Run 2 is `desktop_journeys_test.dart`, run after the app
was restarted. `journey.sh` runs both in order.

Final runs: run 1 `All tests passed` (3:11), run 2 `All tests passed`
(2:27, no step failed), separate hub `All tests passed` at home and away.

## Fixed

- This computer landed on "Can't reach your hub": the hub's live updates
  opening after failed tries didn't refetch.
- Add camera dropped a port typed with the address.
- The camera's password step kept nothing typed after a failed try.
- Keyring needed: the footnote is centred under the empty state (new golden
  `desktop_keyring_needed.png`).
- A removed camera stayed in the list.
- `remote_hub_test.dart` brought up to date (it never went remote with a
  helper the hub names, and it expected a member to read storage).

## Found, not fixed

- The "Camera is offline" probe: a typed address with a port and no brand.
- After removing a camera, the toast reads **"Clip deleted"**. A clip left
  open in History's pane hears its clips go and shows its own toast
  (`clip_player_screen.dart`, `ClipEffect.deleted`).
- Hub settings: "Keep awake" says "This computer won't sleep" while the
  switch is off.
- In the live pane, tapping HD scrolls the status line ("Live · HD") above
  the top edge. A person sees the HD badge, so the tests read the line
  off screen.
- A new hub in Home keeps events quiet, and desktop Cameras says "Pick a
  camera" beside an empty or one-camera list.
- On Linux, `video_player` (media_kit) never answers when the test drives it
  directly, outside the app's widgets. The app's own player plays clips
  (runs 1 and 2), so the away journey checks the clip by checksum.

## Limits

- "Away" means the app's LAN transport is blackholed on the same machine.
  ICE chose host → host, so this run didn't test NAT traversal or TURN.
- The separate hub is built from source on the same machine. It isn't the
  downloaded release in another container.
- Recordings need more than 10% of the disk free (the hub's
  `keep_free_percent`).

## Reproduce

From the repository root, in `nix develop .#rust`, with
`cargo build -p camstead-onvif --example fake_onvif_camera` and
`cargo build -p camstead-hub` run in `hub/` (own `CARGO_TARGET_DIR`), and
`app/tool/build_native.sh linux` for the hub library:

```sh
docs/qa/2026-12-04-v1/linux/journey.sh docs/qa/2026-12-04-v1/linux/private/journey-out both
docs/qa/2026-12-04-v1/linux/separate_hub.sh docs/qa/2026-12-04-v1/linux/private/separate-out both
(cd app && release/desktop.sh linux)   # then app_session.sh with DISPLAY_MODE=xvfb, x.sh to click
```

Ports: the desktop hub 8443/UDP 8555; the pattern cameras 18454 to 18465
and 18474 to 18477; the separate hub 18431/18432.

## Gates

Every gate in its own `CARGO_TARGET_DIR`:

| Gate | Summary |
|---|---|
| `cd hub && make check` | fmt, clippy and tests: `1792 passed, 0 failed, 3 ignored`; `aws-free (hub): 57 crate(s) checked`; exit 0 |
| `cd cloud && make check` | `283 passed, 0 failed`; `aws-free (cloud): 11 crate(s) checked`; exit 0 |
| `cd app && make check` | `flutter analyze`: `No issues found!`; `05:05 +2692: All tests passed!` |
| `cd site && make media && make build` (`nix develop ..#site`) | `✓ built in 485ms` (a fresh checkout needs `make media` first) |
