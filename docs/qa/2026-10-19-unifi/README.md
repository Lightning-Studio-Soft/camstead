# QA: the UniFi Protect driver (2026-10-19)

ADR 0056, crate `hub/crates/camstead-unifi`. Text results only: no phone,
no console, no images (the form's goldens are in `app/test/goldens`).
**Never a real console or camera:** nothing here has UniFi hardware, and
the test camera is a Reolink.

- **Machine:** the dev machine (NixOS), everything on loopback.
- **Build:** debug, the branch's commits merged with main at `6217ffb`.
- **Console:** the fake Protect console from the crate's tests
  (`examples/fake_protect.rs`, which includes `tests/fake/mod.rs`): the
  official Integration API (`/proxy/protect/integration/v1`) as Ubiquiti's
  OpenAPI document 7.3.70 describes it, behind `X-API-KEY`, over HTTPS
  with a certificate made for each run, with its events and devices
  WebSockets and Protect's rate limit (10 a second, `429` past it). Its
  frames follow uiprotect's recordings (MIT). Two made-up cameras: a
  "UVC G4 Bullet" ("Driveway": person, vehicle, animal, baby cry; RTSP
  off) and a "UVC G4 Doorbell Pro" ("Front door": person, package, a
  speaker; only its high stream on). The links it hands out name another
  address (`192.0.2.10`, as a console on several networks does).
- **Streams:** mediamtx (`nix shell nixpkgs#mediamtx`) on 7447, Protect's
  plain RTSP port, serving ffmpeg's `testsrc2` (H.264 640×360, 10 fps, a
  keyframe a second) at the four aliases.
- **Viewers:** the hub's `live_probe` (a headless WebRTC client, str0m)
  on each camera, and headless Chrome on the hub console's `?soak=sub`.

## How to run

```sh
nix develop .#rust -c docs/qa/2026-10-19-unifi/unifi_qa.sh <out>
```

Ports: console 18700, RTSP 7447 (RTP 18704/18705), hub 18710 (UDP 18711,
console 18712); 7447 must be free (the script says so). Data, logs and the
test pattern's still go to `private/run` (gitignored). It runs the hub
with `CAMSTEAD_BRAND_SCAN=off`, never calls `GET /v1/discovery`, never
sounds anything.

## Results

| # | Check | File | Result |
|---|---|---|---|
| 1 | The driver's unit tests (pinning, the key guard, addresses, the API's shapes, event and capability mapping, the frames and the tracker, links, Opus RTP) | `cargo test -p camstead-unifi --lib` | 20 passed |
| 2 | The driver against the fake console (channels, links turned on and played at the console's address, the key's one try, events, a ring, one feed and its reconnect, a camera leaving, a restore, another certificate refused, rotated links, snapshots, presets, talk-back, the rate) | `cargo test -p camstead-unifi --test driver` | 13 passed |
| 3 | The hub's preset path (choose_channel, each channel by brand, already added, a refused key) | `cargo test -p camstead-hub --test presets unifi` | 1 passed |
| 4 | The app: the API key form, the channel picker's adds by brand, the fixtures | `fvm flutter test test/features/cameras/brand_presets_test.dart test/contracts/hub_fixtures_test.dart` | passed (in `make check`) |
| 5 | A fresh hub, the fake console and the test patterns | [results.txt](results.txt) | 24 checks, 0 failed |

What the hub run showed ([results.txt](results.txt)):

- **The key:** a wrong one, sent twice through the `unifi-protect` preset,
  reached the console once (`refused` 1; the second was answered by the
  driver's guard); the hub answered `camera_auth_failed` both times.
- **Adding:** the preset with the right key answered `choose_channel`
  (`nvr` "Home console", UCG-Max, two cameras, both online, with their
  kinds and talk). Each was then added with `brand: unifi` and its
  channel, as the app does; the console was asked to turn on the Bullet's
  high and medium streams and the doorbell's medium one, once. Both came
  online at once, with one events and one devices socket for the two. The
  listing then says both are added.
- **Live:** 60–70 frames in 6 s at each camera's sub stream through the
  headless WebRTC client, about 100 decoded in 10 s in headless Chrome
  (640×360, connected), played from `rtsp://127.0.0.1:7447/<alias>`
  although the console's links named `192.0.2.10`.
- **Events:** a `smartDetectZone` with a person, then its `end`, became a
  person event; a `ring` became a visitor event on the doorbell only.
- **Snapshot:** the console's JPEG through `GET …/snapshot?stream=main`.
- **Reconnect:** the console closed both sockets; the hub opened them
  again (`eventOpens` 2, one live) and the next person was an event.
- **A camera leaving:** the doorbell `DISCONNECTED` in Protect ended its
  stream ("Protect: the camera left"); back `CONNECTED`, its rings were
  events again within seconds.
- **Secrets:** no API key and no alias anywhere in the hub's log, and none
  in the cameras' stored details (`info_json`); the key is the camera's
  password, stored as any camera password is. No `429` from the console.

## Not verified

A real console and real cameras: whether Protect's RTSP on 7447 answers
the aliases as mediamtx does, the exact frames a real console sends, PTZ
slot numbers on a G4 or G5 PTZ, talk-back reaching a speaker, a console
whose certificate is replaced, and Protect versions before 7.3.
