# A native Xiongmai driver over DVRIP

Date: 2026-10-21. Status: built.
Builds on ADR 0017 (camera code in the hub), 0024 (recorder channels),
0049 (H.265), 0051 (the shared codec switch) and 0052 (brand presets).

## Context

Xiongmai's boards run the white-label cameras and DVR/NVR kits behind the
XMEye, iCSee and NETSurveillance apps (Besder, Jooan, Hiseeu kits, Sricam,
Floureon, Anran, some Zosi and a hundred more). ONVIF on 8899 gives most
of them live view, but it hands out links with the login inside, rarely
has events, and does PTZ and the codec setting badly. Their own protocol,
DVRIP ("Sofia", TCP 34567), has all of it. Its framing and payloads are
public through python-dvr (OpenIPC, MIT) and go2rtc's `pkg/dvrip` (MIT).
The boards lock logins out after a few wrong ones, and the research found
unauthenticated requests counted as failures on some.

## Decision

1. **A crate of its own, `camstead-dvrip`, brand `xiongmai`,** registered
   after Hikvision and Dahua, before external drivers and ONVIF, in the
   hub and the hub inside the app. The `xiongmai` preset names it
   `native`. `probe` only connects to 34567 and closes: not a byte is
   sent. Discovery scans TCP 34567.
2. **One try per login.** The JSON login (`LOGIN_REQ2`, message 1000,
   `DVRIP-Web`, the Sofia hash of the password) is the first thing on a
   connection. `Ret` 106/203/204 is a refusal, held 30 minutes for that
   address, user and password (a new password is tried); 205–207 (locked,
   blacklisted) hold every login to the address and answer
   `LockedOut`. Nothing else is sent before a login.
3. **One session per device and login,** shared by a kit's channels:
   requests one at a time, each taking the next answer; keepalives every
   `AliveInterval`; a request without an answer in time, a failed
   keepalive or the connection closing ends it, and the next call logs in
   again (once more when the device says the session isn't logged in).
   The last camera to close logs out.
4. **Video stays RTSP** at Xiongmai's documented path,
   `/user=…&password=…&channel=N&stream=S.sdp?real_stream`, port from
   `NetWork.RTSP`. The link is built with `{user}`/`{pass}` and filled
   only in `stream_source` (ADR 0052's `link`); nothing stores or logs it,
   and the hub's RTSP source now takes the password out of every error it
   logs (retina can quote a link). `Simplify.Encode` gives codecs and
   sizes; an extra stream that's off leaves main as the only (`sub`) one.
5. **What DVRIP adds:** `SystemInfo` and `ChannelTitle` (a kit answers
   `choose_channel`; network channels' state from `NetWork.ChnStatus`);
   ADR 0051's codec switch (the device's own `Simplify.Encode` written
   back with only `Compression` changed, what each encoder takes from
   `EncodeCapability`'s mask, read back); snapshots by `OPSNAP` (one
   packet or several; a device that refuses it has none: the hub can't
   make a JPEG from video); PTZ by `OPPTZControl` (a direction with
   `Preset` 65535 runs until it comes with -1; `SetPreset`, `GotoPreset`,
   `ClearPreset` in 1–32, names in `Uart.PTZPreset`, spliced); alarms by
   `AlarmSet`: `VideoMotion` → motion, `HumanDetect` (and its spellings,
   faces) → person, vehicle and pet names from Xiongmai's function lists;
   Start until Stop (forgotten after 2 minutes without one), no status a
   5 s moment; `VideoBlind` (tampering) logged, as Dahua.

## Consequences

- XMEye and iCSee devices get people, presets, the H.265 switch and a
  kit's channels without ONVIF, and without the hub keeping a link with a
  password in it.
- Verified against a fake DVRIP device (header written out by hand, the
  Sofia hash checked, a lock, sessions that end without keepalives) and a
  fresh hub with test patterns behind the fake's RTSP path. **Not
  verified on any real Xiongmai hardware**, so unverified: the PTZ flags
  (`Uart.PTZ`'s protocol, `SystemFunction`'s `SupportPTZTour`),
  `Uart.PTZPreset`'s shape, `NetWork.RTSP`'s, the vehicle and pet event
  names, the lock codes, `OPSNAP` on recorders, RTSP sessions after the
  codec switch.
- Not done: talk (DVRIP's `OPTalk`, G.711), the XMEye cloud off
  (`NetWork.Nat`), video over DVRIP itself (`OPMonitor`) for boards with
  RTSP off, UDP 34569 discovery, the factory's hidden accounts.
