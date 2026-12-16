# HomeKit cameras (ADR 0062), 2026-10-22

The hub pairs with HomeKit cameras itself (HAP on the LAN: mDNS, pair-setup
with the setup code, pair-verify, the encrypted session, SRTP streams into
the media engine's frame source, motion and doorbell events, talk into
the stream session). Checked
against two fake cameras, never a real accessory: **no pair-setup was sent
to anything on a real network**. The QA runs in a network namespace of
its own (`unshare -rn`: loopback and a dummy `qa0` with 10.77.0.1 for the
hub, .2 and .3 for the fakes), where nothing else can be seen or reached.

- **A. HAP-python's camera** (`fake_camera.py`): HAP-python 5.0.0 from
  nixpkgs, an implementation of HAP independent of the hub's (its SRP, its
  pairing, python-zeroconf's mDNS, its Camera RTP Stream Management), with
  ffmpeg 9.0.1 sending `testsrc2` (libx264) and a 1 kHz tone (libopus)
  over SRTP, a Motion Sensor service and a control port.
- **B. The hub's own fake** (`cargo run -p camstead-homekit --features
  fake --example fake_hap`), a doorbell with a speaker (it decodes the
  hub's sound and counts the tone's cycles), its responder on the mDNS
  group.

## Run

```sh
nix develop .#homekit-qa -c docs/qa/2026-10-22-homekit/homekit_qa.sh <out>
```

It builds the hub and the fake outside the namespace, then runs inside it:
the two fakes, a fresh hub (`--no-cloud`, `CAMSTEAD_BRAND_SCAN=off`), its
owner, and for each camera: discovery, a wrong setup code twice, the right
one (A: the QR payload HAP-python prints, `X-HM://…`), the stored password,
online, a snapshot, live view in headless Chrome (`--no-sandbox`: the
namespace's root) on the hub's console with sound, an event, removal.
B also talks: the hub's `live_probe` plays sub for 12 s and talks a 600 Hz
tone for 8 of them through the hub's talk path, as the app's Talk button
does, and the fake's speaker measures it.
`private/run/` keeps the logs (gitignored). `qa.txt` here is the run of
2026-10-22: **0 failures**.

| Check | A (HAP-python) | B (the hub's fake) |
|---|---|---|
| Found by multicast mDNS, its id, `paired: false` | ok | ok |
| A wrong code: `camera_auth_failed`, sent once then held | ok (HAP-python checked 1 SRP proof for 2 tries) | ok (1 wrong code seen for 2 tries) |
| Paired; the password kept is the pairing (`hk1.`, 120 characters), not the code | ok (the label's QR payload) | ok |
| Snapshot (`/resource`) | 17145-byte JPEG | (tests) |
| Live view, sub, 20 s (A) / 10 s (B), headless Chrome | 590 frames 640×360, 995 sound packets | 99 frames 320×180, 492 sound packets |
| Live view, main, 20 s | 610 frames 1920×1080, 989 sound packets | – |
| Sound | Opus 16 kHz from the camera, played as G.711 by the hub | Opus 16 kHz |
| Event | motion | a ring (`visitor`) |
| Receiver reports to the camera | – | 46, 1 keyframe request |
| Talk: a headless viewer (`live_probe`) talks a 600 Hz tone for 8 s through the hub's talk path | – (no speaker) | `POST` and `DELETE` 204, 400 Opus frames sent, 400 packets at the fake's speaker (Opus 16 kHz), a 599 Hz tone; nothing after the stop |
| Removal removes the hub's pairing | ok (`paired` false again) | ok (`controllers` 0) |
| No setup code or pairing in the hub's log | ok | ok |

## Screens

Goldens of the app's new screens (`flutter test`, Linux,
`test/goldens/homekit_golden_test.dart`; Lagoon, Lagoon Night, Sunrise at
1×, cut from the goldens, which also have 2×); demo data, no camera.

| # | Screen | File |
|---|---|---|
| 1 | Add camera: HomeKit cameras found, one still in Apple Home | `01_found.png` |
| 2 | The setup code step (scanner in place, code, name, Pair) | `02_setup_code.png` |
| 3 | A wrong setup code | `03_setup_code_wrong.png` |
| 4 | A camera still in Apple Home (`already_paired`) | `04_in_apple_home.png` |
| 5 | From the brand list: the address and the code | `05_by_address.png` |

## Also

- Tests: `cargo test -p camstead-homekit --features fake` (41 unit: SRP
  against the HAP specification's vectors, SRTP against RFC 3711's, TLV8,
  HTTP, mDNS, the setup fixture; 6 driver tests through the media engine's
  own source: pairing, a held code, streams main and sub with sound,
  events, a dropped connection, a restore with a stale port, a fresh hub
  refused, removal, a bridge's two doorbells, an accessory out of tries, a
  reset camera paired again, main and sub opened together, talk into a
  session and one of its own (a 1 kHz tone heard at 16 kHz, as Opus and as
  G.711); 1 log test), `cargo test -p camstead-hub --test homekit`
  (through the API, talk past the hub's rate check, a reset camera paired
  again with `PUT …/password`), `cd app && fvm flutter test
  test/features/cameras/homekit_test.dart` and the goldens.
- `make_setup_fixture.py` writes `contracts/fixtures/setup/homekit_setup_codes.json`
  from HAP-python's own setup payload code.

## Not verified

A real HomeKit camera (Eve, Logitech, Aqara, Netatmo, Arlo's base
station): MFi-authenticated pair-setup (`ff` 1) is sent as method 1 and
its certificate isn't checked; real cameras' RTCP expectations, H.264
profiles and AAC-ELD-only sound (video only) are untried. Talk is
checked against the hub's fake only (HAP-python's camera has no speaker):
its speaker decodes the hub's sound and measures the tone; no one has
heard it from a real camera.
