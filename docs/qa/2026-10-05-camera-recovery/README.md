# Camera recovery and Android push (2026-10-05)

Build: Camstead 0.1.0+1 debug, Flutter 3.47.5. Devices: a Samsung phone
on Android 16, and the Android 16 emulator. Images were captured with
`tool/capture_shots.sh`/ADB at integration-test markers. They show a real
camera's picture, so they, the pairing links and the copied recordings are
kept out of git.

## Results

| Check | Result |
|---|---|
| Camera reconnect | Ports 9000/443/554 reachable; the running hub reported it online by itself |
| `cd hub && make probe` | `connected in 1.715246171s`; `snapshot: 151261 bytes in 641.859521ms`; exit 0 |
| Chrome, audio + video offers | Sub first frame 180–188 ms at 896×512; main 188–198 ms warm / 2825 ms cold at 2880×1616 |
| Fresh event clip | 15.196 s, 291,938 bytes, 150 decoded H.264 frames, 896×512; starts at timestamp 0 with a keyframe |
| Actual clip timestamps | 150 packets; zero non-increasing DTS; per-frame duration 65.8–154.256 ms |
| Physical phone on Wi-Fi | Pairing 752 ms, Standard first frame 866 ms, HD swap 2587 ms, fresh clip playback 723 ms; save toggled twice and restored |
| Owner UI on physical phone, USB API | Trim 15,196 → 8,562 ms as a new kept copy; copy plays; UI delete returns to History; copy returns 404; original size/duration retained |
| Remote transport, emulator | LAN route disabled: five API calls, actual sub/main video in 4390/4862 ms, clip checksum matches HTTPS, playback and reconnect pass |
| Real Firebase → physical phone | Synthetic encrypted event decrypted and displayed in foreground and background; second delivery used the background isolate, not the foreground handler |
| App check | `253: All tests passed!` (analysis and goldens included) |
| Hub check | 78 passed, 0 failed; format and clippy clean |

The owner edit check used an isolated hub with a copy of the fresh
recording; only its API was forwarded to the phone over USB (`adb reverse`).
The video and clip journey used Wi-Fi. Neither test sounded the siren. The
live journey panned briefly right and left using the existing PTZ test.

The fresh clip was triggered with the loopback-only
`POST /dev/cameras/<id>/simulate/person` endpoint (six seconds, followed by
postroll). The camera itself supplied the frames. No extra camera RTSP client
was opened. `ffprobe` checked the first packet and all timestamps; decoding
used:

```bash
ffmpeg -v error -i private/fresh.mp4 \
  -c:v wrapped_avframe -enc_time_base demux -fps_mode passthrough -f null -
```

This completed without decoder/timestamp errors. A plain `-f null -` command
initially printed duplicate-DTS warnings because its output time base rounded
variable-duration frames; source packet DTS was strictly increasing. The
existing stale-preroll and empty-clip regression tests still pass. This run
verified new post-recovery video; it did not cause another hardware outage.

## Commands

From `app/`, with fresh pairing links in ignored `env/<env>.json` files:

```bash
make screenshots DEVICE=<device> ENV=camera-qa \
  SHOT_TARGET=integration_test/real_hub_test.dart \
  SHOT_OUT=../docs/qa/2026-10-05-camera-recovery/private/phone-lan
make screenshots DEVICE=<device> ENV=owner-ui-qa \
  SHOT_TARGET=integration_test/owner_clip_test.dart \
  SHOT_OUT=../docs/qa/2026-10-05-camera-recovery/private/phone-owner
make e2e-remote DEVICE=<emulator> ENV=remote-camera-qa
make e2e-push DEVICE=<device> ENV=push-qa
```

`camera-qa` uses a `PAIR_URI` of a hub reachable over Wi-Fi. `owner-ui-qa`
uses the first pairing of a new isolated hub and requires a copied finished
clip longer than five seconds. Do not reset an everyday hub's ownership for
QA: once a hub has an owner, its link is an invite (Share on the owner's
phone, or `POST /v1/pairing-codes` with the owner's token), because
`make pair` pairs only a hub's first device.
`remote-camera-qa` additionally sets `HUB_HOST`, `RENDEZVOUS_URL`,
`REQUIRE_VIDEO=true`, and `REQUIRE_CLIP=true`. `REQUIRE_OWNER=true` can enforce
the owner branch against an isolated hub.

The push test uses `ENABLE_PUSH=true`, a dedicated hub on 8445 (forwarded to
phone TCP 18445), and a separate loopback relay on 8788 configured with
`FCM_SERVICE_ACCOUNT_FILE`. Only devices named `Push QA` are accepted by
`push_probe`. After the phone prints `PUSH_QA_READY` and its registration is
stored, send one synthetic event from `hub/`:

```bash
cargo run -p camstead-hub --example push_probe -- \
  ../docs/qa/2026-10-05-camera-recovery/private/push-hub \
  http://127.0.0.1:8788
```

At `PUSH_QA_BACKGROUND`, send the app to the background, wait for the
transition, and invoke the probe again. Return to the app after delivery.
The test removes its notifications, registration and pairing.

```text
Synthetic encrypted event accepted by relay for 1 device(s)
CAMSTEAD_RESULT real FCM: decrypted synthetic event displayed
CAMSTEAD_RESULT real FCM: background isolate decrypted and displayed
00:11 +1: All tests passed!
```

Your own Firebase configs go in `app/android/app/google-services.json` and
`app/ios/Runner/GoogleService-Info.plist`, and the service account file
wherever `FCM_SERVICE_ACCOUNT_FILE` says; all are ignored by git. Android
push builds explicitly opt in with `ENABLE_PUSH=true`; a normal checkout
builds without any project config. iOS receipt and decryption weren't part of
this run.

## Limits and corrected test failures

- The phone had no cellular connection, so nothing here is a WAN test: with
  Wi-Fi off the app only timed out
  (`TimeoutException after 0:00:25.000000: Future not completed`). That says
  nothing about NAT traversal. TURN wasn't tested.
- The first physical owner test tapped `clip.openTrimmed` at
  `Offset(259.0, -3.8)` during its entrance animation, then timed out waiting
  for playback. Waiting for `.hitTestable()` fixed the test; the rerun passed.
- A Gradle script initially failed with `Unresolved reference 'util'` because
  its `java` extension shadowed `java.util.Base64`. Importing `Base64` fixed
  it; the final push-enabled Android build and real FCM test passed.
