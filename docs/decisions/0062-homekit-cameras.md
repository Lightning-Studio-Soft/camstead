# HomeKit cameras, paired by the hub

Date: 2026-10-22. Status: accepted; built against two fakes, no real HomeKit
camera tried yet. Local only: rules 1 and 2 hold.

## Context

Many cameras speak only Apple's HomeKit Accessory Protocol (HAP) on the
LAN, or speak it besides a cloud: Eve Cam, Logitech Circle View, Aqara
G2H/G3/G4 (HomeKit only, research tier C), Netatmo, ecobee, Onvis, Arlo
through its base station (a HAP bridge). HAP video is local (SRTP from the
camera), but a HAP accessory pairs with one controller pairing domain: in
Apple Home, it refuses everyone else until it's removed from Home or reset.

## Decision

1. **The hub is the accessory's controller.** Brand `homekit`
   (`camstead-homekit`), added by brand or a `setupCode` preset
   (`homekit`, and a HomeKit line under Eve, Logitech, Netatmo, ecobee,
   Arlo and Aqara), never by probing. Discovery is mDNS `_hap._tcp`
   (category 17 camera, 18 doorbell, a bridge named for cameras): its id
   (`deviceId`, sent back as the user name) and whether it's paired
   (`paired`: "Remove it from Apple Home first").
2. **Pairing with the setup code**, typed (8 digits) or scanned from the
   label's QR code (`X-HM://`, read by the app and the hub alike,
   `contracts/fixtures/setup/homekit_setup_codes.json`): pair-setup
   (SRP-6a 3072/SHA-512, Ed25519 long-term keys under ChaCha20-Poly1305),
   then pair-verify (X25519) on every connection. A refused code is sent
   once, then held 30 minutes per accessory; the accessory's own backoff
   and "no more tries" are held as it says. An accessory still in Apple
   Home answers `409 already_paired`.
3. **What's kept:** the hub's controller id and Ed25519 seed (made per
   accessory) and the accessory's id and pinned public key, as the camera's
   password (`hk1.`, 120 characters, sealed in Phone only, ADR 0044),
   through `extra[KEEP_AS_PASSWORD]`; the code itself is never kept.
   Moving from Phone only to a hub takes the pairing along. A reset camera
   is paired again by giving its code (`PUT …/password`). Removing the
   last camera of an accessory removes the hub's pairing from it
   (`CameraDriver::forget`, shared with Matter's ADR 0063; never on a
   restart).
4. **One encrypted connection per accessory** carries events (Motion
   Detected → `motion`; a doorbell's Programmable Switch Event → a 5 s
   `visitor`), snapshots (`/resource`) and streams; a bridge's cameras are
   its channels and share it. When it fails, the accessory is found again
   by its id (HAP accessories change port, and address, when they restart).
5. **Streams** through the Camera RTP Stream Management service, as the
   camera's own frame source (ADR 0059, through ADR 0060's feed): each
   stream the engine opens is one HAP stream session (fresh SRTP keys,
   H.264 at the size asked: main up to 1080p, sub up to 640 wide), ended
   when the engine drops it; receiver reports and a keyframe request back.
   Sound: G.711 as it comes, Opus made G.711 at 16 kHz (as Ring's); a
   camera offering only AAC-ELD streams video only (no decoder here).
6. **Talk** goes into the camera's newest stream session (HAP takes the
   controller's sound only inside one), Opus or G.711 as the session
   agreed, on cameras with a Speaker service; with nobody watching, talk
   opens a session of its own. **Not built:** HomeKit Secure Video's
   recording stream, cameras over HAP on BLE or Thread.

## Consequences

- An owner who wants both Apple Home and Camstead can't have both on the
  same accessory: HAP lets an admin controller add another (add-pairing),
  but Apple Home doesn't offer it, so in practice the camera leaves Home.
- Facts from Apple's HAP specification (non-commercial version, for facts
  only), go2rtc `pkg/hap` and `pkg/homekit` (MIT), HAP-python and
  HAP-NodeJS (Apache-2.0), HomeKitADK (Apache-2.0; its SRP test vectors);
  attribution in NOTICE.
- Verified against HAP-python (an independent implementation, with
  ffmpeg's SRTP) and the hub's own fake, in a network namespace of the QA's
  own (`docs/qa/2026-10-22-homekit`); not yet against a real HomeKit camera.
