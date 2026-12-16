# Live view's WebRTC race (2026-10-18)

On the 32-bit ARM run ([2026-10-18-armv7](../2026-10-18-armv7/README.md))
one live view in 8 crashed inside flutter_webrtc. In a loop it crashed
**19 times in 45** live views there. It wasn't about slow phones: a
64-bit API 36 emulator running native x86_64 code crashed **17 times in
45** too, so the Android app as shipped (0.1.0 (12)) can hit it on any
phone. With our fix: **0 in 60** and **0 in 45**.

## The cause

Two threads disposed the same transceiver:

- **The signaling thread.** While `setRemoteDescription` applies the hub's
  answer, the plugin's `onAddTrack` runs once per received track (video,
  then audio). Each one calls `PeerConnection.getTransceivers()`, and that
  call disposes the list it returned last time.
- **The platform thread.** The first track's event reached Dart before the
  second `onAddTrack` was done. `WebRtcConnection._onTrack` bound it at
  once: `setSrcObject(trackId:)` for video, `track.enabled =` for audio.
  The plugin looks a track up by id through `getTransceivers()` too
  (`getTrackForId` → `getTransceiversTrack`).

When the two overlapped, one transceiver was disposed twice. The
signaling thread threw inside a JNI callback, and libwebrtc aborted:

```
FlutterWebRTCPlugin: onAddTrack
java.lang.IllegalStateException: RtpTransceiver has been disposed.
  at org.webrtc.RtpTransceiver.dispose(RtpTransceiver.java:247)
  at org.webrtc.PeerConnection.getTransceivers(PeerConnection.java:1089)
  at com.cloudwebrtc.webrtc.PeerConnectionObserver.onAddTrack(PeerConnectionObserver.java:556)
# Fatal error in: ../../../sdk/android/src/jni/jvm.cc, line 81
Fatal signal 6 (SIGABRT) ... (signaling_threa)
```

The same race also showed up as `RtpReceiver`, `RtpSender` or
`MediaStreamTrack has been disposed`, from the transceivers read in
`onAddTrack`. Twice in the first run the platform thread lost instead:
the plugin answered `videoRendererSetSrcObject` with the same exception,
and the app didn't crash. That live view fails with "video_renderer"
rather than playing. The run's one `no_video` cycle (28) is probably one
of those two.

flutter_webrtc 1.6.2+hotfix.4 (the latest on pub.dev, 2026-10-07)
doesn't change its Android peer connection code, so the upgrade alone
crashed as often (21 of 45).

## The fix (app)

- **`PeerCalls`** (`lib/core/remote/peer_calls.dart`) runs a connection's
  calls into the plugin one at a time, in order. `close()` skips the calls
  that haven't started and waits for the one in flight (5 s at most). Then
  it tears down once. Later calls throw `PeerClosed` and never reach the
  plugin.
- **Every call in `WebRtcConnection` goes through it:** the start steps,
  ICE polling, `setRemoteDescription`, track binding, mute, stats, relay
  checks and talk. `onTrack` only queues the binding, and the queue starts
  it after `setRemoteDescription` returns, when every `onAddTrack` is
  done.
- **`PeerCalls.app`** is shared by all connections, for
  `setRemoteDescription` and getUserMedia. getUserMedia names its track
  after an id no connection uses, and to find one it reads every
  connection's transceivers. An HD switch has two connections.
- **The teardown also disposes the peer connection.** Before, it was only
  closed, so each live view left one behind in the plugin. If the hub
  answers after the user left, that session is ended too.
- **Tests:** `test/core/remote/peer_calls_test.dart` and
  `test/features/live/webrtc_connection_test.dart`. They use a fake peer
  connection, which counts any track lookup made while its answer adds
  tracks.

## How it was run

- **Devices:** an Android 11 (API 30) x86_64 Google APIs emulator running
  the app as 32-bit ARM through its translation (`emulator-5594`, from
  `../2026-10-18-armv7/armv7_qa.sh sdk` and `emulator`). Also an Android
  16 (API 36) x86_64 Google APIs emulator running the x86_64 app
  (`emulator-5596`, `race_qa.sh emulator64`).
- **Builds:** profile APKs for one ABI each
  (`flutter build apk --profile --target-platform android-arm|android-x64`,
  `env/local.json`), each a fresh install (32-bit ARM with
  `--abi armeabi-v7a`). Before: 61c6615 with flutter_webrtc
  1.6.2+hotfix.3. hotfix.4 only: the same Dart code with 1.6.2+hotfix.4.
  After: this branch (726b10c, cf3fb21).
- **Camera:** a test pattern only (ffmpeg's `testsrc2` through mediamtx).
  HD is `rtsp://10.0.2.2:18555/garden` (1280×720, 20 fps, a keyframe
  every 2 s) and Standard is `garden_sub` (640×360, 10 fps, every 1 s).
  It runs in Phone only, added as an Other camera with both links. It is
  not the test camera, so no camera lock was taken.
- **Loop:** `race_qa.sh loop <out> <cycles>` drives the app through
  uiautomator, cycling three kinds of visit:
  1. Plain: open, wait for "Live · Standard", leave.
  2. HD: open, switch to HD and wait for "Live · HD", switch back to
     Standard, leave.
  3. Leave mid-connect: Back 0 to 2.9 s after the tap (plus adb's own delay).

  A crash is a new app pid during the cycle or 1 s after leaving; its
  logcat is kept. The app is started again and the loop goes on. Each
  cycle's result is in `runs/*.csv` (`kind`: 0 plain, 1 HD, 2 leave
  mid-connect; `live_ms` and `hd_ms` count from the tap). The first run
  used an earlier version of the script whose `note` was off by a cycle,
  so that column is left out there; its exceptions were counted per
  process from the logcats.

```
nix develop -c docs/qa/2026-10-18-webrtc-race/race_qa.sh camera start
DEV=emulator-5594 nix develop -c docs/qa/2026-10-18-webrtc-race/race_qa.sh install <apk> armeabi-v7a
DEV=emulator-5594 nix develop -c docs/qa/2026-10-18-webrtc-race/race_qa.sh setup
DEV=emulator-5594 nix develop -c docs/qa/2026-10-18-webrtc-race/race_qa.sh loop app/build/qa/<run> 45
```

## Results

App crashes per run:

| Device | Build | Cycles | Crashes | Plain | HD | Leave mid-connect |
|---|---|---|---|---|---|---|
| API 30, 32-bit ARM (translated) | before (hotfix.3) | 45 | **19** | 7 / 15 | 9 / 15 | 3 / 15 |
| API 30, 32-bit ARM (translated) | hotfix.4 only | 45 | **21** | 8 / 15 | 11 / 15 | 2 / 15 |
| API 30, 32-bit ARM (translated) | after | 60 | **0** | 0 / 20 | 0 / 20 | 0 / 20 |
| API 36, x86_64 | before (hotfix.3) | 45 | **17** | 3 / 15 | 9 / 15 | 5 / 15 |
| API 36, x86_64 | after | 45 | **0** | 0 / 15 | 0 / 15 | 0 / 15 |

- **What was disposed twice:** 32-bit before: `RtpTransceiver` 11,
  `RtpReceiver` 7, `RtpSender` 1. hotfix.4 only: `RtpTransceiver` 14,
  `RtpReceiver` 6, `MediaStreamTrack` 1. API 36 before: `RtpTransceiver`
  12, `MediaStreamTrack` 3, `RtpReceiver` 2. Every one aborted on the
  signaling thread in `onAddTrack`, at `jvm.cc:81`.
- **After, every visit got video:** no `no_video`, `no_hd` or stuck
  screen. On the 32-bit run the phone hub's log has 100 `session opened`,
  100 `viewer gone`, and no panic or error, so every session was closed.
  On API 36 it has 75 of each.
- **No slower:** tap to "Live · Standard", median over the cycles that
  got there (including uiautomator's polling):

  | Run | Live | HD |
  |---|---|---|
  | 32-bit before | 2.5 s | 3.4 s |
  | 32-bit after | 2.1 s | 2.0 s |
  | API 36 before | 2.6 s | 4.2 s |
  | API 36 after | 2.5 s | 2.5 s |

  The hotfix.4-only run was slower because `make check` was running at
  the same time.

## Not done

- Not run on a real phone, 32- or 64-bit.
- iOS wasn't looped. There the plugin reads `peerConnection.transceivers`,
  reference-counted objects that nothing disposes, so this race shouldn't
  happen; the queue applies there too.
- Nothing was filed upstream. The race is in the plugin's
  `PeerConnectionObserver.onAddTrack` and `getTransceiversTrack`, and
  any app that looks a track up during `setRemoteDescription` can hit it.
