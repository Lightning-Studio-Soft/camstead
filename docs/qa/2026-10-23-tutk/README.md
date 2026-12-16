# TUTK cameras at home: Wyze and Xiaomi (ADR 0082)

`camstead-tutk` ports go2rtc's TUTK (MIT, at c245815) to Rust with a DTLS
1.2 of its own for the two suites the cameras use. Wyze cameras on DTLS
firmware play, sound and talk at home with their keys from Wyze's device
list; Xiaomi's miss runs over TUTK when Xiaomi's cloud names it.
Everything here ran against fakes, **in a private network namespace**:
no real Wyze or Xiaomi account, camera or network, no ThroughTek server,
never the test camera. Every UID, ENR, MAC, password and key below is
made up.

```
nix develop .#rust -c docs/qa/2026-10-23-tutk/tutk_qa.sh <out>
```

The script builds everything first (the hub with `--features qa`,
`live_probe`, `camstead-tutk`'s `dtls_peer`, the Wyze and Xiaomi fakes,
and the Go tool in [`interop/`](interop/main.go) with nixpkgs' Go; `GO=`
picks another), then re-runs itself under `unshare -rn` with only the
loopback and a dummy link: the hub at 10.77.0.1, the fake Wyze cameras at
10.77.0.11–13, the fake Xiaomi camera at 10.77.0.21. Ports: 19901–19902
(DTLS interop), 19910–19912 (the hub's API, WebRTC and console),
19920–19921 (the fake Wyze cloud and its cameras' controls), 19930–19933
(the fake Xiaomi clouds and CS2), 19940 (TUTK, `CAMSTEAD_QA_TUTK_PORT`),
19951–19952 (go2rtc's Xiaomi check).

## The interop tool (test-only, never shipped)

[`interop/`](interop/main.go) builds go2rtc and pion/dtls v3.0.10
**unchanged** (MIT) so the Rust port is checked against the code it was
ported from, not only against itself:

- `vectors <dir>`: go2rtc's `TransCodePartial`, `TransCodeBlob`,
  `XXTEADecrypt`, `XXTEADecryptVar`, `CalculateAuthKey`, `DerivePSK` and
  pion's PRF, key block, verify data and a record go2rtc's 0xCCAC cipher
  sealed, on fixed inputs: written as
  `hub/crates/camstead-tutk/tests/vectors/*.rs`, which the crate's tests
  assert. pion's `PHash` gives the published TLS 1.2 PRF vector.
- `dtls-server`, `dtls-client`: pion with go2rtc's configuration (0xCCAC
  with go2rtc's suite, or `TLS_PSK_WITH_AES_128_CBC_SHA256`, PSK from the
  ENR, identity `AUTHPWD_admin`, no extended master secret).
- `wyze`: go2rtc's `pkg/wyze` producer (IOTC, DTLS, AV login, K-auth,
  frames, `AddTrack` for talk) against a fake camera.
- `xiaomi`: go2rtc's `pkg/tutk` and `pkg/xiaomi/miss` client against the
  fake Xiaomi camera on TUTK.

It dials only 127.x and 10.77.x addresses.

## What ran

Its output is [`qa.txt`](qa.txt) (this branch's working tree before its
commits, 2026-10-23): **0 failures**.

1. **The crate and its DTLS.** `cargo test -p camstead-tutk`: 37 unit
   tests (go2rtc's vectors, pion's PRF and record, both suites with and
   without a cookie, lost datagrams, replays, tampering, fragments) and 4
   against the fake devices. This DTLS with pion's, both ways: the 0xCCAC
   client with pion's server; pion's 0xCCAC client with this server, with
   and without a HelloVerifyRequest; the same for the CBC suite. A wrong
   ENR never connects (a timeout, as the PSK's Finished doesn't decrypt).
2. **go2rtc's own clients against the fakes.** Its Wyze client played all
   three fake Wyze cameras (H.264 and their sound) and talked to them: the
   Cam v3 on the plain form with a DTLS cookie and 16-bit PCM (challenge
   status 3), the 2K Video Doorbell v2 on CC51 with µ-law (status 6; it
   asked frame size 3, 2K), the Video Doorbell with A-law and the older
   K10052 (status 1). Its TUTK and miss client played the fake Xiaomi
   camera (H.265 and A-law) on sessions 16 and 25.
3. **Wyze at home through a fresh hub.** The fake Wyze cloud's device list
   hands out the three cameras' UID, ENR, MAC, address and `dtls` 1: added
   with `localVideo` and `talk`, `cloudVideo` `ask`. 20 s soaks in headless
   Chrome with no yes: about 198 frames and 985–991 sound packets each, the
   Cam v3 on sub and main, both doorbells on main; Wyze's live view never
   asked (no `get-streams`, no Kinesis viewer). The resolution asked: 360p
   for sub, 1080p for the Cam v3's and the Video Doorbell's main, 2K for
   the Doorbell v2's. Talk: `live_probe` sent a 600 Hz tone as Opus for
   8 s through the hub's talk path; the camera's speaker heard 600 Hz
   (16-bit PCM at 16 kHz, from the hub's 8 kHz). The camera unplugged:
   no frames and nothing asked of Wyze while "Video through Wyze" was off;
   turned on: Wyze's Kinesis live view played (123 frames, 613 sound
   packets in a 20 s soak, its first seconds spent trying home); plugged
   back: home again, no new Kinesis viewer.
4. **Xiaomi's miss over TUTK through the hub.** The fake Xiaomi cloud names
   TUTK (vendor 1) and the UID; a key on every connect; 20 s soaks on sub
   and main with sound (198 and 199 frames, 992 and 994 sound packets;
   Opus as A-law). H.264 here, as headless Chrome
   doesn't play H.265; H.265 over TUTK is step 2's and the crate's tests'.
5. **Nothing secret** in the hub's log (no UID, ENR, auth key, Wyze password
   or API key, Mi password) or its database (no UID, ENR or auth key; the
   Mi account's password is a Xiaomi camera's password, as ADR 0060 keeps
   it).

## Not verified

A real Wyze or Xiaomi camera: their DTLS servers' curve and cookie, CC51's
HMAC on the camera's own packets, battery cameras asleep, how many sessions
a camera serves, a v4's AAC (no talk then), real firmware's answer to a
wrong challenge answer. The phone builds (no new native code).
