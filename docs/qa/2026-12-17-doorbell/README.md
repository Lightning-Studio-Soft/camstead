# Doorbell rings: tap to first frame, 2026-12-17

The question: how long from a doorbell press to the alert, and from a tap on
the alert to the door's first frame, at home and away (through the helper),
with the new "look first" preview (ADR 0023, amendment 2026-12-17)?

Every camera here is a fake: a fake Dahua doorbell (`fake_dahua --class VTO`)
whose RTSP port is mediamtx serving ffmpeg's `testsrc2` pattern. Nothing was
sent to any speaker; talk wasn't tried. No real home is in any picture.

## Setup

- **Hub:** this tree's `camstead-hub` (debug build) on the Linux dev machine,
  `--cloud-url https://api-dev.mycamstead.com` (the dev helper: rendezvous
  and push relay). `rig.sh start fresh` starts mediamtx, the pattern, the fake
  doorbell and the hub, and pairs an owner.
- **Phone:** Android emulator (API 36 `google_apis` x86_64, rooted, software
  GPU), this tree's app as a **profile** build with the dev helper's env
  (`flutter build apk --profile --dart-define-from-file=env/dev-ci.json`;
  needs `google-services.json` and the hub library in place, both gitignored).
  Paired with the rig's invite; alerts through FCM.
- **Away:** inside the emulator, iptables drops TCP to the hub's API port, so
  the home network never answers (like a phone on 5G). Video could still take
  the hub's LAN candidate over UDP; the helper did the signalling.
- **Timing:** `time_ring.py warm|cold [away]` presses the doorbell (the fake's
  event endpoint), polls the shade for the alert (every 0.1 s), taps the alert
  itself (not Answer), and reads the app's log: `[push] ring opened` and the
  live page's new `[live] first frame in N ms` line (logcat times corrected
  to the host's clock). Warm: the app in the background. Cold: its process
  ended with `am kill` (the alert's push starts it again).
- **Load:** the dev machine was shared with other work: a load average of 80
  to 100 on its cores throughout, so every number is an upper bound.

## Results (Android emulator)

| Run | Ring → alert | Tap → app has it | Tap → first frame | Page open → first frame |
|---|---|---|---|---|
| At home, warm | 4.33 s | 2.65 s | 23.71 s | 16.5 s |
| At home, warm | 0.62 s | 0.32 s | 5.69 s | 5.2 s |
| At home, cold | 13.74 s | 5.48 s | 18.98 s | 13.0 s |
| Away, warm | 0.85 s | 1.99 s | none in 60 s | none |
| Away, warm | 0.60 s | 0.10 s | none in 60 s | none |
| Away, cold | 14.34 s | 4.37 s | 13.06 s | 8.4 s, through the helper |
| Away, warm, helper held 6 s, with #10 | 0.34 s | 0.07 s | 14.83 s | 14.7 s, reopened when the link came back |
| Away, warm, helper held 6 s, with #10 | 0.33 s | 0.06 s | 16.39 s | 16.3 s, reopened when the link came back |

One more warm run at home found no alert in the shade (the harness's
uiautomator dump ran before the shade had drawn it) and isn't in the table.

What the runs show:

- **The alert comes fast once the push leaves:** 0.6 to 0.9 s warm through
  the dev helper and FCM. Cold, 14 s: most of it is the emulator starting the
  app's engine for the push before the alert is drawn.
- **The preview opens at once:** the page and the ring's picture are there as
  soon as the app has the tap; the first frame then took 5 to 16 s at home
  on this loaded machine.
- **Cold and away, the race worked:** the helper answered first and the
  first frame came 13 s after the tap.
- **Warm and away, no frame came in 60 s, twice** (the first two away rows).
  The app had reopened its link through the helper ("link connecting →
  online (relay)") 3 s after the tap, and the page stayed without video.
  Found later the same day, on `main` too (#10): the live request left for
  the home address before the helper's session was up, timed out at 5 s,
  and nothing opened the video again once the link came back through the
  helper. With a lighter load (about 60) the helper's session was up first
  and warm-away runs worked: 12 of 12 with this branch (1.6 to 7.3 s;
  11.6 s with the emulator and hub pinned to one core) and 2 of 2 on
  `main`. `HOLD` (the helper's rendezvous unreachable until a moment after
  the tap) brought the failure back on both (`HOLD=1.5`, one run each).
  With #10 the live view reopens when the link is back: the last two rows,
  14.8 and 16.4 s after the tap (`HOLD=6`).
- The first warm run at home came right after the app's link had been
  offline for a minute in the background (`link offline after 59.5 s`), and
  the helper had failed to reach the hub just before; that is the 23.7 s.

**Rerun the same evening, live request through the helper the moment it's
up** (fix/ring-live-via-helper). Before: `main` at 648c275 (#9 and #10);
after: this change. Same rig, emulator and pairing for both, one APK after
the other, load about 40 to 60. "Held 6 s": `HOLD=6`.

| Run | Build | Ring → alert | Tap → app has it | Tap → first frame | Page open → first frame |
|---|---|---|---|---|---|
| At home, warm | before | 0.47 s | 0.37 s | 3.92 s | 3.4 s |
| At home, warm | before | 0.35 s | 0.09 s | 1.64 s | 1.5 s |
| At home, cold | before | 4.79 s | 2.88 s | 9.51 s | 6.4 s |
| Away, warm, helper held 6 s | before | 0.45 s | 0.11 s | not logged | not logged: the cold run's page came back (see below) |
| Away, warm, helper held 6 s | before | 0.49 s | 0.24 s | 14.74 s | 14.4 s, reopened when the link came back |
| Away, warm | before | 0.32 s | 0.10 s | 4.03 s | 3.9 s, the helper won the ring's race |
| Away, cold | before | 1.79 s | 1.99 s | 6.74 s | 4.6 s, through the helper |
| Away, cold, helper held 6 s | before | 1.10 s | 0.93 s | 8.08 s | 7.1 s, through the helper |
| At home, warm | after | 0.39 s | 0.05 s | 1.65 s | 1.6 s |
| At home, warm | after | 0.41 s | 0.05 s | 1.28 s | 1.2 s |
| At home, cold | after | 1.25 s | 1.14 s | 3.38 s | 2.2 s |
| Away, warm, helper held 6 s | after | 0.34 s | 0.07 s | 8.34 s | 8.2 s, through the helper once it was up |
| Away, warm, helper held 6 s | after | 0.35 s | 0.05 s | 8.80 s | 8.7 s, through the helper once it was up |
| Away, warm, helper held 6 s | after | 0.35 s | 0.07 s | 8.39 s | 8.3 s, through the helper once it was up |
| Away, warm | after | 0.31 s | 0.06 s | 3.48 s | 3.4 s, the helper won the ring's race |
| Away, cold | after | 1.22 s | 2.74 s | 9.77 s | 6.9 s, through the helper |
| Away, cold, helper held 6 s | after | 3.13 s | 4.28 s | 12.35 s | 8.0 s, through the helper |

- **Away with the helper late, about 6 s sooner:** 8.3 to 8.8 s after the
  tap (three of three), against 14.7 s and once no frame before. The video's
  request left through the helper 1.5 s after the helper was let through
  ("the helper answered before home: asking there"); the first frame came
  0.8 s later. Before, it waited out home's 5 s timeout and the reopen.
- **At home, nothing new:** the LAN answered the ring's race, so the live
  request went home alone; no helper session was asked for it.
- **Cold and away, the same path before and after:** the app was last
  reached through the helper, so it asked there first (ADR 0120) and this
  change isn't involved; the spread (4.6 to 8.0 s from page open) is how
  long the helper's session took to open on this machine.
- The before run without a frame played; only its line was missing. The
  cold run before it had left the camera's page open under Home, so the tap
  opened no new page (the screen on top already, `AlertRoutes`): the page
  came back from the background, its video was reopened through the helper
  and played (the stall watchdog read 15 to 442 decoded frames), but the
  page reports its first frame only once, timed from when it was built. The
  same steps on main, with the page left open on purpose, showed the video
  playing with Talk and Dismiss and no line. Since the fix that followed, a
  page back from the background times its video again.

## One tap, one page (2026-12-20)

`cold_tap.py`, same rig and emulator setup, a profile build before and after
the fixes. Each cell: rings opened / links opened, from the app's log.

| Start, the process ended each time | Want | Before | After |
|---|---|---|---|
| A link, no task | 0 / 1 | 0 / 1 | 0 / 1 |
| A ring's alert, the task first opened by the link | 1 / 0 | 2 / 1 | 1 / 0 |
| The app's icon, same task | 0 / 0 | 0 / 1 | 0 / 0 |
| The same link again | 0 / 1 | 0 / 2 | 0 / 1 |
| The same link, the app open | 0 / 1 | 0 / 1 | 0 / 1 |
| A ring's alert, no task | 1 / 0 | 1 / 0 | 1 / 0 |
| The app's icon, the task first opened by that alert | 0 / 0 | 1 / 0 | 0 / 0 |

Android keeps the intent a task was first opened with and gives it to the
activity each time it is made again; the alert comes after it, and the
notifications plugin tells of it twice. Answer and an event's alert are in
`app/test/core/push/alert_launch_test.dart`, not run here. iOS: from the code
and those tests only.

## Away and asleep: a quick link (2026-12-20)

The question: away from home, a tap on an alert after the phone slept, is the
door's first frame there within 2 to 3 s (ADR 0125)? Same rig, a new emulator
(API 36, rooted, software GPU), profile builds. Before: `main` at d184c91.
After: ADR 0125 with this pull request's alert pictures and launch fixes
merged in. One run of each kind per block, the builds' blocks alternating,
three rounds away and one at home, 33 s apart.

"Asleep": the app's process stopped 30 s from the alert (`ASLEEP=30`, SIGSTOP)
and woken by the tap, so the hub has ended its session and the app doesn't
know. An event's time is to its page's first picture; a ring's, to the first
video frame. Load: the machine's load average at each run (32 cores), shared
with other work. It fell from about 90 to about 20 during the runs, so the
rounds are listed apart.

| Away | Build | Round 1, load 65 to 99 | Rounds 2 and 3, load 16 to 56 |
|---|---|---|---|
| Ring, asleep | before | 7.33, 6.28 s | 3.69, 5.36, 5.21, 3.43 s |
| Ring, asleep | after | 6.70, 4.70 s | 2.10, 1.91, 2.43, 2.66 s |
| Event, asleep | before | 6.11, 4.99 s | 3.79, 7.90, 7.99 s |
| Event, asleep | after | 1.30, 1.20 s | 0.93, 2.01, 1.53, 1.21 s |
| Ring, awake | before | 10.62 s | 2.14, 2.16 s |
| Ring, awake | after | 3.31 s | 1.49, 1.72 s |
| Ring, app closed (cold) | before | 16.78 s | 5.60 s |
| Ring, app closed (cold) | after | 9.02 s | 2.85, 2.67 s |

| At home, load 11 to 37 | Before | After |
|---|---|---|
| Ring, awake | 1.54 s | none: the doorbell's 30 s limit (below) |
| Ring, asleep | 2.44 s | 1.63 s |
| Ring, app closed | 3.80 s | 2.39 s |

- **Asleep away, the ring's first frame in 1.9 to 2.7 s** at a load of 16 to
  47, against 3.4 to 5.4 s before at 28 to 53. The tap starts its own session
  through the helper: up 1.1 to 1.6 s after the tap, the video's answer within
  0.3 s of it, the first frame 0.5 to 0.8 s later. Before, nothing was asked
  until the dead session was found out (2.7 to 3.9 s).
- **An event's picture in 0.9 to 2.0 s, from the alert**, against 3.8 to 8.0 s
  for the hub's answer before; that answer still replaces it when it comes.
- What's left in series: the session, then the video's own connection and its
  first keyframe (0.5 to 1 s). Sending the video's offer with the session's
  would need a hub and contract change (ADR 0125, "Not chosen").
- Before the fixes that came out of these runs, the same build took 19.8 s
  asleep: the try under way when the app slept failed as it woke, and the
  video waited for live updates' 10 s backoff. And `am freeze` had let the app
  run again within seconds, so the first "asleep" runs had been awake.
- Three runs don't count: an old build that didn't close in 2 s, the run after
  it (the app ran while meant to be asleep: refused), and the first at home
  after, whose ring came 22 s after the last block's (the hub rang once).

## Left

- **The iOS Simulator:** done the same evening ("iOS Simulator" below). Left
  there: the helper held back while the tap lands (`HOLD`), and a real iPhone.
- **Away, faster:** done the same day (the rerun above): the live request
  goes through the helper the moment its session is up.
- The same runs on an unloaded machine, and on real phones, for numbers that
  aren't upper bounds.

## Rerun

```bash
cd hub && CARGO_INCREMENTAL=0 cargo build -p camstead-hub --bin camstead-hub -p camstead-dahua --example fake_dahua
cd docs/qa/2026-12-17-doorbell && ./rig.sh start fresh   # HUB_LOG=info,camstead_media=debug,camstead_hub::remote=debug: the live offer and tunnel requests
# emulator: adb root; install the profile APK; pm grant … POST_NOTIFICATIONS;
# adb shell "am start -a android.intent.action.VIEW -d '$(cat private/run/invite.secret)'"   # quoted: the link has &s; Pair, Agree
# rig.sh's ports are fixed (hub 18751, fake 18790, RTSP 18792): one rig per machine at a time
DEV=emulator-5670 python3 -I time_ring.py warm            # 32 s apart: a doorbell rings once every 30 s
adb shell iptables -A OUTPUT -d <hub LAN address> -p tcp --dport 18751 -j DROP   # away
DEV=emulator-5670 python3 -I time_ring.py warm away
HOLD=6 DEV=emulator-5670 python3 -I time_ring.py warm away   # the helper late: the tap lands first
DEV=emulator-5670 python3 -I cold_tap.py                  # "One tap, one page"; ends with 1 on a wrong count
ASLEEP=30 DEV=emulator-5670 python3 -I time_ring.py warm away   # asleep 30 s until the tap wakes it (ADR 0125); needs root
ASLEEP=30 WHAT=event DEV=emulator-5670 python3 -I time_ring.py warm away   # a person seen: to the event page's first picture
./rig.sh stop
```

`ASLEEP` and `FREEZE` stop the app's process (`kill -STOP`): `am freeze` lets
it run again within seconds. `ASLEEP` wakes it with the tap, `FREEZE` just
before the ring. Both refuse a run where the app logged anything meanwhile.
They need an app last reached through the helper (one `warm away` run first).
Leave 30 s between the last ring and the next, across builds too: a doorbell
rings once every 30 s. Each run also prints the app's own timing lines.

## iOS Simulator

Asked: does it work on iPhone? The same rig, on the iOS Simulator, with `main`
at 648c275 (#9 and #10), then the away runs again with #11
(fix/ring-live-via-helper at a0027fc, since merged).

### Setup (iOS)

- **Hub, doorbell, helper:** `rig.sh` on the Linux dev machine, as above.
  This machine's firewall drops every connection from the Mac, so
  `ios/tunnels.sh` forwards ports over SSH to the Mac's `127.0.0.1`: the
  doorbell's event port always, the hub's API only "at home". The app was
  paired with the invite's address changed to `127.0.0.1:18751`.
- **Phone:** a Simulator of its own on a Mac (iPhone 17 Pro, iOS 27.0,
  Xcode 27.1), this tree's app as a **debug** build (`flutter build ios
  --simulator --debug --dart-define-from-file=env/dev-ci.json`; Flutter
  builds nothing else for the Simulator). SpringBoard restarted after boot
  (`agent-notes/qa.md` "Traps: the Mac and the iOS Simulator"). Alerts on,
  registered through Firebase.
- **Alerts are real pushes:** hub → dev helper → FCM → Apple's APNs sandbox
  → the Simulator, not `simctl push`.
- **Away:** the API tunnel down: `127.0.0.1:18751` refuses and the hub's LAN
  address never answers (dropped), so only the helper reaches the hub. Video
  could still take the LAN over UDP, as on the emulator.
- **Timing:** `ios/ring_ios.py warm|cold` runs `DoorbellUI.testRing` (an
  XCTest UI test with no app of its own): it rings the doorbell, polls
  SpringBoard for the banner (every 50 ms plus the query), and taps the
  banner itself (not Answer). XCTest waits about 1.9 s for SpringBoard to
  settle before it touches, so the tap is timed from its "Synthesize event".
  The rest comes from the app's log (the Simulator's clock is the Mac's):
  `[push] ring opened` and `[live] first frame in N ms`. Warm: the app open
  10 s, then the home screen 2 s (or 120 s) before the ring. Cold: its process
  ended with `simctl terminate`. After each run the harness goes back to Home
  in the app: a camera page left open by an earlier ring doesn't log its
  first frame again.
- **Just left home:** `ios/left_home.sh`: the app reached the hub at home,
  went behind the home screen, and the API tunnel went down 4 s later, while
  the app was suspended; the ring came about 20 s after that.
- **Load:** the Linux machine ran the hub at a load of about 80; the Mac ran
  other projects' Simulators beside this one.

### Results (iOS Simulator)

| Run | Build | Ring → alert | Tap → app has it | Tap → first frame | Page open → first frame |
|---|---|---|---|---|---|
| At home, warm | main | 0.95 s | 0.15 s | 0.42 s | 0.24 s |
| At home, warm | main | 0.97 s | 0.15 s | 0.41 s | 0.22 s |
| At home, warm, 2 min behind | main | 1.27 s | 0.15 s | 0.46 s | 0.27 s |
| At home, warm, 2 min behind | main | 1.19 s | 0.15 s | 0.40 s | 0.21 s |
| At home, cold | main | 0.93 s | 2.96 s | 4.06 s | 1.06 s |
| At home, cold | main | 0.84 s | 2.90 s | 4.09 s | 1.16 s |
| At home, cold | main | 1.01 s | 3.04 s | 4.25 s | 1.16 s |
| Away, warm | main | 0.93 s | 0.15 s | 0.76 s | 0.58 s, through the helper |
| Away, warm | main | 0.72 s | 0.14 s | 1.66 s | 1.52 s, through the helper |
| Away, warm, 2 min behind | main | 1.20 s | 0.15 s | 0.76 s | 0.58 s, through the helper |
| Away, warm, 2 min behind | main | 1.27 s | 0.16 s | 0.76 s | 0.57 s, through the helper |
| Away, warm, just left home | main | 1.05 s | 0.15 s | 0.74 s | 0.56 s, through the helper |
| Away, warm, just left home | main | 2.08 s | 0.16 s | 0.71 s | 0.53 s, through the helper |
| Away, cold | main | 0.86 s | 2.95 s | 5.20 s | 2.22 s, through the helper |
| Away, cold | main | 0.93 s | 2.89 s | 5.14 s | 2.19 s, through the helper |
| Away, warm | #11 | 1.52 s | 0.18 s | 1.01 s | 0.79 s, through the helper |
| Away, warm | #11 | 1.14 s | 0.15 s | 0.75 s | 0.56 s, through the helper |
| Away, warm, just left home | #11 | 0.92 s | 0.15 s | 4.33 s | 4.18 s, through the helper |
| Away, warm, just left home | #11 | 7.54 s | 0.36 s | 1.08 s | 0.68 s, through the helper |
| Away, cold | #11 | 7.06 s | 2.89 s | 4.98 s | 2.04 s, through the helper |
| Away, cold | #11 | 0.87 s | 2.99 s | 5.10 s | 2.05 s, through the helper |

What the runs show:

- **It works on iPhone's software:** every ring came as an alert (0.7 to
  2.1 s; twice 7 s, both with #11's build, once warm and once cold: the
  push's way through FCM and APNs, not the app), and every tap gave the door's
  video: 0.4 s at home, 0.7 to 1.7 s away, warm; 4 to 5 s cold, most of it
  the debug build starting.
- **Away was never stuck on "Connecting away from home"** in these runs. The
  app had already moved its link to the helper before the tap ("last reached
  through the helper: asking there first"), even just after leaving home, so
  the ring's race wasn't needed. The case #10 and #11 fix (the tap before the
  helper's session is up) wasn't made here: the Mac can't block the helper
  for a few seconds without an administrator (`HOLD` on the emulator uses
  iptables).
- **#11 changed nothing measurable here**, as expected: same paths. One just-
  left-home run took 4.3 s with nothing logged between the tap and the frame;
  not looked into.
- Faster than the emulator: the Simulator runs natively on the Mac's Apple
  silicon, the emulator in software on a loaded machine.

Runs left out: the first one (16:10), whose test pattern had stopped (another
QA rig on the same ports had taken the stream; `rig.sh` now starts the
pattern again when it stops); two warm runs timed before the tap correction;
two runs on a camera page left open by an earlier ring (no first-frame line);
two cold away runs the first harness didn't read; one run whose SSH tunnel
had dropped before the ring (no ring sent).

### What the Simulator can't show

- **A real iPhone's push timing.** The pushes were real (APNs sandbox), but
  the Simulator never sleeps, never saves power and is on the Mac's network;
  a phone asleep in a pocket on cellular can get them later.
- **Release speed.** Flutter builds only debug for the Simulator, so cold
  taps (about 3 s until the app has the tap) are a debug engine starting.
- **Away on a real network.** Same LAN, with the API blocked: no cellular
  NAT, and TURN not tried.
- **The tap.** XCTest's synthesized touch on the banner, not a finger; the
  lock screen and Answer weren't tried, and nothing was ever sounded.
- The hub library inside the app was 2026-12-13's (`camstead-embed` and its
  binding unchanged since); it isn't used here, the hub is the rig's.

### Rerun (iOS)

```bash
# Linux: the rig, then the Mac's way to it (MAC=user@mac-host)
cd docs/qa/2026-12-17-doorbell && ./rig.sh start fresh && MAC=… ios/tunnels.sh home
sed 's/&a=[^&]*/\&a=127.0.0.1:18751/' private/run/invite.secret > private/run/invite-home.secret
# Mac, in the app tree (a copy, not a git checkout): build and a Simulator of its own
flutter build ios --simulator --debug --dart-define-from-file=env/dev-ci.json
xcrun simctl create "Camstead Doorbell iOS QA" com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro \
  com.apple.CoreSimulator.SimRuntime.iOS-27-0 > <qa>/sim.udid; xcrun simctl boot $(cat <qa>/sim.udid)
# wait ~30 s for apsd, then: xcrun simctl spawn <udid> launchctl kickstart -k system/com.apple.SpringBoard
xcrun simctl install <udid> build/ios/iphonesimulator/Runner.app
# the UI tests (CocoaPods' Ruby for xcodeproj), in <qa>:
ruby docs/qa/2026-12-17-doorbell/ios/make_project.rb ui
xcodebuild build-for-testing -project ui/Doorbell.xcodeproj -scheme DoorbellUITests -destination id=<udid> -derivedDataPath ui/dd
# pair: simctl openurl <udid> "$(cat invite-home.secret)"; ios/ui.sh AlertsUI/testTapSystem BUTTON=Open;
# Pair, Agree, Not now, Turn on (ios/ui.sh AlertsUI/testTapAt X= Y=); ios/ui.sh AlertsUI/testAllow
python3 docs/qa/2026-12-17-doorbell/ios/ring_ios.py warm home   # 30 s apart: a doorbell rings once every 30 s
python3 …/ring_ios.py cold home; IDLE=120 python3 …/ring_ios.py warm home
MAC=… ios/tunnels.sh away            # Linux
python3 …/ring_ios.py warm away; python3 …/ring_ios.py cold away
MAC=… ios/left_home.sh 2             # Linux: home, behind, away, ring
MAC=… ios/tunnels.sh off && ./rig.sh stop
```

A Dart-only branch without a second Xcode build: `flutter assemble` with the
Xcode build's settings (`ios/Flutter/flutter_export_environment.sh`,
`debug_ios_bundle_flutter_assets`), copy its `kernel_blob.bin` into
`Runner.app/Frameworks/App.framework/flutter_assets/`, `codesign --force
--sign -` the framework and the app (`--preserve-metadata=entitlements`),
and `simctl install` over the old one (the pairing stays). #11 was run that
way.
