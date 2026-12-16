# Arlo and Blink through their clouds (ADR 0065, 0066)

Neither brand has local video for anyone but its own apps; the hub signs
in to the account and plays live video through the maker's cloud only
once the owner turned it on for the camera, as with Ring (ADR 0061).
Everything here ran against fakes: **no real Arlo or Blink account,
device or token**, never the test camera, never a siren. Every
account, password, code, token and id below is made up.

## 1. Arlo: `arlo_qa.sh`

```
nix develop .#rust -c docs/qa/2026-10-22-arlo-blink/arlo_qa.sh <out>
```

- `camstead-arlo`'s `fake_arlo` (`--port 19210 --media-port 19211`):
  Arlo's sign-in (`owner@example.com`, `Fake-arlo-pass-1`, code `246810`)
  with its code by text and the trusted browser (a cookie turned over at
  each sign-in), a SmartHub with two cameras (Pro 3, Pro 4) and a
  doorbell on Wi-Fi alone, an MQTT broker over WebSocket that publishes a
  base station's events only to a session it was told to publish to in
  the last two minutes, `startStream` (an RTSP link only for Arlo's
  iPhone app's user agent), `activityState: idle`, the last pictures, and
  an RTSPS media server: ffmpeg's testsrc2 H.264 (320×180, 10 fps,
  `camstead_cloudkeys::testing`) and a 1 kHz AAC-LC tone
  (`camstead-media`'s `tone.aac`), behind the fake's own certificate
  authority (domain `arlo.test`; the link names `127.0.0.1`, as Arlo's
  name an address).
- A fresh hub built with `--features qa` (`CAMSTEAD_QA_ARLO_CLOUD`,
  `CAMSTEAD_QA_ARLO_CA`, `CAMSTEAD_QA_ARLO_DOMAIN`; a release build
  can't), `--no-cloud`, ports 19243 (API), 19253 (WebRTC), 19283
  (console). Live view is checked with headless Chrome on the hub's
  console (`?soak=<stream>&seconds=20&audio=1`), its last second's report.
- Its output is [`arlo_qa.txt`](arlo_qa.txt) (this branch, 2026-10-22):
  **0 failures**. Highlights:
  - Arlo asked for its code (`maker_code_needed`, sent to `***00`), a
    wrong code answered `maker_code_wrong`, the account listed 3 cameras
    (`kind` `account`, `Pro 3, Home Base`…), one code for the whole add,
    the hub became a trusted browser.
  - The database keeps the camera's login (`arlo1.…`), never the
    password in the clear (a `.dump` grep finds no password, code, token,
    cookie or link).
  - Before the opt-in: `409 cloud_video_off`, 0 frames at the console, no
    `startStream` asked.
  - "Not now", then on: 20 s soaks of sub and main: 198 frames each at
    320×180 (the pattern's 10 fps), `connected`, 992 sound packets each
    (the AAC tone made Opus by the hub), over RTSPS checked against the
    fake's authority and domain.
  - Arlo's one stream (sub and main shared it) stopped (`activityState:
    idle`) 49 s after the last soak: Chrome was killed, so the hub first
    waited for WebRTC to say the viewer was gone (as Ring's QA).
  - The base station was told to publish (3 times by then), no camera on
    Wi-Fi alone was ever pinged; a motion with a person arrived as
    `motion` and `person`, the doorbell's press as `visitor`, each within
    61 ms of the fake's message.
  - Arlo dropped the session: the hub signed in again with the trusted
    browser (no code; the cookie turned over, the newest stored 53 s
    later, at its next call to Arlo: snapshots need no token). Signed out
    in Arlo's app: `auth_failed`, no code sent by the hub itself; signed
    in again with a new code: online.
  - No password, code, token, cookie or stream link in the hub's log.

## 2. Blink: `blink_qa.sh`

```
nix develop .#rust -c docs/qa/2026-10-22-arlo-blink/blink_qa.sh <out>
```

- `camstead-blink`'s `fake_blink` (`--port 19220 --immis-port 19221
  --duration 15`): Blink's OAuth with PKCE (`owner@example.com`,
  `Fake-blink-pass-1`, PIN `135790`; the authorize page's cookie, the
  sign-in page's CSRF token, `412` for the PIN, the redirect's code, the
  token checked against the challenge, a UUID hardware id or `406`),
  refresh tokens that turn over, `tier_info`, the homescreen (network
  `Home` with a Sync Module, an Outdoor 4 and an XT2, a Mini, a Video
  Doorbell), clips, thumbnails, live-view commands with their status and
  done, and an immis server: TLS from the fake's own authority (domain
  `blink.test`, the link names `127.0.0.1`), the 122-byte login header
  checked (the connection and client id handed out, the serial), then
  MPEG-TS in framed messages with ffmpeg's testsrc2 H.264 and the AAC tone
  (`camstead_tapo::ts`'s muxer), pings every 3 s. Its views last 15 s
  (Blink's 5 minutes, shortened) so each soak crosses a view's end.
- A fresh hub built with `--features qa` (`CAMSTEAD_QA_BLINK_CLOUD`,
  `CAMSTEAD_QA_BLINK_CA`, `CAMSTEAD_QA_BLINK_DOMAIN`), `--no-cloud`, ports
  19244, 19254, 19284; headless Chrome soaks as for Arlo.
- Its output is [`blink_qa.txt`](blink_qa.txt) (on 6bcb18a plus the Blink
  work, 2026-10-22): **0 failures**. Highlights:
  - Blink asked for its PIN (`maker_code_needed`, `your phone`), a wrong
    PIN answered `maker_code_wrong`, the account listed 4 devices (`Outdoor
    4, Home`, `XT2, Home`, `Mini`, `Video Doorbell`), one PIN for the whole
    add, a UUID hardware id (no `406`), only the refresh token kept.
  - A snapshot was Blink's last thumbnail; no new thumbnail was ever asked
    (it would wake the camera).
  - Before the opt-in: `409 cloud_video_off`, 0 frames, no live view asked.
  - "Not now", then on: 20 s soaks of sub and main: 187 and 166 frames at
    320×180, `connected`, 933 and 830 sound packets; in each soak Blink
    ended a view and the hub started the next (4 views in all for the two
    soaks), with a gap (the concealed sound: 53 088 and 126 673 samples).
    The hub sent keepalives (8), latency reports (58) and pongs (19) and
    read the command (3 times); the server refused no login.
  - Once nobody watched: no view left 6.6 s after the soak, each command
    marked done.
  - A motion clip arrived as `motion` (5 s), the doorbell's press as
    `visitor` (28 s: the clips are read every 30 s).
  - Blink turned the token over and the hub stored the newest; revoked:
    `auth_failed`; signed in again with a new PIN: online.
  - No password, PIN, token, code, cookie or live-view link in the hub's
    log, nor in the clear in its database.

## 3. Tests

| Suite | What |
|---|---|
| `cargo test -p camstead-arlo` | unit: the kept login, lifetimes, the trust cookie, the device list, the stream link, MQTT packets and filters, events, the tracker, the fake media server; `tests/driver.rs`: a wrong password, the code (wrong, right), the listing, the kept login, the last picture, no stream before the opt-in, video and sound over RTSPS into the hub's own media source, the stream stopped after, main and sub on one stream, off again, motion through the base station's subscription, a doorbell press, the session renewed with the trusted browser, a restore and a camera moved from Phone only, signed out and in again, no secret in the logs; without Arlo's code (MFA off), Arlo's cloud down |
| `cargo test -p camstead-hub --test arlo` | the same through the hub's API: `maker_code_needed`/`maker_code_wrong`/`choose_channel`, `cloudVideo` `ask` → `off` (kept across a restart) → `on`, `409 cloud_video_off` for live view and recording, no stream registered while off, frames once on, Arlo's stream stopped after the viewer's `DELETE`, a person as an event, the newest login stored, off again while watched, signed out and `PUT …/password` with the code; Arlo's cloud down: offline, `maker_cloud_down` within 15 s, back online |
| `cargo test -p camstead-cloudkeys` | `session.rs` (nothing before the opt-in, one session for every hold, off ends it, a failed start held), `tls.rs` (domains, a certificate's names), `testing.rs` (the maker trust takes the authority's server by address and nothing else: another domain, the web's roots, another authority) |
| `cargo test -p camstead-blink` | unit: the kept login, the CSRF token, PKCE, regions by tier, where the PIN went, the homescreen, the live-view paths, the thumbnail's path (never another host), clips, the tracker, the immis link and login header byte by byte, the framing; `tests/driver.rs`: a wrong password, the PIN (wrong, right), the listing, the refresh token kept, the thumbnail (no new one asked), no live view before the opt-in, video and sound over immis into the hub's own media source with keepalives, latency reports, pongs and the command read, the view ended and marked done, main and sub on one view, off again, motion and a press from the clips, the token turned over, a restore and a camera moved from Phone only, revoked and signed in again, no secret in the logs; Blink ending its views and the hub starting the next, Blink's cloud down |
| `cargo test -p camstead-hub --test blink` | the same through the hub's API, as Arlo's |
| `fvm flutter test test/features/cameras/arlo_blink_sign_in_test.dart` | Arlo's two lines, its sign-in's note and password helper, the code, the account's cameras added; Blink's one line, no note or helper, the PIN, its four cameras; the first view's line for Blink only |
| `fvm flutter test test/goldens/arlo_blink_golden_test.dart` | `arlo_sign_in`, `blink_sign_in`, `blink_cloud_video_sheet` (Lagoon, Lagoon Night, Sunrise; 1× and 2× text; `app/test/goldens/goldens/linux/`) |

## 4. The app (demo mode, emulator-5628)

Add camera → Other camera → Arlo (its two lines: Cameras and doorbells,
Base station by HomeKit) → sign in (the line "Works without Arlo's cloud
through HomeKit", and "Kept on your hub, sent only to Arlo" by the
password) → Arlo's code → the account's three cameras; then Blink → sign
in (no note: its password isn't kept) → Blink's PIN → its four cameras;
then a Blink camera's first live view asks once with Blink's line, Turn on
plays it; an Arlo camera's first live view asks with Arlo's name, Not now
leaves the calm state. The demo hub answers as the contract says (no hub,
no account, no camera).

- **Device:** Android emulator `emulator-5628` (AVD `camstead_arloblink`,
  API 36 `google_apis` x86_64, Pixel 8 profile, `-gpu
  swiftshader_indirect -no-snapshot -no-audio`; it starts with
  `ANDROID_AVD_HOME=~/.config/.android/avd`), started for this run.
- **Build:** debug, this branch, `integration_test/arlo_blink_test.dart`.
  The bundled hub library was copied from another build; demo mode doesn't use it.
- **Result:** `All tests passed!` (89 s); its checks are in
  [`app_results.txt`](app_results.txt).
- **Theme:** Lagoon (the default), 1× text.
- **Captured with:** `tool/lock.sh emulator tool/capture_shots.sh
  emulator-5628 <out> integration_test/arlo_blink_test.dart` (from `app/`,
  inside `nix develop`); `adb exec-out screencap` on each `CAMSTEAD_SHOT`
  line.
- Goldens (Lagoon, Lagoon Night, Sunrise; 1× and 2× text):
  `app/test/goldens/goldens/linux/arlo_sign_in.png`, `blink_sign_in.png`,
  `blink_cloud_video_sheet.png`; `add_camera_brands.png` changed (Arlo has
  2 kinds).

| # | Screen | File |
|---|---|---|
| 1 | Arlo's two lines: the cloud sign-in, the base station by HomeKit | `app_01_arlo_lines.png` |
| 2 | Sign in to Arlo: the HomeKit line, where the password is kept | `app_02_arlo_sign_in.png` |
| 3 | Enter Arlo's code | `app_03_arlo_code.png` |
| 4 | The Arlo account's cameras: a base station's two, a doorbell | `app_04_arlo_cameras.png` |
| 5 | Sign in to Blink | `app_05_blink_sign_in.png` |
| 6 | Enter Blink's PIN | `app_06_blink_code.png` |
| 7 | The Blink account's cameras: a Sync Module's two, a Mini, a doorbell | `app_07_blink_cameras.png` |
| 8 | The cameras, with the Blink ones | `app_08_cameras.png` |
| 9 | Blink's first live view: "Video through Blink", "No Blink plan needed; 5 minutes a view" | `app_09_blink_first_view.png` |
| 10 | Turned on: the video plays | `app_10_blink_live.png` |
| 11 | Arlo's first live view: "Video through Arlo" | `app_11_arlo_first_view.png` |
| 12 | Not now: "Arlo video is off", Settings | `app_12_arlo_not_now.png` |

## Not verified

- A real Arlo account or device: Arlo's real replies beyond the
  references', its firewall's view of the hub, whether its media
  server's certificate chains to a public root and names an Arlo domain
  (if not, live view fails with a TLS error: the check isn't relaxed),
  the smart feed's real message, H.265 models, the base station's
  subscription's real lapse.
- A real Blink account or device: Blink's real replies beyond blinkpy's,
  whether its live-view servers' certificates come from a public
  authority and name a Blink domain (one client says they come from
  Blink's own: then live view fails, the check isn't relaxed), the clip
  `source` of a doorbell press, the audio codec (AAC assumed), accounts
  that ask for more verification after the token, the older cameras'
  RTSPS live view (refused as unsupported).
- Talk for either brand (not built), and the hub inside the app (Phone
  only) with either brand: the journey runs in demo mode, which doesn't
  use the bundled hub library (copied from main's build for the build to
  pass).
