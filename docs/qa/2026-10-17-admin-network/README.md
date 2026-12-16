# Camera administration and advanced network (2026-10-17)

Reolink parity: the Administration and Advanced network rows
(`docs/FEATURE_PARITY.md`), ADR 0041, `contracts/hub-api.md` → "Camera
administration" and "Advanced network".

## On the test E1 Pro (reset: admin, no password)

Camera: E1 Pro ("E Series E330"), firmware v3.1.0.4417_2412122130, on
Wi-Fi, DHCP. Every run held the shared camera lock and sent
one request at a time. The raw replies hold identifiers, so
they're kept out of git.

Never done on it: the admin's password, its address, DNS, gateway or ports,
a service switched off, firmware installed, a reset, a reboot, a sound.

```sh
cd hub
cargo build -p camstead-reolink --example admin_network_probe
CAM_PASS= ../app/tool/lock.sh camera ./target/debug/examples/admin_network_probe \
  <camera> ../docs/qa/2026-10-17-admin-network/private <mode>
```

| Mode | What it did | Result |
|---|---|---|
| `read` | Users, time, firmware, network and services through the driver; every raw reply saved | Users: `admin` (admin, the hub's login). Levels admin and guest; names 1-31, passwords 6-31. Time: zone, DST rule, 12 or 24 h, date format, NTP, the clock. Firmware v3.1.0.4417 built 2412122130, hardware IPC_NT1NA45MP, `upgrade` ver 2 (online check and upload), `pak,paks`. Network: DHCP or fixed, DNS, Wi-Fi; HTTPS 443, RTSP 554, Baichuan 9000, HTTP 80, RTMP 1935, ONVIF 8000, UPnP and P2P, each with its state. Abilities: `user`, `time`, `hourFmt`, `dateFormat`, `ntp`, `localLink`, `upnp`, `p2p`, `reboot` and `restore` (permit 1), login lock after 10 tries for 300 s |
| `modify-shapes` | A temporary guest; `ModifyUser` in four shapes; deleted | `userName`+`password` → `-4 param error`; `userName`+`newPassword` and `+oldPassword+newPassword` accepted, the new password logs in over HTTPS and Baichuan; `+password+oldPassword` → `-4` |
| `users` | A temporary guest added, its password changed from the admin's session, deleted; then a temporary admin that changes **its own** password (as the hub does for its login), checked with fresh logins, deleted | **PASS** for both: the old password refused and the new one accepted over HTTPS and Baichuan. The user list and its ranges identical to the first read (`before-users.json` = `after-users.json`) |
| `time` | Another zone (its offset and summer time rule from the hub's zone data), 12 h, MM/DD/YYYY, the clock from this machine; then all put back | **PASS**: the camera said summer time on and showed that zone's time; restored with every field identical to the first read but the clock's seconds (`before-time.json` vs `after-time.json`: `sec` 6 → 8) |
| `check-firmware` | `CheckFirmware`: the camera asks Reolink's servers; it installs nothing | `newFirmware` 0: up to date |
| `secure-dry-run` | What "Secure this camera" would do to `admin`, stopping before `ModifyUser` | The login found, protected from deletion (`hub_login`), factory password; a 24-character password within 6-31. Nothing sent |
| `read` (again, at the end) | Every raw reply compared with the first | Identical, the clock, the online sessions and `GetLocalLink.initial`'s MAC aside (a new random one each read; the camera's own `value.mac` is the same) |

The first `time` run set the clock from the *new* zone's local time and
left the camera 4 hours off: `SetTime` reads the clock's fields in the zone
the camera had **before** the write (now in the driver and
the camera traps). NTP put it right again; the second run, above, passed.

## Against fakes only

| What | Where | Result |
|---|---|---|
| A stateful fake Reolink camera (Baichuan logins checked against its users, HTTPS users, clock and zone, firmware chunks, reboot, restore, network): users added, a password changed with `newPassword`, the login's own password changed and only the new one logging in afresh (`check_login`, never the open session), a new zone keeping the clock right, `CheckFirmware`, a 100 000-byte firmware in 3 named chunks after `UpgradePrepare`, restart over HTTPS then Baichuan, `Restore`, services written before the link, a link change that drops the connection | `hub/crates/camstead-reolink/tests/admin.rs` | 6 passed |
| The hub's API on a fake home network: roles (owners write, admins read, members 403); the login and the last admin kept; Secure end to end (24 characters from the injected randomness, a fresh login, kept, the camera restarted with it), refused, ignored, a lost answer, dropped off then settled by `resume`; time with drift and from the hub's clock; firmware check and upload behind `X-Camstead-Confirm`, bad names and sizes; restart; a reset that removes the camera; network checks (needed services, UPnP on, masks, another network, the hub's own address, stale revisions); a fixed address followed; a DHCP move found by serial with another camera tried once; a camera lost, then found with `locate` | `hub/crates/camstead-hub/tests/admin.rs` | 10 passed |
| Core rules: users, strong passwords (uniform, injected), DST days, IANA zones to camera rules (New York, Paris, Sydney, Kolkata), offsets across DST and midnight, firmware names, network validation and moves | `camstead-core` `admin.rs`, `network.rs`, `random.rs` unit tests | pass |
| App cubits (users, time, firmware, network, restart, Secure after adding) | `app/test/features/admin/admin_cubits_test.dart` | 14 passed |
| App screens (Secure, add and delete a user, sync and zone, a file behind a warning, a move confirmed, two-step reset, the rows a camera has, the offer after adding, locked for members) | `app/test/features/admin/admin_screens_test.dart` | 10 passed |
| Fixtures asserted from Rust and Dart | `contracts/fixtures/hub/` (16 new) | pass |

## Checks

| Workspace | Command | Summary |
|---|---|---|
| hub | `nix develop .#rust -c make check` | fmt and clippy `-D warnings` clean; 556 passed, 0 failed, 3 ignored in 45 suites; the Python sample driver's 4 OK |
| cloud (camstead-core changed) | `nix develop .#rust -c make check` | fmt and clippy clean; 234 passed, 0 failed, 49 ignored (DynamoDB Local) in 64 suites; aws-free: hub 16 crates, cloud 10 |
| app | `TMPDIR=$PWD/build/tmp nix develop .. -c make check` | `No issues found!`; `+1428: All tests passed!` |

## Screens (goldens: demo data, Lagoon, Lagoon Night and Sunrise at 1× and 2× text)

Rendered by `app/test/goldens/admin_golden_test.dart` (`make goldens`), on
Linux with the Flutter test renderer.

| # | Screen | File |
|---|---|---|
| 1 | Camera settings → Advanced | `01_camera_settings_advanced.png` |
| 2 | Users, with "Secure this camera" | `02_users.png` |
| 3 | New camera user | `03_add_user.png` |
| 4 | A camera added with its factory login | `04_add_camera_secure.png` |
| 5 | Time (the clock 3 min slow) | `05_time.png` |
| 6 | Firmware (a check, a file being sent) | `06_firmware.png` |
| 7 | Install this firmware? (the warning) | `07_firmware_install.png` |
| 8 | Network (a camera not found after a move) | `08_network.png` |
| 9 | Camera address | `09_network_address.png` |
| 10 | Restart and reset | `10_restart.png` |
| 11 | The reset's second confirmation | `11_reset_confirm.png` |
| 12 | A camera without it | `12_unsupported.png` |
