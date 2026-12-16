# Ivideon through its cloud (2026-10-23)

ADR 0101 (Ivideon). The hub's `ivideon` driver against a fake of our own
(`--features fake`) with test patterns; never a real Ivideon account,
call with credentials, camera, or the test camera. SwitchBot was
re-checked from documents only (ADR 0097): nothing to run.

The script builds the fake and a `qa` hub (`--no-cloud`, Ivideon's
addresses from `CAMSTEAD_QA_IVIDEON_CLOUD`), pairs an owner, and keeps its
logs in `private/` here (gitignored). It uses
`../2026-10-17-hub-recording/lib.sh` and the hub console's soak in
headless Chrome (`SOAK_SECS`, 20 s by default). On this machine run it
with `CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0` to keep `hub/target`
small. The results' first line names the commit as it was before the
branch was rebased onto main; the trees are those of the commits named
below.

This folder held a second maker's QA too until the owner removed that
integration (`docs/decisions/0101-ivideon-cameras.md`); its script, results and
screenshots went with it.

## Ivideon

```text
nix develop .#rust -c docs/qa/2026-10-23-ivideon/ivideon_qa.sh <out>
```

Ports: the fake 20350, the hub 20365 (UDP 20366, console 20367).

The fake Ivideon (`fake_ivideon`): the token endpoint's password grant
and refresh for the web app's `web-client` only (`owner@example.com` /
`Fake-ivideon-pass-1`, made up), refreshes turning tokens over,
`servers?op=FIND` (Shop: "Shop floor" with sound and "Back room"; Home:
"Porch", offline), `live_stream` handing out single-use WebSocket keys,
the WebSocket's fMP4 (`stream-init`, `fragment`, binary fragments) with
the test pattern and an AAC tone, previews.

What the run checks: (1) a wrong password: `camera_auth_failed`, sent to
Ivideon once, then refused by the hub itself; (2) the password: three
cameras to choose, the porch offline; (3) two added from one sign-in,
only a kept login (`iv1.`) as their password; (4) online, the live
preview as the picture, no live stream asked; (5) no video before the
owner's yes; (6) 20 s soaks of main and sub with sound, one live stream
for both, the account's token on it, the stream ended once nobody
watches; (7) revoked: `auth_failed`, the password given again for one
camera brings both back with the new login, the owner's answer kept;
(8) nothing secret in the hub's log or in the clear in its database, only
the web app's client at the token endpoint.

Result, 2026-10-23 on a413445b with the other maker's integration
removed (the working tree before that removal's commit;
`results-ivideon.txt`): 20 ok, 0 failed. The shop floor's last second of
each soak: 198 frames at 320×180 and 992 AAC packets on main, 199 frames
and 995 packets on sub, from one live stream with the account's token on
it; the stream ended 51 s after the soaks (the killed viewer's WebRTC
timeout first); revoked to `auth_failed` in 46 s. The runs before, on
83d15194 and on the Ivideon branch, were the same: 20 ok, 0 failed.

## The app's journey (demo mode)

```text
cd app && tool/lock.sh emulator tool/capture_shots.sh <device> <out> integration_test/ivideon_test.dart
```

Device: emulator-5664 (AVD `camstead_ivideon_api36`, API 36 google_apis
x86_64, Pixel 8), a debug build in demo mode with the hub library built
from the same tree (x86_64 only), the default theme (Lagoon); frames by
`capture_shots.sh` (the integration test's screenshots). Demo account:
`DemoIvideon` (any password but `wrong`). Result (`app/results.txt`):
`00:41 +1: All tests passed!`.

| # | Screen | File |
|---|---|---|
| 1 | Ivideon's sign-in, with its line about RTSP | `app/01_ivideon_sign_in.png` |
| 2 | Ivideon's cameras to choose | `app/02_ivideon_cameras.png` |
| 3 | Shop floor added | `app/03_ivideon_added.png` |
| 4 | The camera list with both Ivideon cameras | `app/04_cameras.png` |

## Tests

- `cd hub && cargo test -p camstead-ivideon` and `cargo test -p
  camstead-hub --test ivideon`.
- `cd app && fvm flutter test test/features/cameras/ivideon_test.dart`
  and `test/goldens/ivideon_golden_test.dart` (Lagoon, Lagoon Night and
  Sunrise at 1× and 2× text).

## Not settled by the fake

- The account's token on `live_stream` (go2rtc and 2mozg-oss send
  `public`), whether Ivideon sends one init per track, a sign-in that
  asks for a code.
