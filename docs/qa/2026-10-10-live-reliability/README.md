# Live video and PTZ reliability (2026-10-10)

**Before you run the scripts:** `export MAC=user@mac-host` (the Mac over SSH; the scripts stop if it is unset).

Laggy video, one freeze, and a camera that kept turning after the joystick
was let go (iPhone, hub on the NixOS machine, E1 Pro): how it was measured,
what was found, and what changed.

## Setup

- **Phone:** a real iPhone 17 Pro Max (iOS 26.6), on USB to the Mac;
  debug build of this tree, run by `flutter test` from the Mac.
- **Hub:** release build on the NixOS machine (Wi-Fi), real E1 Pro
  (fw 3.1.0.4417, Wi-Fi signal −26 dBm).
- **Network:** the NixOS firewall drops the hub's API port, so the phone
  paired and talked to the hub through the dev cloud's rendezvous
  (`--cloud-url`). Video ran peer to peer on the LAN (RTT 5–45 ms).
- **No pictures** in git: frames and snapshots from a real camera are kept
  out of it (rule 11).

```sh
cd hub && KC=<signing keychain folder on the Mac> CLOUD_URL=<dev ApiUrl> \
  ../docs/qa/2026-10-10-live-reliability/live_qa.sh <out> [soak s]
# a hub that already has an owner: add TOKEN=<an owner's or admin's device
# token> (the phone pairs as a member; a console code pairs only the first)
# phone on Wi-Fi only (unlocked): WIRELESS=1 runs it through `flutter drive`
# HD pans with a viewer in headless Chrome on the Mac:
TOKEN=<device token> HUB_LOG=<hub log> \
  ../docs/qa/2026-10-10-live-reliability/hd_pans.sh <out> [pans]
```

`live_qa.sh` pairs the phone with a fresh link and polls the camera's motor
position every 0.4 s (`/dev/cameras/<id>/ptz`, Baichuan cmd 433). It runs
`integration_test/live_reliability_test.dart` on the iPhone, then checks
that the camera was still within 1.5–4 s of every joystick release. The
journey logs the receiver's counters every second (`stats.jsonl`). It soaks
Standard, then works the joystick (holds, a tap, a direction change, a hold
past the hub's 2 s renewal, flicks, leaving the screen mid-hold), then
soaks HD.

## What was wrong

| Symptom | Cause | Fix |
|---|---|---|
| The camera kept turning after letting go | **1.** The joystick disappears while the camera is offline. Disposed mid-hold, it never reported the release, and the app re-sent "move" every second. **2.** Move and stop requests went out in parallel; on the hub a stop could reach the camera first, and the move's auto-stop then skipped itself. **3.** Over the camera's HTTPS API each command took 5–9 s, or failed. | The joystick reports a disposal as a release. The app sends one PTZ request at a time (newest first, 3 s cap, one retry for a stop). The hub keeps one queue per camera (`ptz.rs`): renewals only extend the 2 s deadline, failed stops are retried, and the motor position is checked after a stop. Reolink PTZ goes over Baichuan: 40–180 ms |
| Laggy video | Each joystick renewal and snapshot cost the E1 Pro a TLS handshake (1–10 s each; RTSP stalled twice while PTZ ran over HTTPS). Unpaced HD keyframes lost 12–32 % of their packets on Wi-Fi: freezes every 2 s, jitter buffer 400–670 ms | PTZ and snapshots over Baichuan. A pacer at 3× the stream's rate (`pacer.rs`). A keyframe request re-sends only a GOP under 1 s old |
| A freeze | The camera stopped sending (RTSP stalls of 16–90 s). The app had no stall detection: the picture stayed frozen with "Live" | The app reads `framesDecoded` every 2 s. After 4 s without a frame it shows "Reconnecting…" and swaps in a fresh session behind the last picture (HD comes back in Standard), with one more try before the error and Retry. The hub no longer serves a stale GOP as live |
| HD froze for 5–25 s, and the camera kept turning after a stop (found here) | With HD, the E1 Pro served main and the hub's always-on sub at once: a pan or a recording start then froze both streams, its SD recording and every command, so a stop couldn't land (7 of 14 pans) | The hub gives the E1 family one stream at a time: sub pauses while HD is watched, and clips and health use main (0 of 8 pans froze). PTZ commands give up after 3 s and retry |
| A quick flick didn't turn the camera (found here) | Inside the scroll view the joystick's first move arrives as a pan *start*, which it ignored | It handles the start too |
| Requests stalled for a second after going back to the cameras, away from home (found here) | `nudge()` (run whenever the grid comes back) restarted the socket, which closed the working remote session before knowing the LAN was back | It probes the home addresses first and switches only when one answers |
| Slow start away from home (found here) | iOS never reported ICE gathering complete: every session waited the full 4 s | `gatherIce` stops 300 ms after the candidate type it needs: 361–387 ms |

## Runs

| Pass | Hub / app | Standard | HD | PTZ |
|---|---|---|---|---|
| 1 | PTZ over Baichuan, `ptz.rs`; app stall watchdog | 120 s: 9.9 fps, 0 of 3779 lost, no freeze | 12–32 % loss per keyframe, freezes every 2 s; then the camera stopped both streams for ~24 s | not reached |
| 2 | + pacer, keyframe rule, Baichuan snapshots | 120 s: 10.1 fps, 0 of 3898 lost | **0 of 1028 lost**; the camera stopped both streams 4 s in, for ~42 s | camera offline (no joystick) |
| 3 | + ICE early exit, recovery ×2, HD → Standard | 90 s: 9.9 fps, 0 of 2767 lost; first frame 4.0 s (5.1–5.5 s before) | not reached (test tapped an off-screen chip) | moves 90–160 ms, stop 90 ms; first moves of gestures lost (flick bug) |
| 4 | + joystick handles the pan start | 90 s: 10.1 fps, 0 of 2917 lost; first frame 2.8 s | swap made, then the phone's decoder showed no new frames; recovery hit the dropped remote session | 13 gestures: moves 38–133 ms, stops 31–80 ms, none left turning; leaving mid-hold: stop 1.2 s late (the remote session was rebuilt) |
| 5 | + `nudge()` keeps the remote session; busiest-receiver stats | 90 s: 9.9 fps, 0 of 1675 lost; first frame 3.0 s | 3.0–3.3 Mbps, 0 NACKs, 0 loss, no camera stall (test failed on a scrolled-away label) | 13 gestures: stops 41–97 ms, none left turning; leaving mid-hold: stop 0.5 s after leaving, no rebuild |
| 6 | (journey fixes only) | 90 s: 9.9 fps, 0 of 2350 lost; first frame 2.4 s | not reached (the journey looked the cubit up through the scrolled-away back button) | 13 gestures, none left turning |
| **7** | (journey fixes only) | 90 s: **9.9 fps, 0 of 2510 lost**, no freeze; first frame 3.4 s | swap **2.2 s**; 90 s: **20.1 fps** (p5 19.1), no second without a frame, 2 freezes (0.5 s), 207 of 35281 lost (0.6 %), 6 NACKs, 0 PLIs, jitter buffer 266 ms; ended playing HD | **13 gestures, none left turning**; the journey passed |

| **8** (iOS Simulator on the Mac; the iPhone was locked) | + one stream at a time (E1 family), PTZ fails fast; the journey also works the joystick in HD | 90 s: 9.6 fps, 0 of 2189 lost, no freeze; first frame 1.0 s | swap 2.7 s; 90 s: 20.0 fps (p5 19.0), no second without a frame, 1 freeze (0.3 s), **0 of 33935 lost**; after 11 gestures in HD, 30 s more: 20.0 fps, 0 of 11074 lost, still HD | **24 gestures (13 Standard, 11 HD), none left turning**; at the hub, moves mean 113 ms (max 260), stops mean 103 ms (max 384) |

| 9 (the iPhone, USB) | as 8 | 90 s: 10.0 fps, 0 of 2958 lost, no freeze; first frame 1.8 s | swap 3.9 s; 90 s: **20.1 fps, no freeze, 0 of 35402 lost**. On the 11th gesture in HD the camera froze anyway, with one stream: 13.7 s without video, no answers for ~25 s. The app came back in Standard within 4 s; the camera overshot by ~0.35 s (700 units for a 0.25 s flick), not to its end | 24 gestures: none seen turning, 4 unmeasured (the camera answered no position reads). The hub log shows two stop rounds that failed (9.6 s each) during the freeze |
| **10** (the iPhone, USB) | as 8 | 90 s: 9.9 fps, 0 of 2738 lost, no freeze; first frame 1.6 s | swap 1.9 s; 90 s: 20.2 fps, no second without a frame, **0 of 35037 lost**, 6 short freezes (1.6 s; the phone's link: frames came in bursts, RTT up to 140 ms, while the camera's stream never paused more than 259 ms); after 11 gestures in HD, 30 s more: 20.1 fps, 0 of 11434 lost, still HD | **24 gestures, none left turning** (1 unmeasured); at the hub, 1 stop of 1.1 s, no stream gap of 2 s or more; the journey passed |

PTZ commands at the hub (passes 4–6, Baichuan): 45 moves, mean 112 ms;
39 stops, mean 70 ms. Two outliers (1.4 s and 0.4 s) came while the camera
was busy. Before: 5–9 s over HTTPS, or a failure.

## HD and the camera

**Found:** the E1 Pro freezes when it serves its main and sub streams at
the same time. HD opened main next to the hub's always-on sub stream. A
pan, or the camera starting a recording on motion, then often stopped
everything for 5–25 s:
- both RTSP streams;
- the camera's own SD recording (its files around each freeze end early:
  one is 8 s long with 15 s of post-recording set);
- every command, over Baichuan and HTTPS. A stop sent during a pan didn't
  land, and the camera turned to its end. That is the joystick that "got
  stuck".

The camera's ping stayed normal, and the hub never stops reading
(frames go out through a `broadcast` channel).

**The A/B test.** `hd_pans.sh` does 1 s pans, 35 s apart, with an HD viewer
in headless Chrome on the Mac. A pan "froze" when video stopped for 2 s or
more, or when the stop took seconds and the camera overshot. The modes were
interleaved over 25 minutes:

| The camera serves | Pans | Froze | Stop (ok pans) |
|---|---|---|---|
| main + sub (HD, before) | 14 | **7** | 0.14–0.38 s |
| main only (QA build without sub) | 13 | **0** | 0.11–0.47 s (one 2.2 s) |
| sub only (Standard) | 8 | **0** | 0.09–0.15 s |
| main + sub on the hub, one at a time (**the fix**) | 8 | **0** | 0.12–0.39 s (one 1.7 s); longest video gap 665 ms |

With the fix, the journeys on the Simulator and the iPhone (passes 8–10)
added 33 HD gestures. **One froze** (pass 9), so HD with one stream open
froze on 1 of 54 pans in all, against 7 of 14 with both. That one freeze
was shorter on the controls: the camera overshot by about 0.35 s, not to
its end. It is still a camera freeze and can't be fixed from the hub. If
it matters, these change the camera itself, and none were tried here:
- a lower HD bitrate or frame rate (Settings → camera → Video);
- pre-recording off (the camera then starts its clips at the motion).

**The fix.** `CameraDriver::single_stream` is true for the Reolink E1 family:
- while HD has viewers and Standard has none, the hub pauses sub;
- main disconnects as soon as HD's last viewer leaves, and sub is back a
  second later;
- event clips and video health use main meanwhile.

Checked on the camera:
- sub paused within 2 s of HD opening;
- a person event during HD made a 2880×1616 clip (296 frames, 14.8 s);
- after HD, sub resumed 1 s after main closed, and the next clip was
  896×512;
- the camera stayed Online throughout.

A Standard→HD swap still has both streams open for about 2 s, and so does
a second phone watching Standard.

**30 minutes of HD** (Chrome on the Mac, the camera in night mode), with
the fix:
- 36,511 frames (19.9 fps);
- the longest gap in the camera's stream was 387 ms, with no stall and no
  reconnect;
- the viewer saw 15 NACKs and 0 PLIs, and lost packets in 9 of 360
  five-second windows (at most 1.9 %);
- at the end, main disconnected 1 s after the viewer left, and sub was back
  1 s later.

**Also found:**
- An SD card search (the recordings screen) stops both streams for about
  10 s: `Search` took 7.7 s.
- Killing headless Chrome leaves its WebRTC session open for about 30 s
  (ICE consent). The app closes its sessions itself.

**Earlier notes, now explained:**
- In passes 1 and 2 the camera stopped both streams 4–14 s after HD
  started, for 20–90 s.
- HD to a viewer on the hub machine ran 4 minutes clean, because nothing
  turned or moved.

**The app still copes** if a camera freezes: within 4 s it comes back in
Standard ("HD isn't available now"), it tries twice, then it shows the error
with Retry. PTZ commands give up after 3 s and are retried until the camera
answers. They no longer fall back to the camera's HTTPS API, which took 12 s
more.

## Not checked here


- **The LAN path.** The firewall drops the hub's API port, so every run used
  the rendezvous. Open it to test the phone at home on plain HTTPS.
- **Cellular, two phones at once, and a real thumb on the joystick.** The
  joystick runs used synthetic gestures.
