# iOS push notifications (2026-10-11)

iOS gets Camstead's pushes as a generic "Camstead" alert carrying the
encrypted event. The app's Notification Service Extension
(`app/ios/NotificationService`) decrypts it on the phone and writes the kind
and the camera ("Person", "Test camera"). The app shares the push key and
the paired hubs with it through a keychain group
(`contracts/push.md` → iOS). A tap opens the event.

**Captured:** `push_ios_qa.sh` on the Mac, with the "Camstead QA" Simulator
(iPhone, iOS 27.0, Apple silicon), a debug build of this tree
(`env/push-ios-qa.json`), and a dedicated QA hub on the Mac (its data in
`private/`, gitignored). The event is synthetic (`push_probe`: "Person" on
"Test camera"), so no real home is shown.

```bash
# On the Mac, from ~/dev/camstead (setup: app/agent-notes/builds-and-release.md
# → App icon and signing, iOS signing):
APNS_KEY=<…/AuthKey_<id>.p8> docs/qa/2026-10-11-ios-push/push_ios_qa.sh <simulator udid> <out> apns
# Through the dev relay, FCM and APNs:
docs/qa/2026-10-11-ios-push/push_ios_qa.sh <simulator udid> <out> <dev ApiUrl>
# The extension's decryption alone, against contracts/fixtures/push/:
app/tool/test_push_extension.sh
```

- **`apns`** sends the payload FCM would deliver (`push_probe
  --apns-payload`) straight to Apple's sandbox with the APNs key
  (`apns_send.swift`). This covers everything except FCM: APNs, the
  extension, the shared key and the app.
- **`allow/`** is a small UI test with no app of its own. It taps "Allow" on
  iOS's notification prompt and taps the alert in the background step. A
  Flutter test can't reach system UI.
- `xcrun simctl push` can't stand in for APNs: it never runs the extension.
  The banner then stays the generic "Camstead" (see `04_without_extension.png`).

| # | Screen | File |
|---|---|---|
| 1 | App open: the alert the extension wrote | `01_foreground.png` |
| 2 | App in the background (Settings in front): the same | `02_background.png` |
| 3 | After tapping it: the event | `03_opened.png` |
| 4 | Without the extension (`simctl push`): the generic alert | `04_without_extension.png` |

## Results

Run with `apns` (all passed, `journey exit=0`):

```text
ALLOW_TAPPED
CAMSTEAD_RESULT registered with the hub through FCM
CAMSTEAD_RESULT PUSH_QA_READY
APNs answered 200
CAMSTEAD_RESULT foreground: the extension wrote "Person · Test camera"
CAMSTEAD_RESULT PUSH_QA_BACKGROUND
APNs answered 200
ALERT_SEEN CAMSTEAD, now, Person, Test camera
ALERT_TAPPED
CAMSTEAD_RESULT background: a tap on the alert opened its event (person)
00:36 +1: All tests passed!
```

- The journey reads the delivered alert back (title "Person", body "Test
  camera", grouped as `<hubId>:<cameraId>`). In the background, the UI test
  found it by its text.
- The event screen has no camera name because the synthetic camera isn't on
  the QA hub.
- The extension's decryption: `app/tool/test_push_extension.sh`, 15 checks,
  "all passed". It covers the fixture, an unpaired hub, ±15 minutes, a
  changed byte, another phone's key, sizes, timestamps, and reading the
  app's share.

## Through FCM (2026-10-12)

At first FCM refused to send through the dev cloud's relay:
`fcm 401: Invalid APNs credential (THIRD_PARTY_AUTH_ERROR)` in the relay's
log, although Apple accepted the key for `com.mycamstead.app`. After the key
was uploaded to Firebase again, the journey passed with the dev ApiUrl:

```text
ALLOW_TAPPED
ALERT_SEEN CAMSTEAD, now, Person, Test camera
ALERT_TAPPED
registered with the hub through FCM
foreground: the extension wrote "Person · Test camera"
background: a tap on the alert opened its event (person)
Synthetic encrypted event accepted for 1 device(s)
Synthetic encrypted event accepted for 1 device(s)
journey exit=0
```

## Not checked here

- A real iPhone (the TestFlight build): the same code, with production APNs.
- Opening the app from an alert when it isn't running at all (`getInitialMessage`).
  The journey covers a tap with the app in the background.
