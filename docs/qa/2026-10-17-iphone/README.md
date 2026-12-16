# Journeys on a real iPhone (2026-10-17)

**Before you run the scripts:** `export MAC=user@mac-host` (the Mac over SSH) and `export UDID=<the iPhone's UDID>`; the scripts stop if either is unset. On the Mac, put `UDID` and `KC` (below) in `~/.zshenv`: the jobs started over SSH read them there.

**Four journeys passed on a real iPhone** (iOS 26.6, on USB to the build Mac), against a test Reolink E1 Pro. Each run held the camera lock. The other phone journeys weren't run here: the app lock on a real Face ID, live reliability and push.

| # | Journey | Result |
|---|---|---|
| 1 | `organize_phone_only_test.dart` | **passed**: `01:11 +1: All tests passed!`, after a fix to the test (below) |
| 2 | `manual_recording_test.dart`, with a fresh hub on the Mac | **passed**: `00:25 +1: All tests passed!` |
| 3 | `record_always_test.dart` | **passed**: `00:37 +1: All tests passed!`; the camera's recording settings were left as found |
| 4 | `phone_only_test.dart` with `CAM_FACTORY=true` | **passed**: `00:40 +1: All tests passed!` |

## Setup

| | |
|---|---|
| Phone | a real iPhone, iOS 26.6, USB; system dark mode, default text size |
| Mac | macOS 26.6, Xcode 27.0 (27A266a), Flutter 3.47.5 (fvm) |
| Build | debug builds run by `flutter test` (Xcode build 21–26 s, install and launch 17–20 s each), signed for development with automatic signing |
| Hub library | `native/ios-arm64/libcamstead_embed.dylib`, with the exports `camstead-embed` has |
| Camera | a test Reolink E1 Pro, reset (factory login: admin, empty password) |
| Cloud | `https://api.mycamstead.com`, signed out (journey 1 only); nothing created, nothing bought |

## Results

### 1. Organizing, the lock offer and Plans (Phone only)

```text
App lock offered after setup, once the cameras were in front
the live view has a gear; it opens the camera settings page
a long press offers settings, rename, groups and remove
renamed from its settings page
grouped from its settings page, with no sharing hint
back on the cameras: the new name, the group with Edit
Settings says this phone; Home & Away explains it needs a hub
Plans: cloud recording $1.29 a month, $3.49 a month, $34.99 a month
Plans: backup, recording and relay explained; Set up opens cloud recording
01:11 +1: All tests passed!
```

An earlier run passed the first eight steps and timed out on `needsHub.why`: since ADR 0034, Plans → Set up opens Cloud recording in Phone only, and the test still expected the needs-a-hub sheet. The test was wrong, not the app.

### 2. Manual recording

A fresh `camstead-hub` on the Mac (`--no-cloud`) with the camera added as a Reolink. The phone paired as its owner over the LAN.

```text
capturing after 3037 ms
manual clip: 8623 ms, 99852 bytes, kept
manual clip plays on physical Android     (the test's wording; this was the iPhone)
00:25 +1: All tests passed!
```

- The hub's log: `recording clip … manual=true`, `capturing` 3 s later, then `clip done frames=87 duration_ms=8623`.
- The test requires more than 5 s of a 6 s recording, and it got 8.6 s. An earlier build kept only the last seconds of a short recording.
- The live view shows "Starting…" until the camera's first keyframe, then "Stop recording · Recording · 0:07", timed from the first frame.
- The clip page says "Manual recording", 0:09, 99.9 KB, "Never deleted", and it played. The test deleted its clip.

### 3. Record around the clock on the camera's card (Phone only)

```text
Camera recording shows "Record around the clock", off
on: the camera says 168 of 168 hours, motion 168 as before
off again: 0 of 168 hours, motion 168
00:37 +1: All tests passed!
```

The camera's own settings (`GetRecV20`), read straight from it before and after, had the same digest (a SHA-256 of the whole `Rec` object, sorted).

### 4. Phone only: add the camera with its factory login and watch it

```text
hub started on the phone and paired in 5771 ms
camera added in 2758 ms
first frame in 933 ms
00:40 +1: All tests passed!
```

### What the frames show (iOS)

The frames show a real camera's picture, so they're kept out of git.

- **The lock offer mentions Face ID:** "Use Face ID or a PIN to open it, so only you see your cameras", with Turn on and Not now.
- **The needs-a-hub sheet doesn't offer this phone:** "A computer at home" and "An old Android phone… with Use as hub on", then Pair hub.
- **The plans' info sheets fit the screen** at the default text size.
- **Prices come from the App Store**, signed out: cloud recording $1.29, $3.49 and $34.99 a month. Relay: Top-up 10 GB $0.99; Extra 25/50/100 GB $2.49/$4.99/$9.99 a month.
- **Use a Focus mode during runs:** other apps' banners can cover the top of a frame.

## What failed on the way (harness, not app)

| What | Cause | Fix |
|---|---|---|
| Allow helper: "Timed out while enabling automation mode" | the first UI test on a phone asks for its passcode | type it once |
| `timed out waiting for … 'add.done'`, and a failed first pairing | iOS's Local Network prompt: every fresh install asks, and connections made while it's up fail | the Allow helper, plus a warm-up (below) |
| a run started without the camera lock | `flock -o` doesn't pass the lock to its child: killing flock frees it while the job goes on | stopped before it reached the camera, then run again |

## Harness (`harness/`, copied to `private/` in this folder on the Mac)

- **`run_journey.sh <name> <test> [args]`:** what `app/tool/capture_shots.sh` does (it only knows Simulators and adb), for a physical iPhone: it saves each `CAMSTEAD_SHOT` with `xcrun devicectl device capture screenshot` and collects `CAMSTEAD_RESULT` lines. `KC` names a folder with a signing keychain (`review.keychain-db`) and its password file, unlocked for the run only.
- **`journey.sh <name> <test> [args]`** runs one journey in four steps:
  1. it uninstalls the app;
  2. it starts the Allow helper;
  3. it runs the warm-up (`lan_warmup_test.dart` with `--no-uninstall`): one TCP connection to the Mac, so the Local Network prompt comes up and the helper allows it, with no app launch and no storage;
  4. it runs the journey, whose install updates the app and keeps the permission.
- **The Allow helper** (`AllowPrompts.swift`, `make_project.rb`): a UI test with no app of its own. It taps Allow on the Local Network and notification prompts, and only logs any other alert.
- **`lan_warmup_test.dart`:** copy it into `app/integration_test/` for a phone run.
- **`manual_hub.sh`:** journey 2's fresh hub on the Mac (`unpair --all` so the phone pairs as owner; data deleted at the end).
- **`rec_state.sh`:** the camera's `GetRecV20` digest. **`record_always_run.sh`:** journey 3 between two digest reads, in one lock hold.
- **`locked_run.sh` and `chain2.sh`** (the Linux machine): they hold the camera lock (`app/tool/lock.sh camera`) for one job at a time, and stop (exit 75) if the phone is locked. `locked_run.sh` takes the camera's login from its environment (`CAM_USER`, `CAM_PASS`) and sends it to the Mac on ssh's stdin; unset, it's admin with an empty password (a reset camera). On the Mac it goes on curl's stdin or in a 0600 defines file, deleted after.

```sh
locked_run.sh organize ./journey.sh organize integration_test/organize_phone_only_test.dart \
  --dart-define=CAM_HOST=<camera> --dart-define=CLOUD_URL=https://api.mycamstead.com
locked_run.sh manual ./manual_hub.sh manual <camera>
locked_run.sh record_always_run env CAM_HOST=<camera> ./record_always_run.sh
locked_run.sh phone_only ./journey.sh phone_only integration_test/phone_only_test.dart --dart-define=CAM_FACTORY=true --dart-define=CAM_HOST=<camera>
```
