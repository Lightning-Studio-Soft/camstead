# Camera alerts through Camstead cloud

ADR 0018. The hub inside the app ("Phone only") runs only while the app does,
so it can't tell a phone about an event when the app is closed. Instead each
camera posts its own alerts (a webhook) to Camstead cloud, which pushes them
to the phone. The cloud gets the camera's name and the phones' push
addresses and keys; it never gets a camera password, a picture or a video.

```
camera ──HTTPS POST──▶ cloud /v1/alerts/in/{id}/{secret} ──FCM (push v1)──▶ phone
   ▲ webhook set over the camera's HTTP API
hub inside the app ──POST/PUT/DELETE /v1/alerts/channels──▶ cloud
```

The hub's side: `GET`/`PUT /v1/alerts/cloud` in `hub-api.md`. The parsing
and the push encryption are in `hub/crates/camstead-alerts`, which the cloud
uses too (ADR 0017: camera code lives in the hub).

## Channels (the hub inside the app)

### `POST /v1/alerts/channels` (no auth; 30 per address per hour) → `201`
```json
{
  "hubId": "0192…",
  "cameraId": "0192…",
  "cameraName": "Garden",
  "targets": [ { "provider": "fcm", "token": "…", "publicKey": "<X25519, base64url>" } ]
}
```
1 to 5 targets, FCM only for now. A target may also carry what that phone
doesn't want to hear about, its `mutedKinds` and `quietHours` (the hub's
`NotificationSettings`, `hub-api.md`; `fixtures/alerts/channel_request.json`).
The cloud applies them to each alert with the hub's own rules
(`camstead_core::notify`); hours it can't read are `400`. `mutedKinds` are
the kinds the phone has off in Away on this camera; a phone with nothing on
there isn't a target. A snooze isn't carried (no hub runs to end it). Answer:
```json
{ "id": "01k…", "path": "/v1/alerts/in/01k…/<secret>", "key": "<secret>" }
```
`path` (under the cloud's own address) is where the camera posts; `key`
manages the channel. Neither is shown again: the cloud keeps only their
SHA-256.

### `PUT /v1/alerts/channels/{id}` → `204`, `DELETE` → `204`
`Authorization: Bearer <key>`. `PUT` takes `{ "cameraName"?, "targets"? }`
(a rename, a new push address). Without the right key the channel doesn't
exist (`404`).

### How long a channel lasts

400 days after it was last used, then it's gone (`404`) and deleted. Using
it is:
- a `PUT`: the hub inside the app sends one for each channel at most once a
  day while the app is open, changed or not;
- the camera's post, its test included, while a phone is left to alert.

So alerts never stop for someone who doesn't open the app, as long as the
camera has seen anything in 400 days. A `PUT` that answers `404` makes the
hub open a new channel and set the camera's address again.

Deleting the account a hub is linked to deletes that hub's channels too. A
phone that still has these alerts on opens new ones the next time the app
runs at home: they don't need an account.

## The camera's post

### `POST /v1/alerts/in/{id}/{secret}` → `200 { "test": bool, "sent": n }`
The body is the camera's own (16 KiB at most). Reolink, as the E1 Pro (fw
3.1.0.4417) sends it (`fixtures/alerts/reolink_test.json`):
```json
{"alarm":{"alarmTime":"2026-10-12T02:56:57.000+0000","channel":0,"channelName":"Garden",
 "device":"Garden","deviceModel":"E1 Pro","message":"…","name":"…","title":"Test message","type":"TEST"}}
```
- Only `alarm.type` is read. `TEST` (the camera checking its address) is
  answered and not sent. Otherwise it's mapped to a kind: `PEOPLE` →
  person, `VEHICLE` → vehicle, `DOG_CAT` → pet, `VISITOR` → visitor, `CRY`
  → cry, anything else (`MD`) → motion. Only `TEST` has been seen from the
  E1 Pro so far.
- The phone gets a push v1 event (`push.md`) sealed as from `hubId`, with a
  new event id, the cloud's time, the registered camera name, and no
  snapshot or clip. It shows like any of the hub's alerts.
- Wrong `id` or `secret`: `404`. Not a camera alert: `400`. 180 per hour and
  1000 per day per channel: `429`. A target FCM says is gone is dropped.
- Reolink's quirks: its `Host` header has no port, and its test
  (`TestWebHook`) fails (code `-100`) unless the address answers 2xx.

## On the camera (Reolink)

Push → For developers: four webhook slots. The hub uses the slot already
holding a Camstead address (a path with `/v1/alerts/in/`), else the first
empty one, and never touches the others. The camera posts only while its
push is on (which also pushes to the Reolink app on phones signed in to the
camera), so the hub turns push on if it's off, notes that, and turns it
back off when it clears the webhook. It sets the webhook in Away mode and
clears it at home, and tests the address each time it sets it. The
camera's own push schedule (hours per kind) still applies.
