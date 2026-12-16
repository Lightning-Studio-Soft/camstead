# The live grid (2026-10-18, ADR 0047)

Several cameras live at once: Cameras → the grid button. 2 × 2 on a
phone, 3 × 3 on a tablet, each tile on its sub stream with sound off. A
tile opens that camera's live view, and back returns to the grid.

## How it ran

- **Device:** an Android 16 (API 36) x86_64 Google APIs emulator on
  emulator-5590 (`live_grid_qa.sh emulator`, swiftshader, 4 cores), its own
  AVD in `app/build/avd-grid`.
- **Build:** a profile APK for android-x64 from this branch
  (`fvm flutter build apk --profile --target-platform android-x64
  --dart-define-from-file=env/local.json`), with the hub library built
  from the same tree (`make native`).
- **Phone only**, the hub inside the app. Four Other cameras added through
  the app with uiautomator (`setup`), each with an HD and a Standard link.
- **Cameras:** test patterns only, from ffmpeg through mediamtx on
  :18575 (`camera start`): `testsrc2`, `testsrc`, `life` and
  `smptehdbars` with a turning hue, named Garden, Porch, Drive and Shed.
  HD 960 × 540 at 15 fps (a keyframe every 2 s), Standard 640 × 360 at
  10 fps (every 1 s), as the E1 Pro. Not the test camera, so no camera
  lock.
- **Driving it:** uiautomator only. A tile is live when its semantics say
  "<name>, Live" (after its first frame). A crash is a new app pid during a
  cycle or a second after it, or a fatal line in the crash log. Each
  session the grid closes logs what it decoded
  (`[grid] tile N (id) closed (why): F frames in S s`), which `frames`
  counts. Times include uiautomator's polling (about a second a dump).

```
nix develop -c docs/qa/2026-10-18-live-grid/live_grid_qa.sh camera start
nix develop -c docs/qa/2026-10-18-live-grid/live_grid_qa.sh emulator
nix develop -c docs/qa/2026-10-18-live-grid/live_grid_qa.sh install app/build/app/outputs/flutter-apk/app-profile.apk
nix develop -c docs/qa/2026-10-18-live-grid/live_grid_qa.sh setup
nix develop -c app/tool/lock.sh emulator docs/qa/2026-10-18-live-grid/live_grid_qa.sh journey <out>
nix develop -c app/tool/lock.sh emulator docs/qa/2026-10-18-live-grid/live_grid_qa.sh loop <out> 30
nix develop -c docs/qa/2026-10-18-live-grid/live_grid_qa.sh frames <out>
nix develop -c docs/qa/2026-10-18-live-grid/live_grid_qa.sh emulator-stop
```

## Results

**The journey** (`journey`, the screenshots below):

| Step | Result |
|---|---|
| Open the grid | all four live in 7.2 s (each tile 1.0 to 2.3 s after it started, two at a time) |
| A tile (Porch) | its live view, "Live · Standard", in 4.0 s; the grid's four sessions closed meanwhile |
| Back | all four live again in 8.8 s |
| Home, then back to the app | the four sessions closed in the background; all four live again in 7.1 s |
| Pick cameras | the grid kept playing under the sheet (three tiles, 366 frames each, never closed) |
| Shed out, then back in | three tiles, then four live in 3.0 s |
| Crashes | none (one app pid all along) |

While playing, a tile decoded about 9 of the Standard stream's 10 frames
a second (361 to 366 frames in about 40 s).

**Opening and closing the grid** (`loop`, 30 cycles a run): each cycle
opens the grid, waits for all four tiles to play and goes back; every
fifth also opens a tile's live view and comes back, every tenth also goes
to the background and back.

| Run | Cycles | Crashes | Stuck | All four live (median, range) | A tile and back | Background and back | The phone hub's sessions |
|---|---|---|---|---|---|---|---|
| 1 | 30 | **0** | 0 | 6.2 s (3.4 to 9.2) | 2.5 to 9.7 s, back 4.8 to 9.5 s | 6.7 to 7.9 s | 176 opened, 176 ended (with the journeys) |
| 2 | 30 | **0** | 0 | 9.6 s (5.6 to 21.5) | 2.9 to 8.0 s, back 6.1 to 12.2 s | 6.5 to 12.6 s | 154 opened, 154 ended, no error or panic |

- **No fatal line** in the crash log in either run. Run 2's whole device
  log (every buffer, from before its first cycle) has no "has been
  disposed" and no exception from flutter_webrtc.
- **Frames:** run 2 streamed the app's log. 149 tile sessions played and
  149 closed, each with frames decoded (1 to 100; the loop leaves
  as soon as the fourth tile plays), none failed. Run 1's ring buffer kept
  its last 88 sessions: all with frames.
- **A freeze, handled:** in run 2 the machine was loaded by other work
  (load average 66 to 77 on 32 cores, two other emulators), which slowed
  the emulator's software decoding. Once, Garden decoded 11 frames in 20 s:
  the grid called it frozen, connected it again, and it played 8.2 s
  later. That cycle (20) skipped its tile visit and background step,
  since the script found no "Garden, Live" to tap.
- Times count from the tap and include uiautomator (about a second a
  look). A camera's first viewer starts its stream at the hub, so a tile
  that's the first to watch its camera takes a second or two longer.

## Screens

Emulator-5590, the build above, Lagoon (light), 1× text, Phone only, test
patterns. Device screenshots (`adb exec-out screencap`) taken by
`journey`.

| # | Screen | File |
|---|---|---|
| 1 | Cameras: the grid button next to Add | `01_cameras.png` |
| 2 | The grid, four tiles live | `02_grid_live.png` |
| 3 | A tile's live view (Porch) | `03_tile_live_view.png` |
| 4 | Back: the grid live again | `04_grid_back.png` |
| 5 | Back from the background: live again | `05_grid_foreground.png` |
| 6 | Pick cameras over the grid, still playing | `06_picker.png` |
| 7 | Shed taken out: three tiles | `07_grid_three.png` |

The states a test pattern can't show (offline, privacy on, live view off,
not shared, no video, the relay question and limit, a tablet's 3 × 3, the
picker when full, 2× text) are goldens in Lagoon, Lagoon Night and
Sunrise: `app/test/goldens/live_grid_golden_test.dart` →
`app/test/goldens/goldens/linux/live_grid*.png`.

## Not checked here

- A real phone, and iOS (the plugin keeps its transceivers there; the
  queue applies all the same).
- Away from home: the relay question and the relay limit are unit tests
  (`live_grid_cubit_test.dart`), not a TURN run.
- A tablet on a device (a widget test and the goldens only).
- Demo mode on the device (a widget test with the demo engine, and the
  goldens).
