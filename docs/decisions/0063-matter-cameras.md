# Matter cameras: the hub as one more admin

Date: 2026-10-22. Status: accepted; built against rs-matter's own camera
example and a fake. No real Matter camera tried yet.

## Context

Matter 1.5 (2025-11) added cameras: device types Camera (0x0142) and
Video Doorbell (0x0143), live video over WebRTC (the WebRTC Transport
Provider cluster, 0x0553) with H.264 and Opus mandatory, snapshots and
streams in Camera AV Stream Management (0x0551), motion zones in Zone
Management (0x0550). Few ship it yet (Aqara G350; Tapo C260, C560WS,
C660 and Ezviz C6c 4K certified mid-2026). Matter's multi-admin lets a
camera belong to several ecosystems at once, each with its own fabric.

## Decision

1. **One more admin, not a replacement.** The camera stays in the owner's
   Apple Home, Google Home or SmartThings. The owner shares it there
   ("pair with another app", which opens a commissioning window with a new
   passcode) and types the 11-digit code, or scans its QR code, in
   Camstead (the `matter` preset, `setupCode`; `matterCode` on the add).
2. **IP network only.** The camera is already on Wi-Fi or Ethernet: PASE
   over UDP, the hub's root certificate and the camera's NOC (AddNOC),
   then CASE over TCP (Matter's large-payload transport, which SDP needs),
   UDP when the camera has no TCP. No BLE or Thread commissioning, no
   Wi-Fi credentials. Without an address the hub finds the camera by the
   code's discriminator over mDNS (`_matterc._udp`, legacy unicast queries
   on its own LAN; it never binds 5353 or answers anyone).
3. **The hub's own fabric**, made on the first add: a self-signed P-256
   root (no intermediate), the hub's NOC and an IPK. Each camera keeps the
   fabric with its node ID and fabric index as its password (`matter1:…`,
   sealed with the phone's key in Phone only, carried by backups), so a
   restore, a move from Phone only and a restart need nothing else. The
   setup code is never kept or logged. Admin vendor ID: the first test
   vendor (0xFFF1), as Camstead has none of its own; the fabric is
   labelled "Camstead" on the camera.
4. **Video:** the hub makes the offer (`ProvideOffer`: H.264 and Opus to
   receive, its host candidate toward the camera, no STUN or TURN); the
   camera's answer, ICE candidates and end come to the hub's Camera
   Controller endpoint (the WebRTC Transport Requestor cluster). Media
   flows camera to hub on the LAN (str0m), into the media engine as the
   camera's frame source (ADR 0059), Opus as G.711. One session per
   camera, shared by every viewer and recording, opened only while
   someone watches or records (`CameraDriver::on_demand`) and ended
   (`EndSession`) 10 s after the last.
5. **Events** are read every second by event number (rs-matter 0.4.1's
   client establishes subscriptions but can't receive their reports):
   zones and occupancy as `motion`, a Video Doorbell's Generic Switch
   press as `visitor`. Snapshots with `CaptureSnapshot` where the camera
   has the Snapshot feature. No PTZ, talk, siren or light yet.
6. **Removal leaves the camera:** `RemoveFabric` for the hub's fabric
   (`CameraDriver::forget`), after `EndSession`; the other ecosystem's
   fabric stays.
7. **Built on rs-matter 0.4.1** (Apache-2.0) as a dependency, run on a
   thread of its own beside tokio: its commissioner, PASE and CASE
   initiators, generated cluster clients and the requestor cluster's
   types. A virtual camera ports its `webrtc_camera` example.

## Consequences

- **Device attestation isn't checked** (rs-matter 0.4.1 has no DCL check);
  the camera's own ecosystem checked it when the owner set it up.
- rs-matter 0.4.1 reuses a finished PASE session for the next camera at
  the same address (fixed upstream after 0.4.1): the PASE half runs on a
  throwaway node.
- Verified only against rs-matter's own camera example (video only) and
  the fake (sound, motion, a doorbell, a snapshot), in a private network
  namespace.
  Real cameras may need `VideoStreamAllocate` before `ProvideOffer`, may
  offer only `SolicitOffer`, may lack TCP; none of that is tried.
- A camera that can't be reached at removal keeps the hub's fabric: the
  owner removes "Camstead" in its other app.
- **iOS needs a patched nix** (2026-10-22): rs-matter turns on nix 0.31's
  `net`, whose `UtunIfname` and `KextControl` use `SYSPROTO_CONTROL`, which
  libc defines for macOS only, so `camstead-embed` didn't build for iOS.
  `hub/vendor/nix` limits them to macOS (`hub/vendor/README.md`); iOS build
  19 shipped without Matter in the iPhone app's own hub before the patch.
