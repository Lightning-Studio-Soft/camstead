# Phone only and the phone's network (2026-10-18)

The owner, on the iPhone in Phone only: away from the home's Wi-Fi the
camera "does not connect" (the tile said Offline), and back on the Wi-Fi
"the app isn't reacting to wifi changes (actually it did after a while)".
ADR 0048 has what changed and why.

## Where the delay came from

The app talks to the hub inside it on loopback, so its own link never
moved: the delay was the hub's backoff with the cameras. Away from home
each RTSP try waits out its 10 s DESCRIBE timeout (the home address goes
out the mobile network and nobody answers), then 10 s of backoff, so the
Wi-Fi coming back lands anywhere in a 20 s cycle. In the hub's log
before the change:

```
00:15:29.74  rtsp: describe timed out; retrying source=Garden/sub attempt=24
00:15:49.74  rtsp: describe timed out; retrying source=Garden/sub attempt=25
00:16:09.75  rtsp: describe timed out; retrying source=Garden/sub attempt=26
00:16:21.04  streaming source=Garden/sub
```

The camera's events loop (Reolink) has the same backoff, and Reolink's
driver answers a remembered failed login for 2 s. The tile also said
"Offline" only after 15 to 20 s without video (15 s, then the 5 s status
tick), and a live view left open said "Camstead couldn't start. Reopen
it." (the words for the hub inside the app not starting), then waited
for Retry.

After: the app sees the network settle (700 ms), the hub inside it reads
its interfaces again and tries every camera that isn't online at once
(a try still hanging on the mobile network starts over), and the tiles
say "Connecting":

```
2658  camera status camera=Garden status=Connecting
2658  network changed: trying the cameras again now cameras=1 down=1 streams=1
8263  network changed: trying the cameras again now cameras=1 down=1 streams=1
8264  rtsp: the network changed; retrying source=Garden/sub attempt=1
9589  streaming source=Garden/sub
9589  camera status camera=Garden status=Online
```

(ms after airplane mode went off: mobile data came back first at 2.7 s,
the emulator's Wi-Fi at 8.3 s.)

## Timings

Seconds after the network came back (`cmd connectivity airplane-mode
disable`, or `svc wifi enable` with mobile data on), three cycles each,
after 30 s away. "Hub" columns are the hub's own log (to the
millisecond); "screen" columns are uiautomator, polled, so a second or
two late. Live video is timed from the network back, with the tile tapped
as soon as the screen showed it online.

| | Before (1740974) | After |
|---|---|---|
| Tile down after the cut (screen) | "Offline" at 19.1 to 24.2 | "Out of reach" at 3.2 to 4.7 |
| "Connecting" | never: "Offline" until online | the moment the app saw the Wi-Fi (6.2 to 8.3, the emulator's Wi-Fi joining) |
| Camera online (hub) | 9.8, 16.8, 17.8, 20.2, 25.2, 27.5 (median **19.0**) | 7.5, 7.7, 7.8, 9.0, 9.4, 9.6 (median **8.4**) |
| Online after the app saw the Wi-Fi (hub) | (no signal: 10 to 20 s backoff) | 0.9 to 1.6 |
| Tile online (screen) | 12.3 to 30.3 (median 22.8) | 9.3 to 11.9 (median 10.1) |
| Video to the app (hub, `viewer streaming`) | 15.1 to 35.2 (median 26.8) | 12.2 to 15.5 (median 13.9) |
| "Live · Standard" (screen) | 17.5 to 42.2 (median 32.4) | 14.7 to 21.6 (median 18.3) |

Per cycle (`runs/before.csv`, `runs/after.csv`; ms):

| Cycle | Before: hub online | After: Wi-Fi seen, hub online |
|---|---|---|
| airplane 1 | 27 458 | 6 207, 7 450 |
| airplane 2 | 25 192 | 6 915, 7 795 |
| airplane 3 | 9 764 | 8 263, 9 589 |
| wifi 1 | 16 807 | 7 575, 9 042 |
| wifi 2 | 20 204 | 8 058, 9 377 |
| wifi 3 | 17 794 | 6 181, 7 748 |

- What's left after the change is the platform: the emulator's Wi-Fi
  takes 5.5 to 7.5 s to join again, then RTSP's DESCRIBE, SETUP, PLAY and
  the first frame about 1.2 s. In airplane cycles mobile data comes back
  first (2.0 to 2.8 s): the hub tries then too, and a try that hangs on
  the mobile network is started over when the Wi-Fi arrives
  (`rtsp: the network changed; retrying`).
- On the Wi-Fi the tile says "Connecting" for that 1.2 s, too short for
  the polled screen to catch: `shots` holds the camera's port shut on the
  Wi-Fi for a moment to show it (04).
- Live view left open across a cut (06 to 08) said "Out of reach", then
  came back by itself 13.6 s and 17.2 s after `svc wifi enable` (two
  runs). Before, the view kept its failure until Retry (from the code;
  not timed).

## Screenshots

API 36 emulator, after build, Lagoon, 1× text, test-pattern camera
"Garden", taken by `network_qa.sh shots` with `adb exec-out screencap`.

| # | Screen | File |
|---|---|---|
| 1 | Cameras, on the Wi-Fi, online | `01_online.png` |
| 2 | Wi-Fi off (mobile data): "Away from home? / Cameras need your Wi-Fi", the tile "Out of reach" | `02_away_mobile.png` |
| 3 | The info button's sheet: a hub at home, a computer or an old Android phone | `03_away_sheet.png` |
| 4 | Wi-Fi back, the camera being tried again: "Connecting", no line | `04_back_connecting.png` |
| 5 | Online again | `05_back_online.png` |
| 6 | Live view | `06_live.png` |
| 7 | Live view, Wi-Fi off: "Out of reach" (was "Camstead couldn't start. Reopen it.") | `07_live_away.png` |
| 8 | Wi-Fi back: the video again, without Retry | `08_live_back.png` |
| 9 | After the owner's decision (later on 2026-10-18; golden render, demo data, three themes at 1× and 2×): live view away says "Live view away needs a hub", See how and Retry | `09_live_away_needs_hub.png` |
| 10 | The same on Cameras: "Away from home? / Live view away needs a hub" (golden render) | `10_cameras_away_needs_hub.png` |

Goldens (Lagoon, Lagoon Night, Sunrise; 1× and 2×) in
`app/test/goldens/goldens/linux/`: `cameras_away_grid.png`,
`cameras_away_list.png`, `cameras_back_on_wifi.png`,
`needs_a_hub_away.png` (`test/goldens/network_golden_test.dart`).

## How it was run

- **Device:** an API 36 `google_apis` x86_64 emulator on emulator-5596
  (`network_qa.sh emulator`), 1080 × 2280, Lagoon, 1× text.
- **Builds:** debug APKs for x86_64 with the hub library from the same
  source (`cargo ndk -t x86_64 … --profile embed -p camstead-embed`):
  "before" from 1740974, "after" from this branch (the screenshots from
  the same build plus the live view's "Out of reach", which changed no
  timing).
- **Camera:** mediamtx and two ffmpeg test patterns on the host
  (`network_qa.sh camera start`, RTSP :18557, main 1280×720 at 20 fps,
  sub 640×360 at 10 fps), added in Phone only as an RTSP camera at
  10.0.2.2.
- **Away from home:** the emulator's mobile data reaches the host like its
  Wi-Fi, so `away on` drops the camera's port on the cellular link
  (`iptables … -o eth0 … -j DROP`, after `adb root`). Connections then
  hang until their timeout, as on a phone away from home.
- **A cycle:** with Garden online, cut the network (`airplane`: airplane
  mode; `wifi`: Wi-Fi off, mobile data on), wait until the tile is down,
  hold 30 s, bring the network back, then time what the tile says
  (uiautomator, polled, so within about a second; the dump takes about
  1 s here), what the hub logged (its own clock, `files/phone-hub.log`),
  and live video ("Live · Standard", the tile tapped as soon as it's
  online). Three cycles of each, under `app/tool/lock.sh emulator`.

```
docs/qa/2026-10-18-network-changes/network_qa.sh camera start
docs/qa/2026-10-18-network-changes/network_qa.sh emulator
docs/qa/2026-10-18-network-changes/network_qa.sh install <apk>
docs/qa/2026-10-18-network-changes/network_qa.sh setup
docs/qa/2026-10-18-network-changes/network_qa.sh away on
app/tool/lock.sh emulator docs/qa/2026-10-18-network-changes/network_qa.sh cycle <out> airplane 3 30
app/tool/lock.sh emulator docs/qa/2026-10-18-network-changes/network_qa.sh cycle <out> wifi 3 30
app/tool/lock.sh emulator docs/qa/2026-10-18-network-changes/network_qa.sh shots <out>
docs/qa/2026-10-18-network-changes/network_qa.sh emulator stop
docs/qa/2026-10-18-network-changes/network_qa.sh camera stop
```

The raw cycles are in `runs/` (`before.csv`, `after.csv`).

`make native` built the library for arm64-v8a, armeabi-v7a and x86_64;
each exports 13 `camstead_*` symbols now (`llvm-nm -D --defined-only`),
`camstead_hub_network_changed` the new one, and armeabi-v7a's clippy is
clean (`cargo ndk -t armeabi-v7a … clippy --profile embed -p
camstead-embed -- -D warnings`).

## Not verified here

- **The iPhone.** iOS's signal is NWPathMonitor through connectivity_plus;
  it wasn't run on a phone or the Simulator. The iOS hub library needs
  `app/tool/build_native.sh ios` on the Mac for the new symbol.
- **A Reolink camera.** The driver's part (a failed login no longer held
  back after a network change) is tested against a closed port, not the
  the test E1 Pro, which this task didn't touch.
- **A real hub at home.** The link's check after a network change is
  covered by tests with a fake hub, not on a device.
