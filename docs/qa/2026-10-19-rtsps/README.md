# RTSPS (2026-10-19)

ADR 0055. `rtsps://` cameras (RTSP over TLS: Wyze Cam v3 and Pan v3's
default, Bosch INTEOX from firmware 8.90, Bosch Smart Home, UniFi
Protect's 7441 links) play, record and talk like plain RTSP ones. The hub
does the TLS itself and hands retina a one-connection bridge on loopback.
The camera's certificate is pinned when it's added; another one is refused
before any login until the owner trusts it.

**Test patterns only.** No Wyze, UniFi or Bosch camera was used, and never
the test camera. mediamtx serves the patterns over TLS with a
throwaway self-signed certificate made by each run (`private/camera`,
gitignored), behind a digest login (`qa-rtsps` / `Tls-Pattern-1`, made
up). The hub ran with `CAMSTEAD_BRAND_SCAN=off`.

## Run it

```bash
nix develop .#rust -c docs/qa/2026-10-19-rtsps/rtsps_qa.sh camera start
nix develop .#rust -c docs/qa/2026-10-19-rtsps/rtsps_qa.sh hub docs/qa/2026-10-19-rtsps/hub
nix develop .#rust -c docs/qa/2026-10-19-rtsps/rtsps_qa.sh camera stop
```

`camera start` makes the certificate, starts mediamtx (RTSPS on :18931
for readers, plain RTSP on :18930 for the patterns publishing to it) and
four paths: `stream0` (H.264 1280×720 15 fps with AAC at 16 kHz),
`stream1` (H.264 640×360 10 fps), `h265` (H.265 1280×720 15 fps) and
`AbCdEf123` (a UniFi-style token path, no login). It ffprobes each over
RTSPS against the certificate. `camera new-cert` makes a new one and
starts mediamtx again (a reset camera); `camera password <pw>` changes the
login.

The whole output is in [`hub/qa.txt`](hub/qa.txt), and the hub's RTSPS
lines are in `hub/hub_rtsps.log`.

## Results (2026-10-21)

| # | Check | Result |
|---|---|---|
| 1 | The Wyze preset (`host:18931`: 322 is privileged here, so the port goes with the address and is tried as TLS first) | 201 in 53 ms, main H.264 1280×720 and sub 640×360, stored `rtsps://127.0.0.1:18931/stream0` |
| 2 | Its pin | the SHA-256 openssl gives for mediamtx's certificate |
| 3 | A headless WebRTC viewer (`live_probe`), 5 s each | sub 53 frames; main 54 frames at 15 fps |
| 4 | A pasted `rtsps://` link, H.265 main and H.264 sub | 201; main offering H.265: 53 H.265 frames at 15.6 fps; offering H.264 only: served from sub; sub 55 frames |
| 5 | Manual recordings over TLS (8 s asked; capture starts at the next keyframe) | H.265 1280×720, 116 frames, 7.73 s; the Wyze main H.264, 93 frames, 6.2 s, with the camera's AAC (97 frames at 16 kHz) |
| 6 | A UniFi link (`unifi-protect-link`) pasted with `?enableSrtp` | 201, stored `rtsps://127.0.0.1:18931/AbCdEf123` (no SRTP query), its viewer 42 frames |
| 7 | mediamtx restarted with a new certificate | every camera says `certificateChanged` with the old pin and the new offer; mediamtx saw no reader after the change (no login went out; its log: `tls: handshake failure`) |
| 8 | Live view meanwhile | `409 certificate_changed` |
| 9 | Accepting another fingerprint / the offered one | 409 / 200; all three cameras (one TLS server) online again 0.7–1.2 s later with the new pin, frames again |
| 10 | The password changed on the camera, mediamtx restarted | 2 refused logins in a minute, one per stream that connects (the two logged-in cameras' warm sub streams), each held: `login refused; next try in 30 min` |
| 11 | `PUT …/password` with the right one (3 s after mediamtx's file changed: sent at once, it raced mediamtx's reload and was refused) | 200, a fresh login over TLS with the pin, online 0.7 s later |
| 12 | The password in the hub's log / hub errors | 0 / 0 |

The numbers come from the run in `hub/qa.txt` (hub at 971d4f4 plus the
script's reload wait); another run differs in the milliseconds. The
viewer's first frame came 1.5–2 s after its answer on most streams: that
is `live_probe` (str0m as a receiver, see the hub's Traps), as in the plain
RTSP QA of 2026-10-18, not TLS.

## Tests

`cd hub && cargo test -p camstead-rtsps && cargo test -p camstead-rtsp -p camstead-media -p camstead-hub --test rtsps`
run the same against `camstead_rtsps::fake` (no mediamtx): retina through
the bridge for H.264 and H.265 with sound set up (so `RTP-Info` must name
both tracks), Digest checked against the camera's own URIs, keepalives and
the TEARDOWN after a session, a stranger on the loopback port refused, a
changed certificate refused and accepted, a 401 held, the driver's add and
pin, talk over TLS to the pinned certificate only, and the API (a pasted
link, the Wyze preset TLS then plain, UniFi TLS then plain, a recording,
the change, the owner's accept for every camera of one server, a restart
keeping the pin).

## The app

The camera's picture and tile say "Certificate changed", live view's
error reads the same, and the owner gets a banner, "Certificate changed /
Tap to check the new one", that asks "Trust new certificate?". Golden:
`app/test/goldens/goldens/linux/cameras_certificate_changed.png` (Lagoon,
Lagoon Night and Sunrise at 1× and 2× text, rendered by `make goldens`'s
test, no device). Widget tests: `app/test/features/cameras/camera_certificate_test.dart`.

## Not verified

- A real Wyze Cam v3 or Pan v3, UniFi Protect console or Bosch camera
  (their TLS versions and suites, Bosch's tunnel path over TLS, UniFi's
  answer without `?enableSrtp`, Wyze's `/stream0` without its trailing
  slash).
- Talk over RTSPS against anything but the fake camera.
- The app on a phone against an RTSPS camera (the flow ran in widget
  tests and the golden).
