# Cameras whose keys come from the maker's cloud: an opt-in exception

Date: 2026-10-21. Status: accepted. An exception to rules 1 and 2, like ADR 0012's
(Reolink's P2P, never built: ADR 0018). Builds on ADR 0017, 0044, 0049.

## Context

Some cameras stream on the home network but only after the maker's cloud
hands out the keys: Xiaomi's "miss" (a signed key on **every** connect),
eufy's P2P-only cameras (the station's P2P id and keys from eufy's account
API), Wyze's older models (TUTK: a UID and `enr` key from Wyze's API).
Rule 2 keeps cameras on the LAN; rule 1 wants everything local to work
without the internet.

## Decision

1. **Off by default, per camera, opt-in when adding.** A catalog preset
   with `makerCloud` names the maker. The add form asks for the maker
   account's email and password and shows a switch, off, labelled in one
   line ("Uses Xiaomi's servers to connect"). Without it the hub answers
   `maker_cloud_off` before anything is sent, and a stored camera without
   it never connects. The choice is kept with the camera
   (`extra.makerCloud`) and moves with it to a hub; removing the camera
   turns it off.
2. **Only the account login goes to the maker, only to its login and key
   endpoints** (constants in each driver; tests and a `qa` build feature
   point them at fakes; release builds can't; a redirect elsewhere isn't
   followed). Back come a session, the camera's ids and its keys. **Video
   and sound stay on the home network:** the hub reaches the camera's LAN
   address only, never the maker's lookup or relay servers; a camera only
   a relay reaches isn't reached.
3. **Secrets:** the account's password is the camera's password (sealed in
   Phone only, ADR 0044), its email the user. Sessions and keys live in
   memory only. None is logged; errors are scrubbed.
4. **The maker's login is tried once:** a refusal is held 30 minutes per
   account and password (`camera_auth_failed`). A code check answers
   `maker_code_needed` with where it went (`details.sentTo`); the same add
   with `makerCode` finishes it. A captcha answers `maker_captcha` (not
   built). eufy routes accounts by `country` (the phone's region).
5. **The maker's cloud down:** adding answers `maker_cloud_down` within
   about 20 s; a stored camera's connection fails within 10 s, it shows
   Offline after the hub's usual 15 s and retries on the usual backoff. A
   stream already playing keeps playing.
6. **With a hub and in Phone only.** The drivers give frames
   (`camstead-cloudkeys`' `Feed`); since 2026-10-22 the media engine opens
   them itself, through each camera's frame source (`FeedFrames`, ADR 0059),
   in place of the first loopback RTSP bridge.
7. **Built:** `camstead-xiaomi` (go2rtc's `pkg/xiaomi`, MIT): CS2
   cameras, H.265/H.264, G.711, Opus as G.711. `camstead-eufy` (eufy-sdk,
   Apache-2.0): cameras and HomeBases (their cameras as channels), the
   local lookup only, H.264/H.265 and AAC. **Not built: Wyze TUTK.**
   go2rtc has an open TUTK (MIT, pure Go), but it needs DTLS 1.2 with an
   ECDHE-PSK ChaCha20 suite (0xCCAC) no Rust library offers, a Wyze
   developer API key, and Wyze turned TUTK off on new v4 firmware; Cam v3
   and Pan v3 work through Wyze's own RTSP (the `wyze` preset).

## Consequences

- Xiaomi cameras need the internet on every connect: rule 1 doesn't hold
  for them, which the switch says before anything is sent.
- The maker sees the account log in, from the home's address. A eufy
  login ends the eufy app's session on that account: the setup line says
  to use a second account shared from the owner's.
- No events, snapshots, PTZ or talk for either yet. A login that wants a
  code after a restart shows the camera's login failed until it's added
  again.
- Verified against fakes shaped from the references' code, not real
  cameras.
- *2026-10-23:* Wyze's and Xiaomi's TUTK are built, with DTLS of our own
  (ADR 0082).
