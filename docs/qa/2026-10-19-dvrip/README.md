# QA: the Xiongmai DVRIP driver (2026-10-21)

ADR 0057, crate `hub/crates/camstead-dvrip`. Text results only: no phone,
no camera, no images. **Never a real camera:** the test camera is a
Reolink, and nothing here has a Xiongmai board.

- **Machine:** the dev machine (NixOS), everything on loopback.
- **Build:** debug, the branch merged with main at `9ab7307` (RTSPS, ADR 0055; UniFi Protect, ADR 0056).
- **Devices:** the fake DVRIP device from the crate's tests
  (`examples/fake_dvrip.rs`, which includes `tests/fake`): DVRIP's 20-byte
  header written out by hand, JSON shaped like python-dvr's samples, the
  Sofia hash checked, a lock after wrong logins, alarms pushed to sessions
  that asked. Made-up model, serial and titles. A camera on
  `127.0.0.1:34567` (DVRIP's own port: a preset reaches the driver with
  the bare address) whose main says H.265 1080P and extra H.264 D1, and a
  4-channel NVR kit on `34568`.
- **Video:** each fake's RTSP server takes Xiongmai's path with the login
  inside (`/user=…&password=…&channel=N&stream=S.sdp?real_stream`), checks
  it, and relays to mediamtx (`nix shell nixpkgs#mediamtx`), which can't
  serve such a path itself (`=` and `&` aren't allowed in its path
  names). Test patterns from ffmpeg's `testsrc2`: `xm_main` (H.264
  1280×720, 15 fps), `xm_main265` (H.265, what main sends until the codec
  switch; a switch ends the relay, as a camera's encoder restart would),
  `xm_sub` (H.264 640×360, 10 fps).
- **Viewers:** headless Google Chrome on the hub console's `?soak=sub`
  (WebRTC through the hub's media engine), and the hub's `live_probe`
  example for main (offering H.264 and H.265, or H.264 only).

## How to run

```sh
nix develop .#rust -c docs/qa/2026-10-19-dvrip/dvrip_qa.sh <out>
```

Ports: DVRIP 34567 and 34568, control 18711/18731, RTSP 18712/18732,
mediamtx 18714 (RTP 18716/18717), hub 18720 (UDP 18721, console 18722).
Data, logs and the snapshot still go to `private/run` (gitignored). The
hub runs with `CAMSTEAD_BRAND_SCAN=off`; the script never calls
`GET /v1/discovery` (the hub would scan the home network) and never
sounds anything (the driver has no siren).

## Results

| # | Check | File | Result |
|---|---|---|---|
| 1 | The driver's unit tests (framing, return codes, the Sofia hash against python-dvr's, JSON as firmwares write it, encoders and the switch, presets spliced, PTZ flags, alarms to kinds, snapshot packets, the guard) | `cargo test -p camstead-dvrip --lib` | 23 passed |
| 2 | The driver against the fake device | `cargo test -p camstead-dvrip --test driver` | 12 passed |
| 3 | The `xiongmai` preset going to the driver in the hub | `cargo test -p camstead-hub --test presets xiongmai` | 2 passed |
| 4 | A fresh hub, both fakes and the test patterns | [results.txt](results.txt) | 40 checks, 0 failed |

What the hub run showed ([results.txt](results.txt)):

- **Login:** a wrong password, sent twice through `POST /v1/cameras` with
  the `xiongmai` preset, reached the device once (`failedLogins` 1, the
  second held by the driver; `camera_auth_failed` both times). Nothing
  reached the device before a login (`beforeLogin` 0), the probe included.
  The hub log names the refusal and the 30-minute hold, never a password.
- **Adding:** the preset went to the DVRIP driver (brand `xiongmai`):
  model `XM530_50H20L_FAKE`, main h265 1920×1080, sub h264 704×576, PTZ
  with presets, a snapshot, the codec switch, detections motion and
  person. Online at once, alarms asked for once, keepalives every 2 s on
  one session. The stored camera holds no password.
- **Live:** 128 frames in 12 s at 640×360 in headless Chrome, `connected`;
  main through `live_probe`: H.265, 72 frames in 5 s. The device's RTSP
  server saw the right login in the path for both streams, and refused
  none.
- **Events:** `VideoMotion` Start/Stop became a motion event of 2 s,
  `HumanDetect` a person event of 3 s; `VideoBlind` was logged.
- **PTZ:** a preset saved ("Gate", number 1; its name written to
  `Uart.PTZPreset`), renamed ("Front gate", on the device too), gone to
  (`GotoPreset 0 1 4`), a move left and its stop (`Preset` 65535, then
  -1), deleted (`ClearPreset`).
- **Codec:** main H.265 → H.264 through `PUT …/codec`, read back; the
  hub read the camera again (nothing left to switch), main came back on
  the new encoder, and a viewer offering only H.264 got main in H.264 (71
  frames in 5 s).
- **Snapshot:** `OPSNAP` in three packets, joined: the camera's picture
  byte for byte.
- **Reconnect:** the device dropped every session; the hub logged in
  again, asked for alarms again, and a person after it was an event.
- **Kit:** without a channel, `choose_channel` with 4 channels (`CAM01`…);
  channel 2 added (`CAM02`, codecs unknown until they play: a kit's
  network cameras aren't in its `Simplify.Encode`), online, playing
  (`channel=2` at its RTSP server).
- **Removal:** deleting the camera logged out of the device (`logouts`,
  no session left).

Not verified: any real Xiongmai camera or kit (see ADR 0057's list).
