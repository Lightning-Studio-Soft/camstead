# Two phones, one household — 2026-10-09

Phase 2 done-when, first half: "two phones arm and disarm automatically by
presence". Run here with two emulated Android phones, each with a real
background geofence. The run is
[`household_qa.sh`](household_qa.sh), which drives
`app/integration_test/household_phone_test.dart` on each phone.

## Setup

- **Phones:** two emulators, `camstead_api36` (`emulator-5584`, "Phone A")
  and a clone `camstead_api36_b` (`emulator-5586`, "Phone B"). Both run
  Android 16 with Google Location Accuracy on.
- **Hub:** `camstead-hub` from this tree on a fresh data dir, port 18445. The
  phones reach it at `10.0.2.2`.
- **Owner:** the host pairs as owner and turns the household rule on
  (`presence: true`).
- **Each phone:**
  1. Pairs as a member.
  2. Shares its presence and reports Home.
  3. Draws its geofence (150 m) where it is, which is home.
  4. Stays until the owner turns the rule off, then unpairs itself.
- **Reports:** come only from each phone's geofence callback, in the
  plugin's background engine.
- **Moves:** the host moves each phone with `adb emu geo fix` between Praça
  do Comércio (Lisbon, a public square) and a point about 1.5 km north, and
  reads `GET /v1/mode` after every move.

## Result

```text
01:33:48 owner paired; household rule on
01:34:18 OK: Phone A at home, sharing after 30 s: {"mode":"home",…,"changedBy":null}
01:34:48 OK: Phone B at home, sharing after 30 s: {"mode":"home",…,"changedBy":null}
01:34:48 both home: Home
01:34:48 Phone A leaves
01:35:18 OK: Phone B is still home, the hub stays Home: {"mode":"home",…}
01:35:18 Phone B leaves
01:35:26 OK: everyone left: Away after 8 s: {"mode":"away",…,"changedBy":"Everyone left"}
01:35:26 Phone A comes home
01:35:33 OK: Phone A is home: Home after 7 s: {"mode":"home",…,"changedBy":"Phone A is home"}
01:35:33 owner turns the household rule off; phones unpair
01:35:37 phone a: 01:30 +1: All tests passed! EXIT 0
01:35:37 phone b: 01:00 +1: All tests passed! EXIT 0
```

The activity log (`GET /v1/audit`) has both automatic changes, by the hub
itself (`deviceId` null):

```text
"actor":"Phone A is home","action":"mode","detail":"home"
"actor":"Everyone left","action":"mode","detail":"away"
```

Away needed Phone A's exit to have been reported too: with A still home,
the household would have stayed Home.

## Found on the way

- **A connection drop after the permission grant.** On the emulator, the
  first request after granting location sometimes failed to connect within
  5 s. The phone's first share now retries a few times.
- **Fresh emulators need setup.** A new AVD needs Google Location Accuracy
  switched on before geofences work (app `AGENTS.md`, Traps).
  `avdmanager` can't read the Nix store's device list, so the second AVD
  is a copy of the first one's `config.ini`, booted with `-wipe-data`.

## Not covered

- **Real phones walking out of the house.** Real devices fire geofences
  later than the emulator, typically within a few minutes, and Android may
  defer background work when the battery is low.
- **iOS region monitoring.**
- **Remote reports during a real network change** (Wi-Fi to cellular). The
  rendezvous route itself is verified in
  [Home/Away QA](../2026-10-08-home-away/README.md).
