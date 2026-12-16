# G.711 camera sound (2026-10-18, ADR 0050)

Most cameras that aren't Reolinks send G.711 (PCMA/PCMU). Test patterns
only (ffmpeg's `testsrc2` and `aevalsrc`), never the test camera, no
siren. The signal everywhere: a quiet 440 Hz bed (0.05), and every 2 s a
white frame and a 100 ms 1 kHz beep (0.5) at the same moment. Hub at this
branch (after merging main's H.265, ONVIF v2); the app's debug build of
this branch, the hub inside it built from this tree (x86_64).

## What the phones play: the choice of format

| Format in the hub's fMP4 | Android (media3 1.9.2, the app's) | Apple (AVFoundation) | Cost on the hub |
|---|---|---|---|
| AAC-LC, transcoded | plays | plays | oxideav-aac 0.1.7: 14 % of a desktop core for 8 kHz mono, 29 % for 16 kHz (release build; `cos` per MDCT term). rusty_aac 1.1.1 encodes whole streams only; fdk-aac's licence, faac/ffmpeg LGPL |
| Opus in MP4 (`Opus`/`dOps`) | parser knows `audio/opus` | macOS 26.6 decodes | an encode per recording; iOS 15–16 (the app's minimum is 15) unproven |
| **G.711 as-is (`alaw`/`ulaw`)** | **parser maps them to `audio/g711-alaw`/`-mlaw` (in `BoxParser`); Android's `c2.android.g711.*.decoder` decodes** | **macOS 26.6 and the iOS 27 Simulator decode the hub's files; Photos takes them** | **none** |

Found on the way: AVFoundation decoded ffmpeg's fragmented `-f mov` files
(`ftyp qt`) for 4 ms only, the same bytes branded `isom` (as the hub's
`iso6`) in full.

## Rust tests

- `camstead-media` (65 tests): the ITU tables for every code against
  libavcodec's (`tests/fixtures/g711/*_codes.s16le`) and G.711's end values;
  `AudioConfig::from_sdp` (static payload types, 16 kHz, stereo, refused
  codecs); 1024-sample frames on the camera's clock (holes, time going back,
  stereo); RTP recorded from mediamtx (`pcma_8k`, `pcmu_8k` in 40 ms packets,
  `pcmu_16k`) through `AudioIngest`: Opus decoded back has every beep and
  the bed at their levels at the same moments as the clip frames (within a
  20 ms window); a synthetic tone at 8 and 16 kHz, both laws, stereo; Opus
  holes and jumps; `alaw`/`ulaw` entries with `chan` written and read back,
  silence in a lost frame, trims and joins in step, a part without sound or
  with AAC turning into G.711 silence, other sound left out of a clip.
- `camstead-rtsp` (8 tests): the backchannel by static payload type and in
  the m-line's order; the talk encoders by G.711's intervals for every
  16-bit value (libavcodec's encoder picks the nearest level instead: 179
  of 8192 sweep samples differ); a fake ONVIF camera with a Digest login:
  DESCRIBE with `Require`, SETUP on the camera's interleaved channel, PLAY,
  two 20 ms PCMA packets (payload type 8, sequence and timestamp steps),
  TEARDOWN.
- Fixtures: `make_fixtures.sh` (ffmpeg and mediamtx from nixpkgs, the
  hub's own `rtp_audio_dump` example).

## A fresh hub (`g711_qa.sh`)

```sh
nix develop .#rust -c docs/qa/2026-10-18-g711/g711_qa.sh docs/qa/2026-10-18-g711/hub 150
```

Two `rtsp` cameras on mediamtx: **Porch** (main 1280×720 and sub 640×360,
both A-law 8 kHz) and **Yard** (sub µ-law 8 kHz, main µ-law 16 kHz, MStar's).
All numbers in `hub/qa.txt`; 0 failures.

- `capabilities.audio` true on both, the hub's recording audio available.
- **Live, headless Chrome** (the console's soak, `audio=1`, 30 s): Porch's
  sub 1497 Opus packets, 1 424 640 samples played, 0 concealed, 81 ticks of
  20 ms heard as the beep and 1391 as the bed; Yard's main (16 kHz µ-law)
  1495 packets, 0 concealed, 85 beep and 1394 bed ticks (`hub/soak_*.txt`).
- **Files**, every one `pcm_alaw`/`pcm_mulaw` at the camera's rate, 0
  decode errors, each beep 0–1 ms from its flash, as ffmpeg's own RTSP
  client hears that stream (each publisher's reference: 0–1 ms on the subs,
  19 and 24 ms on the mains):

| File | Video (start – end, packets) | Sound (codec, start – end, packets) | Beeps matched, mean, max ms |
|---|---|---|---|
| Porch minute 1–3 | 0 – 60 / 60 / 30.1 s | A-law 8 kHz, 468 / 469 / 234 | 30/30/15, 1, 1 |
| Porch manual, main, 20 s | 0 – 19.4 s, 388 | A-law, 0.029 – 19.357, 151 | 9 of 10 (the first flash opens the file), 1, 1 |
| Porch event clip | 0 – 8.6 s, 86 | A-law, 0.052 – 8.501, 66 | 4 of 5, 1, 1 |
| Porch export, minutes 2–3 | 0 – 90.1 s, 901 | A-law, 0.013 – 89.996, 703 | 45, 1, 1 |
| Yard minute 1–3 | 0 – 60 / 60 / 30.2 s | µ-law 8 kHz, 468 / 468 / 235 | 30/30/15, 1, 1 |
| Yard manual, main, 20 s | 0 – 19.45 s, 389 | µ-law **16 kHz**, 0.041 – 19.433, 303 | 9 of 10, 1, 1 |
| Yard event clip | 0 – 8.6 s, 86 | µ-law, 0.025 – 8.473, 66 | 4 of 5, 1, 1 |
| Yard export, minutes 2–3 | 0 – 90.2 s, 902 | µ-law, 0.113 – 90.097, 703 | 45, 1, 1 |

  Exports were fetched in two `Range` parts and whole: the same bytes. No
  dropouts in the bed. (An earlier run found the last 128 ms of a
  recording that stops silent: the frame being cut, ADR 0050.)

## Apple: AVFoundation (`device_qa.sh mac`, `avcheck.swift`)

The same eight files on the build Mac (macOS 26.6) and in its iOS 27.0
Simulator (a command-line build spawned with `simctl`): all playable,
`alaw`/`ulaw` at 8 or 16 kHz, decoded in full with every beep (30 a
minute, 45 an export, 2.00 s apart) and the bed at 0.050; on iOS
`isCompatibleWithSavedPhotosAlbum` true (Download). Output in
`avfoundation.txt`. Not an iPhone, and no iOS older than 27.

## Android: the emulator (`device_qa.sh`)

An API 36 x86_64 Google APIs AVD of its own on `emulator-5600`, the app in
Phone only with an Other camera on the test pattern (sub A-law 8 kHz, main
µ-law 16 kHz), `integration_test/g711_test.dart`:

```sh
nix develop -c docs/qa/2026-10-18-g711/device_qa.sh camera start
nix develop -c docs/qa/2026-10-18-g711/device_qa.sh native
nix develop -c docs/qa/2026-10-18-g711/device_qa.sh emulator
nix develop -c docs/qa/2026-10-18-g711/device_qa.sh journey docs/qa/2026-10-18-g711/android
```

What the emulator plays is recorded, never out of this machine's
speakers: the emulator plays into a null sink of a PulseAudio server of
our own and the journey records it in real time (runs 4–7; runs 1–3 used
the emulator's gRPC `streamAudio`). `heard.py` finds the beeps and the bed
in each 8 s span by the phone's own clock. Every run is in
`heard_runs.txt`. How often each span was heard in full in five runs of
this branch (1, 3, 4, 6 and 7; run 4 under a load of 30+; runs 2 and 5 lost
most of the emulator's sound to the machine's load):

| Span (8 s) | Path on the phone | Heard in full | When heard |
|---|---|---|---|
| Live, Standard | A-law 8 kHz → the hub's Opus → WebRTC | 5 of 5 | 4 beeps 2.0 s apart, beep:bed 9.7 |
| Live, HD | µ-law 16 kHz → Opus → WebRTC | 4 of 5 | 4–5 beeps, 2.0 s, 10.3–10.5 |
| The hub's 24/7 minute (Porch) | A-law `alaw` → ExoPlayer → `c2.android.g711.alaw.decoder` | 5 of 5 | 4 beeps, 2.0 s, 9.9–10.0 |
| The hub's event clip (Porch) | A-law | 5 of 5 | 3–4 beeps, 2.0 s, 9.9–10.0 |
| The hub's export (Porch) | A-law | 5 of 5 | 4 beeps, 2.0 s, 9.9 |
| The hub's manual recording (Yard) | µ-law **16 kHz** → `c2.android.g711.mlaw.decoder` | 3 of 5 (run 7: 25 dB down) | 4 beeps, 2.0 s, 10.0 |
| The hub's export (Yard) | µ-law 8 kHz | 4 of 5 | 4 beeps, 2.0 s, 10.1–10.9 |
| An HD recording in the app's clip player, opened from live view | µ-law 16 kHz | 2 of 5 (both gRPC runs; silent in the PulseAudio ones) | 3 beeps, 2.0 s, 10.0 |

When heard, the bed is at a tenth of the beep, as the camera sends them,
and the beeps keep the 2 s beat (a 16 kHz file played as 8 kHz would beep
at 500 Hz every 4 s); the files at the camera's own level (0.494 for 0.5).
MediaCodec's records (`android/decoders.txt`): `c2.android.g711.alaw.decoder`
and `c2.android.g711.mlaw.decoder` for the sound, `c2.goldfish.h264.decoder`
for the video. media3 notes that Android's µ-law decoder declares 8 kHz
only ("Format exceeds selected codec's capabilities") and uses it for
16 kHz anyway, heard at the right speed. Live view with sound on kept its
video: 98 frames in 9.8 s (10 fps) Standard, 197 in 9.8 s (20 fps) HD, no
freezes (`android/results.txt`).

The misses aren't the codec's: the same spans were heard in other runs on
the same code, and under load the emulator lost its sound for whole spans
of either law, live and files alike (System UI stopped answering), while
video went on. Two left open, both the app's and any camera's, not G.711's:

- **The clip player opened from live view.** Live view stays open under
  it, sound and all (run 1 heard both: two beep trains), and its WebRTC
  session keeps Android in its call audio mode: the recording played at
  about a fifth of the level of the same player alone (run 3) or, out of
  the emulator's PulseAudio output, not at all (runs 4–7).
- **16 kHz µ-law** exceeds what Android's decoder declares; it played
  right, but a stricter player could refuse it (MStar's Yi cameras send it).

| # | Screen | File |
|---|---|---|
| 1 | Live view muted (the default): the Sound button shows for a G.711 camera | `01_android_live_muted.png` |
| 2 | Live, Standard, sound on | `02_android_live_standard_sound.png` |
| 3 | Live, HD, sound on | `03_android_live_hd_sound.png` |
| 4 | The HD recording in the clip player | `04_android_clip_player.png` |

Run 7's frames (`adb exec-out screencap` from `tool/capture_shots.sh`):
the Pixel 8-sized AVD (1080×2280, 440 dpi), the default light theme, a
debug build. video_player reports 1 ms for files without a duration in
their header (24/7 minutes, exports) while they play.

## Hikvision and Dahua (`brands_qa.sh`)

```sh
nix develop .#rust -c docs/qa/2026-10-18-g711/brands_qa.sh docs/qa/2026-10-18-g711/brands
```

The drivers' own fake devices (`fake_isapi`, `fake_dahua`) in front of
test patterns with each brand's default sound, added by brand to a fresh
hub (`brands/qa.txt`, 0 failures):

- **Hikvision** (µ-law on `/Streaming/Channels/101` and `102`):
  `capabilities.audio` true (the driver now counts G.711 as sound); live
  at headless Chrome 990 Opus packets in 20 s, 0 concealed, 51 beep and
  917 bed ticks; a 20 s manual recording `pcm_mulaw`, 12 beeps with their
  flashes, 0 decode errors.
- **Dahua** (A-law on `/cam/realmonitor?channel=1&subtype=1`): mediamtx
  answers PLAY there with RTP-Info URLs that leave the query out
  (`url=rtsp://…/realmonitor/trackID=0`), so retina finds no start for the
  tracks and sound can't be lined up with video. The hub now goes on
  without sound (video 198 frames in 20 s, a recording with no sound
  track) instead of failing the stream: before ADR 0050 such a camera's
  G.711 was never set up and it played video. Real Dahua cameras answer
  `url=trackID=0;…` (retina's `dahua_play` fixture), which matches; the
  Dahua driver counts G.711 as sound too. Dahua sound through the hub was
  not heard here.

## Talk

Not on a real camera: the fake ONVIF camera above. The generic RTSP
driver now checks for a backchannel when a camera is added (the test
pattern's mediamtx has none: `talk` false).

## Not verified

- A real G.711 camera (none here); a real phone; an iPhone or the app on
  iOS with these files (only AVFoundation, macOS and the iOS 27 Simulator);
  iOS 15–26.
- Talk on a real camera; 16 kHz talk (the speaker path is 8 kHz).
