# ONVIF driver: other brands without code

Date: 2026-10-12. Status: built.

## Context

Phase 3's goal is that a non-Reolink camera works without code of its own.
Most IP cameras speak ONVIF Profile S, and many also Profile T (events). The
RTSP driver already plays any H.264 URL, but it can't find cameras, move
them, take pictures or report detections, and people have to know their
camera's URL.

## Decision

1. **A native `camstead-onvif` driver, brand `"onvif"`**, registered after
   Reolink and before RTSP. A Reolink camera stays on the Reolink driver
   (siren, light, settings); anything else that answers ONVIF gets this one.
2. **Only what the hub needs:**
   - device: information, capabilities;
   - media: profiles, stream and snapshot addresses (H.264 only, the largest
     is `main`, the smallest `sub`);
   - PTZ: continuous move, stop;
   - events: a pull point, so nothing has to reach the hub;
   - WS-Discovery to find cameras.
   Presets, imaging, audio back-channel and Profile G recordings come later.
3. **Written from the specification**, with no ONVIF library. The hub needs
   a dozen fixed envelopes, and cameras' quirks (below) need control over
   every request. The most active Rust client (`oxvif`, MIT) is six months
   old and at 0.17 after 17 releases (crates.io, 2026-10-12); we can switch
   if it settles. Answers are read with `roxmltree`. Login is WS-Security's
   PasswordDigest, signed with the camera's own clock (read first), and a
   pull point also gets WS-Addressing's `Action` and `To`.
4. **Detections are read from topic words.** Topics differ by brand, so
   `…/CellMotionDetector/Motion`, `…/PeopleDetect`, `…/VehicleDetect` and
   `…/DogCatDetect` map by the words each part starts with. A topic the hub
   can't place is ignored.
5. **Robust to slow cameras** (the E1 Pro while it streams):
   - one connection per SOAP call, because the E1 Pro misreads a second
     request on a kept connection;
   - a call that times out is asked again once;
   - snapshots keep their connection, follow one redirect by hand (logging
     in again) and get 25 s;
   - adding waits up to 45 s in the app.

## Consequences

- Any ONVIF camera with H.264 can be found, added, watched, recorded and
  moved, and can send motion and smart detections. Siren, light and camera
  settings stay Reolink's.
- Checked on one camera: the test E1 Pro, through ONVIF alone. Other
  brands' quirks will show up as people try them; each fix gets a fixture.
- WS-Discovery is multicast: a hub on another subnet (a VPN, a Docker
  bridge) finds nothing and has to be given the address.
