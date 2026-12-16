# H.265 cameras (2026-10-18, ADR 0049)

Test patterns only (ffmpeg's `testsrc2`), never the test camera, no
siren. Hub at 1055566 + this branch; app 0.1.0 debug builds of this branch
(`flutter test`), the hub inside the app built from this tree
(`make native`, `tool/build_native.sh ios` on the Mac).

## The test camera

- **Here:** `h265_qa.sh camera start`: mediamtx on :18575 with four ffmpeg
  pushers: `h265` (1280×720, 20 fps, H.265 Main, an IDR every 2 s, no
  B-frames, AAC-LC beeps at 16 kHz mono), `h264_sub` (640×360, 10 fps,
  H.264, a keyframe a second), `h265_sub` (the same in H.265) and
  `fixture` (320×180, 10 fps, H.265). "Garden" is `h265` + `h264_sub`
  (the usual H.265 camera); "Drive" is `h265` + `h265_sub` (H.265 only).
- **The Mac:** no ffmpeg there, so `h265_qa.sh patterns <dir>` makes 10 s
  loops of the same patterns here (an access unit delimiter before each
  picture, whole GOPs) and camstead-media's `pattern_rtsp` example serves
  them over RTSP on the Mac's :18575 (TCP interleaved, RTP-Info, sprop
  parameter sets). ffmpeg decodes 12 s of it across the loop with no
  error.

## Phones: does WebRTC decode H.265?

Yes, on both, read from the running app (`getRtpReceiverCapabilities`
and the receiver's stats: `codec`, `decoderImplementation`).

| Device | Decodes | HD (H.265 1280×720) | Standard |
|---|---|---|---|
| Android 16 emulator, API 36 x86_64 Google APIs (`emulator-5598`, own AVD) | h264, h265 | `c2.goldfish.hevc.decoder`, 20 fps, 98 of 105 frames in 5 s, 0 freezes, 0 lost | H.264 `c2.goldfish.h264.decoder`, 10 fps |
| iOS Simulator "Camstead QA" (iOS 27.0, the Mac) | h264, h265 | `VideoToolbox`, 20 fps, 104 of 105 frames in 5 s, 0 dropped, 0 freezes | H.264 `VideoToolbox`, 10 fps |

How the SDKs carry it (WebRTC-SDK 150.7871.01 via flutter_webrtc
1.6.2+hotfix.4): the Android AAR has `VideoCodecMimeType.H265`, offers it
when MediaCodec has an HEVC decoder (the emulator has
`c2.goldfish.hevc.decoder` and `c2.android.hevc.decoder`), and its native
library has `VideoRtpDepacketizerH265`; the iOS framework has
`RTCVideoDecoderH265` (VideoToolbox) and the same depacketizer. A real
phone wasn't tried (no device on this machine; a real iPhone wasn't
used).

## Journeys (`integration_test/h265_test.dart`, Phone only)

Each: a fresh install, Phone only, Garden or Drive added as an Other
camera, live view in Standard, HD where the chip shows, then `OPENS` more
opens (back, open, HD, 3 s), then an HD recording of ~8 s opened in the
app's player. `H264_ONLY=true` makes the phone's capabilities (and so its
offer) leave H.265 out: a phone without an H.265 decoder.

| Run | Device | Result |
|---|---|---|
| Garden, 30 opens | Android | 30 of 30 played in HD H.265, no crash, no miss; Standard's first frame 342 to 648 ms (median 566); 61 to 76 frames decoded in the 3 s after HD showed, 19.5 fps mean; recording 10.15 s H.265 HD, played by ExoPlayer: 1280×720, 10.11 s, at 3.18 s after 3 s |
| Garden, 30 opens | iOS Sim | 30 of 30 played in HD H.265 (VideoToolbox), no crash, no miss; Standard's first frame 335 to 1223 ms (median 343); 19.5 fps mean; recording 11.55 s H.265 HD, played by AVPlayer: 1280×720, 11.55 s, at 3.17 s after 3 s (`hvc1` plays on iOS) |
| Garden, H264_ONLY, 5 opens | Android, iOS Sim | decodes h264 only: no HD chip, Standard H.264 every time (5 of 5 each); the Standard recording plays |
| Drive (H.265 only), H264_ONLY | Android, iOS Sim | `codec_unsupported`: "Can't play H.265 video" / "Set the camera to H.264", with Retry |
| Drive (H.265 only), 3 opens | Android | Standard in H.265 (640×360, `c2.goldfish.hevc.decoder`), HD in H.265, 3 of 3; HD recording plays |

Commands (from the repo root, `nix develop`; the emulator run holds the
emulator lock):

```
docs/qa/2026-10-18-h265/h265_qa.sh camera start
docs/qa/2026-10-18-h265/h265_qa.sh emulator
docs/qa/2026-10-18-h265/h265_qa.sh journey docs/qa/2026-10-18-h265/android --dart-define=OPENS=30
docs/qa/2026-10-18-h265/h265_qa.sh journey <out> --dart-define=H264_ONLY=true --dart-define=OPENS=5
docs/qa/2026-10-18-h265/h265_qa.sh journey <out> --dart-define=H264_ONLY=true --dart-define=RTSP_SUB=rtsp://10.0.2.2:18575/h265_sub --dart-define=CAMERA_NAME=Drive
```

On the Mac (a separate folder, `~/dev/camstead-h265`, synced with
`rsync --files-from` like the app's Mac copy, its CocoaPods files taken
from `~/dev/camstead`; the owner's copy untouched): `pattern_rtsp 18575
h265=…/h265.hevc:20 h264_sub=…/sub.h264:10 h265_sub=…/sub.hevc:10`, then
`tool/capture_shots.sh <udid> <out> integration_test/h265_test.dart
--dart-define=RTSP_MAIN=rtsp://127.0.0.1:18575/h265
--dart-define=RTSP_SUB=rtsp://127.0.0.1:18575/h264_sub`. Each run's
`CAMSTEAD_RESULT` lines are in its folder's `results.txt`.

## The hub without a phone (`h265_qa.sh hub <out>`, `hub/qa.txt`)

A fresh hub with Garden and Drive, the phone's part played by
`camstead-hub`'s `live_probe` example (str0m receiving, its own
depacketizer) and every file checked with ffprobe and an ffmpeg decode:

- `streams[].codec`: Garden main h265, sub h264; Drive both h265.
- HD offering H.264 and H.265: served main in H.265, 20.5 fps, decoded
  without an error. HD offering H.264 only: served sub in H.264
  (`serving another` in the hub's log), 10 fps. Drive offering H.264
  only: `409 codec_unsupported`; with H.265: sub in H.265.
- Event clip (Drive's H.265 sub), manual recording (Garden HD, H.265 with
  AAC), 24/7 minutes on HD, an export of them (joined, not re-encoded) and
  a time lapse of Drive's sub: every file `hevc Main hvc1`, its frames
  counted, 0 decode errors, sound where the stream had it.

## Rust tests

- `camstead-media/tests/h265.rs`: the RTP fixture (`tests/fixtures/
  h265_testsrc.rtp`, recorded with `h265_qa.sh fixture` from the
  `fixture` path: fragmentation units and in-band parameter sets)
  depacketized into 3 s of pictures at 10 fps, a keyframe every 10 with
  VPS/SPS/PPS first, 320×180 and 10 fps from the SPS; written as `hvc1`
  and read back; ffprobe (`codec_tag_string=hvc1`, `profile=Main`, every
  frame) and an ffmpeg decode with `-xerror`; trimmed and joined, never
  with an H.264 file; a time lapse resumed in its codec.
- `camstead-media/src/h265.rs`: aggregation packets, fragments, waiting
  for an IRAP, parameter sets put in front, libx265's SPS and the `hvcC`.
- `camstead-hub/tests/api.rs`
  `a_phone_without_h265_gets_the_h264_stream_or_a_reason`: the fallback,
  the error, the answer's codec, and a stream's real codec over what the
  camera said.
- ONVIF picking H.265 profiles, Reolink's `h265Preview` main, the RTSP
  probe, the fixtures (`camera_h265.json`, `live_answer_codec.json`,
  `error_codec_unsupported.json`) round-tripped in Rust and Dart.

## Not verified

- A real H.265 camera (none here), and Reolink's `h265Preview_NN_main`
  path on hardware.
- A real phone's hardware decoder (the emulator's goldfish decoder and
  the Simulator's VideoToolbox stand in). Low-end phones may decode H.265
  in software.
- Cameras that send B-frames (the muxers write no composition offsets;
  cameras' live streams have none).
- The live grid with an H.265 camera on a device (unit tests only).

## Screenshots

Test patterns only. Android: the emulator above, Lagoon (default light),
1× text, `adb exec-out screencap` from `tool/capture_shots.sh`. iOS: the
Simulator, Lagoon, `xcrun simctl io screenshot`.

| # | Screen | File |
|---|---|---|
| 1 | Add camera: an Other camera with an H.265 main and an H.264 sub | `01_add_camera.png` |
| 2 | Android: Standard (H.264) | `02_android_standard_h264.png` |
| 3 | Android: HD in H.265 | `03_android_hd_h265.png` |
| 4 | Android: recording HD | `04_android_recording_hd.png` |
| 5 | Android: the H.265 recording playing | `05_android_clip_h265.png` |
| 6 | Android, no H.265 decoder: Standard only, no HD chip | `06_android_no_h265_standard.png` |
| 7 | Android, no H.265 decoder, an H.265-only camera | `07_android_codec_unsupported.png` |
| 8 | Android: an H.265-only camera, Standard in H.265 | `08_android_h265_only_standard.png` |
| 9 | iOS: HD in H.265 | `09_ios_hd_h265.png` |
| 10 | iOS: the H.265 recording playing | `10_ios_clip_h265.png` |
| 11 | iOS, no H.265 decoder: Standard only | `11_ios_no_h265_standard.png` |
| 12 | iOS, no H.265 decoder, an H.265-only camera | `12_ios_codec_unsupported.png` |

The live view's codec state also has goldens (Lagoon, Lagoon Night,
Sunrise at 1× and 2×): `app/test/goldens/goldens/linux/camera_view_codec_unsupported.png`.
