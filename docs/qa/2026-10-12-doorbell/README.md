# Doorbell ring and answer (2026-10-12)

ADR 0023. A camera's `visitor` (its doorbell pressed) now rings: a push
in any mode with Answer and Dismiss, a ring sheet in the app, at most one
ring per camera every 30 s. Answer opens the camera's live view talking.

**Captured (Android):** `doorbell_qa.sh` on this machine, with the
`camstead_api36_b` emulator (`emulator-5580`, Android 16, API 36, Google
APIs image so FCM works) and a debug build of this tree (Lagoon theme).
This machine also ran:
- a fresh hub (`hub/target/debug/camstead-hub`), in Home mode, with its
  helper locked to the one below and its dev console on loopback;
- a test-pattern camera named "Front Door" (ffmpeg's `testsrc2` through
  mediamtx; an RTSP camera, so no speaker), so no real home is shown; the
  ring's picture is the app's demo illustration
  (`app/assets/demo/door_person.png`);
- the self-hosted helper (`camstead-helper`) with real FCM (Camstead's
  Firebase project).

```bash
FCM_SERVICE_ACCOUNT_FILE=<main checkout>/cloud/private/firebase-service-account.json \
  nix develop -c docs/qa/2026-10-12-doorbell/doorbell_qa.sh emulator-5580 <out>
```

The script is the hub's owner; the app pairs with an admin invite. The
journey (`app/integration_test/doorbell_test.dart`):
1. **Demo mode** (the demo's Front Door has a speaker): a ring shows the
   sheet; Answer opens its live view, talking. A quiet ring says so;
   Dismiss sends it away.
2. **The real hub.** For each step the script presses the doorbell (the
   dev console's `simulate/visitor?seconds=1`, with the picture):
   - `answer`: the app in the background (Home key). The alert comes with
     Answer and Dismiss; the script taps Answer in the shade, and the
     camera's live view opens. The test camera has no speaker, so it says
     "Talk isn't available here".
   - `sheet`: the app open. The ring sheet shows, and the alert on the
     Doorbell channel; the sheet's Answer opens the camera and clears the
     alert.
   - `presses`: five presses 2 s apart. One ring, one alert.
   - `quiet`: quiet hours around now, in the phone's time zone. The ring
     comes, quietly (the sheet says so; the alert is silent).
   - `muted`: the camera muted. Nothing.
   - `dismiss`: the app in the background; the script taps Dismiss in the
     shade, then brings the app back. The alert is gone, nothing opened.

   Between steps the journey waits for the hub's 30 s spell to end.

| # | Screen | File |
|---|---|---|
| 1 | Demo: the ring sheet rising over the Cameras tab (bell swinging, what the Front Door sees) | `01_sheet.png` |
| 2 | Demo: Answer opened Front Door's live view, talking (the microphone button lit) | `02_answered_talking.png` |
| 3 | Demo: a ring in quiet hours ("Quiet hours: no sound", a still bell) | `03_sheet_quiet.png` |
| 4 | Real hub, app in the background: "Doorbell · Front Door" in the shade, with its picture, Answer and Dismiss | `04_notification.png` |
| 5 | Its Answer, tapped in the shade: Front Door's live view (a test pattern), "Talk isn't available here" | `05_answered_from_alert.png` |
| 6 | Real hub, app open: the ring sheet at the bottom, Android's heads-up alert (the ringtone) at the top | `06_sheet_real_hub.png` |
| 7 | Real hub, quiet hours: the quiet ring sheet | `07_quiet_real_hub.png` |
| 8 | Real hub, app in the background: the shade right after Dismiss, the ring gone | `08_after_dismiss.png` |

The test camera has no snapshot capability, so its sheet shows the door
placeholder; the alert's picture is the one the script handed the hub.

## Results

On this tree rebased on `main` (e8e23b2), 2026-10-12. The journey's lines
(`exit=0`):

```text
demo: Answer opened Front Door, talking
demo: a quiet ring says so; Dismiss sends it away
paired as admin
registered for push (fcm)
in home mode, from the background: Answer opened Front Door; no speaker, so it says so
open app: the ring sheet, and "Doorbell · Front Door" on the doorbell channel
the sheet's Answer opened Front Door and cleared the alert
5 presses in 10 s: 1 ring, 1 alert
quiet hours around now: a quiet ring
muted camera: no ring, no alert
Dismiss in the shade: the alert went, nothing opened
DOORBELL_DONE
```

The script's lines:

```text
ring (app in the background): 204
Answer tapped in the shade
ring (sheet): 204
press 1: 204 … press 5: 204
ring (quiet): 204
ring (muted): 204
ring (dismiss, app in the background): 204
Dismiss tapped in the shade
journey exit=0
hub: presses 10, rings 6, held back 4
hub: 2026-10-12T18:50:38Z doorbell ring camera=Front Door
hub: 2026-10-12T18:50:39Z push sent count=1 kind="visitor"
hub: 2026-10-12T18:51:23Z doorbell ring camera=Front Door
hub: 2026-10-12T18:51:23Z push sent count=1 kind="visitor"
hub: 2026-10-12T18:51:56Z doorbell ring camera=Front Door
hub: 2026-10-12T18:51:56Z push sent count=1 kind="visitor"
hub: 2026-10-12T18:51:58Z doorbell pressed again: no new ring camera=Front Door
hub: 2026-10-12T18:52:00Z doorbell pressed again: no new ring camera=Front Door
hub: 2026-10-12T18:52:02Z doorbell pressed again: no new ring camera=Front Door
hub: 2026-10-12T18:52:04Z doorbell pressed again: no new ring camera=Front Door
hub: 2026-10-12T18:52:29Z doorbell ring camera=Front Door
hub: 2026-10-12T18:52:29Z push sent count=1 kind="visitor"
hub: 2026-10-12T18:53:02Z doorbell ring camera=Front Door
hub: 2026-10-12T18:53:02Z push sent count=0 kind="visitor"
hub: 2026-10-12T18:53:39Z doorbell ring camera=Front Door
hub: 2026-10-12T18:53:39Z push sent count=1 kind="visitor"
```

- **Home mode:** the hub stayed in Home mode the whole run; every ring was
  pushed anyway.
- **Rate limit:** the five presses were five events; the first rang, the
  other four were held back.
- **Quiet hours:** the ring was still pushed (count=1), quietly.
- **Muted:** the ring was decided, then no phone wanted it (count=0).

## Found on the way

- **Dismiss in the shade did nothing** (run 6):
  flutter_local_notifications doesn't declare the receiver its actions
  that don't open the app need. It's now in `AndroidManifest.xml`
  (`app/AGENTS.md` → Traps). Also, the alert's picture, arriving after a
  Dismiss, would have brought the alert back ringing: the update now
  checks the alert is still there.
- **The helper needs an FCM service account.** Without one the first run's
  helper died at once, and the hub's push failed. The
  script now takes `FCM_SERVICE_ACCOUNT_FILE` and stops when the helper
  isn't up.
- **The first sheet's screenshot can miss it.** In one run, frame 1 was
  captured before the sheet was drawn (the test had found it). Look at the
  frames before trusting a run.
- **The sheet first dropped from the top**, where Android's heads-up alert
  covered it while the app was open. It now rises from the bottom.
- **`access_updates_test.dart`** waited a fixed 20 ms for the device read;
  under load it failed 1 run in 3. It now polls.

## Not checked here

- **iOS.** No Mac was used: the extension's Swift (ring
  category, time-sensitive, shorter picture wait) wasn't compiled or run,
  nor `tool/test_push_extension.sh` with `ring.json`. The time-sensitive
  entitlement needs Apple's developer console.
- **A real doorbell**, in this run (one was tested since:
  [2026-12-05](../2026-12-05-v1/reolink-doorbell/README.md)) (a Reolink Video Doorbell's Baichuan `visitor`, an
  ONVIF doorbell's topic). The hub's event path is the same one the dev
  console drives.
- **Talking through a real speaker after Answer.** The test camera has no
  backchannel; talk after Answer was seen in demo mode (no microphone) and
  in the cubit and widget tests. The microphone prompt itself wasn't
  exercised on the emulator.
- **Dismiss in the shade while the app is open** clears the alert but not
  the in-app sheet (the action runs in a background isolate); the sheet
  leaves after 30 s.
