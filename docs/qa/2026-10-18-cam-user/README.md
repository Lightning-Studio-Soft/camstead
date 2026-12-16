# A camera login other than `admin` (2026-10-18)

Every probe, QA script and real-camera journey used to log in as `admin`
(with `CAM_PASS`, or the blank factory login). Now they all take
`CAM_USER` (default `admin`), so a camera whose `admin` password only its
owner knows can be tested with a second admin-level user. Root
`AGENTS.md`, "Owner's camera", says how to pass it. No screens changed.

## What takes the user

| Where | What |
|---|---|
| `hub/crates/*/examples/` | Every camera example reads `CAM_USER`. `GetAbility`'s `userName` and `light::get` name the login's own user, as reolink_aio does (`{"User": {"userName": self._username}}`, `api.py`), through `HttpApi::username()`; so do `settings::get`/`set` (the probes' helpers, which said `admin`). `rules_probe`, `sd_listing_probe` and `webhook_probe` now log out of HTTPS when they're done |
| `admin_network_probe` | Two read-only modes: `wifi` (the driver's read: `GetWifi`, `GetLocalLink`, `GetWifiSignal`, `GetAbility`, Baichuan 115; never `ScanWifi`, `TestWifi` or `SetWifi`; no network name or password printed) and `sessions` (`GetOnline`: sessions by user, the other users' entries as a digest) |
| Fresh-hub scripts | `username:$u` from `CAM_USER` in `POST /v1/cameras` |
| iOS Simulator and iPhone harnesses | `locked_sim.sh` and `locked_run.sh` send `CAM_USER` and `CAM_PASS` to the Mac on ssh's stdin; the camera reads send them on curl's stdin, and the journey gets them as `--dart-define-from-file` (a 0600 file, deleted at the end) |
| macOS and Windows hub runs | `run.sh` sends the login on ssh's stdin; `hub_run.sh` (bash 3.2, no jq: escaped by hand, body on curl's stdin) and `hub_run.ps1` (`[Console]::In`, the body file deleted after each call) read it |
| Journeys (`app/integration_test/`) | `camUser` (`--dart-define=CAM_USER`, default `admin`) and `submitCameraLogin` in `support.dart`: the user typed into `add.username` when it isn't admin, the password when there is one |

Scripts that only reach test-pattern or sample-driver cameras (restore,
external drivers, keystore, race, use as hub, virtual ONVIF) are unchanged.

## On a real E1 Pro, read only, as a second admin-level user

Each probe was one command under the camera lock. Its output was checked
not to hold the password. Nothing was written: no siren or sound, no
reboot, reset, format, firmware check, password or user change, no
network or Wi-Fi change, no settings write.

| Probe | Logged in | What it read |
|---|---|---|
| `admin_network_probe sessions` | HTTPS | open sessions by user, with the fields `canbeDisconn`, `ip`, `level`, `sessionId`, `userName` |
| `admin_network_probe read` | HTTPS | the users and which one is the login; time, zone, summer time, NTP; firmware and hardware; network, UPnP, P2P and each service. `GetSysCfg`: login lock on, 10 tries, 300 s |
| `detection_probe` (no `--roundtrip`) | HTTPS | 3 kinds: motion (always on), person, pet; their zones; the masks (4 at most) |
| `ptz_siren_light_probe … read` | HTTPS, Baichuan | `GetAbility` for a user other than `admin` answers the whole ability set (ptzCtrl 1, ptzPreset 1, aiTrack 1, alarmAudio 1, floodLight 0). Position, presets (64 at most), guard, tracking, the siren's alarm and the light's placeholders. `PASS`; nothing moved, nothing sounded |
| `media_storage_probe … read` | HTTPS, Baichuan | 8 of 12 reads answered, 4 absent as on the E1 Pro before (`GetDeviceAudioCfg`, `GetAudioFileList`, `GetAutoReply`, `GetDingDongList`) |
| `controls_probe` (no flags) | HTTPS | 10 sections: sounds 2 fields, display 29, lights 2, recording 5, tracking 3, maintenance 4, time 4, device 6, network 9, storage 4 |
| `rules_probe` (no `toggle`) | HTTPS, Baichuan | `supportIfttt` 0, 199's linkages false, 685 answered 405: no rules of its own |
| `admin_network_probe wifi` | HTTPS, Baichuan | `activeLink` "Wifi", the signal in bars (`wifiSignal`) and dBm (Baichuan 115), `GetWifi` `freq` **2** (`freqPolicy` 1, `protocol` 3), read as 5 GHz; it can test and scan (abilities). No scan, test or switch was sent |

`freq` 2 is what the driver reads as 5 GHz, an inference neither
Reolink's guide nor reolink_aio confirms: compare it with the band the
router shows for the camera.

## Sessions

Every probe logged out of HTTPS at its end (each sessions read found one
session of its own), and Baichuan sessions end with their connection.

- 4 sessions were open at once, so the camera allows at least 4; none of
  its replies (`GetOnline`, `GetAbility`, `GetSysCfg`) names a limit.
- A phone's `admin` sessions stayed open through several of these logins
  and lapsed later by themselves, so the probes didn't push them out. What
  the phone showed meanwhile wasn't checked.

## Not run here

- Write modes, the fresh-hub scripts (a fresh hub sets the camera's time
  zone and more) and the journeys. Each journey would also spend one
  failed `admin` login first: Add camera tries the factory login by itself.
- The Mac and Windows harnesses: only a dry run, with a fake `ssh` that
  clears the login from its environment. `locked_sim.sh` and
  `locked_run.sh` delivered a user and a password with a space, `$`, `"`
  and `'` through stdin; `hub_run.sh`'s escaping was checked with jq (bash
  5, not the Mac's bash 3.2); `hub_run.ps1` wasn't run.

## Checks

| What | Result |
|---|---|
| `make check` in `hub/` | fmt, clippy `-D warnings`, 737 Rust tests passed and 3 ignored in 51 suites, the Python sample's 4 OK |
| `make check` in `app/` | analyze "No issues found!", "+1909: All tests passed!" |
| `bash -n` / `zsh -n` (by shebang) on the 23 changed scripts | all OK |
