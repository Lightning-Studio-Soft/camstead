# Ring sound: each phone's own (2026-12-05)

ADR 0119. App only: the hub, the relay and the push payload are unchanged. The relay
already sends every iOS push with `mutable-content: 1`
(`cloud/crates/relay/src/push.rs`, `push_payload`), so the notification
extension sees every ring.

## What was checked

| Check | Where | Result |
|---|---|---|
| Swift conversion (`tool/test_ring_sound.sh`): 3 s WAV kept whole; 40 s AIFF and 31 s AAC trimmed to 29 s; 16-bit linear PCM CAF in `Sounds`, named by content; 6 channels become 2; text, empty and missing files refused; no half-made files left | the Mac, Xcode 27.1, `~/camstead-ring-sound` | 18 checks pass (`swift-tests.txt`) |
| Swift extension (`tool/test_push_extension.sh`): the share's `ringSound` read, an older share rings with the default, paths and other names refused | the Mac | 45 checks pass (`swift-tests.txt`) |
| MP3, AAC (M4A), Vorbis (OGG) through `RingSound.swift` | the Mac (macOS) | all three decode |
| Kotlin `RingPcmTest` (limits, trimming inside a piece, 6 to 2 channels, RIFF header, ids and names) | here, `./gradlew :app:testDebugUnitTest` | 6 pass (`kotlin-unit-tests.xml`) |
| Dart: `RingSounds`, the store, Android channels (Default `doorbell` with the ringtone, a picked sound on `doorbell.<id>`, old channels deleted), the share's `ringSound` against `ios_share.json`, the cubit (bloc tests) | here | 22 pass |
| Goldens in Lagoon, Lagoon Night, Sunrise at 1x and 2x: the sheet with Default, the sheet with a file playing, Notifications with the row | `app/test/goldens/goldens/linux/ring_sound_*.png`, `notifications_ring_sound.png` | reviewed |
| `integration_test/ring_sound_test.dart` on the Android emulator (API 36, `camstead_api36_b`, read-only), `android.sh` | here | 7 of 7 pass (`android/results.txt`) |
| A ring push (the `ring.json` test vector) after picking a 5 s WAV | the emulator | shown on `doorbell.300dcd20` ("Doorbell", importance 5, sound `content://com.mycamstead.app.ringsound/camstead-ring-300dcd20.wav`: `android/dumpsys-ring.txt`); SystemUI's `RingtonePlayer` played that URI (`android/logcat-ring.txt`); the shade: `android/shade.png` |
| The same test on an iOS 27.0 Simulator made for the run and deleted after | the Mac | 6 pass, the Android-only ring skipped (`ios-simulator-results.txt`); the app, with the new Swift files in the project, builds for the Simulator. The made CAF is in the app's `Library/Sounds`; MP3 and M4A decode; OGG is refused (iOS has no Vorbis decoder) |

Run them again:

```sh
# Mac (copy app/ios, app/tool, contracts/fixtures/push to a folder there)
tool/test_ring_sound.sh; tool/test_push_extension.sh
# Kotlin
cd app/android && ../tool/lock.sh gradle ./gradlew :app:testDebugUnitTest --tests 'com.mycamstead.app.ring.*'
# Emulator (inside nix develop; an emulator booted on DEVICE)
app/tool/lock.sh emulator docs/qa/2026-12-05-v1/ring-sound/android.sh emulator-5660 "$PWD/out"
```

The emulator run used a hub library from an older build; the ring sound
test doesn't call the hub.

## Not checked

- **A ring on an iPhone or the Simulator through the extension.**
  `xcrun simctl push` never runs a notification extension (it goes straight
  to Notification Center), so the extension's sound needs real APNs to a
  device. What's covered: the extension's code that reads `ringSound`
  (Swift tests), the CAF iOS needs (Swift tests, the Simulator), and the
  name it gives `UNNotificationSound(named:)` in the app's `Library/Sounds`,
  which Apple documents as a place it looks.
- **Hearing it.** The headless emulator has no sound device; the evidence is
  SystemUI playing the URI. Opening the shade stops a ring's sound
  (Android's behaviour), so the screenshot follows the sound.
- **A real Android phone:** only the emulator.

## Found on the way

- The Doorbell channel's audio usage reads `USAGE_NOTIFICATION` in
  `dumpsys` (Android 16 emulator), though the app asks
  `notificationRingtone` and flutter_local_notifications passes it to
  `setSound`. Default's `doorbell` channel is made by the same code, so this
  isn't new here; if Android keeps it, a ring follows the notification
  volume rather than the ringer's. Worth a look on a real phone.
