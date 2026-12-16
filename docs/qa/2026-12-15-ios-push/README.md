# iOS alerts on a fresh install, 2026-12-15

The question: does a fresh install get no APNs token, and so no alerts, now that the app asks for no Firebase token
before alerts are allowed?

Answer: no. The app works; the Simulator didn't. Every run here was on a Simulator,
none on a real iPhone.

## What was run

The rig in `docs/qa/2026-12-13-alerts` (real hub, fake Dahua cameras, the
stand-in relay to Apple's APNs sandbox, with pictures from
`docs/qa/2026-12-13-store-media/rig/relay.py`), in a Mac copy of the tree, on a
Simulator of its own (iPhone 17 Pro, iOS 27.0, Xcode 27.1). Each run: erase,
install, pair by invite, "Not now" to App lock, "Turn on" on Home and on the
alerts sheet, then Allow on iOS's prompt.

| Run | Result |
|---|---|
| The new build, erased Simulator | No token. "[push] push setup unavailable" every 40 s, Firebase `I-FCM002022` |
| Build 31 (before that change), erased Simulator | The same: no token |
| The new build with a logging AppDelegate | Neither `didRegister…` nor `didFail…` called. SpringBoard logs "Request per-app token" for the app, but `apsd` gets no request |
| The same, SpringBoard restarted, app started again | Token at once, "[push] device registered for alerts (fcm)" |
| The new build, erased, SpringBoard restarted after boot | Token 0.1 s after Allow, registered with the hub 1 s later. A real alert came through APNs (200). The extension fetched its picture and attached it (`attachments: 1`, `attachmentCount=1`) |
| With `askPermission` made testable, the same way | Registered 1.5 s after Allow; a real alert, picture fetched and attached ("Handled temporary attachment YES") |

The fix is in the rig (restart SpringBoard after boot, `agent-notes/qa.md`
"Traps: the Mac and the iOS Simulator"), not in the app. The new order is
right with firebase_messaging 16.7.0: `setAutoInitEnabled(true)` (after the
person allows) registers with APNs and passes on the token it holds.

## Dart tests (`app/test/core/push/push_service_test.dart`)

- a fresh install that allows from the app's sheet;
- allowing while setup is still reading the old answer;
- allowing later in iOS Settings (back to the app);
- an update that had already allowed (registers at start);
- refused, then allowed in iOS Settings.
