# Notification controls and alert pictures (2026-10-12)

ADR 0019. Settings → Notifications says what this phone hears about from
the hub: kinds, cameras, pictures and quiet hours. The hub applies it before
each push. An alert now brings the event's picture: the hub seals it and
leaves it with its helper for an hour, and the push carries its id and key.

**Captured (Android):** `alert_pictures_qa.sh` on this machine, with the
`camstead_api36_b` emulator (`emulator-5580`, Android 16, API 36, Google APIs
image so FCM works) and a debug build of this tree (Lagoon theme). This
machine also ran:
- a fresh hub (`hub/target/debug/camstead-hub`), with its helper locked to
  the one below and its dev console on loopback;
- a test-pattern camera (ffmpeg's `testsrc2` through mediamtx), so no real
  home is shown; its picture is the app's demo illustration
  (`app/assets/demo/yard_person.png`);
- the self-hosted helper (`camstead-helper`) with real FCM (Camstead's
  Firebase project, `cloud/private/firebase-service-account.json`), which
  keeps pictures in its own folder.

```bash
nix develop -c docs/qa/2026-10-12-alert-pictures/alert_pictures_qa.sh emulator-5580 <out>
```

The script is the hub's owner; the app pairs with an admin invite. The
journey (`integration_test/alert_pictures_test.dart`) sets Away, then asks
for a person on the camera (the hub's dev console, with the picture) four
times:
1. With every alert on: the alert, then the same alert with its picture.
2. With the camera muted: no alert.
3. With quiet hours around now, in the phone's time zone: no alert.
4. With pictures off: the alert in words, and nothing left at the helper.

| # | Screen | File |
|---|---|---|
| 1 | Settings → Notifications on a real hub (a test-pattern camera detects no kinds, so only Cameras) | `01_notifications.png` |
| 2 | The alert with its picture: "Person · Porch" | `02_notification.png` |
| 3 | Porch muted | `03_muted.png` |
| 4 | iOS: the alert pressed open, with the picture the extension fetched from the dev cloud | `04_ios_picture.png` |

## Results

The journey's lines (`exit=0`):

```text
paired as admin
registered for push (fcm)
alert: "Person · Porch"
muted camera: no alert
quiet hours around now: no alert
pictures off: the alert in words only
ALERT_PICTURES_DONE
```

The script's lines:

```text
person (picture): 204
the notification shade captured
person (muted): 204
person (quiet): 204
person (pictures off): 204
no picture left at the helper
journey exit=0
pictures left at the helper: 1
phone: alert picture shown (12964 bytes)
hub: 2026-10-12T13:42:53Z push sent count=1 kind="person"
hub: 2026-10-12T13:42:53Z alert picture left bytes=12992
hub: 2026-10-12T13:43:16Z push sent count=0 kind="person"
hub: 2026-10-12T13:43:52Z push sent count=0 kind="person"
hub: 2026-10-12T13:44:28Z push sent count=1 kind="person"
helper: pictures taken: 1
```

- The hub left 12,992 sealed bytes, which is the 12,964-byte JPEG plus a
  12-byte nonce and a 16-byte tag. The phone opened the same 12,964 bytes.
- The muted and quiet alerts were never sent ("count=0"); the events were
  still kept.

## iOS

**Captured:** `docs/qa/2026-10-11-ios-push/push_ios_qa.sh` on the Mac, with
the "Camstead QA" Simulator (iOS 27.0) and a debug build of this tree:

```bash
PICTURES=<dev ApiUrl> docs/qa/2026-10-11-ios-push/push_ios_qa.sh <simulator udid> <out> apns
```

- The QA hub runs with the dev cloud as its helper, so it registers there
  and the app learns that address.
- `push_probe --picture` seals the demo illustration and leaves it on the
  dev cloud (`PUT /v1/relay/pictures/{id}`, signed as the hub, stored in
  DynamoDB). It then sends the push straight to APNs (the run predates the
  APNs key fix; the extension does the same whichever way the push comes).
- The journey turns off "Hide pictures on the lock screen" first. With it
  on, iOS adds no picture.
- In the background step, a UI test presses the alert open before tapping
  it.

```text
pictures shown on the lock screen
registered with the hub through FCM
foreground: the extension wrote "Person · Test camera"
background: a tap on the alert opened its event (person)
picture left at the helper (24324 bytes)
APNs answered 200
ALERT_EXPANDED
journey exit=0
```

The Simulator's log shows the extension's fetch (200 in 84 ms) and
"replacement content … attachments: 1". On iOS 27 the short banner shows no
thumbnail; the picture appears when the alert is pressed open (frame 4).

## Found on the way

- **`/tmp` on this machine is a nearly full tmpfs.** `flutter test` stalled
  with no test running, and three hub tests lost their clips: the hub's
  disk guard deleted them below 10% free. The tests now turn the disk guard
  off (`watch_disk: false`), and `make check` in `app/` runs with `TMPDIR`
  on the real disk (AGENTS.md → Traps).
- **The camera's push setting is now restored** when Away alerts end
  (`webhook_probe arm` / `disarm` on the test E1 Pro: push off, armed →
  on, disarmed → off again; already on → left on).

## Not checked here

- A real iPhone. The extension's picture path was checked on the
  Simulator through APNs directly (above) and by
  `app/tool/test_push_extension.sh`; plain alerts through FCM pass too
  since the APNs key fix (`docs/qa/2026-10-11-ios-push`).
- A real camera's snapshot as the picture. The hub reads the same saved
  snapshot file whatever the camera; the test E1 Pro takes them through
  Baichuan.
- An alert through prod: its routes were checked (unsigned 401, unknown
  404), not a full alert.
