# "Use as hub": an old Android phone as the hub (2026-10-11)

ADR 0018, item 3. On the hub inside the app ("Phone only"), Settings → Hub
→ **Use as hub** restarts the same hub (cameras, pairing) in home mode: on
the home network for other phones, with away access and alerts. A
foreground service keeps it running with the app closed, and starts it
again after a reboot or an update.

**Captured:** `use_as_hub_qa.sh` on this machine, with the
`camstead_api36_b` emulator (`emulator-5580`, Android 16, API 36) and a
debug build of this tree (Lagoon theme). This machine also ran:
- a test-pattern camera, ffmpeg's `testsrc2` served by mediamtx, so no real
  home is shown;
- a self-hosted helper (`camstead-selfhost` on :8797) as the cloud.

```bash
nix develop -c docs/qa/2026-10-11-use-as-hub/use_as_hub_qa.sh emulator-5580 <out>
```

It runs `integration_test/use_as_hub_test.dart` (Phone only with the
camera, then Use as hub, away access, an invitation). Then it checks the
hub from outside the phone:
1. The emulator forwards a host port to the phone's own address
   (10.0.2.15), not loopback, and the hub answers there.
2. Another phone (`hub/examples/remote_probe`) pairs on that address with
   the invitation. Then it reaches the hub the way it would from away, not
   through the home-network API: a signed offer through the helper, then
   API calls over a WebRTC data channel.
3. With the app in the background for 20 s, it still answers.
4. After a reboot, it answers again without anyone opening the app.
5. After an update (the same build installed again), too.

| # | Screen | File |
|---|---|---|
| 1 | Settings → Hub on the phone's own hub: Use as hub, Off | `01_phone_only.png` |
| 2 | "Make this phone the hub?" | `02_confirm.png` |
| 3 | Then away access, chosen by the owner as after pairing | `03_away.png` |
| 4 | Saved: connecting through the helper | `04_away_saved.png` |
| 5 | On: its home address, Battery, Away, People and Invite | `05_on.png` |
| 6 | Back from the background | `06_back.png` |
| 7 | The service's notification, app in the background | `07_notification.png` |
| 8 | After a reboot, the app never opened | `08_after_reboot.png` |

## Results

`results.txt` of the final run (`exit=0`):

```text
use as hub: restarted at home in 653 ms
at home on 10.0.2.15:47443, 10.0.2.16:47443; service running
1. home network: the hub answers on the phone's own address
2. another phone paired on the home network and reached the hub through the helper
3. background: the hub still answers after 20 s
back in the app; the hub stays on
journey exit=0
   opened: Status: ok
   the app runs the same hub
   before the reboot: stopped=false
4. after a reboot: the same hub answers 7 s after boot, the app never opened
   service: isForeground=true
5. after an update: the same hub answers 3 s after the install, the app not opened
```

Check 2, from `probe.log` (keys and ids cut):

```text
answer via rendezvous in 3.953213ms (hub signature verified)
data channel 'api' open after 69.939519ms
#3 HTTP 200: {"changedBy":null,"mode":"home",…}
#1 HTTP 200: {"cameraCount":1,"helperUrl":"http://10.0.2.2:8797",…}
#2 HTTP 200: {"cameras":[{"activity":{},"brand":"rtsp",…
#4 snapshot over the data channel: HTTP 409, 74 bytes in 1 parts, JPEG=false
4 of 4 responses
```

The snapshot's 409 is expected: the test-pattern RTSP camera has no
snapshots (`"snapshot":false`).

- The service runs as *connected device* (type `0x10`), with its
  notification and its Wi-Fi and multicast locks (in the phone's log after
  each start).
- Turning it on restarts the hub in 0.6–0.9 s (617–905 ms over the runs).

## Found on the way

- **Check 2 passed falsely at first.** The journey started the app with
  `launchApp`'s own `Env`, which ignores `--dart-define`s, so the phone's
  hub connected to the hosted cloud instead of this helper. The probe got
  `hub_offline` from the helper, and the script only checked that an
  answer came back. The journey now uses `Env.fromDefines()`, and the
  script requires the data channel and no error.
- **Then it failed honestly.** The probe advertised a WebRTC candidate on
  127.0.0.1, which inside the emulator is the phone itself. It now takes
  `PROBE_IP` (this machine's LAN address, which the emulator reaches through
  its NAT).
- **HTTPS from the hub inside the app failed on Android.** reqwest's
  platform verifier needs Android's Java context. Push registration, the
  relay allowance and the rendezvous lookup to a hosted cloud all failed;
  this QA's helper is plain HTTP, so it didn't show here. Fixed with
  webpki-roots on Android (`camstead-hub/src/http.rs`), found with Away
  alerts (`docs/qa/2026-10-11-away-alerts`).

- **`flutter test` force-stops and uninstalls the app when a journey ends**
  (`--no-uninstall` keeps it). A force-stopped app gets no boot or update
  broadcast until it's opened, so the script installs the normal build
  over the journey's and opens it once, as an owner would.
- **A journey that relaunches the app must read its services again.** The
  journey kept the first launch's sessions after its clean start and failed
  with "no active hub". `phone_only_test` and `phone_to_hub_test` had the
  same bug; all three are fixed.
- **`adb reboot` skips Android's shutdown.** An app opened seconds before
  then came back "stopped" (Android saves that state a little later), got no
  boot broadcast, and the hub stayed off. The script reboots with `svc power
  reboot`, as from the power menu.
- **The service starts the hub only when the app hasn't** in that process
  (at boot, after an update, in a restarted process). Otherwise a late start
  on the service's thread could undo what the app just did.

## Not checked here

- A real old phone, for days: battery, heat, a phone vendor's own app
  killers (the Battery row opens Android's settings for them).
- Alerts from it: Away-mode pushes go through the helper as from any hub
  (`hub/crates/camstead-hub/src/push.rs`); iPhones also need Firebase's APNs
  key.
- Live video from another phone, and any phone on another network
  (cellular, another NAT). The data channel here ran between this machine
  and the emulator on the same machine.
