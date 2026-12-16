# GoPro cameras on the hub's USB or their own Wi-Fi

Date: 2026-10-23. Status: built.

## Context

go2rtc's `gopro` source (MIT) plays HERO9 to HERO12 cameras plugged into
its machine by USB: the camera is a network device at
`172.2X.1YZ.51:8080` (XYZ the serial's last digits), its Open GoPro HTTP
API takes no login there, and its webcam sends MPEG-TS over UDP to whoever
asked (port 8554 unless `port=` says otherwise). The same API answers on
the camera's own Wi-Fi access point (`10.5.5.9`). Open GoPro's
specification (read for facts: the repository isn't MIT as a whole since
2025-02) adds the preview stream (`/gopro/camera/stream/start`, H.265 on
HERO13) where the webcam isn't offered, `501` for a call the model
doesn't have, a keep-alive every 3 s, and `/gopro/camera/info` on HERO12
and later. Neither stream carries sound. The camera on the home network
(COHN, HERO12 and later) is provisioned over Bluetooth.

## Decision

1. **`camstead-gopro`, brand `gopro`, the `gopro` preset**, with a new
   catalog flag **`noLogin`**: the form asks for the address alone, and
   the hub takes an empty user for these brands (`NO_LOGIN_BRANDS`).
   Discovery finds a camera on USB from the hub's own address there;
   never probed otherwise.
2. **Adding**: `/gopro/webcam/status` (the check), the model, then a
   stream started once for the first picture: the webcam, else the
   preview (HERO9 to HERO11 over Wi-Fi, HERO13's `500`).
3. **Live video as a frame source, on demand**: streaming warms and drains
   the camera, so the hub opens it only while someone watches or records.
   go2rtc's sequence (stop, a UDP port bound, start), datagrams only from
   the camera's address, a keep-alive every 3 s, stopped when dropped. One
   stream: main and sub are the same.
4. **Only `api::USED`'s calls**: never the shutter, a setting, a preset or
   the camera's media. No pictures or events; the status read every 15 s
   is its presence (online).
5. **Not built**: COHN (Bluetooth provisioning), RTSP (`protocol=RTSP` on
   HERO12 and later, which needs the webcam started first).

## Consequences

- A GoPro becomes a live camera of the hub with no account or cloud,
  where the hub runs on a machine with USB (a Pi, a PC), or in Phone only
  on the phone's USB.
- Two GoPros on one hub need HERO11 or later (only they take `port=`).
- Wired USB Control must be off for the webcam (Open GoPro's FAQ).
- Checked against the fake only (`docs/qa/2026-10-23-more-sources`).
  Unverified on a real camera: that the stream goes to the asker's
  address, the webcam's state after a reconnect (GoPro's FAQ names a
  bug), the hub's firewall letting UDP 8554 in (the NixOS host blocks it
  unless opened).
