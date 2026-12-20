# Doorbell ring and answer

Date: 2026-10-12. Status: built.

## Context

Doorbell cameras report a `visitor` when their button is pressed, and live
view can already talk through the camera's speaker. But a press arrived as
an ordinary "Visitor" alert, only in Away mode, once per press. People
expect a doorbell to ring the phone and to answer it in one tap.

## Decision

1. **A `visitor` is a ring.** The hub pushes it in any mode (a doorbell is
   answered at home too); other alerts stay Away-only. Each push carries
   `"ring": {"quiet": …}` inside the encryption (`push.md` → Doorbell rings);
   apps that predate it show a plain "Visitor" alert.
2. **Rate limit in the hub, before sealing:** a camera rings at most once
   every 30 s, counted from the last ring, not the last press, so someone who
   keeps pressing rings again every 30 s. Every press is still an event. A
   clock that went back rings rather than staying silent
   (`camstead_core::ring`, tested with the injected clock).
3. **Notification controls apply, with one difference:** muting `visitor` or
   the camera drops rings; **quiet hours deliver them quietly** (listed, no
   sound). A dropped ring can't be answered, and someone at the door at night
   is worth knowing about in the morning; muting stays the way to never hear
   it.
4. **Android:** its own "Doorbell" channel with the phone's ringtone (no sound
   of ours to license), maximum importance, category `call`, Answer (opens the
   app) and Dismiss. **No full-screen intent:** it needs
   `USE_FULL_SCREEN_INTENT`, which Android 14 grants by default only to
   calling and alarm apps, with a Play declaration we'd have to justify; a
   heads-up ring with the ringtone does the job.
5. **iOS:** the notification extension marks a ring with the category
   `camstead.ring` (Answer, Dismiss; the app registers it) and `timeSensitive`
   (passive and silent when quiet), and waits about 2 s for the picture
   instead of 10. The app has the **Time Sensitive Notifications**
   entitlement (since 2026-12-17; the App ID and the "Camstead App Store"
   profile have it), so a ring breaks through a Focus. No Critical Alerts
   (Apple approval).
6. **Answer opens live view talking** (a tap on the ring itself looks first
   since 2026-12-17: see the amendment below): Answer opens
   `/camera/<id>?answer=1`; talk starts with the first frame, after App lock
   is unlocked (never a microphone behind the lock). Viewers, guests and
   cameras without a speaker get the video and one line saying talk isn't
   available; a refused microphone says so with a Settings button.
7. **In the app:** the hub also sends a `ring` WebSocket message, filtered per
   device like the push. The app shows a ring sheet over every screen (theme
   springs, a swinging bell, a buzz unless quiet) with Answer and Dismiss; it
   clears the system alert too, and leaves after 30 s. It rises from the
   bottom: within the thumb's reach, and clear of Android's heads-up alert at
   the top, which still comes (it carries the ringtone).

## Consequences

- At home, doorbell presses now ring phones that didn't hear about them
  before. Muting "Visitor" in Settings → Notifications turns that off.
- "Answered by …" on the other phones isn't built: the hub doesn't know
  which phone answered a ring. It could follow when a talk session starts
  within the ring's minute; left for later.
- "Phone only" homes' Away alerts (the camera's webhook through the cloud,
  `alerts.md`) still arrive as ordinary alerts: the cloud has no ring path
  yet.

## Amendment 2026-12-04: new homes start in Away

Decided after a v1 review found that a new user's first camera saw someone and
no alert came: a new hub started in Home, and Home pushes only rings.

- **A new hub starts in Away**, so alerts are on from the first camera.
  At start the hub stores its mode once (`state::seed_mode`): Away when it
  has no hub id yet (new), Home for a hub that ran before without ever
  storing a mode (it behaved as Home and keeps doing so). A stored mode is
  never changed. A restored hub keeps the backup's mode.
- **Home keeps its meaning:** "I'm home, keep quiet". Rings still come in
  both modes (decision 1).
- **The app says what each mode does:** the switch's helper is "Alerts
  off" in Home and "Alerts on" in Away.

## Amendment 2026-12-17: look first

The owner chose to see who is at the door before the microphone opens.

- **A tap on the ring itself previews** (`/camera/<id>?ring=1`): the live
  view with the microphone off, the ring's picture at once while the video
  connects (fetched from the helper with the alert's own key, before the hub
  answers), and big Talk and Dismiss at the bottom. Talk answers as in
  decision 6 (after App lock); Dismiss leaves the camera.
- **Answer still talks at once**, from the system alert's Answer and the
  in-app ring sheet's Answer (decision 6 unchanged for them).
- (Since ADR 0125 every alert does this, and launches too.)
  **Opened from a ring, the hub is tried through the home network and the
  helper at the same time**, whatever route worked last; the first to
  answer is used and the helper session closes when home won. Requests wait
  for that race rather than the home network's timeouts.
- **The page says "Connecting away from home"** while the helper is the way,
  and a speaker another phone holds (`talk_busy`) reads "Someone else is
  talking".
- **iOS rings are Time Sensitive** (decision 5).
- **A ring tapped with that camera's page already open** (the ring's own
  page, or the camera opened by hand) goes to the open page: its Talk and
  Dismiss come back, even after Dismiss, the ring's picture shows while the
  video connects, and Answer talks. It doesn't open a second page (two
  live sessions) or nothing. Other cameras' pages and other screens are
  unchanged.
- **The router says which page takes it** (2026-12-17): on a wide window the
  camera open beside the list is the page, so a ring for it goes to that pane
  while the list is on top; a pane under a page, or a page under another,
  never takes it. Not the tickers (App lock turns them off until the frame
  after the unlock, when a ring tapped meanwhile arrives). A ring while Back
  closes the page opens the page again; a dialog or sheet over the page
  leaves it that camera's page. A ring for another camera, or with the list
  covered, opens a page as before.
- Times from a ring's alert to the first frame:
  [QA](../qa/2026-12-17-doorbell/README.md).
- **A ring tapped while the video is full screen** (2026-12-18): the page's
  full screen, on a phone or the pane's over the whole window, shows the same
  Talk and Dismiss bar over the video, from the same state (`ringing`), instead
  of leaving the ring to the page under it. Talk and Answer talk as before and
  the full screen's microphone button shows it. Dismiss there only hides the
  bar and the video stays full screen (the person opened the full screen
  before the ring, so they were watching this camera: dismissing returns them
  to that, on a phone and in the pane, over any page); on the page itself
  Dismiss still leaves the camera. Chosen over leaving full screen for the
  page: the person keeps looking at the door and the system bars and
  orientation stay as they were.

## Amendment 2026-12-20: every alert's picture at once, and a spinner where the page waits

The picture the push names (ADR 0019) is not only a ring's.

- **A tap on any event alert fetches its picture at once** from the helper the
  phone knows for that hub, with the alert's own key, and the event page shows
  it before the hub is reached, as the ring's page does. It never waits for
  the hub. The tap's payload (`PushDelivery.payloadOf`, on Android and, after
  a tap, on iOS) carries `picture` and `cameraName` for ordinary events too.
- **The first try is immediate from a tap** (`PictureFetcher.tapWaits`, the
  same ten seconds in all): from a tap the picture has usually been at the
  helper for a while. The notification path keeps its half second
  (`defaultWaits`).
- **In memory only**: the ring's picture is held by `RingPictures`, an event's
  by `EventThumbs.preview`, a few at a time; nothing is written to disk. The
  hub's own snapshot replaces the alert's picture when it comes, in the same
  widget, so nothing flashes.
- **The live view shows a spinner with the words** ("Connecting", "Connecting
  away from home", "Reconnecting…" over a frozen video being opened again)
  from connecting until the first frame; the title bar doesn't repeat them
  while it shows. Over a picture (the alert's, the camera's, the frozen
  frame) it is one small pill near the bottom, above the buttons there (or
  just above Talk and Dismiss when they cover them), so a visitor's face
  stays in view as far as the room allows: in full screen at large text the
  pill can reach the chin. With no picture yet it is a card in the middle. It never shows over the failure, privacy or cloud-off panels,
  and it lifts clear of Talk and Dismiss, in full screen too.
- **The event page shows a spinner** for the picture and the camera's row
  while they are on their way, the camera's name from the alert until the
  hub says it, and, when the hub can't be reached (offline, or no answer in
  ten seconds), "Can't reach your hub" under that name (root `AGENTS.md` rule
  1: no wait without an end). Any other answer from the hub (the camera is
  gone, refused) only ends the spinner. The hub's snapshot always wins over
  the alert's picture, whichever comes first, and a second tap whose fetch
  failed keeps the picture the first one brought. Forgetting a hub drops its
  pictures (`EventThumbs.clearHub`).
