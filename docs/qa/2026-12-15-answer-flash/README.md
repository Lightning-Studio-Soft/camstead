# An alert that starts the app, 2026-12-15

The question: with the app closed, does tapping Answer on a ring (or the alert
itself) show the alert's page first, with no frame of Home before it?

**Yes on Android and on the iOS Simulator.** Nobody has tried it on a real
iPhone or in a release build. On an overloaded Mac, where the start took more
than 8 seconds, one film did show Home first (below). The films are kept
out of git; every camera in them is a fake or a drawn scene.

## Android (emulator, Android 16, debug build)

The rig in `docs/qa/2026-12-13-alerts` (real hub, fake Dahua cameras, real
pushes through a local ntfy server). `am kill` ended the app's process, `pidof`
confirmed it, then the alert was tapped in the shade while `screenrecord` ran.
The recorder writes a frame whenever the screen changes; each was looked at.

| Tapped | Frames | Seen |
|---|---|---|
| Answer on a ring | 225 | Shade, launch screen, Front Door's live page ("Connecting"). No Home. Back goes Home |
| An ordinary alert | 64 | Shade, launch screen, the event's page. No Home. Back goes Home |

The fake cameras send no video, so the live page stayed on "Connecting".

**A start no alert caused.** Profile build, 12 starts from the icon's intent,
with a temporary stopwatch around the one `await` the change adds: 11 to 31
microseconds in 11 starts, 325 in one. The question to the system runs beside
the rest of the start and was answered before it was needed. Whole-start times
(`am start -W`) varied by seconds from run to run on a busy machine, old
build and new, so they neither show nor rule out a small difference.

## iOS (Simulator, iPhone, iOS 27.0, debug builds, real pushes from Apple's sandbox)

The rig in `docs/qa/2026-12-13-store-media` (real hub, drawn scenes). A UI test
ended the app, locked the phone, waited for the alert and tapped it, while
`simctl recordVideo` ran. Every frame that differs from the one before it was
looked at, from the lock screen to after Back.

| Build | Tapped on the lock screen | Seen |
|---|---|---|
| Before the change | Answer | Home; the camera had not opened 14 s later |
| The first version | Answer | Still Home; the camera had not opened 8 s later |
| **The final version** | Answer | Launch screen, then Front Door's page, then its live picture. No Home. Back goes Home |
| **The final version** | An ordinary alert | Launch screen, then the event's page. No Home. Back goes Home |
| **The final version** | "Alert settings" | Launch screen, then that camera's alerts. No Home. Back goes Home |

**Home did flash in one film.** Same code but for one log line, with the Mac's
load at 326: 8.6 s from the lock screen to the first page, Home
for about 0.1 s, then the camera's page fading in. The launch screen is held
for 1.5 s at most, on purpose, and that start was most likely past the limit;
the film can't prove it. The app now logs "the alert's page took too long" when
that happens. The films in the table ran at loads of 25 to 60, without that
line in the log.

**Why Answer failed at first.** iOS 27 gives the scene a plain tap
(`connectionOptions.notificationResponse`), but not a button. The button goes
to the app delegate only, and Firebase loses what it reports before Dart
listens. Logged with a temporary build, twice: the app delegate got
`ring.answer` 0.27 s and 0.12 s before Dart first asked, just before the scene
came to the front.

A release build starts Dart much faster, so that order may not hold on a real
iPhone. So Swift keeps a late button, and Dart asks again before anything is
drawn and a last time as it starts listening to Firebase. A button that only
the last ask finds opens its page, after Home. Those two late cases are covered
by Dart tests; no film shows them.

App lock, another hub's alert, a forgotten hub's, a join request, Snooze and a
warm start are covered by `app/test/app/alert_launch_test.dart` and
`app/test/core/push/alert_launch_test.dart`, not by films.

## Seen on the way, not changed

- Android: after a force stop, starting the app again from its icon opened the
  last tapped alert's page. The code before this change reads the same launch
  details, so it probably did too; that wasn't run.
- Android: when a pairing link was what first started the app, a later start
  from an alert put the pairing page on top of the alert's page.
- iOS 27's lock screen answers a tap on an alert with an "Open" button.
- `simctl push` shows only the bare "Camstead" alert (the extension doesn't
  run), so films need Apple's sandbox.
- The hub sends no second alert for the same camera within a couple of minutes:
  film two from one camera several minutes apart.
- Pairing the Simulator again leaves its old entry on the hub with the same
  push token, and every alert then comes twice.
