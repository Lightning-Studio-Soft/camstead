# The camera's Wi-Fi, 2026-10-18

Reolink parity, Settings → Network → Wi-Fi in Reolink's app: the network
the camera is on, its signal, and a switch to another one. ADR 0045;
`contracts/hub-api.md` → "The camera's Wi-Fi".

**Read on hardware, never switched on it.** Only the read ran on the test
E1 Pro (below). Everything else ran against fakes modelled on Reolink's
HTTP API guide v8 (3.3.21 to 3.3.25) and the E1 Pro's `GetWifi`,
`GetWifiSignal` and abilities as recorded on 2026-10-05 (`GetWifi` has
`ssid`, a masked `password`, `freq` 2, `freqPolicy` 1, `protocol` 3;
`GetWifiSignal` 4; abilities `wifi` and `wifiTest` ver 1).

## Screens

Copied from the goldens (`app/test/goldens/camera_wifi_golden_test.dart`,
alchemist on Linux, Flutter 3.47.5, `TZ=America/New_York`). Each file has
Lagoon, Lagoon Night and Sunrise at 1× and 2× text. Demo data only: the
demo's living room E1 Pro on a made-up "Home" network.

| # | Screen | File |
|---|---|---|
| 1 | Camera settings → Network, with the Wi-Fi row at the top | [01_network_row.png](01_network_row.png) |
| 2 | Wi-Fi: the network, signal bars and dBm, band, link, Change network | [02_wifi.png](02_wifi.png) |
| 3 | Choose a network: what the camera sees, Other network, the hub line | [03_networks.png](03_networks.png) |
| 4 | Join a network: the picked name, the password | [04_join.png](04_join.png) |
| 5 | Switch network? The camera goes offline for a moment | [05_confirm.png](05_confirm.png) |
| 6 | Joining: the hub looks for the camera, Change network waits | [06_switching.png](06_switching.png) |
| 7 | On the new network, where the hub found it | [07_joined.png](07_joined.png) |
| 8 | Camera not found, with Find it | [08_lost.png](08_lost.png) |
| 9 | On its cable, as an admin sees it (read only) | [09_cable_admin.png](09_cable_admin.png) |

## Checks

| What | Where | Result |
|---|---|---|
| Names and passwords as Wi-Fi allows; the password and the network's name never in `Debug`; the revision follows the network, not the signal; how a switch ends; bars from dBm; the list strongest first, each name once, no hidden ones | `cargo test -p camstead-core --lib wifi` | 6 passed |
| The E1 Pro's `GetWifi` shape read (masked password never in the API type), a reset camera, a cable, dBm only, an odd level; `ScanWifi` as the guide has it; what a write sends | `cargo test -p camstead-reolink --lib wifi` | 4 passed |
| A stateful fake Reolink camera (HTTPS and Baichuan): read with dBm from Baichuan 115, scan, `TestWifi` refusing a wrong password and passing the right one (nothing changed), `SetWifi`, a switch whose answer never comes, a camera without the commands; every log line of every crate at trace level checked for the passwords and the network's name | `cargo test -p camstead-reolink --test admin wifi` (and `a_camera_without_wifi`) | passed, 5 runs in a row |
| The hub on a fake home network: admins read and scan, members don't, only the owner switches; bad names and passwords, a stale read; a failed test changes nothing; a switch tested then written, the camera found at its new DHCP address (`joined`, stored, the Network page shows the move); a lost answer followed; a camera that stays (`stayed` after 3 finds); one never seen again (`lost`, kept where it was) then found by `POST …/locate` (`joined`); on its cable (`saved`, nothing followed); no Wi-Fi (`unsupported`); the password only at the camera, never in a response, the audit or a log line | `cargo test -p camstead-hub --test admin` | 15 passed (5 new), 3 runs in a row |
| Fixtures `camera_wifi*.json`, `wifi_change.json`, `wifi_networks.json`, `camera_admin.json` with `wifi` | Rust `tests/fixtures.rs`, Dart `test/contracts/hub_fixtures_test.dart` | round-trip in both |
| Cubit: read, unsupported, scan, trying then switching then joined (the page reads again), refused input never sent, admins can't switch, a failed test shown once and not sent again, a stale read, Find on a lost camera | `test/features/camera_wifi/camera_wifi_cubit_test.dart` | passed |
| Screens: the page, pick, password check, confirm, joining, joined; an open network; a typed name; a failed test; Phone only's line and the same switch; admin read only; a cable; no Wi-Fi; the Network page's row; Camera settings' row only without a Network page | `test/features/camera_wifi/camera_wifi_screen_test.dart` | passed |

Whole suites, 2026-10-18: `make check` in `hub/` (fmt, clippy `-D
warnings`, 730 Rust tests passed and 3 ignored, the Python sample's 4) and
in `app/` (analyze "No issues found!", "+1841: All tests passed!"), with
`TMPDIR` on the real disk. `tools/privacy_check.sh --all`: OK.

## Read on the test camera

With an admin-level user of its own (`test`), the driver's read ran on the
E1 Pro, read only, under the camera lock:
`admin_network_probe … wifi` (`GetWifi`, `GetLocalLink`, `GetWifiSignal`,
`GetAbility`, Baichuan 115; no `ScanWifi`, `TestWifi` or `SetWifi`). On
Wi-Fi (`activeLink` "Wifi"), 4 of 4 bars (`wifiSignal` 4), −22 dBm, `freq`
2 (`freqPolicy` 1, `protocol` 3), which the driver reads as 5 GHz; Change
network offered (`wifi`, `wifiTest` ver 1). The band still needs checking
against the router before `freq` is trusted. Details in
[../2026-10-18-cam-user](../2026-10-18-cam-user/README.md).

## Not checked on a real camera

The scan (`…/wifi/networks`), a test of a password and a switch. A run
would, under the camera lock: read `GET …/wifi` and `…/wifi/networks`,
compare the band with the router's, then switch the camera between two
networks on the same LAN and back.
