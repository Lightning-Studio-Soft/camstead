# Sound and crying detection done by the hub

Date: 2026-12-04. Status: accepted (2026-12-04, for v1). Adds a detection kind
(`sound`) and a second source of `cry` events: the hub listening to the
camera's own sound. Extends ADR 0019 (alerts), ADR 0038 (automations) and ADR
0022 (MQTT and Home Assistant), which now list `sound`.

**Runtime, in short (for the on-hub AI work that shares it):** **tract-onnx
0.23.11** (MIT OR Apache-2.0), running an ONNX model on the CPU. Chosen
because it's pure Rust (no C++ runtime, no ONNX Runtime shared library to ship
per platform), cross-compiles wherever the hub does (Linux, macOS, Windows,
iOS, Android arm64 and armv7), loads ONNX exported from TensorFlow or PyTorch,
and ran YAMNet in 5.5 ms per window on a desktop. The classifier sits behind a
small trait (`camstead_sound::Classifier`: 16 kHz mono PCM in, class scores
out), so it can move onto a shared hub inference runtime without touching the
detector, and tests use a fake. The hub's local AI (`camstead-ai`, ADR 0113)
runs on the same tract pin (`=0.23.11`, default features off); the two crates
stay separate, one workspace dependency.

## Context

- Tapo's C100 advertises baby-cry detection, and many cameras (Tapo,
  Reolink's E1 line, Wyze, UniFi) have sound or crying alerts of their
  own. Camstead had a `cry` kind only where the camera reports one
  (Reolink, ONVIF's `BabyCry`, UniFi's `alrmBabyCry`, Wyze, Frigate, Home
  Assistant); every other camera with a microphone heard nothing.
- The hub already receives every camera's sound that has any (ADR 0040,
  0050), whatever the brand, and keeps the sub stream connected:
  - RTSP and ONVIF cameras send AAC-LC or G.711 (PCMA/PCMU);
  - frame sources (Tapo, ADR 0059; eufy) feed AAC or G.711 through the
    same `AudioIngest`;
  - Opus never reaches the engine: Xiaomi's sessions, Home Assistant's and
    the maker clouds' WebRTC turn it into 16 kHz A-law first
    (`camstead_cloudkeys::sound::OpusToAlaw`, ADR 0060).

  So the engine has exactly two sound codecs, AAC-LC and G.711, at 8 to
  48 kHz, and `Source::subscribe_aac` already hands them out as they came
  (cheap: no decode).

## Decision

1. **Two kinds, from the hub.**
   - `sound` ("Loud sound"): new. The level rises well above the room's
     usual quiet. Works on every camera with sound, no model needed.
   - `cry` ("Crying"): the existing kind. The hub's classifier hears a
     baby (or anyone) crying.

   Smoke and CO alarms and glass breaking were tried on the same model
   (point 4) and left out: a synthetic T3 smoke-alarm pattern scored
   0.03 to 0.68 on "Smoke detector" (top class "Sine wave"), which isn't
   reliable enough to wake anyone, and AudioSet's "Glass" and "Shatter"
   classes are weak by Google's own figures. They can be added later
   without a new mechanism: one more class index and kind.

2. **How the hub hears a camera.** A per-camera task
   (`camstead-hub/src/sound.rs`) subscribes to the **sub stream's**
   `subscribe_aac()` (the stream the hub keeps connected; a single-stream
   camera's only one), and `camstead_media::audio::PcmDecoder` turns each
   frame into 16 kHz mono PCM: G.711 through the ITU tables
   (`g711_decode`), AAC-LC through oxideav-aac's decoder (the one live
   view uses), then a downmix and a linear resampler. Nothing new is
   asked of the camera and no second connection is opened.
   - Cameras that are `battery` or `on_demand` (their sub isn't kept on)
     aren't offered sound detection: holding their stream open would
     drain the battery or the maker's session. The camera's sound settings
     say why (`unavailable: "on_demand"`).
   - A camera with no video the hub opens says `unavailable: "no_video"`;
     a stream that carries no sound simply hears nothing.

3. **Loud sound by level, everywhere.** `camstead-sound::level`:
   - the level of every 100 ms block, in dBFS (RMS);
   - the room's quiet: a floor that drops at once to a quieter block and
     rises 0.2 dB a second (a fan that starts becomes the new quiet in a
     minute or two; a TV doesn't get there before its loud scene ends);
   - loud: two blocks in a row above both `floor + margin` and an absolute
     level; sensitivity 1..100 moves the margin from 30 dB to 6 dB and
     the absolute level from −30 to −50 dBFS (default 50: 18 dB, −40
     dBFS);
   - the event lasts while blocks stay loud and ends 30 s after the last
     (10 s until 2026-12-05: a room with a sound every 25 s made a new
     event and push each time; `docs/qa/2026-12-05-v1/sound-tune/`).

4. **Crying by a classifier, where the hub can afford it.** Google's
   **YAMNet** (MobileNet v1 on a log-mel patch of 0.975 s at 16 kHz, 521
   AudioSet classes; 3.7 M weights):
   - Licence: Apache-2.0 (the model and `tensorflow/models`); class names
     from the AudioSet ontology, CC BY 4.0. The file is the ONNX export
     `audiomagic/yamnet-onnx` on Hugging Face (tf2onnx, opset 15, weights
     unchanged, the mel front end inside the graph so there's nothing to
     re-implement), SHA-256
     `d3835ffbbd4a1bb3e777f0ca217b5007907f5171dd5d17c4236b95b2af8f908e`,
     16,093,355 bytes. It lives in `hub/crates/camstead-sound/model/` with
     its licence, its source and its checksum, and is embedded in the
     binary (`include_bytes!`, feature `yamnet` of `camstead-sound`, on by default).
   - Inference: **tract-onnx 0.23.11** (MIT OR Apache-2.0, pure Rust, no
     C++ runtime: it builds wherever the hub does, 32-bit ARM included),
     pinned with `=` in the workspace.
   - Accuracy: Google reports a balanced mAP of 0.306 and d′ 2.318 over
     AudioSet's 521 classes. On the CC0 test clip (`camstead-sound/tests/fixtures/`,
     a newborn crying), the classes "Crying, sobbing" and "Baby cry"
     score 0.7 to 1.0 on the windows with crying, both straight from the
     file and after the camera's path (8 kHz A-law, back to 16 kHz); the
     silent and cooing windows score under 0.05. A 1 kHz tone, white
     noise and the T3 alarm pattern score 0.00.
   - The score is the larger of "Baby cry, infant cry" (20) and "Crying,
     sobbing" (19); a cry starts after **two windows in a row** at or over
     the threshold (sensitivity 1..100 moves it from 0.8 to 0.3; default
     0.55), and ends 20 s after the last.
   - While the classifier is listening, a loud sound waits for it before
     it becomes a `sound` event: a window of the sound itself that isn't
     crying makes it one (a window that began in the quiet before doesn't:
     a cry's first half second scores about 0.1), and so does nobody
     looking within a window and a hop (about 1.7 s). A cry is never also
     a loud sound.
   - A window is classified only when something is heard: its loudest
     block is 6 dB over the floor and over −60 dBFS, or a cry is going on.
     A quiet room costs the level meter alone.
   - Windows overlap by half (a new one every 0.48 s) where one
     inference takes under 50 ms; otherwise one every 0.96 s.
   - **Where the hub can't afford it**: the hub times one inference when
     it first loads the model. Over 250 ms (a quarter of a core at one a
     second), crying isn't offered on that hub (`cryUnavailable:
     "slow"`, and `cry` isn't listed), and loud sound still works. One inference
     runs at a time per hub (a blocking thread); a window that finds the
     classifier busy is skipped and counted.
   - A build without the feature (`sound-classifier` in camstead-hub) offers
     loud sound only (`cryUnavailable: "no_model"`).

5. **Cost, measured on a desktop and estimated for the phone hub.**
   | | Desktop (Ryzen AI Max+ 395, Zen 5, release build) | Phone hub (an entry-level phone: Helio G37, Cortex-A53, armv7 userland) |
   |---|---|---|
   | Model load and optimise | 38 ms, once | estimate 1 to 2 s, once |
   | One inference (0.975 s window) | 2.7 ms median, 3.1 ms worst (61 windows) | estimate 40 to 70 ms |
   | Classifier, crying all minute, per camera | 0.52 % of one core (two windows a second) | estimate 4 to 7 % of one core (one window a second) |
   | Quiet room, per camera (level meter only) | under 0.01 % of one core | estimate under 0.5 % |
   | G.711 decode and resample, per camera | 0.01 % of one core | estimate under 0.5 % |
   | Memory | +72 MB resident once per hub with the model loaded (16 MB of it the embedded file); under 1 MB per camera | the same model, once |

   - The desktop numbers are tract on one thread, from
     `cargo run --release -p camstead-sound --example cost` (output under
     "Measurements"). A first probe before the crate (default tract
     features, another build) measured 5.5 ms an inference and 216 ms to
     load; the crate's build is the one that ships.
   - The phone figures are an estimate: no phone was measured. Method: MobileNet-class networks run about 15 to
     25 times slower on one Cortex-A53 core (32-bit NEON) than on one
     Zen 5 core. The hub checks this itself (point 4): if a phone is slower
     than estimated, crying turns itself off there.
   - Binary size: the model adds 16 MB to the hub and to the app that
     carries it (about 14 MB once compressed). A build can leave it out
     (camstead-hub `--no-default-features --features keyframe-pictures`).
   - The classifier loads the first time any camera asks for crying
     (`set_sound_detection`, or a camera starting with crying on), not at
     hub start: a hub without sound alerts pays nothing.

6. **Per camera, off by default.** `GET/PUT /v1/cameras/{id}/sound-detection`
   (owner, admin; `contracts/hub-api.md` "Sound detection"): `loud`,
   `cry`, `sensitivity` 1..100 (50), and read-only `unavailable`
   (`on_demand`, `no_video`) and `cryUnavailable` (`slow`, `no_model`,
   `failed`). The app turns both on from "Sound alerts". Stored on the hub
   (`cameras.sound_json`), so it works for every brand and moves with
   backups. While on, the camera's `capabilities.detections` lists
   `sound` (and `cry`), so automations' choices, the history filters and
   Home Assistant's sensors follow it. The app's camera settings show it
   as "Sound alerts" for every camera with video.

7. **Events like any camera's.** The hub's own kinds join the driver's in
   `apply_detections` (a union: neither ends the other's events), so
   recording triggers, history and the timeline, automations (ADR 0038),
   MQTT and Home Assistant (ADR 0022), mail and pushes take them as they
   take motion. Pushes:
   - `sound` follows Home and Away like motion (pushed in Away);
   - `cry` is pushed **in Home too**, like a doorbell press: a parent at
     home is the one who wants it. Each device's own notification kinds
     can still mute it.
   - A noisy room alerts a few times, not every event (2026-12-05,
     `docs/qa/2026-12-05-v1/sound-tune/`: a Tapo soak with talk, a TV and
     clapping pushed 84 times in 57 minutes): per camera and kind, three
     alerts in a row, then one each 20 minutes (a token bucket,
     `camstead_core::sound_detection::AlertGate`). Push, mail and the live
     update's `notify` ask the same gate; every event is still kept,
     recorded and sent to automations, MQTT and Home Assistant. Three lets
     a real incident (glass, shouting, a door) be followed for its first
     minutes; an hour of quiet gives all three back.
   - A camera in privacy mode hears nothing (the source is closed); the
     hub's sound task stops with it.

8. **Privacy.** Sound is analysed in memory, a window at a time (at most
   2 s of PCM per camera), and dropped. Nothing is written, logged or
   sent: no scores in logs beyond the event itself, no clips of their
   own. What's kept is what recording already keeps (an event clip's
   sound, ADR 0040, when the camera's recording plan keeps sound).
   Nothing reaches the cloud (rule 1: it works with no internet).

## Consequences

- Every camera with a microphone gets loud-sound alerts, and every hub
  that can afford it gets crying alerts, with no account and no camera
  setting. Tapo's baby-cry detection (C100) is covered without the
  TP-Link password.
- Old apps show `sound` events as motion (`kindLabel`'s fallback) and
  round-trip unknown kinds as strings; an old hub has no settings route
  (404: the Sound alerts screen says to update the hub).
- An automation that sounds a camera's siren on `sound` from the same
  camera hears its own siren: the rule's cooldown (ADR 0038 point 3)
  keeps that from looping, and the ADR 0038 editor already warns on a
  siren rule. Talk through the camera is heard too; ignoring the camera's
  sound while someone talks is left for later.
- Repository size: the 16 MB model is the largest file in the repository.
  If that becomes a problem, it moves to a release asset fetched by the
  build with the same checksum.

## Measurements

`cargo run --release -p camstead-sound --example cost` on a desktop (AMD Ryzen
AI Max+ 395, NixOS, 2026-12-04), a minute of the CC0 cry clip as a camera's 8
kHz A-law:

```text
model load and optimise: 37.896662ms (one inference at load: 2.599838ms)
hop: 7680 samples (0.48 s)
G.711 decode and resample, a minute: 4.290497ms = 0.01 % of one core
one inference: median 2.681251ms, worst 3.081143ms (61 windows)
quiet room, a minute: 2.149462ms = 0.00 % of one core (0 windows classified)
crying room, a minute: 311.85593ms = 0.52 % of one core (118 windows classified)
loud sound only (no classifier), a minute: 2.099397ms = 0.00 % of one core
resident memory: 5 MB before the model, 77 MB after (+72 MB)
```

Not measured: a phone; its figures in point 5 are estimates, and the hub turns
crying off by itself where one inference takes over 250 ms. AAC decoding (live
view's decoder) wasn't timed here; it already runs for every viewer of a
camera with AAC.