# Automatic Home/Away — 2026-10-08

Phase 2, slice A: the household rule (presence), schedules in the hub's time
zone, and Wi-Fi presence from the app. Contract: `contracts/hub-api.md` →
Home / Away.

## Hub (real binary, real clock)

The `camstead-hub` debug build from this tree ran on a throwaway data dir
(scratch folder, ports 18443/18555). Two to three devices paired with fresh
`camstead-hub pair` codes; the routes were driven with curl. There was no
camera; the automation doesn't use one. (Today a console code pairs only
the first device: later ones need an invite, `POST /v1/pairing-codes` or
`POST /v1/invites` with the owner's token.)

| Check | Result |
|---|---|
| `GET /v1/mode/automation` (member) | `{"presence":false,"schedule":[],"timeZone":"UTC"}` 200 |
| `PUT /v1/mode/automation` (member) | 403 `forbidden` |
| `PUT /v1/mode/automation` presence on (owner) | 200 |
| Owner reports `home:false` (only phone sharing) | mode `away`, changedBy `Everyone left` |
| Second phone reports `home:true` | `home`, `Sam2 is home` |
| Second phone reports `home:false` | `away`, `Everyone left` |
| Manual `PUT /v1/mode home`, then the same `away` report | stays `home` by `Owner` (no change in the household) |
| `DELETE /v1/devices/current/presence` | 204; the device drops out of `GET /v1/devices` presence |
| Unknown time zone `Mars/Olympus` | 400 `invalid_request` "unknown time zone Mars/Olympus" |
| Rule Thu 03:00–05:00 Europe/Lisbon, saved at Fri 03:54 Lisbon | not active (correct: it was Friday) |
| Rule Fri 03:00–05:00 Europe/Lisbon, saved at Fri 03:55 | `away` at once, `Schedule` |
| Manual `home`, hub restarted, 25 s later | still `home` by `Owner` (the applied state is stored) |
| Same rule shortened to end at 03:57, manual `away` | at 02:57:11 UTC (the 20 s tick): `home`, `Schedule` |

DST, past-midnight and overlap rules are covered by `camstead-core` unit
tests (`modes::tests`); fake-clock boundaries and the household rule by the
hub API tests `schedule_switches_at_its_boundaries` and
`household_presence_switches_home_and_away`.

## App (demo mode)

Android emulator `camstead_api36` (Pixel 8 profile, Android 16 / API 36
`google_apis` x86_64, headless, swiftshader), debug build from this tree on
ba84623, Flutter 3.47.5. Captured with
`make screenshots DEVICE=emulator-5584 SHOT_TARGET=integration_test/home_away_shots_test.dart SHOT_OUT=<dir>`
inside `nix develop`. Demo data only. In the demo, Sam's iPhone shares its
presence and is out, so when this phone stops sharing the household turns
the hub to Away.

| # | Screen | Lagoon | Lagoon Night | Sunrise |
|---|---|---|---|---|
| 01 | Settings: the new Home & Away row | [01](lagoon_01_settings.png) | [01](lagoon_night_01_settings.png) | [01](sunrise_01_settings.png) |
| 02 | Home & Away: right now, presence, schedule, time zone | [02](lagoon_02_home_away.png) | [02](lagoon_night_02_home_away.png) | [02](sunrise_02_home_away.png) |
| 03 | Share this phone on: listed as Home | [03](lagoon_03_sharing.png) | [03](lagoon_night_03_sharing.png) | [03](sunrise_03_sharing.png) |
| 04 | New rule sheet: Home, weekends | [04](lagoon_04_new_rule.png) | [04](lagoon_night_04_new_rule.png) | [04](sunrise_04_new_rule.png) |
| 05 | Rule added | [05](lagoon_05_rule_added.png) | [05](lagoon_night_05_rule_added.png) | [05](sunrise_05_rule_added.png) |
| 06 | Sharing off: everyone left, Away | [06](lagoon_06_everyone_left.png) | [06](lagoon_night_06_everyone_left.png) | [06](sunrise_06_everyone_left.png) |

The time zone row shows a chevron in these shots because the emulator's zone
isn't the demo hub's `Europe/Lisbon`; tapping it offers to use the phone's.

Goldens (1× and 2× text, three themes): `app/test/goldens/goldens/linux/home_away.png`
and `rule_sheet.png`.

## Background geofencing (emulator, real hub)

A real geofence (native_geofence → Play services) on `camstead_api36`
(`emulator-5584`, Android 16), a fresh hub from this tree with
`--cloud-url http://127.0.0.1:8787`, and the rendezvous from
`cloud/crates/rendezvous/examples/memory_rendezvous.rs` (keys in memory, no
DynamoDB). [`geofence_qa.sh`](geofence_qa.sh) runs
`app/integration_test/geofence_real_hub_test.dart`. It grants location when
asked, then moves the emulator between Praça do Comércio (Lisbon, a public
square) and a point about 1.5 km north with `adb emu geo fix`. The
callback runs in the plugin's background engine, not the test. The test
only reads the hub's `GET /v1/devices`.

```text
CAMSTEAD_RESULT lan away: hub saw away after 8 s
CAMSTEAD_RESULT lan home: hub saw home after 4 s
CAMSTEAD_RESULT rendezvous away: hub saw away after 6 s
CAMSTEAD_RESULT rendezvous home: hub saw home after 4 s
00:29 +1: All tests passed!
```

The hub log for the second pair:
`presence through the rendezvous device=… home=false`, then `home=true`.
In the rendezvous round, the stored hub address is `127.0.0.1:9`, so the
LAN attempt fails and the callback sends the signed presence envelope.

Two emulator setup failures before this run:
- With Google Location Accuracy off (the default on this image), Play
  services refuses geofences with error 1000 (`GEOFENCE_NOT_AVAILABLE`). The
  app now says "Turn on location accuracy" instead of a generic error.
- On a freshly booted emulator, `getCurrentPosition` timed out. `here()`
  now falls back to the last known position.

## Not covered

- A real phone walking out of the house. Geofence timing on real devices
  depends on the OS, typically from under a minute to a few minutes.
- iOS region monitoring. It is set up (usage strings, background engine
  registration) but not run on a device.
- The household going Away from two real phones.
