# QA: the TP-Link Tapo driver (2026-10-22)

ADR 0059, crate `hub/crates/camstead-tapo`, and the media engine's frame
sources (`camstead_core::frames`). Text results only: no phone, no camera,
no images. **Never a real Tapo device and never the test camera** (a
Reolink); never a siren.

- **Machine:** the dev machine (NixOS), everything on loopback.
- **Build:** debug, the branch merged with main at `370db30` (maker-cloud
  cameras, ADR 0060), with Xiaomi and eufy moved onto the frame source.
- **Devices:** the fake Tapo devices from the crate's tests
  (`examples/fake_tapo.rs`, which includes `tests/fake`): the local API on
  HTTPS with a certificate made per run (`discover`, then the secure,
  plain or TPAP login checked against the password, `securePassthrough`,
  `multipleRequest`, `controlChild`, a lock after 5 wrong passwords), and
  the encrypted 8800 stream (Digest, the key exchange, AES-CBC parts) of
  the crate's MPEG-TS fixtures (ffmpeg's `testsrc2` with an A-law tone,
  H.264 or H.265). Made-up models, device ids and passwords. Each fake has
  its own loopback address, since the hub reaches every Tapo device on the
  same ports:
  - `127.0.0.2`: a wired pan and tilt camera (C520WS) with a Camera
    Account: its ONVIF is camstead-onvif's fake (user `camstead`), its
    RTSP mediamtx with a test pattern (H.264 1280×720 and 640×360, A-law
    8 kHz);
  - `127.0.0.3`: an H200 hub with a battery camera (C420) and a battery
    doorbell (D230), its stream with `deviceId`, a JPEG of the pattern as
    the picture;
  - `127.0.0.4`: a wired camera with the TP-Link password only, its main
    H.265, TPAP's login.
- **Viewers:** headless Google Chrome on the hub console's `?soak=sub`
  (WebRTC through the hub's media engine, with sound), and the hub's
  `live_probe` example for H.265 main.

## How to run

```sh
nix develop .#rust -c docs/qa/2026-10-21-tapo/tapo_qa.sh <out>
```

Ports, on each fake's address: the API 18443, the stream 8800, ONVIF
2020, control 18444 (`POST /qa/ring`, `POST /qa/person?seconds=4`, `GET
/qa/state`); doorbell presses to UDP 20005 on 127.0.0.1. mediamtx 18614
(RTP 18616/18617), hub 18620 (UDP 18621, console 18622). The hub runs with
`CAMSTEAD_TAPO_PORTS=api=18443,stream=8800,onvif=2020,doorbell=20005` and
`CAMSTEAD_BRAND_SCAN=off`; the script never calls `GET /v1/discovery`.
Data and logs go to `private/run` (gitignored).

## Results (2026-10-22, 14:39 UTC)

| # | Check | Result |
|---|---|---|
| 1 | A wrong TP-Link password, twice, with the `tapo` preset | `camera_auth_failed` both times; the camera saw 2 requests (`discover` and the login's first step) and no password proof: the second try never left the hub |
| 2 | The right one, with the Camera Account | added by the `tapo` driver (C520WS, H.264 main and sub, pan and tilt with presets, light, siren, talk, privacy, ONVIF's motion, person, vehicle and pet); online; its video the Camera Account's RTSP |
| 3 | Live view, sub, 15 s in headless Chrome | at second 15: 142 frames, connected, 710 sound packets |
| 4 | A person over ONVIF (4 s) | a `person` event, and its clip: H.264 640×360 with A-law, 12.7 s (ffprobe) |
| 5 | A preset round trip | "Gate" saved (id 2) and kept by the camera, gone to (204), deleted (204), "Door" left; a move and its stop 204 |
| 6 | The white light | on, read back from the camera |
| 7 | The H200 with `tapo-battery` and only the TP-Link password | `choose_channel` with Garden 1 (C420) and Front door (D230) |
| 8 | Its battery camera | added (battery), online from its hub's list; not woken while nobody watched (wakes 4, then 4 after 35 s) |
| 9 | Its live view, sub, 15 s, through Tapo's encrypted stream | at second 15: 145 frames, connected, 740 sound packets |
| 10 | Its picture | the camera's JPEG, byte for byte (HTTP 200) |
| 11 | The doorbell, a press (UDP 20005) | added with `visitor`; the press became a `visitor` event |
| 12 | A wired camera with only the TP-Link password | main H.265 through `tapo://`: `live_probe` got H.265, 54 frames, 5 keyframes, 0 gaps, 11 fps, 252 Opus frames; its login TPAP's |
| 13 | Secrets | no password in the hub's log; none in a camera's stored details; the TP-Link password kept beside each of the 4 cameras |

`-- 0 failed`. The full output is [results.txt](results.txt).

## Also checked

- `cargo test -p camstead-tapo`: the driver against the fakes (the three
  logins; a wrong password one try then held, for the API and the stream;
  a blocked camera; SHA-256 asked, MD5 taken; H.264 and H.265 with
  A-law; presets, privacy, the light, the alarm without a sound, the
  picture, talk; a hub's cameras, a battery camera that sleeps; a
  doorbell press; the Camera Account's RTSP and ONVIF; nothing tried
  without the TP-Link password), and TPAP's SPAKE2+ against pytapo's
  own numbers (`tests/tpap_vector.rs`).
- `cargo test -p camstead-media --test frames`: a frame source's units
  reach viewers and clips as RTSP's do (parameter sets, keyframes, stamps,
  A-law frames for clips), H.265, a refused login one try per 30 minutes,
  an unsupported camera held as long, a down camera on the backoff, and a
  camera's own source winning over its link's scheme.
- `cargo test -p camstead-hub --test tapo`: through the hub's API, the
  `tapo` preset with a TP-Link password streaming through `tapo://`, the
  password given again, the `tapo-battery` preset's wrong password (one
  try), `choose_channel`, a battery camera with no warm stream, frames,
  `already_added`. `cargo test -p camstead-store`: the TP-Link password
  sealed, lost and backed up like a camera password.
- Xiaomi and eufy (ADR 0060) through the frame source instead of their
  loopback RTSP bridge: `cargo test -p camstead-cloudkeys -p
  camstead-xiaomi -p camstead-eufy`, `-p camstead-hub --test maker_cloud`,
  and `docs/qa/2026-10-21-cloud-keys/cloud_keys_qa.sh` again (its README).
- The app: `test/features/cameras/brand_presets_test.dart` (the Tapo
  forms, the TP-Link password sent, missing and refused),
  `camera_passwords_test.dart` (a Tapo line sends `cloudPassword`), the
  contract fixtures, goldens `add_camera_preset_no_stream.png` (the Tapo
  form) and `add_camera_preset_cloud_password.png` (battery cameras and
  hubs, refused) in `app/test/goldens/goldens/linux/`.

## Not verified

No real Tapo camera, doorbell or hub has answered. The logins, the reply
shapes and the stream's framing follow pytapo's and go2rtc's code, and
TPAP pytapo's numbers. In particular: the child list's fields, how a real
camera counts wrong passwords before it blocks, old firmware's TLS
(rustls offers no RSA key exchange or CBC suites), PTZ step sizes, the
picture request, the doorbell's UDP packet, and battery cameras' wake
times.
