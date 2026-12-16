# "Phone only": no hub (2026-10-11)

ADR 0018. Welcome offers **Phone only** next to **Pair hub**. The app starts
the real hub inside itself (`hub/crates/camstead-embed`, bundled by
`app/packages/camstead_hub_native`), pairs with it as owner, and goes
straight to adding a camera. Every screen then works as with a hub.

**Captured:** `integration_test/phone_only_test.dart` with a test-pattern
RTSP camera (ffmpeg's `testsrc2` served by mediamtx, so no real home),
Lagoon theme, debug builds of this tree.

- **Android:** emulator `emulator-5560` (`sdk_gphone64_x86_64`, API 36),
  with the camera at `rtsp://10.0.2.2:8554/garden` (this machine).
- **iOS:** the "Camstead QA" Simulator (iPhone, iOS 27.0) on the Mac,
  with mediamtx on the Mac (official v1.20.1 release, checksum verified,
  in `/tmp`) fed from this machine.

```bash
cd app && tool/build_native.sh android      # or `ios` on the Mac
tool/capture_shots.sh <device> <out> integration_test/phone_only_test.dart \
  --dart-define=RTSP_URL=rtsp://<host>:8554/garden
# A Reolink camera instead: --dart-define=CAM_PASS=<admin password> [CAM_HOST=…]
```

| # | Screen | File |
|---|---|---|
| 1 | Welcome with Phone only (Android) | `01_android_welcome.png` |
| 2 | Add a camera, right after setup | `02_android_add_camera.png` |
| 3 | Another camera (RTSP) | `03_android_rtsp.png` |
| 4 | Added | `04_android_added.png` |
| 5 | Cameras | `05_android_cameras.png` |
| 6 | Live video through the hub in the app | `06_android_live.png` |
| 7–12 | The same on iOS | `07_ios_welcome.png` … `12_ios_live.png` |

## Moving to a hub

`integration_test/phone_to_hub_test.dart` on the same emulator: Phone only
with the test-pattern camera, then a fresh hub on this machine
(`camstead-hub --no-cloud`, its pairing link passed as `PAIR_URI`), with
the camera at `rtsp://192.0.2.10:8554/garden` (reachable from both).

| # | Screen | File |
|---|---|---|
| 13 | Settings → Hub on the phone hub, with Add a hub | `13_android_phone_hub_settings.png` |
| 14 | Paired: "Move your cameras?" | `14_android_move_offer.png` |
| 15 | Moved | `15_android_moved.png` |
| 16 | Live video, now through the hub | `16_android_live_on_hub.png` |

Results (`results_move.txt`):
- the hub offered to move 1 camera;
- the move took 144 ms;
- the phone hub was gone afterwards;
- live video played through the hub.

The first run failed: the app still had the previous library build, without
the export function (`app/AGENTS.md` → Traps).

## Results

| | Android emulator | iOS Simulator |
|---|---|---|
| Hub started in the app and paired | 3328 ms | 1899 ms |
| Camera added | 1183 ms | 131 ms |
| First live frame | 1108 ms | 601 ms |

Also checked:

- The library builds unchanged for `aarch64-linux-android`,
  `x86_64-linux-android`, `aarch64-apple-ios` and `aarch64-apple-ios-sim`
  (about 17–22 MB each, uncompressed).
- `cargo test -p camstead-embed`: it starts, answers over HTTPS on
  `127.0.0.1`, gives a pairing link, stops, and restarts with the same
  identity. A bad config is an error, not a crash.
- App tests: the setup cubit covers pairing as owner, a phone set up before,
  a hub that lost this phone (unpair all, then owner again) and failures.
  Goldens: `welcome_phone_only`, `hub_settings_phone`.

## Not checked here

- The test E1 Pro in phone-only mode. The journey's Reolink path needs
  the camera password (`~/.config/camstead/cam.env`), which this session's
  sandbox can't see.
- A real phone. Real phones run the same library (arm64), and the Simulator
  and emulator ran the full path.
- After a long time in the background: phones suspend the app, and the hub
  inside it reconnects to the cameras when it comes back.
