# Push v1: relay (FCM) and UnifiedPush

iOS pushes can only be sent with the App Store app's APNs key, and Android
pushes with its Firebase project, so an open-source hub can't send them
itself through FCM or APNs. The **push relay** (part of `camstead-cloud`, also
in the self-hosted `camstead-helper`) forwards hub → phone notifications.
UnifiedPush, for phones with a distributor app, needs no relay: the hub sends
Web Push itself (below). Payloads are **end-to-end encrypted to the phone**:
the relay or distributor sees only an opaque blob, a collapse key and a
priority.

## Flow

1. At pairing the app gives the hub its push registration
   (`PUT /v1/devices/current/push`, see `hub-api.md`): provider, token and an
   X25519 public key.
2. On an event the hub decides who to notify (mode, per-camera settings),
   encrypts the payload for each device, and calls the relay.
3. The relay checks the hub's signature and rate limits, then sends through
   FCM HTTP v1 (Android and iOS via FCM) with the ciphertext in the data
   payload and a generic visible title ("Camstead") that the app replaces
   after decrypting (iOS Notification Service Extension / Android data
   message handler).

## `POST /v1/relay/push` (cloud API)

Headers: `X-Camstead-Hub: <hubId>`, `X-Camstead-Timestamp: <unix seconds>` (±300 s),
`X-Camstead-Signature: <base64url Ed25519 over 'camstead-push:' + timestamp + ':' + sha256(body) hex>`.
The timestamp is signed so a captured request can't be replayed later; the
relay also answers an identical body from the same hub within 7 days with the
stored result instead of sending again. The hub key is the one
registered through the rendezvous (`hubId → publicKey`).

```json
{
  "messages": [
    {
      "provider": "fcm",
      "token": "…",
      "priority": "high",
      "collapseKey": "camera-<cameraId>",
      "ttlSeconds": 600,
      "ciphertext": "<base64url>"
    }
  ]
}
```
Response `200`:
```json
{ "results": [ { "status": "sent" } , { "status": "invalid_token" } ] }
```
`status`: `sent` | `invalid_token` (hub must drop it) | `rate_limited` |
`failed`. Limits per hub: 20 messages a minute and 500 a day; 60 and
5,000 when the hub's owner account has Plus (`higherAlertLimits`,
`plans.md`, `homes.md`). Alert pictures follow the same limits.

## UnifiedPush (no relay)

Without Google or a Camstead server (ADR 0013): when the phone has a
UnifiedPush distributor (ntfy or another), it registers
`{ "provider": "unifiedpush", "token": "<endpoint>", "publicKey", "webPush": { "p256dh", "auth" } }`
and the hub sends to the endpoint itself (RFC 8030):

```
POST <endpoint>
Content-Encoding: aes128gcm
Content-Type: application/octet-stream
TTL: 600
Urgency: high

<RFC 8291 body, one record>
```

The encrypted content is the same data an FCM message carries,
`{"v":"1","ciphertext":"<see below>"}`, so the app decrypts both alike:
RFC 8291 to the phone's Web Push keys (the distributor sees nothing), then
our ciphertext to its X25519 key. `2xx` = sent; `404`/`410` drop the
registration. The hub accepts only https endpoints, or http to a private
address (a distributor server on the home network or VPN). The RFC 8291
code is tested against the RFC's own example (`hub/src/webpush.rs`).

## Ciphertext

`ciphertext = base64url( ephemeralPublicKey(32) || nonce(12) || ChaCha20-Poly1305(key, nonce, plaintext) )`
(IETF ChaCha20-Poly1305, 16-byte tag at the end, no associated data), where
`key = HKDF-SHA256(ikm = X25519(ephemeralSecret, devicePublicKey), salt = "camstead-push-v1", info = hubId, length = 32)`.
The ephemeral key is new for every message, so the random nonce never repeats under a key.

Plaintext:
```json
{ "v": 1, "hubId": "…", "kind": "event", "event": { …Event… }, "cameraName": "Living Room", "title": "Living Room saw someone", "body": "Living Room" }
```

`title` is the event as an English sentence with the camera as its subject
(2026-12-05; any camera name reads right): "Living Room saw
someone", "Backyard saw a dog" (what the hub's local AI saw, ADR 0113),
"Nursery heard crying", "Someone rang Front Door" for a ring. Phones write
their own words in the same shape; `body` stays the camera's name for apps
that predate it.

With Cloud AI on for the home (ADR 0116, `contracts/ai.md`), an alert may
add `"caption": "A person walks up to the door."`: the event's description,
only when it came back within 2 seconds of the push. Apps show it as the
alert's text (the title already names the camera); apps that predate it ignore it. A
ring never waits for one.

The Android app resolves only locally paired hubs, derives the key for each
hub id, and ignores invalid/tampered messages and events more than 15 minutes
from its clock (relay TTL is 600 seconds). It displays the event as a localized
sentence naming the camera, the caption (Cloud AI's, else the hub's) as its
text when there is one, with private lock-screen visibility. Notification
ids are stable per hub/event, so duplicate delivery replaces the same alert.
The X25519 seed stays in secure storage and is separate from Ed25519 pairing.

`fixtures/push/event.json` contains a synthetic device seed and encrypted
message asserted by Rust, Dart and Swift. Android foreground/background
delivery has been exercised with real FCM.

## Pictures (ADR 0019)

A push is too small for a camera picture (the relay takes 3072 characters
of ciphertext, and a 128×72 JPEG of a real frame is already 1.5 KB). So when
the hub has a helper and the phone wants pictures (`pictures` in
`NotificationSettings`, `hub-api.md`), its plaintext names one:
```json
{ "v": 1, "hubId": "…", "kind": "event", "event": { … }, "cameraName": "Living Room",
  "title": "Living Room saw someone", "body": "Living Room",
  "picture": { "id": "<16 random bytes, base64url>", "key": "<32 random bytes, base64url>" } }
```
The push goes out at once. When the camera's snapshot comes (within 10 s),
the hub seals it, `sealed = nonce(12) || ChaCha20-Poly1305(key, nonce, jpeg,
aad = "camstead-picture-v1:" + id)`, and leaves it with its helper for an
hour:

- `PUT /v1/relay/pictures/{id}` with `{ "picture": "<base64url sealed>" }`,
  signed like a push but over
  `camstead-picture:<timestamp>:<id>:<hex SHA-256 of the raw body>`. `204`;
  `409` when another hub has the id. Up to 256 KB sealed; 20 a minute and
  500 a day per hub.
- `GET /v1/relay/pictures/{id}` → `{ "picture": "…" }`, or `404` until it's
  there and after an hour. No auth: the id is 128 random bits and the bytes
  are sealed.

The phone fetches it only from the helper it knows for that hub (never an
address from the push), retries `404` for about 10 s, opens it, and adds it
to the alert: Android shows the text at once, then the same notification
with the picture (no second sound); iOS's extension waits for it before
showing the alert. With "Hide pictures on the lock screen" (App lock),
Android keeps the alert private on a secure lock screen and iOS adds no
picture and no caption (the title's sentence alone). A tap on an event
alert fetches the same picture again for the page it opens, the first try at
once (the notification path waits half a second), and keeps it in memory
only. `fixtures/push/picture.json` is a sealed picture Rust, Dart and Swift
open.

## Doorbell rings (ADR 0023)

A camera's `visitor` (its doorbell pressed) is a ring, not an ordinary
alert. The hub pushes it at Home and in Away unless the phone turned it
off for that mode, at most once every 30 s per camera
(`camstead_core::ring`; the presses in between are only events). Its plaintext adds `ring`, and its title is "Someone rang <camera>":
```json
{ "v": 1, "hubId": "…", "kind": "event", "event": { …Event, "kind": "visitor"… },
  "cameraName": "Front Door", "title": "Someone rang Front Door", "body": "Front Door",
  "ring": { "quiet": false } }
```
- **Who gets it:** each phone that sees the camera and has `visitor` on
  for it in the home's mode (`hub-api.md`, notifications), snoozed or not.
  In its quiet hours the ring still comes, with
  `"quiet": true`: listed without a sound (`camstead_core::notify::ring`).
- **Relay message:** `collapseKey` `ring-<cameraId>` (a later alert on the
  camera doesn't replace it), `ttlSeconds` 120 (a ring two minutes late
  isn't ringing).
- **Android:** the Doorbell channel (`doorbell`): the phone's ringtone,
  maximum importance, category `call`, Answer (opens the app) and Dismiss.
  A quiet ring is silent. No full-screen intent (ADR 0023). A ring sound
  this phone picked (ADR 0119) rings on a channel of its own,
  `doorbell.<id>` (also named Doorbell), whose sound is the app's
  `content://<package>.ringsound/camstead-ring-<id>.wav`.
- **iOS:** the extension gives a ring the category `camstead.ring` (Answer,
  Dismiss; the app registers it) and `timeSensitive`, or `passive` with no
  sound when quiet. Its sound is the share's `ringSound` (a CAF in the
  app's `Library/Sounds`, ADR 0119), else iOS's default. It waits about 2 s for the picture, not 10. Its title
  comes from `sentences.ring` in the share ("Someone rang Front Door").
- **A tap on the ring, or Answer,** opens the camera's live view and starts
  talk; Dismiss clears it. Apps that predate rings show an ordinary
  "Visitor" alert.

`fixtures/push/ring.json` (a ring and the same ring in quiet hours, sealed
to `event.json`'s synthetic seed) is opened by Rust, Dart and Swift.

## Notices (`homes.md`)

Some pushes aren't about a camera. When a phone rejoins a hub as owner
(`homes.md` §2), every other owner and admin with push gets:
```json
{ "v": 1, "hubId": "…", "kind": "notice", "notice": "rejoined", "title": "Owner rejoined",
  "body": "Pixel 9", "deviceName": "Pixel 9", "at": "2026-10-12T16:00:00.000Z" }
```
- Relay message: `collapseKey` `notice-<hubId>`, `ttlSeconds` 3600.
- The app shows its own words: "Owner rejoined" and the device name with
  the hub's name. A tap opens the app.
- When someone other than the owner comes back on a new phone (`homes.md`
  §1a), the same notice with `"notice": "memberRejoined"`, `"title": "Back
  on a new phone"`. The app shows those words and the phone's name.
- An automation's `push` step with no event to alert about (a mode change,
  a test; `hub-api.md` → Automations, ADR 0038) is a notice too, to owners,
  admins and members outside their quiet hours:
  `"notice": "automation"`, `"title"` and `"deviceName"` the rule's name,
  `"body"` the rule's name. The app shows the rule's name with the hub's.
- A phone that scanned the hub's code and asks to join (ADR 0107,
  `hub-api.md` → Access requests) is a notice to every owner and admin
  with push: `"notice": "pairRequest"`, `"title": "Wants to join"`,
  `"deviceName"` and `"body"` the asking phone's name. The app shows
  "Wants to join" and the name with the hub's; a tap opens the hub's
  requests (the Android notification's payload, and on iOS the tapped
  message decrypted again). Same relay message as a rejoin's.
- A phone's own test (`hub-api.md` → `POST /v1/devices/current/push/test`)
  is a notice to that phone only: `"notice": "test"`, `"title": "Test alert"`,
  `"deviceName"` and `"body"` the phone's name. The app shows "Test alert"
  with the hub's name.
- Apps that predate notices ignore them (`kind` isn't `event`); iOS's
  extension keeps the generic "Camstead" alert for them.

`fixtures/push/notice.json` is a notice sealed to `event.json`'s
synthetic seed; `fixtures/push/notice_pair_request.json` an access
request's (Rust and Dart open it).

## iOS

FCM hands the message to APNs as a generic "Camstead" alert with
`mutable-content`. The app's Notification Service Extension
(`app/ios/NotificationService`, CryptoKit) decrypts it on the phone with the
same rules as Android and writes the title (the kind) and body (the camera
name), grouped by camera (`threadIdentifier` = `hubId:cameraId`). What it
can't read keeps the generic alert: iOS can't drop a notification without
Apple's filtering entitlement.

The extension can't run Dart, so the app shares what it needs in a keychain
item only the app and the extension can read (group
`<team>.com.mycamstead.app.push`, this device only, readable after first
unlock): service `camstead.push`, account `share`, and the JSON in
`fixtures/push/ios_share.json` (`v`, the push key's `seed`, the paired
`hubIds`, the app's word for each kind in `labels`, plus `ring` for a
doorbell ring, and each alert title in `sentences`, `{camera}` where the
camera's name goes: "{camera} saw someone", `ring`: "Someone rang {camera}";
the extension uses `sentences` and leaves the text empty, or with an older
share the word over the camera's name; `ringSound`, when this phone picked
one, the file name `camstead-ring-<8 hex>.caf` a ring plays, ADR 0119). The app rewrites it
when the hubs change and deletes it when none is left. A tap opens the event:
the app decrypts the message again, at any age (the alert may be old).
