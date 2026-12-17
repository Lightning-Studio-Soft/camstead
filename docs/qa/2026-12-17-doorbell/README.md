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

## Left

- **The iOS Simulator** runs (ring to alert through APNs, tap to first frame,
  at home and through the helper) weren't done in this pass.
- **Away, faster:** the live request still waits out the 5 s home timeout
  before the reopen; sending it through the helper as soon as the session is
  up would save those seconds.
- The same runs on an unloaded machine, and on real phones, for numbers that
  aren't upper bounds.

## Rerun

```bash
cd hub && CARGO_INCREMENTAL=0 cargo build -p camstead-hub --bin camstead-hub -p camstead-dahua --example fake_dahua
cd docs/qa/2026-12-17-doorbell && ./rig.sh start fresh   # HUB_LOG=info,camstead_media=debug,camstead_hub::remote=debug: the live offer and tunnel requests
# emulator: adb root; install the profile APK; pm grant … POST_NOTIFICATIONS;
# am start -a android.intent.action.VIEW -d "$(cat private/run/invite.secret)" com.mycamstead.app; Pair, Agree
DEV=emulator-5670 python3 -I time_ring.py warm            # 32 s apart: a doorbell rings once every 30 s
adb shell iptables -A OUTPUT -d <hub LAN address> -p tcp --dport 18751 -j DROP   # away
DEV=emulator-5670 python3 -I time_ring.py warm away
HOLD=6 DEV=emulator-5670 python3 -I time_ring.py warm away   # the helper late: the tap lands first
./rig.sh stop
```
