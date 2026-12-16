# Use as hub on a real Android phone (2026-11-18)

The hub inside the app (`camstead-embed`, ADR 0018 "Use as hub") on a Moto
G Play 2023, with a Linux machine as a second client on the same network.

**Outcome:** all six checks pass with a **test-pattern camera**. The
Reolink part (Add camera with a real login, its live view and recordings
through the phone hub) was **not done**: the test E1 Pro was offline.

## The phone and the build

- **The phone runs 32-bit Android**: Android 12 (API 31), `armv7l`,
  `zygote32`, ABIs `armeabi-v7a,armeabi`. It doesn't run arm64. So what
  ran is the **`armeabi-v7a` hub library** (`android-arm`), on a real
  32-bit phone for the first time (until then, only the API 30 emulator's
  ARM translation had run it: `docs/qa/2026-10-18-armv7`).
- Hub library: `make native` (about 25 min; all three ABIs, `embed`
  profile). The APK carries it for every ABI (`apk_libs.txt`).
- App: **debug** build (JIT) with `CAMSTEAD_ENV=e2e`, `DEV_MENU=true`,
  `DEMO_LIVE_EVENTS=false`, no push, no cloud (away access: home network
  only). Journeys go through `flutter test --no-uninstall`; the normal build
  (`moto_qa.sh build`) is installed over the journey's for step 5.

## Commands

```bash
# From the repo root. SERIAL=<the phone's adb serial>.
nix develop -c make -C app native
nix develop -c docs/qa/2026-11-18-hub-platforms/android/moto_qa.sh build
cd hub && cargo build -p camstead-hub --example live_probe && cd ..   # it must take PROBE_IP
RUN=pattern nix develop -c docs/qa/2026-11-18-hub-platforms/android/moto_qa.sh run 3
# With a real camera (one admin factory try, then the login in cam.env):
nix develop -c app/tool/lock.sh camera docs/qa/2026-11-18-hub-platforms/android/moto_qa.sh run 3
```

`moto_qa.sh run` takes the phone's lock, runs `use_as_hub_moto_test.dart`
(copied into `app/integration_test/` for the run only, removed after), then
checks the hub from the Linux machine. `RUN=pattern` serves a test pattern
with the E1 Pro's shape (main 1280x720 20 fps keyframe 2 s, sub 896x512 10
fps keyframe 1 s) by mediamtx, reached by the phone through `adb reverse`.
The logs, clips, Annex B dumps and screenshots show LAN addresses and the
phone's screens, so they're kept out of git.

## Results (the second run)

| # | Check | Result |
|---|---|---|
| 1 | Hub library for Android, an APK the phone runs | PASS: `make native` exit 0; debug APK with `armeabi-v7a/libcamstead_embed.so`; installs and runs |
| 2 | Use as hub on, a camera, live view on the phone, service running | PASS with the test pattern: camera added, live view on the phone 101 frames decoded in 10 s (896x512, 0 dropped), first frame 4.0 s; Use as hub restarted at home in 3.1 s; service in the foreground. **Real camera: not done** |
| 3 | Second client on the LAN gets live video | PASS: it reached the phone's LAN address; the served certificate is the invite's pinned fingerprint; paired as admin; `/v1/cameras` without a token is 401. WebRTC live video: sub 202 frames in 20 s (10.1 fps), main 400 frames in 20 s (1280x720, ~20 fps), ffprobed |
| 4 | A recording on the phone hub | PASS: manual recordings, sub 29.9 s (299 packets, 896x512) and main 28.7 s (574 packets, 1280x720), downloaded from the phone hub; ffmpeg decodes both to the end with no errors |
| 5 | Survives backgrounded and swiped away | PASS: Home for 3 min: the hub answered 9 of 9 looks, then live video (153 frames, 10.2 fps). Normal build installed over it and opened: the same hub. Swiped away from Recents for 3 min: 9 of 9 looks, the **same app process** throughout, service in the foreground; then sub 209 frames and main 271 frames (20.1 fps) |
| 6 | Afterwards: Use as hub off, camera removed | PASS: Use as hub off (home=false, service stopped), 0 cameras; the LAN port is closed (no answer), no service, no app process |

The first run passed the same hub checks; its recording and swipe steps hit
bugs in the script, fixed for the second. The second run's lines, with the
addresses masked, are in [`results_pattern.txt`](results_pattern.txt).

## Found on the way

- **`live_probe` couldn't watch a hub on another device.** It bound its
  WebRTC socket to the hub's first LAN address, which exists only when the
  hub runs on the same machine. `PROBE_IP` fixes it, as `remote_probe` has.
- **In landscape on a small phone** (870x387 logical) Welcome's "Phone
  only" sat outside the view and the journey couldn't tap it. The script
  locks portrait for the run and puts the setting back. Whether Welcome
  scrolls in landscape on a small phone wasn't checked.
- **Under `flutter test` on this phone the journey never saw the app
  resume** after Home and `am start`. The screen stayed black, though the
  hub kept serving. The journey now ends on a `qa_done` file that the host
  writes.
- **Use as hub's restart takes 3–4 s on this phone** (0.6–0.9 s on the
  emulator); the first phone live frame takes about 4 s.
- The service is shown by `dumpsys` (`isForeground=true`), not a picture:
  the notification shade's screenshots were stale.
- `GET /v1/cameras/{id}/recordings` needs `?date=`; the script's listing
  call left it out (the clips themselves were fetched by id).

## Not checked here

- **A real camera** (the Reolink driver through the phone hub, its HD
  stream at 2880x1616 on this phone, its recordings).
- Reboot of the phone, days of running, heat and battery.
- Away access through a helper, and a second phone app as the client
  (`live_probe` played that part).
