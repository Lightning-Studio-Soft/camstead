# Live view and the media engine
Read before working on `camstead-media`: live view and WebRTC, sources and camera status, H.264 and H.265, pictures from a keyframe (`camstead-picture`), sound (AAC, G.711, Opus), RTSPS, frame sources, retina.

## Live view

- **Live view:** `POST /v1/cameras/{id}/live` → `MediaEngine::open_viewer`.
  The worker answers with host candidates on UDP 8555, and once DTLS is up
  *and* the video m-line is known it sends the cached GOP with timestamps
  1 ms apart, then live frames. A viewer's keyframe request (PLI/FIR) re-sends
  the cached GOP while it began under 1 s ago (RTSP cameras can't make a
  keyframe on demand); an older one waits for the camera's next keyframe. A
  GOP whose newest frame is over 2 s old isn't served (a stalled camera's
  last picture isn't live). Viewers' packets go through `pacer.rs`. Measured on
  the E1 Pro (2026-10-04, headless Chrome on the hub machine): sub stream
  first frame 146–216 ms; main 170–215 ms warm, 574 ms cold.

## Sources and camera status

- **Sources:** the sub stream is kept connected (instant start, health);
  main connects on the first viewer and disconnects 60 s after the last.
- **Camera status** = events channel up OR sub video streaming → `online`;
  neither for 15 s → `offline`; Baichuan 401 → `auth_failed`.
  `CameraManager::network_changed` (the phone hub when the phone's network
  changes, a hub's own network watch when its addresses change; ADR 0048)
  makes every camera that isn't online `connecting` for another 15 s and
  tries it at once: `Source::retry_now` starts a stream that hasn't
  delivered over and skips its backoff, the events loop skips its wait,
  `CameraDriver::network_changed` drops Reolink's remembered failed
  connection (not a refused login). Streams that deliver are left alone.

## H.264 and H.265

- **H.264 and H.265** (ADR 0049): a source takes the first H.264 or H.265
  video in the SDP, depacketizes it itself (`h264.rs`, `h265.rs`) and
  remembers the codec it got (`Source::codec`, kept while stopped).
  `cameras.rs::video_health` writes that into `streams[].codec` (a
  `camera` message) and `with_seen_codecs` keeps it over a driver's
  re-read. `api.rs::pick_live_stream` reads the offer's codecs
  (`webrtc::offer_codecs`): the asked stream when it can take its codec,
  else another stream of the camera it can (`LiveAnswer.stream`), else
  `409 codec_unsupported`. The answer has only the stream's codec
  (`enable_h264`/`enable_h265`); a viewer whose stream sends another codec
  is closed. Every writer makes its init segment from a `VideoConfig`
  (`VideoConfig::of(frame)`): `avc1`/`avcC` or `hvc1`/`hvcC`, parameter sets
  kept out of the samples; two keyframes with different configs are two
  files. Verified on test patterns (`docs/qa/2026-10-18-h265`).

## Pictures from a keyframe

- **A camera with no picture of its own** (ADR 0106: most RTSP presets,
  ONVIF without `GetSnapshotUri`, plain RTSP, Kasa, Creality) gets its
  snapshot, event and alert pictures from one H.264 keyframe.
  `camstead-hub/src/pictures.rs` picks it: the asked stream's cached GOP,
  else the stream held open (acquire, start) up to 8 s; an event's wants
  one from after the event, 4 s. `camstead-picture` decodes it (OpenH264
  from source) into a JPEG on a blocking thread, two at once.
- **The capability isn't stored:** `cameras.rs::Runtime::capabilities`
  adds `snapshot` each time a camera is shown, from the stored
  capabilities and stream codecs (`keyframe_streams`); `info_json` keeps
  the driver's own. Never for H.265, `battery`, `cloud_video` or a driver
  that's `on_demand`.
- **One stream at a time** as in time lapse: a single-stream camera's
  picture holds nothing and takes whichever stream flows.
- **The fake RTSPS camera's own H.264 frames don't decode** (placeholder
  slices). A test that decodes gives it a real stream: `Options::h264`
  with `camstead_rtsps::fake::access_units` of the Ring fake's
  `TEST_PATTERN` or `camstead-picture`'s fixtures (`tests/pictures.rs`).

## G.711 sound

- **G.711 sound** (ADR 0050, 2026-10-18): `AudioConfig::from_sdp` takes
  PCMA/PCMU (an `rtpmap`, or retina's static payload types 0 and 8) as
  well as AAC; the session's `AudioIngest` decodes it with our ITU tables
  into the same Opus encoder (only while someone listens) and cuts it
  into 1024-sample frames for clips (only while one takes them), which
  everything downstream places like AAC frames. Files carry an
  `alaw`/`ulaw` entry with a `chan` layout (`AudioTrack.codec`; read back
  by `parse_init`), silence is 0xD5/0xFF. Talk: the generic RTSP driver
  offers the backchannel too (`RtspTalk::supported` when added; `track`
  takes static payload types 0 and 8 without an `rtpmap`). Verified on
  test patterns: a fresh hub, headless Chrome, the Android emulator's own
  sound output, AVFoundation on a Mac and the iOS Simulator
  (`docs/qa/2026-10-18-g711`).

## Frame sources

- **Frame sources** (2026-10-22, ADR 0059; `camstead_core::frames`): a
  stream that isn't RTSP. `cameras.rs::set_source` passes the driver's
  `frame_source()` (Xiaomi and eufy: `FeedFrames`, ADR 0060) to
  `MediaEngine::set_source_with`; without one the link's scheme picks a
  source added at start from the factories' `frame_sources()` (`tapo`),
  else RTSP. `Source::frames_once` opens it (20 s) for the stream and
  feeds each unit's NAL units through the RTSP depacketizers (one
  connection's first stamp is 0), sound through `AudioIngest` (AAC as
  AAC-hbr payloads, G.711 as it came; a stamp within 10 ms of where the
  last ended is taken as on time). Everything after is RTSP's.
- **Never two `FrameSource` kinds for one camera:** a camera's own
  (`CameraDriver::frame_source`) wins over its link's scheme, so a
  driver that returns one must give links the engine won't try to dial
  (`FeedFrames::link`: `xiaomi://…`).
- **Unwatched streams stop on every camera, `single_stream` ones too**
  (`engine.rs` idle loop; fixed 2026-10-23, `tests/idle.rs`): a
  single-stream camera's main stops as soon as its last viewer leaves and
  its warm sub pauses for HD (`one_stream_at_a_time`); its on-demand sub
  (a battery camera, a maker's session) and a lone stream stop after
  `QUICK_STOP_AFTER` or `IDLE_STOP_AFTER` like any camera's. Until then
  the loop skipped single-stream cameras, and eufy's battery cameras,
  Wyze at home and battery HomeKit cameras with one stream service stayed
  on after their last viewer.
- **Main and sub that are one session** (a GoPro's webcam, a vacuum's
  camera, the maker clouds' cameras) share a
  `camstead_cloudkeys::session::SharedSession` and aren't `single_stream`:
  both can be open at once, and a single-stream camera's Standard
  recordings hold nothing (they follow what flows), which would record
  nothing on a camera that's on demand.
- **A frame source's stream ends the camera's session when dropped**:
  the engine stopping a source only drops its stream, so a driver whose
  camera keeps sending until told (TUTK: Wyze at home's `LocalSource`
  sends the DTLS close; eufy's `Session` sends `END`) says so in `Drop`.

## RTSPS

- **RTSPS** (2026-10-19, ADR 0055; `camstead-rtsps`). A camera any of
  whose stream links is `rtsps://` gets one `Pin` in its `Runtime.tls`
  (`cameras.rs::start`, from `StoredInfo.tls_pin`; the add takes
  `extra.tlsPin` out of the driver's details into it), shared by its
  sources (`MediaEngine::set_source_pinned`) and told to the driver
  (`tls_pinned`, for talk). `stream_once` opens the TLS bridge before
  DESCRIBE; a refused certificate is the source's error (`tls: the
  camera's certificate changed`, normal backoff) and the pin's `offered`.
  `video_health` → `follow_tls` stores a certificate trusted on first use
  and sends the camera when `certificateChanged` comes or goes.
  `open_live_for` answers `409 certificate_changed`;
  `CameraManager::accept_certificate` (owner, `POST …/certificate`) pins
  the offered one for every camera at the same `host:port` offering it,
  stores it and `retry_now`s their sources. Presets: `streams_at` fills a
  set of templates; `rtsp.tls` ones go first where their port answers (or
  on a given port that isn't a plain one), plain RTSP after a TLS try that
  found nothing (`Fallback`); UniFi links: `rewrite_link` drops
  `?enableSrtp`, `plain_link` is the 7447 form used when the console's
  TLS fails.

QA, from `hub/`:

| Goal | Command |
|---|---|
| RTSPS against mediamtx over TLS with test patterns (a throwaway certificate in `private/`): the Wyze preset, a pasted `rtsps://` link, a UniFi link, a headless viewer, manual recordings, the certificate change and its accept, a refused login held (ADR 0055) / the tests' fake RTSPS camera | `cd .. && nix develop .#rust -c docs/qa/2026-10-19-rtsps/rtsps_qa.sh camera start`, then `… hub <out>` (README there) / `camstead_rtsps::fake::FakeCamera` (feature `fake`) |

## Commands: media

From `hub/`:

| Goal | Command |
|---|---|
| Dump a stream through our depacketizer | `CAM_USER=… CAM_PASS=… cargo run -p camstead-media --example dump_h264 -- rtsp://<camera>/h264Preview_01_sub /tmp/x.h264 5` then `ffprobe -count_frames /tmp/x.h264` |
| RTP of a stream as the hub reads it, for a fixture (ADR 0049) / a test-pattern RTSP camera from Annex B files, no ffmpeg (a Mac) / a headless viewer offering H.264 and H.265 or H.264 only, counting what arrives (a running hub) | `cargo run -p camstead-media --example record_rtp -- <rtsp url> <out.rtp> 3` / `cargo run --release -p camstead-media --example pattern_rtsp -- <port> <path>=<file.hevc|.h264>:<fps> …` / `cargo run -p camstead-hub --example live_probe -- <api> <owner token> <camera> main|sub <seconds> both|h264|h265 [out.annexb]` (`docs/qa/2026-10-18-h265`; with `TALK_HZ=600 [TALK_SECS=8]` it also talks a tone as Opus, as the app's Talk button: `docs/qa/2026-10-21-ring`) |

The time-to-first-frame benchmark is in `hub/AGENTS.md` "Commands"; a test-pattern camera: `hub/agent-notes/qa-tools.md` "A camera without a camera".

## Traps: RTSP ingest and retina

- **Retina's demuxer rejects the E1 Pro sub stream** ("Bad SPS … time_scale
  UnexpectedEof"): its SPS VUI is truncated. We read raw RTP from retina and
  depacketize ourselves (`h264.rs`). Don't switch back to `demuxed()`.
- **Retina's errors can quote a link** (a track's control URL in "Expected
  rtptime on PLAY … missing on stream 0 (…)"), and Xiongmai's links carry
  the password. The RTSP source scrubs the password, as typed and
  percent-encoded, from every error it logs or keeps (`source.rs::scrub`).
- **Audio and video line up only through RTP-Info.** retina's
  `Timestamp::elapsed()` counts from each stream's `rtptime` in the PLAY
  answer, which it requires when audio and video are both set up; that's
  what puts `AacFrame::ts90k` on the video's clock. A camera without it
  doesn't PLAY with audio at all (it would fail before recording).
- **mediamtx's RTP-Info leaves a path's query out** (2026-10-18): on
  `/cam/realmonitor?channel=1&subtype=1` (the Dahua driver's URL) PLAY
  answers `url=rtsp://…/cam/realmonitor/trackID=0;rtptime=…` while the
  tracks' controls keep the query, retina matches neither ("Expected
  rtptime on PLAY … missing on stream 0") and a stream with sound fails
  whole. The source then leaves the sound out (`sound_off`, until it's
  reconfigured) and plays the video, as a G.711 camera did before ADR 0050.
  QA with sound: paths without a query.
- **mediamtx over TCP now and then leaves `rtptime` out of RTP-Info**
  (2026-10-23), path query or not: sound goes off only at the third such
  PLAY in a row (`Inner::note_unaligned`), the count reset by a PLAY that
  works and by `reconfigure`.

## Traps: RTSPS

- **retina can't be given a connection** (0.4.21 and its master,
  2026-10-19): it dials `url.host():port` itself and refuses any scheme
  but `rtsp`. RTSPS goes through `camstead_rtsps`'s loopback bridge; check
  retina's releases (scottlamb/retina#78) before adding anything to it.
- **retina's TEARDOWN comes after the session**: dropping a `Session`
  spawns a task that sends TEARDOWN on the same connection. The bridge is
  a task of its own that ends when either side closes (tied to the
  session, it would cut every TEARDOWN off; `tests/bridge.rs` counts
  them at the camera).
- **A Digest answer signs the URI it was made for**, and mediamtx
  (gortsplib) checks that `uri` is the request's: renaming the request
  line alone is a 401. The bridge signs again for the camera's URI, but
  only an answer that checks out with the camera's login; otherwise any
  local process (another app on a phone) could have a request signed by
  connecting first. The token in the loopback path is the second lock.
- **A camera may answer with its own URL in `Content-Base` and
  `RTP-Info`**: with audio and video set up, retina needs RTP-Info to name
  each track as its SDP did (InitialTimestampPolicy). Answers are renamed
  back to retina's URL (`rtsp` or `rtsps`, the host with its port, or
  without it when it's 322).
- **Tests can't listen on 322 or 554**: a preset with `rtsp.tls` takes a
  `host:port` that isn't one of its plain ports as TLS first, then plain,
  which is how the API tests reach the fake camera.
- **A TLS hello to a plain RTSP server can wait for the handshake's
  limit** (12 s) when the server keeps reading for a request; real ones
  answer 400 or close. The fake camera closes on a first byte that isn't a
  letter.

## Traps: WebRTC and viewers

- **Relayed sessions are known from the hub's DTLS destination, not str0m's
  `PeerStats`.** Stats come once per interval, so the app's first `live`
  request on a fresh channel would beat them. DTLS (first byte 20–63)
  always goes to the selected pair; STUN checks go to every candidate and
  say nothing. The API tests fake a TURN-only phone by rewriting its
  offer's `typ host` to `typ relay` (`Phone::connect` in `tests/api.rs`).
- **Chrome silently drops a truncated SPS** (WebRTC's VUI rewriter fails), so
  packets arrive but `framesReceived` stays 0 and PLIs climb. `sps.rs`
  repairs it; the SPS arrives with a trailing zero byte, so parse up to the
  RBSP stop bit like decoders do.
- **str0m emits `MediaAdded` right after `Connected`**, not before. Start
  sending only when both happened (`maybe_start`), or the first keyframe is
  lost.
- **Keyframes sent at once lose packets on Wi-Fi.** Unpaced, the E1 Pro's
  ~210 KB HD keyframes lost 12–32 % of their packets to an iPhone (freezes
  every 2 s); through `pacer.rs` none. Don't bypass the pacer for viewers.
- **SCTP buffers are small** (str0m default 128 KiB, we use 1 MiB): a
  rejected `channel.write` returns `Ok(false)`; queue and flush on
  `ChannelBufferedAmountLow`, never drop.
- **Answer audio offers with Opus enabled.** The phone offers audio + video;
  with H.264 only, str0m answers `m=audio 0 …` with no payload type, which
  libwebrtc on Android refuses to parse. Keep `enable_opus` in the session
  config even when the source has no supported audio (test
  `answers_audio_offers_with_a_payload_type`; bench with `&audio=1`).
- **A malformed offer is a 400 before it's a codec question**: the
  viewer's codec check ran on the raw SDP first and turned "hello" into
  `409 codec_unsupported` (`cameras_crud_and_errors`). The worker parses
  the offer, then checks its codecs.
- **str0m as a receiver isn't a phone** (`examples/live_probe.rs`): its
  H.265 depacketizer hands an aggregation packet of VPS/SPS/PPS over as a
  frame of its own, and gave the first picture of a cached GOP ~2 s late
  while the hub had sent it 20 ms after the answer (`viewer streaming
  cached=6`). The probe starts its file at parameter sets or a keyframe;
  its first-second numbers say nothing about phones.

- **Hidden tabs don't render**, so `requestVideoFrameCallback` never fires in
  a background tab. Benchmark
  in headless Chrome instead (the time-to-first-frame benchmark in
  `hub/AGENTS.md` "Commands").

## Traps: codecs and sound

- **The muxers write no composition offsets** (H.264 and H.265): a stream with
  B-frames would play out of order. Cameras' live streams have none, but
  libx265 makes them by default, and open GOPs (CRA keyframes) and parameter
  sets on the first keyframe only. QA patterns pass `-tune zerolatency` and
  `-x265-params keyint=…:open-gop=0:bframes=0:repeat-headers=1`, as a camera
  sends.
- **oxideav-aac's encoder is too slow to run per camera** (0.1.7, 2026-10-18):
  18 ms a frame in a release build, 14 % of a desktop core for 8 kHz mono and
  29 % for 16 kHz (its forward MDCT calls `cos` for every term). That's why
  G.711 is kept as-is in clips instead of turned into AAC (ADR 0050).
- **The AAC decoder runs in the task that reads the camera's stream**, so a
  slow one starves the video too. oxideav-aac 0.1.7's decoder (a `cos` per
  IMDCT term) couldn't keep up with one doorbell on a Raspberry Pi 4: while
  anyone watched with sound, live view lost half its frames and 24/7 recording
  broke into 2-7 s pieces (1.0.0, found 2026-12-08). Symphonia's (FFT)
  replaced it. On a fast PC neither shows: check sound and video work on a Pi.
- **libavcodec's G.711 encoder isn't the ITU reference** (2026-10-18): it
  picks the nearest level, G.711 (and Sun's and G.191's code, and ours in
  `camstead-rtsp::talk`) the level of the interval the sample is in, so they
  differ by a step near segment edges (179 of 8192 sweep samples in A-law).
  Its decoder is exact. Test encoders by intervals
  (`encodes_g711_by_its_intervals`), not against ffmpeg's bytes.
- **AVFoundation plays G.711 in fragmented MP4 only under an ISO brand**
  (macOS 26.6, iOS 27, 2026-10-18): ffmpeg's `-f mov` fragments (`ftyp qt`)
  decoded 4 ms of sound, the same bytes branded `isom` (and the hub's `iso6`)
  the whole file. Keep the hub's `ftyp`.
- **Chrome's audio levels stay 0 behind a muted element**: the console's soak
  plays the remote track on a muted `<audio>` (Web Audio gets a remote track
  only while an element plays it, and QA plays nothing out loud), so
  `audioLevel`/`totalAudioEnergy` read 0; its analyser's ticks are what was
  heard.

## Traps: the hub's motion zones and privacy zones

ADR 0112; code in `camstead-hub/src/hub_zones.rs`, `camstead_core::hub_zones`
and `camstead_picture::zones`.
- **The video is never re-encoded.** Privacy zones black out the hub's
  pictures (snapshots, event pictures) and the app draws them over live
  video; live streams and recordings still hold those areas. The app says
  so ("Recordings still show these areas"). A picture that can't be masked
  is refused (409), never sent unmasked; an event picture that can't be
  masked isn't saved.
- **Motion by pixels needs H.264 and a stream the hub holds.** H.265,
  battery and on-demand cameras report `unavailable` with the reason; a
  build without `keyframe-pictures` reports `no_decoder`.
- **The detector budget is global** (`Budget`): a quarter of the cores (at
  least half of one), 25 % of one on a phone. Over it, a camera falls back
  to keyframes and retries every 60 s. Phone numbers on armv7 are not
  measured yet.
- **Camera boxes are held while their kind is on;** other sources' boxes
  go stale after `BOX_FRESH_MS`. A disconnect clears both, then refilters.
- **Snapshot masking re-checks the zones** after the picture arrives and
  masks again if they changed mid-request; a cached snapshot is dropped on
  every zones write.

## The hub's local AI

ADR 0113; code in `camstead-ai` (models, `hub/agent-notes/crates.md`),
`camstead-hub/src/ai.rs` (the worker and `/v1/ai`), `cameras.rs`
(`apply_merged`, `start_sampler`, `ai_seen`) and `camstead-store`'s
`event_ai.rs` (one row an event: labels, boxes, caption, embedding).
- Off until the owner turns a task on (`PUT /v1/ai`, kept in the meta key
  `ai_tasks`); turning it on downloads its model into `<data>/models/<id>/`,
  turning it off deletes it. `CAMSTEAD_AI_MIRROR` points downloads at
  `<mirror>/<id>/<file>`.
- One worker thread: samples latest-wins per camera, then event pictures,
  then captions (64 each, oldest dropped). While a camera reports any
  detection, `start_sampler` takes its newest keyframe picture every tier
  interval; what detection finds joins the camera's kinds for 10 s
  (`AiCam::merged`), filtered by the hub's motion zones when they're on.
- `AiCam::see` raises only kinds the driver doesn't report itself, from a
  score of `scenery::RAISE`; a camera's own person, vehicle or pet comes
  only from the camera, and the AI labels it (ADR 0113, 2026-12-13).
- Search ranks by CLIP over the newest 20,000 embeddings (floor 0.2), and
  falls back to the AI's words when search is off.

## Commands: the hub's local AI

From `hub/`:

| Goal | Command |
|---|---|
| Time each model on a picture | `cargo run --release -p camstead-ai --example ai_probe -- <models dir> <picture.jpg>` |
| The end-to-end test (downloads through a local mirror, a fake camera, events, alerts, search, captions; skipped without models) | `CAMSTEAD_AI_TEST_MODELS=<dir with <id>/<file> of every model> cargo test -p camstead-hub --test local_ai` (about 35 s) |

## Traps: the hub's local AI

- **A late answer must not start events.** Detection on a sample can come
  back after the camera went quiet; `AiCam::see` ignores it while the
  camera reports nothing, or the hub would raise events from old pictures.
- **Scenery:** a parked car, or a fixed thing the model takes for a person,
  would raise events all day. `Ai::without_scenery` drops its boxes before
  kinds, labels and alert words are made (`camstead_core::scenery`, whose
  constants say when; in memory, so learned again after a restart).
- **A wrong kind in an alert:** look at the event's `ai.byHub` before
  blaming the camera; it says the hub raised it.
- **Dev builds are slow without optimised tract:** `hub/Cargo.toml` builds
  tract, `camstead-ai` and zune-jpeg at opt-level 3 in dev and test; a
  caption takes minutes at opt-level 0.
- **A shared `CARGO_TARGET_DIR` across worktrees mixes their crates:**
  workspace crates are keyed by their path inside the workspace, so two
  worktrees in one target compile each other's sources. Give every
  worktree its own target (`export CARGO_TARGET_DIR=$PWD/hub/target`).
