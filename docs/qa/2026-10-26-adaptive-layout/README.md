# Adaptive layout on tablets, a foldable, a phone on its side and iPads, 2026-10-26 (ADR 0108)

The owner's plan, phase 2: every screen works on phones, tablets and
desktop windows. One journey (`app/integration_test/adaptive_shots_test.dart`)
walks each device in demo mode: Cameras, a camera live (beside the list on
a wide window, pushed on a narrow one), its full screen, the live grid,
History with a clip open, Settings with the Hub page.

- **Build:** debug, `feat/adaptive-layout` (on main `f60e8a2a`, access
  requests merged), demo mode, the default theme (Lagoon). The other
  themes and 2× text at every width are in the wide goldens
  (`app/test/goldens/goldens/linux/wide_*.png`: Lagoon 1× at 1180×820,
  Lagoon Night 2× at 820×1180, Sunrise 1× at 1440×900). The Android hub
  library was the main checkout's prebuilt one (demo mode doesn't run it).
- **Android emulators** (API 36 `google_apis` x86_64,
  Android 16): `camstead_tablet_api36` (Pixel Tablet, 2560×1600 at 320 dpi:
  1280×800, large) on 5650; `camstead_fold_api36` (Pixel 9 Pro Fold, inner
  screen 2076×2152 at 390 dpi: 852×883, expanded) on 5652;
  `camstead_adaptive_phone` (Pixel 8, on its side: 914×411, a compact
  height) on 5654.
- **iPad Simulators** on the Mac (iOS 27.0, a copy of the app in
  `~/dev/camstead-adaptive`): "Camstead Adaptive iPad Air 11" (iPad Air
  11-inch M4: 820×1180 medium, 1180×820 expanded) and "Camstead Adaptive
  iPad Pro 13" (iPad Pro 13-inch M5: 1032×1376 expanded, 1376×1032
  large).
- **Turning the device:** Android 16 ignores an app's orientation on
  large screens and iPadOS ignores it for a multitasking app, so:
  - Android: `adb shell settings put system user_rotation 0|1` between
    runs (`SHOT_ORIENTATIONS=as_is`), and `font_scale 2.0` for 2× text;
  - the tablet turned during a run (`SHOT_HOLD=25`): a camera live in the
    pane in landscape, then portrait, shot 10;
  - iPad landscape: `UIRequiresFullScreen` set in the Mac's QA copy only
    (never in the repo, it turns Split View off), then the journey turns
    it. `simctl` saves those shots sideways; they were turned upright.
- **Captured** by `tool/capture_shots.sh` (`adb exec-out screencap`, on
  the foldable `SHOT_DISPLAY=<inner display>`; `xcrun simctl io
  screenshot` on the Mac) when the journey prints `CAMSTEAD_SHOT`, then
  halved with ffmpeg.
- **Not verified on devices:** iPad Split View and Stage Manager (the
  Simulator can't be put in them from a script over SSH); the foldable's
  outer screen (the emulator locks when it folds, so the app doesn't carry
  over). The page kept when a window narrows is verified by the tablet
  turned (shot 10) and the widget tests.

```sh
cd app
tool/capture_shots.sh emulator-5650 <out> integration_test/adaptive_shots_test.dart \
  --dart-define=SHOT_PREFIX=pixel_tablet_landscape --dart-define=SHOT_ORIENTATIONS=as_is \
  --dart-define-from-file=env/local.json
# the phone (it turns itself): --dart-define=SHOT_ORIENTATIONS=landscape
# the foldable: SHOT_DISPLAY=$(adb -s emulator-5652 shell dumpsys SurfaceFlinger --display-id | …)
```

Results: every run `All tests passed!` (tablet: landscape, portrait, both
at 2×, and turned with a camera open; foldable: unfolded, turned, at 2×;
phone on its side; iPad Air and Pro in portrait and landscape).

| # | Screen | File |
|---|---|---|
| 1 | Pixel Tablet, landscape (large): the rail with labels, Cameras, "Pick a camera" beside the list | `01_tablet_landscape_cameras.png` |
| 2 | Living Room live beside the list, its tile ringed, Close instead of Back | `02_tablet_landscape_live_in_pane.png` |
| 3 | Its full screen over the whole window, landscape kept as held | `03_tablet_landscape_fullscreen.png` |
| 4 | The live grid, 3 × 3 | `04_tablet_landscape_live_grid.png` |
| 5 | History: a clip playing beside the list | `05_tablet_landscape_clip_in_pane.png` |
| 6 | Settings: Hub beside the rows, its row tinted | `06_tablet_landscape_hub_in_pane.png` |
| 7 | Pixel Tablet, portrait (medium): the rail, one pane | `07_tablet_portrait_cameras.png` |
| 8 | A camera pushed full-window, as on a phone | `08_tablet_portrait_live_pushed.png` |
| 9 | Full screen in portrait: a tablet isn't turned to landscape | `09_tablet_portrait_fullscreen.png` |
| 10 | Turned from landscape to portrait with a camera live in the pane: the page stays, alone, still live | `10_tablet_turned_live_kept.png` |
| 11 | Landscape at 2× text (large: still two panes) | `11_tablet_landscape_2x_clip_in_pane.png` |
| 12 | Portrait at 2× text: the rail's labels and the rows fit | `12_tablet_portrait_2x_settings.png` |
| 13 | Pixel 9 Pro Fold, unfolded (expanded): two panes | `13_fold_cameras.png` |
| 14 | A camera live beside the list | `14_fold_live_in_pane.png` |
| 15 | History with a clip | `15_fold_history_clip.png` |
| 16 | At 2× text: one pane (two need large at 2×) | `16_fold_2x_history.png` |
| 17 | Pixel 8 on its side (compact height): the rail, one pane | `17_phone_landscape_cameras.png` |
| 18 | Settings on its side | `18_phone_landscape_settings.png` |
| 19 | iPad Air 11", portrait (medium): the rail | `19_ipad_air_portrait_cameras.png` |
| 20 | A clip pushed full-window | `20_ipad_air_portrait_clip_pushed.png` |
| 21 | iPad Air 11", landscape (expanded): live beside the list | `21_ipad_air_landscape_live_in_pane.png` |
| 22 | iPad Pro 13", portrait (expanded): live beside the list | `22_ipad_pro_portrait_live_in_pane.png` |
| 23 | Hub beside the Settings rows | `23_ipad_pro_portrait_hub_in_pane.png` |
| 24 | iPad Pro 13", landscape (large): the extended rail, a clip beside History | `24_ipad_pro_landscape_clip_in_pane.png` |
| 25 | Full screen from the pane | `25_ipad_pro_landscape_fullscreen.png` |
