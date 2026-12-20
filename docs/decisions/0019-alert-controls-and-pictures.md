# Alert controls and pictures

Date: 2026-10-12. Status: built.

## Context

Alerts came for every detection, at any hour, as words only ("Person ·
Porch"). People expect to mute a camera or a kind, to sleep, and to see what
the camera saw.

Where to filter: iOS can't drop a push it received without Apple's filtering
entitlement (`contracts/push.md` → iOS), so the phone can't filter. The hub
can. When no hub runs ("Phone only", ADR 0018), the camera posts to the cloud
and the cloud has to filter.

A picture can't ride in the push. FCM and APNs carry 4 KB, the relay takes
3072 characters of ciphertext, and a 128×72 JPEG of a real frame was already
1.5 KB at very low quality (measured on the test camera, 2026-10-12).

## Decision

1. **Per phone, per hub: `NotificationSettings`** (`hub-api.md`): muted kinds,
   muted cameras, quiet hours (a guest's hours' rules: days, local times, the
   phone's IANA zone, past midnight) and pictures (on by default). Any role
   sets its own. Settings → Notifications edits the active hub's.
2. **The hub applies them before it seals each push**
   (`camstead_core::notify::allows`). Events are still kept.
3. **Away alerts carry them to the cloud**: each target has its muted kinds
   and quiet hours, and the cloud runs the same function. A phone that
   muted the camera isn't a target.
4. **Pictures go beside the push, sealed** (`push.md` → Pictures):
   - The push names a picture: a random 128-bit id and a 256-bit key, inside
     the end-to-end encrypted payload.
   - When the event's snapshot comes, the hub seals it (ChaCha20-Poly1305,
     bound to the id) and leaves it with its own helper for an hour. The
     helper keeps only bytes it can't open.
   - The phone fetches it from the helper it already knows for that hub,
     never from an address in the push.
   - Android updates the alert without a second sound. iOS's extension
     waits up to about 10 s for the picture.
   - No helper, or no phone that wants pictures: none leaves the hub.
   - A tap on the alert reads the same picture again for its page: the tap
     payload carries `picture` for every event, and the app fetches it from
     the helper at once (ADR 0023, amendment 2026-12-20).
5. **App lock's "Hide pictures on the lock screen"** (on by default) keeps
   its meaning:
   - Android keeps the alert private on a secure lock screen and shows the
     picture once unlocked.
   - iOS can't hide one alert's picture there only, so it adds none.

## Consequences

- Camstead cloud now holds sealed pictures for an hour (DynamoDB, the hubs
  table's `ttl`; the self-hosted helper keeps them in a folder). This is a new
  data flow for the privacy page and the store answers, even though we
  can't read it.
- iPhones show pictures only after their owner turns off "Hide pictures on
  the lock screen".
- Away alerts (a camera's own webhook) carry no picture.
- Quiet hours follow the zone they were set in, like a guest's hours.

## Amendment 2026-12-09: per-camera alerts, and alerts at Home

Decided: some alerts at Home too, and alerts set per camera.

- **Each camera has a When, per phone**: Away only (the default, as before),
  Home and Away, or Off (Off is `mutedCameras`). Home and Away is
  `homeCameras` in `NotificationSettings`.
- **And a What**: kinds muted on that camera only (`cameraMutedKinds`), on
  top of the kinds muted for every camera. A kind is muted if either says
  so; a kind off for every camera can't be turned on for one.
- **Each phone decides the mode, not the hub**: a `kind` event on camera
  C reaches a phone when its settings don't mute it (quiet hours as
  before) and the home is in Away or C is in its `homeCameras`
  (`camstead_core::notify::hears_in`). Doorbell rings and crying come in
  any mode, as before (ADR 0023, 0117). Pushes and the live updates'
  `notify` (ADR 0109) follow the same rule (`Grant::alert_in`).
- **An automation's Alert at Home** goes only to the phones that didn't
  get the event's own alert, so none gets it twice.
- **Unchanged**: the hub's alert mail stays hub-wide and Away only; Away
  alerts through the cloud carry each camera's own kinds folded into the
  phone's muted kinds. Phone only offers no Home and Away: its alerts come
  from camera webhooks set only in Away (`cloud_alerts.rs`).

## Amendment 2026-12-10: one alert a spell per camera and kind

A doorbell facing a street can raise a motion event every few seconds for
hours. The hub pushed every one, and the push relay's per-hub limit (20 a
minute, 500 a UTC day) then refused everything, doorbell rings included,
until the next day. Decided: at most one alert per camera and kind every 2
minutes; rings and crying always alert; everything is still recorded, only
the extra alerts are skipped.

- **The rule** (`camstead_core::notify::AlertCooldown`): per camera and
  kind, an event alerts when that camera and kind had no event in the last
  2 minutes, alerted or not, or its last alert was at least 15 minutes ago
  (a reminder while it keeps going). The constants are
  `ALERT_QUIET_SECS` and `ALERT_REMINDER_MINUTES`.
- **Rings and crying always alert** and don't count: the doorbell's ring
  gate (ADR 0023) and the sound gate (ADR 0117) already hold those.
- **It sees every event**: one nobody hears (at Home, with no phone
  hearing that camera there) keeps the camera from being quiet but isn't
  an alert, so the first heard event after it still alerts.
- **Every output the event drives agrees**: the live update's `notify`
  (computers' own alerts, ADR 0109), the pushes and the hub's alert mail.
  The camera manager asks first; the notifier asks again for the same
  event and gets the same answer, as with the sound gate. `sound` events
  pass both gates. An automation's own Alert step keeps its own cooldown
  (ADR 0038).
- **The events, pictures, clips and history are unchanged**; only the
  extra alerts are skipped. The hub logs "event kept, alert skipped".
- **In memory**: a restart forgets it, and the next event alerts.
- **Not covered**: the cloud's alerts from cameras while no hub runs
  (`contracts/alerts.md`) keep their own limits.

### One moment, one alert (2026-12-10, later the same day)

*(Corrected 2026-12-13: the `person` events were the hub's own AI, not the
doorbell's; see the amendment below.)*

On a street-facing doorbell a passing car raised `vehicle` and `person` within
about 0.4 s, and usually `motion` too, in one clip. The hub pushed each, so
one car was three alerts, and when `person` came first the first one said
someone was there. Decided: one alert per camera per moment.

- **A moment** (`camstead_core::notify::Moments`, `MOMENT_MS` = 1500): a
  `motion`, `person`, `vehicle` or `pet` event opens one on its camera;
  the same kinds starting there before it closes, 1.5 s later, join it.
- **One alert, the most specific kind**: vehicle, then person, then pet,
  then motion (`moment_rank`); the first of equals. So a car that also
  says "person" is announced as a vehicle.
- **It fits the spell rule above** (`AlertCooldown::allow_moment`): the
  lead event is asked as alone, so its kind's spell decides whether the
  moment alerts. The others never alert; they keep their kind's spell
  busy and, when the lead was heard, count as alerted with it, so a
  "person" a second after the car doesn't alert on its own. Each event's
  answer is kept, so the camera manager and the notifier agree.
- **Held only the window**: each event is stored and announced at once
  (its live update says `notify: false`); when the moment closes the
  alerting event's update comes again with `notify: true`, and the
  notifier is called for every event (push and mail for the lead only).
  Rings, crying and sounds are never held or merged.
- **Nothing else changes**: every event, picture and clip is kept and
  listed; the push payload is the same, only which event alerts changes.
  It also eases the helper's 500 pictures a day.

## Amendment 2026-12-13: switches per camera, mode and kind, and a snooze

One camera's alerts are often wanted at Home when the others' aren't, kind by
kind; and a car was announced as a person.

**The cause, corrected.** "One moment" above blamed the doorbell's AI for
the `person` beside each car. The hub's own detection raised them, from a
fixed thing at the edge of the picture. ADR 0113 (2026-12-13) stops that at
its source, so the workaround of naming the vehicle first goes too.

- **The grid** (`NotificationSettings.cameras`, `contracts/hub-api.md`):
  per device and camera, one switch a kind for Home and one for Away.
  Quiet hours and pictures stay per device.
- **Defaults follow what the camera reports itself**
  (`camstead_core::notify::default_on`). Home: rings and crying; people
  too on a doorbell. Away: everything, except plain motion where the
  camera tells people, vehicles or pets apart, and vehicles on a doorbell
  (it faces a street). Kinds only the hub's AI finds get a switch and don't
  change the defaults.
- **Only differences from the defaults are stored**, so a better default or
  a new kind reaches everyone who didn't choose otherwise.
- **Older apps** get the old lists, worked out from the grid, and a `PUT`
  without `cameras` changes only the switches its lists say differently
  from the last answer. Stored lists from before keep their old meaning;
  a device that never chose anything gets the new defaults.
- **A snooze** (`POST .../notifications/snooze`, 1 minute to 7 days, 0 ends
  it): one device, one camera, every kind but rings.
- **One alert a device a moment.** `crate::alerting` decides once per event
  who it alerts, and the live update, the pushes and the hub's mail follow
  that answer. The moment's lead is now person, vehicle, pet, then motion,
  among the kinds *that device* has on: with people off it hears the car.
- **The spell rule is kept per listener** (a device, or the mail): what one
  device hears or turned off never holds another's alert. A busy night is
  still a few alerts (`a_whole_night_of_motion_is_a_few_alerts_a_device`).
- **An automation's Alert** at Home or Away goes to the devices the event
  didn't alert by itself, except those that turned the kind off in both
  modes, snoozed the camera or are in quiet hours.
- **Not covered**: alerts the cloud sends while no hub runs follow the Away
  switches (camera and kind) and quiet hours, not a snooze.
