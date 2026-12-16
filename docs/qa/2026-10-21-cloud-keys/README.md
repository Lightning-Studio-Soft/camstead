# Cameras whose keys come from the maker's cloud, 2026-10-21

ADR 0060: Xiaomi (miss over CS2) and eufy (eufy's P2P), each an opt-in,
checked end to end against fakes only. No camera, no phone, no maker's real
server: the fake Xiaomi cloud and miss camera (`camstead-xiaomi`'s
`fake_xiaomi`) and the fake eufy cloud and station (`camstead-eufy`'s
`fake_eufy`) speak the shapes of go2rtc's and eufy-sdk's code, with
made-up accounts, ids and keys, ffmpeg's `testsrc2` pattern (320×180,
10 fps, H.265) and a tone (Opus from the Xiaomi fake, AAC from eufy's). A
fresh hub is built with the `qa` feature, whose drivers take the fakes'
addresses from `CAMSTEAD_QA_XIAOMI_CLOUD` / `CAMSTEAD_QA_EUFY_CLOUD`
(release builds can't).

```sh
nix develop .#rust -c docs/qa/2026-10-21-cloud-keys/cloud_keys_qa.sh <out>
```

Live view is checked with the hub's headless WebRTC viewer
(`camstead-hub`'s `live_probe`, str0m), which now also counts the Opus
frames of the sound: headless Chrome on Linux can't decode H.265, so the
console's Chrome soak answers nothing for these streams. What arrived is
checked with ffprobe.

## Run of 2026-10-22 (the branch at 28315b5 with this folder's scripts)

| # | Check | Result |
|---|---|---|
| 1 | The catalog names a maker's cloud on exactly two presets | `xiaomi` (Xiaomi), `eufy-p2p` (eufy), each with its setup line |
| 2 | Xiaomi without the opt-in (`{}`, `makerCloud: false`) | `maker_cloud_off` both times; the fake cloud got 0 requests |
| 3 | A code check | `maker_code_needed` with `sentTo` `q***@example.com`; a wrong code asks again; the right one adds the camera in 156 ms, online 58 ms later |
| 4 | A wrong password, twice | `camera_auth_failed` twice; 1 login reached the fake cloud |
| 5 | Added with the opt-in | 95 ms; online after 60 ms; main and sub H.265 320×180 10 fps, sound on, no snapshot |
| 5 | Live view, sub, 15 s | 165 frames, 15 keyframes, 0 gaps, 11.0 fps; 750 Opus frames; ffprobe: hevc 320×180, 143 frames decoded |
| 5 | Live view, main, 15 s | 165 frames, 15 keyframes, 0 gaps; 748 Opus frames; ffprobe: hevc 320×180, 150 frames |
| 5 | Keys | 7 handed out: one per connection (two probes when added and one per connection after) |
| 6 | Xiaomi's servers down (502) while sub streams | still online 20 s later; a viewer joining then gets 57 frames and 250 Opus frames in 5 s |
| 6 | Adding while they're down | `maker_cloud_down` in 53 ms |
| 6 | The hub restarted while they're down | the camera offline in 14.6 s (the hub's usual 15 s), 4 refused bridge connections (503) logged |
| 6 | Xiaomi's servers back | online again in 3.4 s, by itself |
| 7 | eufy without the opt-in | `maker_cloud_off`; the fake eufy cloud saw no login (its request count rose by the count's own request only) |
| 7 | eufy with the opt-in | added in 505 ms as `T8410`, one stream (sub) H.265 320×180, sound on; online after 60 ms |
| 7 | eufy live view, sub, 15 s | 165 frames, 15 keyframes, 0 gaps; 752 Opus frames (AAC from the station); ffprobe: hevc 320×180, 144 frames |
| 7 | Adding while eufy's servers are down | `maker_cloud_down` in 52 ms |
| 8 | Secrets in the hub's log (120 lines) | none of the passwords, accounts, the code, `serviceToken` or `passToken` |

`failures: 0`. The full output is [qa.txt](qa.txt).

## Run of 2026-10-22: through the engine's frame source

Since 2026-10-22 the media engine opens these cameras' feeds itself,
through each camera's frame source (`camstead_cloudkeys::FeedFrames`, ADR
0059), and the loopback RTSP bridge is gone. The same script, unchanged
but for one log count, on the Tapo branch (`a11fecf` with the switch in
the working tree): `failures: 0`. Live view: Xiaomi sub and main 165
frames each, 15 keyframes, 0 gaps, 748 Opus frames; eufy sub 166 frames,
748 Opus frames; ffprobe hevc 320×180. Keys: 7, one per connection. With
Xiaomi's servers down, a stream already playing kept playing; the hub
restarted then showed the camera offline in 14.6 s (4 failed tries
logged, "the maker's servers didn't answer") and online 3.5 s after they
were back. The full output is
[qa-frame-source.txt](qa-frame-source.txt).

## Also checked

- `cargo test -p camstead-cloudkeys`: feeds through `FeedFrames` with the
  hub's own `camstead_media::Source` on the other end (H.264 with G.711
  8 kHz, H.265 with G.711 16 kHz, no sound, the stream the engine asked
  for, the maker refusing the login as a held `login refused`, its
  servers down on the backoff, an unsupported camera held 30 minutes),
  Opus to A-law, the test patterns. (Before 2026-10-22: the bridge's
  tests.)
- `cargo test -p camstead-xiaomi`: RC4 (RFC 6229, and OpenSSL's rc4-40),
  NaCl's `crypto_box_beforenm` vector, ChaCha20 (RFC 8439), CS2
  reassembly; against the fakes: nothing sent without the opt-in, live
  frames and sound over UDP and TCP, one login for refused passwords, the
  code check, the cloud down and back, a camera not in the account, a
  TUTK vendor refused, a camera that refuses the key, no secret in a log
  line (its own test binary).
- `cargo test -p camstead-eufy`: the same against eufy's fakes, a
  HomeBase's cameras as channels, a level-1 start without a level-2 key.
- `cargo test -p camstead-hub --test maker_cloud`: through the hub's API:
  the catalog, `maker_cloud_off` with nothing sent, the code check's two
  steps with `details.sentTo`, `maker_cloud_down`, `camera_auth_failed`,
  added and online from its video, the opt-in kept in `extra`, no
  password in an answer or the stored info, `already_added` without a
  second login, `PUT …/password` with the stored opt-in.
- The app: `test/features/cameras/maker_cloud_test.dart` (the cubit and the
  form: off by default, nothing sent while off, the code step, a refused
  code), goldens `add_camera_preset_maker_cloud.png` and
  `add_camera_preset_maker_code.png` (Lagoon, Lagoon Night, Sunrise at 1×
  and 2×) in `app/test/goldens/goldens/linux/`.

## Not verified

No real Xiaomi or eufy camera, and no real Xiaomi or eufy server: the
login flows, field names and media framing follow the references' code
(go2rtc's `pkg/xiaomi`, eufy-sdk) and were never answered by the makers.
In particular: Xiaomi's real login redirects and cookies, its regions'
device lists past one page, CS2 cameras' real timing, Opus at other
rates; eufy's live account API (eufy calls its own legacy API deprecated),
real level-2 key exchange, AAC-ELD, battery cameras waking.
