# Reolink parity: live audio and camera controls

A development build of 2026-10-05. This is a first step towards parity, not
the whole list; see
[FEATURE_PARITY.md](../../FEATURE_PARITY.md).

## Verification

- Hub: `cd hub && make check` — **90 passed, 0 failed**, format and clippy pass.
- App: `cd app && make check` — **274 tests passed**, analysis and goldens pass.
- A Samsung phone, Android 16, on Wi-Fi: Standard video **1088 ms**, HD
  **1945 ms**, **297 Opus packets** received while muted by default. Sound
  toggles and fullscreen pass; clip playback **646 ms** and keep/restore pass.
  Command: `make screenshots DEVICE=<phone> ENV=camera-qa
  SHOT_TARGET=integration_test/real_hub_test.dart SHOT_OUT=<private path>`.
- Silent talk bridge: headless Chrome → authenticated hub WebRTC → Opus
  decode/downsample → ONVIF RTSP PCMU/8000 backchannel. **136 received audio
  packets**, stop **204**, late renewal and expired lease **409**. Hub logged
  **13120 PCM samples** sent before stop, then **18880** in the expiry test.
  No speech or siren was played. `talk_probe` separately sends only 200 ms
  of silence and verified DESCRIBE/SETUP/PLAY/TEARDOWN.
- Settings: `controls_probe -- <camera> --roundtrip` read **60 allowlisted
  fields**, **40 editable**, across ten groups; changed, read back and
  restored the status LED. Other settings were read, not exhaustively mutated.
- Physical phone settings test: **all ten groups loaded**, status LED changed
  through the UI, read back from camera, then restored. Command:
  `make screenshots DEVICE=<phone> ENV=controls-qa
  SHOT_TARGET=integration_test/real_camera_controls_test.dart
  SHOT_OUT=<private path>`. Used an isolated QA hub over a temporary USB
  forward.
- Demo journey: **36 screenshots**, Lagoon, Lagoon Night and Sunrise, Android
  emulator, captured by `adb screencap` through `tool/capture_shots.sh`:
  `make screenshots DEVICE=emulator-5580 ENV=local
  SHOT_TARGET=integration_test/camera_controls_shots_test.dart
  SHOT_OUT=../docs/qa/2026-10-05-reolink-parity/demo`.
- Eleven camera-settings golden sheets cover the index and every settings
  group in all three themes at 1×/2× text. Camera-view golden covers the new
  controls. All committed imagery uses demo illustrations and synthetic data.

Initial phone HD regression failed with `no_video` despite **193 decoded HD
frames**. Binding the renderer to the explicit received track fixed it; the
full journey then passed. Settings initially failed with
`camera settings timed out`: HTTPS stopped accepting connections while
RTSP/Baichuan remained reachable and privacy was off. Restarting HTTPS did not
recover it. A Baichuan reboot restored it in about 50 seconds, followed by the
passing phone settings journey. The cause of the camera HTTPS stall is not
established.

## Limits

Saved hub clips are still video-only. Talk was verified with silence, not
human listening; microphone/speaker quality and iOS remain unverified.
SD playback, detection zones/schedules, privacy switching/masks, manual
recording/gallery save and the other gaps remain in the parity matrix.
These are LAN/USB checks, not WAN
or TURN verification. No siren, destructive card operation, password or
network-address change was performed. Frames from
the real camera, its raw settings and the logs are kept out of git.

## Screenshots

| # | Screen | File |
|---|---|---|
| 1 | lagoon 01 live controls | [View](demo/lagoon_01_live_controls.png) |
| 2 | lagoon 02 settings | [View](demo/lagoon_02_settings.png) |
| 3 | lagoon 03 sounds | [View](demo/lagoon_03_sounds.png) |
| 4 | lagoon 04 display | [View](demo/lagoon_04_display.png) |
| 5 | lagoon 05 lights | [View](demo/lagoon_05_lights.png) |
| 6 | lagoon 06 recording | [View](demo/lagoon_06_recording.png) |
| 7 | lagoon 07 tracking | [View](demo/lagoon_07_tracking.png) |
| 8 | lagoon 08 storage | [View](demo/lagoon_08_storage.png) |
| 9 | lagoon 09 device | [View](demo/lagoon_09_device.png) |
| 10 | lagoon 10 network | [View](demo/lagoon_10_network.png) |
| 11 | lagoon 11 time | [View](demo/lagoon_11_time.png) |
| 12 | lagoon 12 maintenance | [View](demo/lagoon_12_maintenance.png) |
| 13 | lagoon night 01 live controls | [View](demo/lagoon_night_01_live_controls.png) |
| 14 | lagoon night 02 settings | [View](demo/lagoon_night_02_settings.png) |
| 15 | lagoon night 03 sounds | [View](demo/lagoon_night_03_sounds.png) |
| 16 | lagoon night 04 display | [View](demo/lagoon_night_04_display.png) |
| 17 | lagoon night 05 lights | [View](demo/lagoon_night_05_lights.png) |
| 18 | lagoon night 06 recording | [View](demo/lagoon_night_06_recording.png) |
| 19 | lagoon night 07 tracking | [View](demo/lagoon_night_07_tracking.png) |
| 20 | lagoon night 08 storage | [View](demo/lagoon_night_08_storage.png) |
| 21 | lagoon night 09 device | [View](demo/lagoon_night_09_device.png) |
| 22 | lagoon night 10 network | [View](demo/lagoon_night_10_network.png) |
| 23 | lagoon night 11 time | [View](demo/lagoon_night_11_time.png) |
| 24 | lagoon night 12 maintenance | [View](demo/lagoon_night_12_maintenance.png) |
| 25 | sunrise 01 live controls | [View](demo/sunrise_01_live_controls.png) |
| 26 | sunrise 02 settings | [View](demo/sunrise_02_settings.png) |
| 27 | sunrise 03 sounds | [View](demo/sunrise_03_sounds.png) |
| 28 | sunrise 04 display | [View](demo/sunrise_04_display.png) |
| 29 | sunrise 05 lights | [View](demo/sunrise_05_lights.png) |
| 30 | sunrise 06 recording | [View](demo/sunrise_06_recording.png) |
| 31 | sunrise 07 tracking | [View](demo/sunrise_07_tracking.png) |
| 32 | sunrise 08 storage | [View](demo/sunrise_08_storage.png) |
| 33 | sunrise 09 device | [View](demo/sunrise_09_device.png) |
| 34 | sunrise 10 network | [View](demo/sunrise_10_network.png) |
| 35 | sunrise 11 time | [View](demo/sunrise_11_time.png) |
| 36 | sunrise 12 maintenance | [View](demo/sunrise_12_maintenance.png) |
