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
| Away, warm, helper held 6 s | before | 0.45 s | 0.11 s | none in 60 s | none: reopened, the hub sent 493 frames, none drawn |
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
- The before run without a frame is a separate finding: the reopened video
  reached the phone (the hub counted 493 frames sent over 49 s) and the page
  never drew one. Not seen in the other reopened runs; not looked into here.

## Left

- **The iOS Simulator** runs (ring to alert through APNs, tap to first frame,
  at home and through the helper) weren't done in this pass.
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
./rig.sh stop
```
