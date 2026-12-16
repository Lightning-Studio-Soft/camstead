# Phone only: camera passwords sealed with the Keystore key — 2026-10-17

ADR 0044. In Phone only, the hub inside the app now keeps camera passwords
(and its other secrets) sealed with a key that the phone's Keychain or
Keystore holds. Before, they were plain in its `hub.db` in the app's private
folder. This run shows the password in the database's bytes before the
change, gone after an upgrade, gone on a fresh install, and the app asking
for it again once the key is lost.

- **Device:** Android emulator `camstead_keystore` (API 36, google_apis
  x86_64, Pixel 8 profile), port 5592, cold boot.
- **Build:** debug, from this branch (the hub library built for x86_64
  only, `cargo ndk -t x86_64 … --profile embed -p camstead-embed`); the
  "before" phase used the library built from 3bc0837 with the same app.
- **Theme:** the default (Lagoon, light).
- **Camera:** mediamtx with a login (user `qa`, a made-up password made per
  run and kept in the gitignored `private/run/password`), two ffmpeg
  `testsrc2` streams (main 1280×720, sub 896×512), added as an RTSP camera
  at `rtsp://10.0.2.2:18954/{main,sub}`. No real camera, no real home.
- **Frames:** `app/tool/capture_shots.sh` (a device screenshot at each
  `CAMSTEAD_SHOT` of `integration_test/phone_keystore_test.dart`).

## Commands

From the repo root, in `nix develop`:

```sh
docs/qa/2026-10-17-phone-keystore/keystore_qa.sh camera start
D=docs/qa/2026-10-17-phone-keystore
$D/keystore_qa.sh emulator-5592 $D/private/baseline add   # with the old library
# build the new library, then:
$D/keystore_qa.sh emulator-5592 $D/private/upgrade reopen
$D/keystore_qa.sh emulator-5592 $D/private/lost forget-key
$D/keystore_qa.sh emulator-5592 $D/private/lost lost
$D/keystore_qa.sh emulator-5592 $D/private/fresh add
$D/keystore_qa.sh emulator-5592 $D/private/lost2 forget-key   # again, for the frames below
$D/keystore_qa.sh emulator-5592 $D/private/lost2 lost
docs/qa/2026-10-17-phone-keystore/keystore_qa.sh camera stop
```

After each app phase the script copies `files/phone-hub/hub.db`, `-wal`
and `-shm` out of the app (`adb exec-out run-as com.mycamstead.app cat …`)
and counts the password in their bytes (`grep -c -a -F`), in the hub's own
log (`files/phone-hub.log`) and in logcat. It reads `cameras.password`
with sqlite3, and lists `no_backup/` for the wrapped key.

## Results

| Phase | What ran | Password in `hub.db` / `-wal` / `-shm` | log / logcat | `cameras.password` | Video |
|---|---|---|---|---|---|
| before (3bc0837) | Phone only, the camera added | 0 / **1** / 0 | 0 / 0 | plain | first frame 745 ms |
| upgrade | the new app on the same data | 0 / 0 / 0 | 0 / 0 | sealed (80 chars) | 751 ms |
| key lost (twice) | `no_backup/phone-hub.key` deleted, the app again | 0 / 0 / 0 | 0 / 0 | sealed (80 chars) | 789 ms and 765 ms, after the password was given |
| fresh | Phone only from the start, the camera added | 0 / 0 / 0 | 0 / 0 | sealed (80 chars) | 647 ms |

The hub's log said, in order:

```
upgrade:  INFO camstead_hub: secrets sealed with the phone's key; the file was rewritten without them secrets=2
key lost: WARN camstead_hub: secrets sealed with a key that's gone were dropped; cameras wait for their passwords cameras=1 automations=0 settings=1
key lost: WARN camstead_hub::cameras: the camera's password was lost with the phone's key; waiting for it camera=Garden
fresh:    INFO camstead_hub: secrets sealed with the phone's key; the file was rewritten without them secrets=0
```

- **Upgrade:** the new app made its key (61 bytes in `no_backup/`: a
  version byte, the Keystore's 12-byte IV, the 32-byte key and the GCM
  tag) and started the hub with it. The hub sealed the plain password and
  one secret setting in one transaction, then checkpointed and vacuumed:
  the old value is in none of the files. Live video uses the sealed one.
- **Key lost:** with the wrapped key gone, the app made a new one. The hub
  couldn't unwrap its data key, so it dropped what that key sealed and
  kept the camera, marked `needsPassword`, with no login tried. The grid
  showed "Password needed"; the sheet took the password in one line; the
  camera came back and played. No crash, no loop.
- **Fresh:** a new Phone only hub seals from its first camera.

What the tests cover besides (paste of `make check`: see the hand-off):
the store's round trip, the plain → sealed migration (including a row
deleted long before, whose pages wait on the free list), a crash before the
commit and before the rewrite, a wrong and a missing key, backups out and
in (`camstead-store`, `tests_sealed.rs`); the C interface with a key, a
restart with a key after a start without one, no key for a sealed database
(`camstead-embed`); `PUT /v1/cameras/{id}/password` (`camstead-hub`
`tests/api.rs`); the key made once and reused, and never replaced on a
read error (`app/test/core/hub/phone_hub_key_test.dart`); the passwords
sheet (`app/test/features/cameras/camera_passwords_test.dart`, goldens
`camera_passwords` and `cameras_passwords_needed`).

Not run: iOS (the Dart and Rust paths are shared; the Keychain item's
options are checked in the Dart test), the Android service starting the
hub at boot with the key (code review only), the test camera.

## Screens

| # | Screen | File |
|---|---|---|
| 1 | Before: the camera added, its password plain in the database | [01_before_cameras.png](01_before_cameras.png) |
| 2 | Upgrade: the same camera plays with its sealed password | [02_upgrade_live.png](02_upgrade_live.png) |
| 3 | Key lost: "Password needed" | [03_lost_asks.png](03_lost_asks.png) |
| 4 | Key lost: one line a camera | [04_lost_sheet.png](04_lost_sheet.png) |
| 5 | Key lost: the password taken | [05_lost_saved.png](05_lost_saved.png) |
| 6 | Key lost: the camera plays again | [06_lost_live.png](06_lost_live.png) |
| 7 | Fresh: Phone only with a sealed password from the start | [07_fresh_live.png](07_fresh_live.png) |
