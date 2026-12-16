# A native Hikvision driver (2026-10-18)

ADR 0053. The Hikvision driver (`hub/crates/camstead-hikvision`, brand
`hikvision`) speaks ISAPI to Hikvision cameras and NVRs and the OEM lines
on their firmware. **No real Hikvision was used** (there is none here):
the checks run against a fake ISAPI device built from the documentation's
shapes (`hub/crates/camstead-hikvision/tests/fake`, fixtures in
`tests/fixtures`, no real serials or MACs) in front of a test pattern. The
the test E1 Pro was not touched, and nothing sounds anything. No screen
changed, so there are no screenshots: Hikvision cameras use the existing
screens through their capabilities.

## How it was checked

| # | What | Command | Result |
|---|---|---|---|
| 1 | Unit tests: Digest against RFC 7616's vectors (MD5, SHA-256), challenges, the lock read from `userCheck`, the certificate pin, the `Guard` (a refused login held, a lock for the device's time), `ResponseStatus`, deviceInfo, capabilities, ports, NVR channels, streams and the codec switch's splice (byte for byte), alerts to kinds, the multipart scanner (whole, byte by byte, in chunks, a picture split across reads, framing that disagrees, JSON parts), staleness, PTZ capabilities and presets, G.711, the light, privacy masks, event triggers | `cd hub && cargo test -p camstead-hikvision --lib` | 39 passed |
| 2 | The driver against the fake device (camera and NVR, HTTP and HTTPS, Digest MD5 and SHA-256, Basic) | `cargo test -p camstead-hikvision --test driver` | 14 passed |
| 3 | A fresh hub with the fake device in front of a test pattern | `nix develop .#rust -c docs/qa/2026-10-18-hikvision/hikvision_qa.sh <out>` | [`results/qa.txt`](results/qa.txt): 28 passed, 0 failed |
| 4 | Everything in the hub workspace | `cd hub && make check` | fmt, clippy `-D warnings`, 882 tests passed (3 ignored), the Python sample's 4 |
| 5 | The crate for 32-bit ARM (the hub inside the app) | `cargo ndk -t armeabi-v7a --platform 26 clippy --profile embed -p camstead-hikvision -- -D warnings` (in `nix develop`) | no warnings. The whole `camstead-embed` stopped at `opusic-sys`'s CMake here, before any Camstead crate |

### The driver tests (2)

| Test | What it shows |
|---|---|
| `a_camera_over_https_is_read_whole_and_its_certificate_pinned` | name, model ("Hikvision DS-2CD2387G2-LU"), firmware with its build, serial; main H.265 3840×2160 at 20 fps, sub H.264; PTZ with presets, talk, light, privacy, the codec switch; motion, person, vehicle; `extra.pin` = the device's SHA-256; RTSP from `adminAccesses`; "Notify Surveillance Center" added to two triggers (motion had it), only when added |
| `a_restored_camera_refuses_another_certificate` | a restore with another pin answers "the camera's HTTPS certificate changed…"; with its own it works without asking first |
| `plain_http_with_sha256_digest_and_https_with_basic` | both logins; no pin over HTTP |
| `a_wrong_password_is_sent_once_and_held` | a refused connect sent one login; a driver restored with that password by the same factory sends none (snapshots, events, PTZ, a network change); after the hold (shortened to 0.8 s) one more try; another password is tried at once; an empty password sends no request at all |
| `the_lock_is_read_from_the_reply_and_respected` | the second wrong password locks: `LockedOut(Some(1800))`, "about 30 min left"; the right password is then held by the hub for the device's time; a new factory (a hub restart) sees the lock in the device's challenge and sends nothing; after the lock lifts it works |
| `an_nvr_lists_its_channels_and_shares_one_connection` | `ChooseChannel` with Driveway (online) and Garden (offline) and their models; channel 0 and 1 added on one `Device`, streams `101` and `202`, snapshots through the NVR's proxy, a missing channel refused; one alert stream for both, each channel seeing its own alerts, a legacy `channelID` 34 as channel 2 |
| `a_person_walking_past_becomes_detections_that_end` | motion, then motion and person, then clear; tampering left out; a region entrance as motion, ended 5 s after its only post |
| `the_alert_stream_reconnects_by_itself` | the device drops the stream; a second one opens and the same subscription carries on; an old device's `/Event/notification/alertStream` |
| `the_owner_switches_the_main_stream_to_h264_and_it_is_read_back` | `video_codec` shows main H.265 (can send H.264), sub H.264; a switch read back over the encoder's lag (≥ 4 reads), `videoCodecType` H.264 with Smart Codec off and `GovLength` as it was; sub not written; then nothing left to switch |
| `ptz_moves_and_a_preset_round_trip` | moves at the hub's speeds, the position, two presets saved, gone to, one renamed (its position kept: the camera went there first), one deleted; 272 usable of 300; preset 94 (a dome's reboot) refused without a request; no guard |
| `talk_sends_g711_to_the_speaker` | 8 kHz, the bytes at the speaker are µ-law of what was sent, closed after; a session left open is closed first |
| `the_white_light_and_privacy_mode` | white light on at 80, off back to the mode the camera had; privacy on (a mask over the 704×576 picture), off (the owner's own mask kept); no siren |
| `probe_recognises_hikvision_without_a_login` | HTTP and HTTPS recognised with no login sent; another brand's 401 and a closed port aren't |
| `a_new_password_is_checked_with_a_connection_of_its_own` | the running client refused once and stays refused; `check_login` with the new password reads the serial |

### Through a fresh hub (3)

The camera: mediamtx with ffmpeg test patterns at `/Streaming/Channels/101`
(H.265 1280×720) and `/102` (H.264 640×360), and `fake_isapi` on
127.0.0.1:18970 (HTTP) and 18971 (HTTPS), saying RTSP is mediamtx's port.
The hub: home only, no cloud, paired with curl.

| # | Check | Result |
|---|---|---|
| 3 | No brand, a wrong password | `camera_auth_failed`; the probe chose Hikvision ("refused the login; not trying it again for a while" in the hub log), the device saw one wrong login |
| 4 | Added as `hikvision` over HTTPS | model, firmware; PTZ with presets, talk, light, privacy, `codecSwitch`; motion, person, vehicle; online, the sub stream pulled; two linkages added |
| 5 | Headless Chrome on the hub console (`?soak=sub`) | 127 frames in 12 s at 640×360 |
| 6 | `POST /qa/person?seconds=4` on the device | a person and a motion event, ended 4 s later when the alerts said so |
| 7 | The device drops the alert stream | a new one within the reconnect wait; the next person is a new event; the camera stayed online |
| 8 | Snapshot | the device's JPEG |
| 9 | Presets through the API | saved at the fake's position, moved, saved again, gone to (back at the first position), renamed (position kept), deleted |
| 10 | `GET`/`PUT /v1/cameras/{id}/codec` | main H.265 (can send H.264), switched and read back; the camera read again: both streams H.264, `codecSwitch` gone (the test pattern's main was restarted in H.264, as a camera's encoder would) |
| 11 | Light and privacy | on at 70, off; privacy then online |
| 12 | A hub restart | online from what was saved (pin included), streaming, a new alert stream, events |
| 13 | Logs and the device | no password in the hub's logs; still the one wrong login of step 3 |
| 14 | Removal | `204` |

[`results/hub_hikvision.log`](results/hub_hikvision.log) has the driver's
own lines from that run.

## What isn't verified

- **Any real Hikvision camera or NVR.** The fake device follows Hikvision's
  ISAPI documentation, the open-source references and the brand research;
  a real firmware may spell fields otherwise. Most likely to differ: the
  401 body (`userCheck` fields), the supplement light's modes, the privacy
  mask's coordinate space and slot count, NVR PTZ and per-channel
  capabilities, a doorbell's event type, two-way audio's `sessionId`.
  Needed: a G2 AcuSense camera, a PTZ dome and a small NVR.
- **H.265 live view at HD** through a browser (headless Chrome only played
  the sub stream); the media engine's H.265 path is ADR 0049's.
- **Two-way audio from a phone**: only the driver's side (the fake speaker
  got the expected µ-law bytes).
- **RTSP after a password change on the camera** on a real Hikvision: the
  media engine now waits 30 minutes after a refused RTSP login (751f12c),
  as the driver's `Guard` does for ISAPI; whether the device counts both
  toward one lock isn't known.
