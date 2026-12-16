# QA: the native Dahua driver (2026-10-18)

ADR 0054, crate `hub/crates/camstead-dahua`. Text results only: no phone,
no camera, no images. **Never a real camera:** the test camera is a
Reolink, and nothing here has a Dahua, Amcrest or Lorex.

- **Machine:** the dev machine (NixOS), everything on loopback.
- **Build:** debug, from the commits on top of `a0bd5af` (main with H.265,
  ADR 0049, and ONVIF v2's codec switch, ADR 0051).
- **Camera:** the fake Dahua device from the crate's tests
  (`examples/fake_dahua.rs`, which includes `tests/fake/mod.rs`): Dahua's
  HTTP API as the V3.26 spec and the research notes describe it, behind
  HTTP Digest (MD5, `qop=auth`, nonce counts checked) with a lock after 3
  wrong logins. Made-up model, serial and names. Its main stream says
  H.265 2688×1520, its first extra stream H.264 640×360, a third MJPEG
  one switched off. Its RTSP port points at mediamtx
  (`nix shell nixpkgs#mediamtx`, v1.20.1) serving ffmpeg's `testsrc2`
  (H.264 640×360, 10 fps, a keyframe a second) at `/cam/realmonitor`;
  mediamtx ignores the query, so `channel=1&subtype=0` and `subtype=1` are
  the same picture.
- **Viewer:** headless Google Chrome on the hub console's `?soak=sub`
  (WebRTC through the hub's media engine).

## How to run

```sh
nix develop .#rust -c docs/qa/2026-10-18-dahua/dahua_qa.sh <out>
```

Ports: fake 18680, RTSP 18682 (RTP 18684/18685), hub 18690 (UDP 18691,
console 18692). Its data, logs and the test pattern's still go to
`private/run` (gitignored). It never calls `GET /v1/discovery` (the Reolink
driver would scan the home network) and never sounds the siren.

## Results

| # | Check | File | Result |
|---|---|---|---|
| 1 | The driver's unit tests (digest vectors incl. the HTTP API's own example and RFC 7616's, multipart framing and its quirks, event mapping, A-law, snapshot repairs, encoders) | `cargo test -p camstead-dahua --lib` | 30 passed |
| 2 | The driver against the fake device | `cargo test -p camstead-dahua --test driver` | 13 passed |
| 3 | A fresh hub, the fake and the test pattern | [results.txt](results.txt) | 30 checks, 0 failed |

What the hub run showed ([results.txt](results.txt)):

- **Login:** a wrong password, sent twice through `POST /v1/cameras`,
  reached the camera once (`failedLogins` 1, the second held by the
  driver); the right one then added it, and the camera ended the run with
  that one failed login. The hub log names the refusal and the 30-minute
  hold, never a password.
- **Adding:** without a brand; the hub's probe chose `dahua`. Model
  "Dahua IPC-HDW3849H-AS-PV", firmware `2.800.0000000.8.R`, main h265
  2688×1520, sub h264 640×360, PTZ with presets, siren, light, talk,
  privacy, detections motion / person / vehicle. Online at once, one event
  stream attached.
- **Live:** 122 frames in 12 s at 640×360 in headless Chrome, `connected`.
- **Events:** `SmartMotionHuman` Start/Stop became a person event of 3 s;
  a `CrossLineDetection` Pulse whose object is a `Vehicle` became a
  vehicle event (a 5 s moment).
- **PTZ:** a preset saved ("Gate", slot 1), renamed ("Front gate"), gone to
  (`GotoPreset 0 1` reached the camera), a move left and its stop, and
  the preset deleted; the camera had none left.
- **Codec (ADR 0051's route):** `capabilities.codecSwitch` true;
  `GET /v1/cameras/{id}/codec` listed the H.265 main (takes h264, h265)
  and the H.264 sub; `PUT {"codec":"h264"}` answered both H.264, the
  camera's `Encode` said H.264, and the hub read the camera again by
  itself (no switch left).
- **Snapshot:** 200 `image/jpeg`, 17 KB, a JPEG.
- **Reconnect:** the fake ended its event stream; the hub attached again
  (2 attaches, 1 live) and a person after it was an event too.

What the driver tests cover beyond the hub run: Basic for 2014–2015
firmware, a `403` refusal, cameras whose nonces are single use or go stale
(no failed login for either), a lock that holds the right password too
until it's over, the CGI switched off, a recorder's channels
(`choose_channel` with online states, one login, one shared event stream
filtered by `index`), heartbeats keeping a stream open and silence ending
it, Amcrest's `-- myboundary`, a doorbell press, PTZ codes and diagonals,
the light on and off, the siren only switched off, the lens mask, and talk:
8000 samples arrived as 8000 bytes of G.711 A-law in one
`Content-Length` upload with `Content-Type: Audio/G.711A`.

## Not verified

No real Dahua, Amcrest, Lorex, EmpireTech, IC Realtime or Imou hardware:
the lock's wording, which answer a refused login gets on current firmware,
the preset rename keeping its position, talk on a doorbell or camera,
`getCameraState` and events through a real recorder, H.265 from a real
Dahua (the test pattern is H.264), and the siren (never sounded).
