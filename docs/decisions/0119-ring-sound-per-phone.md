# A ring sound of your own, chosen on each phone

Date: 2026-12-05. Status: accepted (2026-12-05, for v1). Extends ADR 0023 (doorbell rings).

## Decision

Each phone chooses the sound its doorbell rings play: **Default** (as
before: the phone's ringtone on Android, iOS's alert sound) or **a file the
person picks**. The choice is the phone's alone. The hub, the relay and the
push payload don't change; the sound is applied on the phone, when the ring
is shown.

- **Where it's chosen:** Settings → Notifications, a "Ring sound" row on
  phones, shown when the hub has a doorbell (`visitor` is one of the kinds).
  Not in the doorbell's camera settings: those are the hub's, shared by every
  phone, and one phone's sound covers all its doorbells.
- **The file:** the first 29 s are decoded to 16-bit PCM on the phone (iOS:
  CAF in the app's `Library/Sounds`; Android: WAV in the app's files). A
  longer file is trimmed, not refused, and the sheet says so in one line. A
  file with no audio the phone can decode is refused ("Can't play this file"):
  what decodes is the phone's own (MP3, AAC, WAV, AIFF, CAF on both; Ogg
  Vorbis on Android only, iOS has no decoder for it). 29 s because iOS plays
  its default instead of any sound of 30 s or more, or any format other than
  linear PCM, IMA4, µ-law or a-law in aiff/wav/caf; Android gets the same
  limit so a ring is the same on both.
- **iOS:** pushes already reach the Notification Service Extension
  (`mutable-content`, `cloud/crates/relay/src/push.rs`, contracts/push.md →
  iOS). The app adds `ringSound` (the file's name) to the keychain share the
  extension already reads, and the extension gives a ring
  `UNNotificationSound(named:)`. iOS looks the name up in the app's
  `Library/Sounds`, so the extension never needs the file. No App Group: the
  keychain share already crosses to the extension, and an App Group would need
  new entitlements and profiles in Apple's portal for nothing the app
  container doesn't already do.
- **Android:** rings are data messages (FCM or UnifiedPush) the app decrypts
  and shows itself on the Doorbell channel. A channel's sound is fixed when
  it's created, so a picked sound gets its own channel, `doorbell.<id>` (named
  "Doorbell" like the first; `<id>`: the first 8 hex digits of the converted
  file's SHA-256), and the previous custom channel is deleted, so Android's
  settings list one Doorbell channel. Default keeps `doorbell`. The system
  reads the file through a `content://` URI from the app's own FileProvider
  (`RingSoundProvider`), which the app grants to the notification system.
  Changing the sound resets that channel's own Android settings (importance,
  Do Not Disturb override): accepted, it's rare and the defaults are the
  ring's.
- **Quiet hours** are unchanged: a quiet ring has no sound, custom or not.
- **The preview** plays on the phone only (the picked file, or the phone's
  ringtone / iOS's alert sound for Default); nothing is sent anywhere.

## Why not elsewhere

- **The hub or the payload** (`aps.sound`): the push is end-to-end encrypted
  and the APNs alert generic (contracts/push.md), the sound is a file on one
  phone, and the hub would have to know each phone's file name for nothing.
- **Bundled sounds only**: a person's own file was the first idea; more
  bundled ones can come later as more choices in the same sheet.
