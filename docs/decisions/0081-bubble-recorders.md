# ESeeCloud and dvr163 devices, through their bubble stream

Date: 2026-10-23. Status: built.

## Context

Many white-label DVRs, NVRs and cameras (often JUAN boards) are watched
through the ESeeCloud or dvr163 apps. Their own stream, "bubble", is an
HTTP request (`/bubble/live?ch=&stream=`) followed by an XML description
of the inputs and binary frames: a plain-text login, a stream opened by
channel and stream, then H.264 or H.265 frames and G.711 A-law sound.
go2rtc reads it (`pkg/bubble`, MIT); the C file go2rtc cites carries no
licence. Some of these devices also answer RTSP or ONVIF, many don't, and
none of that is documented per model.

## Decision

1. **`camstead-bubble`, brand `bubble`**, after DoorBird in the hub and
   the hub inside the app, through the catalog's `eseecloud` preset
   (brand ESeeCloud, alias dvr163; admin by default). Never probed: port
   34567 is also Xiongmai's DVRIP, and the first bytes sent are a login.
2. **The login's one try** is the first session: on the port typed, else
   80, then 34567. A refusal is held 30 minutes for that device and
   login. The login goes in plain text, as the protocol has it, on the
   home network only (it has no other form).
3. **A recorder's inputs are channels** (the XML's `vin`), one at a time;
   a single input is a camera. Each stream (main 0, sub 1) is a session
   of its own, a frame source (ADR 0059), with its sound.
4. "Too many viewers" (kind 8) is told apart from a refused login and
   asked again twice, since a device counts a viewer that just left.
5. No events, pictures or PTZ: none are known over bubble.

## Consequences

- These devices play in Camstead without their maker's cloud: video
  (H.264 or H.265) and sound, every input of a recorder.
- Health comes from video alone; motion needs ONVIF where the device has
  it (a separate add).
- The timing of frames is the hub's clock (the frames' own tickets aren't
  relied on), and sound is timed by its samples.
- Ported from go2rtc's `pkg/bubble` (MIT). Checked against a fake only
  (`docs/qa/2026-10-23-bridges`). Unverified on a real device: the ports,
  an answer to the HTTP request other than `200`, sound other than A-law,
  whether a recorder sends other channels' frames on one session.
