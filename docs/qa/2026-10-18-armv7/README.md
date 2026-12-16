# Phone only on 32-bit ARM (2026-10-18)

Android 0.1.0 (12) shipped Flutter for `armeabi-v7a` but no hub library
for it, so Phone only and Use as hub failed at the first native call on a
32-bit phone. Now:

- `tool/build_native.sh android` builds `libcamstead_embed.so` for
  arm64-v8a, **armeabi-v7a** and x86_64;
- the build hook maps 32-bit ARM to `native/android-arm/`, and a build
  without that file stops and names the script;
- the app asks once whether the library loads (`HubLibrary`). Where it
  doesn't, Phone only is off with "This phone can't run the hub", and
  nothing calls into the library.

**Device:** an Android 11 (API 30) x86_64 Google APIs emulator on this
machine (`emulator-5594`). Its ARM translation (`libndk_translation`) runs
armeabi-v7a apps: `ro.product.cpu.abilist` is
`x86_64,x86,arm64-v8a,armeabi-v7a,armeabi`. The newer images (API 34–36)
have no 32-bit ABIs, and ARM system images don't run on x86_64 hosts.

**Build:** this branch, a profile APK with only the 32-bit ARM code
(`flutter build apk --profile --target-platform android-arm`,
`env/local.json`), installed with `adb install --abi armeabi-v7a`
(`primaryCpuAbi=armeabi-v7a`). Lagoon theme. The camera is a test pattern
(ffmpeg's `testsrc2` through mediamtx at `rtsp://10.0.2.2:18555/garden`),
so no real home.

**Captured:** `armv7_qa.sh` (steps in its header), driving the app through
uiautomator; screenshots with `adb exec-out screencap`.

| # | Screen | File |
|---|---|---|
| 1 | Welcome: Phone only offered (the library loads) | `01_welcome.png` |
| 2 | Add a camera, right after Phone only; New camera offered too | `02_add_camera.png` |
| 3 | Other camera: the RTSP link | `03_rtsp.png` |
| 4 | Added | `04_added.png` |
| 5 | Cameras | `05_cameras.png` |
| 6 | Live video through the 32-bit hub | `06_live.png` |
| 7 | The same APK without `libcamstead_embed.so`: Phone only off, one line | `07_welcome_no_library.png` |

The golden `app/test/goldens/goldens/linux/welcome_phone_unsupported.png`
has screen 7 in Lagoon, Lagoon Night and Sunrise at 1× and 2× text.

## Results

| | 32-bit ARM, translated |
|---|---|
| Phone only to Add a camera (hub started and paired) | 4040 ms (3973 ms in an earlier run) |
| Camera added | 2518 ms |
| Live view, tap to "Live · Standard" | 4259 ms |

The hub's log (`files/phone-hub.log`, read with `adb root`):
`phone hub started`, `camera added camera=Garden`, `streaming
source=Garden/sub`, `session opened`, `viewer streaming`. No panic, no
error. The process maps `libndk_translation.so` (25 mappings).

**Without the library** (screen 7: the same APK with
`lib/*/libcamstead_embed.so` deleted, re-signed with the debug key):

```
[phone-hub] this phone can't load the hub library (Invalid argument(s):
Couldn't resolve native function 'camstead_hub_free' in
'package:camstead_hub_native/camstead_hub_native.dart' : Failed to load
dynamic library 'libcamstead_embed.so': … dlopen failed: library
"libcamstead_embed.so" not found.
```

Tapping Phone only there does nothing, and the app keeps running (same pid).

## The library

- Each `.so` is ELF for its ABI and "for Android 26" (`llvm-readelf`):
  ELF32 ARM (EABI5) for armeabi-v7a, ELF64 AArch64, ELF64 x86-64.
- Each exports the same 12 `camstead_*` symbols (`llvm-nm -D
  --defined-only`, the three lists identical) and the two
  `Java_com_mycamstead_app_hub_HubNative_*` entry points.
- Its imports are all in API 26's libc, libm and libdl except weak ones
  (`getrandom`, `copy_file_range`, aws-lc's `OPENSSL_memory_*`,
  `sdallocx`), as on arm64. API 21 would lack `getifaddrs` and
  `__register_atfork`, so minSdk 26 is right for 32-bit too.
- The release bundle (`flutter build appbundle --release`, prod config,
  the upload key; not uploaded) has `base/lib/armeabi-v7a/libcamstead_embed.so`
  (17 MB), next to arm64-v8a (24 MB) and x86_64 (28 MB).

## Seen, not fixed

- **The first live view crashed once** (1 of 8 opens; the later 7 didn't).
  The crash wasn't in the hub: flutter_webrtc's `onAddTrack` (signaling
  thread) and a track lookup from Dart (platform thread) both called
  `PeerConnection.getTransceivers()`, which disposes the previous list.
  One transceiver was disposed twice ("RtpTransceiver has been disposed"),
  and libwebrtc aborted (`jvm.cc:81`). It's a race in flutter_webrtc
  1.6.2+hotfix.3. Translated ARM is slower, which makes the race more
  likely. A slow real phone could hit it too, on any ABI. Fixed on our
  side the same day: [2026-10-18-webrtc-race](../2026-10-18-webrtc-race/README.md).
- **`flutter test`-style journeys can't run translated.** In a profile
  build started outside `flutter test`, `tester.enterText` typed nothing.
  So this run drives the real app through uiautomator.
- Not run on a real 32-bit phone.
