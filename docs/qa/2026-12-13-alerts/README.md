# Alerts QA, 2026-12-13: the notification buttons

The new alerts (words, "Snooze 1 hour", "Alert settings", the app's link in iOS
Settings, per-camera ticks) run through the real app and the real hub code, with
synthetic events on fake cameras only. Nothing here is a real home.

## What was checked on iOS (Simulator, iOS 27, debug build of this tree)

| # | Check | Result |
|---|---|---|
| 1 | Alert arrives with its words; long press shows "Snooze 1 hour" and "Alert settings" | pass (`img/c1_actions_small.png`) |
| 2 | Snooze with the app in front, behind, and killed: hub stores `snoozedUntil` = press + 60 min each time; phone says "Snoozed until ..."; app doesn't open | pass. Killed: 5 s warm, 19 s the very first cold run in a debug build (the watchdog is 25 s) |
| 3 | Hub down: "Couldn't snooze" 8 s after the press; tapping it opens "Front Door alerts" | pass (`img/c3_opened.png`). A refused connection fails fast; a hub that drops packets was not tried |
| 4 | "Alert settings" running and killed; plain tap; ring keeps Answer and Dismiss | pass after a fix (below) |
| 5 | Settings > Apps > Camstead > Notifications > "Camstead Notification Settings" opens Alerts (background and killed) | pass (`img/c5_*.png`) |
| 6 | Snoozed: person alerts nobody, ring still comes; after the snooze, alerts return; Home defaults (doorbell person yes, other camera no); ticks in the app move the hub's stored settings and the alerts follow | pass (`img/c6_ticked.png`) |

Found and fixed: with the app killed, "Alert settings" opened Home, not the
camera. It went through Firebase's "message opened" event, which fires before
Dart listens when the tap launches the app. `AppDelegate` now passes it to
`AlertActions.openSettings` (Dart asks for it with `takeSettings` at start).
No Dart test can cover it (Swift only); this folder reruns it.

## Rerun (iOS, on the Mac)

The Mac's firewall lets the Simulator reach the hub; the Linux dev machine's
doesn't, so the hub runs on the Mac.

1. Copy the tree to a Mac folder; build the hub there (`cargo build -p camstead-hub
   --bin camstead-hub --example fake_dahua`, `CARGO_INCREMENTAL=0`).
2. Compile `docs/qa/2026-10-11-ios-push/apns_send.swift` to `qa/apns_send`; `APNS_KEYS`
   is the folder with your APNs key, kept out of git (the scripts use it and never print it).
3. `xcrun simctl create` a Simulator, put its id in `qa/sim.udid`. After each boot,
   restart its SpringBoard before the app registers, or no APNs token comes
   (`agent-notes/qa.md` "Traps: the Mac and the iOS Simulator"). Build the QA
   entry: `flutter build ios --simulator --debug --target
   integration_test/alerts_qa_app.dart --dart-define-from-file=env/push-ios-qa.json`;
   install and launch it (it leaves the APNs token in `Documents/push_qa_apns_token`).
4. `mac_hub.sh start fresh` (two fake cameras, the stand-in `relay.py` that forwards
   the hub's pushes to Apple's sandbox, the hub). Pair with the invite in
   `run/invite.secret` (`simctl openurl`, then `ui.sh testTapSystem BUTTON=Open`).
5. `ui/make_project.rb` makes the UI-test project; build it with `xcodebuild
   build-for-testing`. Then `ev.sh door person` (waits the hub's 120 s of quiet),
   `ui.sh testAlert ALERT=saw "PRESS=Snooze 1 hour" SAYS=30` after `pre.sh fg|bg|killed`;
   `state.py` prints what the hub stored. `testOpenSettings` does check 5.
   Taps on Flutter screens need coordinates (`testTapAt X= Y=`, fractions).

## Android (emulator, Android 16, debug build of this tree) and the old hub

Hub and fake cameras run on a Linux machine (the emulator reaches it as the LAN
address). Alerts go hub, ntfy server, ntfy app (UnifiedPush), our app; no relay.

| # | Check | Result |
|---|---|---|
| A1 | Alert arrives; expanded it shows "Snooze 1 hour" and "Alert settings" | pass (`img/android_a1_actions_small.png`) |
| A2 | Snooze with the app in front, in the background, and its process gone: hub stores `snoozedUntil` = press + 60 min; "Snoozed until ..." notice; app doesn't open | pass 3 of 3 (`img/android_a2_snoozed_small.png`). Android's notice lasts 15 s. A cold engine adds about 8 s |
| A3 | Hub stopped: "Couldn't snooze" at once (refused connection); tapping it opens "Front Door alerts" | pass |
| A4 | "Alert settings" from the running app and with the process gone opens that camera's page; a plain tap opens the event; a ring keeps Answer and Dismiss, both work | pass. No cold-start bug like iOS: the action is a plain `startActivity` |
| B | New app, released 1.0.5 hub: Alerts pages load, no Snooze on them, a tick saves and stays, an alert arrives | pass (`img/android_b_old_hub_small.png`), except: the alert still carries "Snooze 1 hour", which fails (below) |

Found and fixed (commit "alerts after a Snooze from a closed app are no longer
dropped on Android"): after Snooze was pressed with the app's process gone,
every later alert was dropped until that process died. The button's engine
registers all plugins, so the UnifiedPush plugin counts as present and its
service stops starting an engine of its own (`Plugin.count == 0`); the engine
that is there never listened. `alertActionInBackground` now listens first
(`listenForUnifiedPushHere`). Unit-tested (the call is made for Snooze,
Dismiss and a plain tap); on the emulator the dropped alert and the shown one
were both seen. `app/agent-notes/connection-and-push.md` has the trap.

Found, not fixed in this run: an alert from a 1.0.5 hub carries "Snooze 1
hour", and pressing it says "Couldn't snooze" (that hub has no snooze route:
404). The Alerts page knows (`settings.perMode`) but only while it is open;
`EventAlerts.snoozes` looks only at whether the hub is inside the phone. It
needs a per-hub "no snooze" memory, written when the page loads settings
without per-mode and when a snooze answers 404, and read by `snoozesOn` (Android)
and the `noSnooze` list shared with iOS' extension.

If no alert comes, look at ntfy first, not our app: ntfy's own
subscriber service can't start in the background on Android 12+ unless the app is
exempt from battery optimization (ntfy asks for it on first run), so the message
sat in the ntfy server (`subscribers=0` in its log, `Failed to start foreground
service` in logcat) while our app had registered and the hub had sent. Step 4
below prevents it.

### Rerun (Android)

1. Emulator (`system-images;android-36;google_apis;x86_64`; `avdmanager` fails on
   the Nix SDK, so write `~/.android/avd/<name>.ini` and `<name>.avd/config.ini`
   by hand, copying another AVD's), `emulator -avd <name> -no-window -port 5660`.
   Start long-lived helpers with `setsid`.
2. ntfy 2.28.0 (nixpkgs `ntfy-sh`) on the host's LAN address, which the emulator
   reaches (`10.0.2.2` is the host's loopback, not that):
   `ntfy serve --listen-http $IP:2586 --base-url http://$IP:2586`. Install the
   ntfy-android F-Droid APK, `pm grant io.heckel.ntfy android.permission.POST_NOTIFICATIONS`,
   open it, Settings, Default server `http://$IP:2586`.
3. Build: `cd hub && CARGO_INCREMENTAL=0 cargo build -p camstead-hub --bin camstead-hub
   -p camstead-dahua --example fake_dahua`; `cd app && fvm flutter build apk --debug
   --dart-define-from-file=env/local.json` (needs `native/android-*` in
   `app/packages/camstead_hub_native/`). Install it.
4. `adb shell dumpsys deviceidle whitelist +io.heckel.ntfy`, then open ntfy and go Home.
5. `RUN=<folder> android_hub.sh start fresh`; pair with `run/invite.secret`
   (`am start -a android.intent.action.VIEW -d <invite> com.mycamstead.app`, tap
   Pair). For check B: `HUB_BIN=<released camstead-hub> android_hub.sh start fresh`
   in another folder, `pm clear com.mycamstead.app`, grant notifications, pair again.
6. `android_ev.sh door person|ring` (waits the 120 s of quiet), open the shade
   (`cmd statusbar expand-notifications`), `DEV=emulator-5660 RUN=<folder>
   android_press.sh "Snooze 1 hour"`. `android_tap.py list|<label>` taps by label;
   `state.py <RUN>/hub <RUN>/owner.secret sdk_gphone64_x86_64 [--end]` shows or ends
   the stored snooze. A process "gone": `adb shell am kill com.mycamstead.app` with
   the alert showing (swiping the app away is not enough: the alert's own push
   starts the process again).
