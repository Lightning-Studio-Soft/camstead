# Camstead v1 on a real Android phone (2026-12-04, partial)

The v1 check on a Moto G Play 2023 (Android 12, 32-bit `armeabi-v7a`,
720x1600 at 280 dpi), dark mode on, over wireless adb. **The run stopped
part way:** the rest is listed under "Not done".

## The build

- The `dev` pre-release's APK **crashed at launch**: R8 removed WorkManager's database
  constructor (bug 1). Every release APK and bundle had it, Play internal's
  too; the earlier runs on this phone used debug builds, which don't shrink.
- It also **didn't install over** the earlier debug install: it's signed
  with another key than a local `~/.android/debug.keystore`.
- What ran: a local release build with the fix (`armeabi-v7a`), dev's
  dart-defines (`app/env/prod.json` pointed at `api-dev.mycamstead.com`,
  as `tools/setup_github_repo.sh` makes them), with the CI's hub library
  taken from the pre-release APK.

```bash
# From app/, in nix develop: env/dev-ci.json as above.
tool/lock.sh gradle fvm flutter build apk --release --target-platform android-arm \
  --dart-define-from-file=env/dev-ci.json
# The rig (camera and hub on the Linux machine, ports 185xx), in nix develop .#rust:
docs/qa/2026-12-04-v1/android/v1_rig.sh camera start
docs/qa/2026-12-04-v1/android/v1_rig.sh hub start
```

The phone reaches the camera and hub through `adb reverse` (TCP 18543, 18554, 18565).

## Results

| Journey | Result |
|---|---|
| Install and first start (release build) | **FAIL, fixed** (bug 1): crash at launch; with the fix, Welcome in 5.7 s cold (`shots/welcome.png`) |
| Phone only: add a test-pattern camera by stream link | **PASS after bug 2**: "Camera is offline" while the pattern was down emptied the form; with the pattern up, added |
| Live view, Standard (896x512) and HD (1280x720) | PASS (`shots/live_standard.png`) |
| Manual recording, then playback in History | PASS: 0:18 clip, 12.4 MB, plays (`shots/clip_playback.png`) |
| Snapshot | PASS (`shots/snapshot.png`) |
| Pair hub: camera permission denied | Polish: "Camera unavailable", no way to ask again (`shots/pair_camera_denied.png`) |
| Pair hub by link (the dev pre-release's Linux hub) | Not finished |

## Bugs fixed (one commit each, with a test)

1. **Release builds crash at launch.** `native_geofence` brings
   `work-runtime` 2.10.2 and `room-runtime` 2.6.1, whose R8 rule keeps
   `RoomDatabase` subclasses but not their constructors; R8 full mode
   removed `WorkDatabase_Impl.<init>()`. `app/android/app/proguard-rules.pro`
   keeps it. Test: the release build starts on the phone (no unit test can
   see R8's output).
2. **A refused stream link empties the form.** The form is
   built again after the adding step; now it starts from what was sent
   (not the password). Widget test in `brand_presets_test.dart`.

## Found, not fixed

- Typing `host:port` in "Or type its address" keeps the host and drops the
  port (`AddCameraCubit.manual`), then says "Camera is offline". The hub's
  presets take `host:port`; whether its own brand detection does wasn't
  checked.
- Pair hub with the camera permission denied: "Camera unavailable / Paste
  the link instead" and "Point at the code your hub shows" together, and no
  way to ask for the camera again (a button to the app's settings).
- The app-lock prompt's line "Use biometrics or a PIN keeps your cameras
  private" reads wrongly.

## Not done

Pairing with the hub, alerts and push through the dev cloud, Home/Away
(a fresh hub starts in Home, so no alerts until Away), settings and themes, family invites and requests, Use as hub (backgrounded,
swiped away), away from home through the rendezvous, permissions
(notifications, location, battery), rotation, small screen, `app/integration_test/`
journeys on the phone, `make check`.
