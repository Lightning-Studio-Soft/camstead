# The camera grid, live view and History
Read before working on the camera grid and its tiles, live view (WebRTC, HD, PTZ, manual recording, privacy mode), the live grid, clips or History. Where each lives: `app/agent-notes/layout.md`; live view QA loops: root `agent-notes/qa.md` "Phone only".

## Clips and History

- **Clips** download through the pinned client to a temp file (platform
  video players can't pin) and play with video_player.
- History videos are cached per clip id + size (a trim in place or a
  finished recording changes the size, so it downloads again; the old copy
  is deleted).
- The demo hub plays windows of the bundled 12 s videos, so trims behave
  like the hub's (cuts round outwards to whole seconds).

## Waiting for video and for an alert's page

- **The live view's spinner** (`_Waiting` in `camera_view_screen.dart`,
  `CsSpinner` from `core/design/cs_spinner.dart`): while `phase` is
  connecting and the camera isn't private or cloud-off, or `playing` and
  `stalled` (a frozen video being opened again). The words are
  `liveConnecting` / `liveConnectingAway` / `liveReconnecting`, so the title
  bar's status is empty then (not said twice). With a picture on screen
  (`placeholder`, or a frozen frame) it is a compact pill, centred, above the
  48 px row of buttons along the bottom; with none it is a card in the
  middle. With a ring's bar it measures itself against the page's bottom and
  lifts clear of `_RingBar.height`: keep that formula true to the bar
  (`test/features/live/live_connecting_test.dart` checks the pill against the
  buttons, badge and bar in the page and in full screen at 1x and 2x text).
  The pill has the buttons' scrim (0.55).
- **The event page** (`EventDetailCubit`): the alert's picture
  (`EventThumbs.preview`) and camera name (`EventRouteArgs.cameraName`) show
  first; `loading` is a picture on its way, `cameraPending` the camera's
  answer not yet here, `unreached` a hub that can't be reached (an `offline`
  answer, or none in `patience`, 10 s): the camera row says it, the spinners
  end. Any other answer only ends the spinner. A new wait on that page ends
  the same way. `refreshClip` uses `copyWith`, so a field added to the state
  isn't lost on the way back from the clip page. The hub's snapshot always
  wins over the alert's picture: `EventPicture.preview` marks `initial` as
  the alert's, and the cubit checks `EventThumbs.peek` before showing it. Both
  pages log when their first picture showed, for timing runs.
- `CsSpinner` is the one spinner built from tokens; the older
  `CircularProgressIndicator`s elsewhere are unchanged.

## Traps: live view and PTZ

- **The joystick disappears when the camera goes offline** (it's shown only
  while online), so it can be disposed mid-hold. `PtzJoystick` reports that as
  a release; without it, `LiveCubit`'s 1 s renewal kept the camera turning
  after the thumb let go (seen on 2026-10-09).
- **A joystick in a scroll view must win the gesture arena on touch-down.** A
  tilt is a vertical drag, and the scroll view's 18 px slop beats a plain
  pan's 36 px, so the page scrolled under a held joystick (2026-10-11).
  `PtzJoystick` uses an eager pan recognizer (`_EagerPan`);
  `ptz_direction_test.dart` checks that the page stays put. The detection
  editors' `EagerPan` does the same for painting.
- **PTZ requests go out one at a time, newest first** (`LiveCubit._ptz`).
  Fired off in parallel, a stop could overtake its move on another connection
  and leave the camera turning.
- **A connected session can still show a frozen picture**, for example when
  the camera stops sending. `LiveCubit` reads `framesDecoded` every 2 s. After
  4 s without a new frame it shows "Reconnecting…" and connects a fresh
  session behind the last picture (HD comes back in Standard), with one more
  try before the error and Retry.
- **Privacy mode follows the camera's status.** `LiveCubit._setCamera` closes
  the video on entering `privacy` and reconnects on leaving it, whoever
  switched it; pictures from before privacy mode are never shown (the grid
  drops its cached one).
- **"Recording" only once the hub captures** (until 2026-10-13 a recording
  could keep 1 s of a pan while the app counted from the press). A manual
  recording's clip says `capturing`: until then the live view shows
  "Starting…" and the button cancels (a `no_video` stop is a quiet cancel);
  the timer counts from the clip's `startedAt` (its first frame), and "Waiting
  for video" shows while the camera sends nothing. The capture update can
  arrive over the WebSocket before the start's HTTP answer: `LiveCubit` keeps
  it (`_recordingNews`) and applies it after the answer. HD is locked while
  recording: the hub holds the recorded stream, and a second one would freeze
  a single-stream camera (the E1 family), so a frozen HD recording also
  reconnects in HD, not Standard.
- **RTSP cameras may report stream sizes of 0**: `StreamInfo.aspectRatio`
  falls back to 16:9; `capabilities.snapshot == false` shows a placeholder,
  never a shimmer.
- **Live view's effects are one-shot**: testing them,
  `app/agent-notes/testing.md` "Traps: cubit tests".

## Traps: WebRTC

- **iOS rarely reports ICE gathering complete** within the 4 s cap, so
  every remote live start waited the full 4 s. `gatherIce` stops 300 ms
  after the offer has the candidate type the ICE servers can give (relay,
  else srflx, else host).
- **Bind WebRTC's received track explicitly.** Unified Plan audio can
  replace its stream wrapper during an HD swap. Android can decode every
  video frame while `renderer.srcObject = stream` silently binds no track.
  Use `setSrcObject(stream: stream, trackId: event.track.id)`; verify HD
  after fullscreen and sound toggles on a physical device.
- **flutter_webrtc calls go through `PeerCalls`, one at a time**
  (2026-10-18, still so in 1.6.2+hotfix.4). On Android a track lookup by id
  (`setSrcObject` with a `trackId`, `track.enabled =`, getUserMedia) lists
  the connection's transceivers, which disposes the last list, and
  `onAddTrack` does the same on the plugin's signaling thread while
  `setRemoteDescription` runs. Binding the first track during it crashed
  the app in 19 of 45 live views on a translated 32-bit ARM emulator and 17
  of 45 on an API 36 x86_64 one (`RtpTransceiver has been disposed`,
  `jvm.cc:81`). `WebRtcConnection` queues every call, so `onTrack` work
  runs after the answer is set; `close()` waits for the call in flight (5 s
  at most) and skips the rest; getUserMedia and setRemoteDescription also
  take `PeerCalls.app`, as getUserMedia scans every connection. A new call
  into the plugin goes through `_calls.run`, never directly. Loop QA:
  `docs/qa/2026-10-18-webrtc-race/race_qa.sh`.
- **The plugin also scans every connection to add a track to our own
  stream** (2026-10-18, the live grid): an answer without msid makes
  `_bind` wrap the track in `createLocalMediaStream`, and `addTrack` calls
  `getTrackForId(id, null)`, which lists each connection's transceivers in
  turn. With several tiles connecting, that can meet another connection's
  `setRemoteDescription`, so it goes through `PeerCalls.app`
  (`webrtc_connection_test.dart` fails without it).
- **H.265 in live view** (2026-10-18, ADR 0049): the offer's codec order is
  the video transceiver's `setCodecPreferences` (H.265, then H.264, then
  the rest), read from `getRtpReceiverCapabilities('video')`, both through
  `_calls.run`. Android's plugin finds the transceiver by id, which lists
  the connection's transceivers: never outside the queue. What the phone
  decodes (`LiveEngine.decodes`) is read once a run; HD shows only when it
  has main's codec, and the label follows the stream the hub serves
  (`LiveAnswer.stream`), not the one asked.

## Traps: the live grid and camera tiles

- **A sheet makes the page under it not current** (2026-10-18): the live
  grid paused under its own Pick cameras sheet, since `ModalRoute.isCurrent`
  is false under any route. It pauses only when the top page
  (`Navigator.widget.pages.last`) isn't its own, which a sheet or dialog
  doesn't change.
- **`GridTile` is Flutter's** (material exports it), like `Action`: the
  live grid's tile is `LiveTile`.
- **A camera's small tile says its state only through the pill**
  (2026-10-19): compact pictures show an icon, and the pill showed only for
  cameras that aren't online. A state a camera can have while online from
  its events (an RTSPS certificate change, ADR 0055) needs the pill's
  condition and `_down` both (`camera_tile.dart`), or the tile looks fine.
- **The camera page's quick settings** (2026-12-15): `CameraTiles` shows Cloud
  recording and Alerts beside Recording, each with its state; a tap opens
  `camera_quick_sheets.dart` (the page's own cubits go in explicitly, as a
  sheet is outside its providers). `CameraView` owns `CameraCloudCubit` (only
  when `cloudRecordingForHub`, `cloud_recording_offer.dart`) and an
  `AlertsCubit` (loaded `pictures: false`, for every role). Cloud is the
  owner's, with an account, and in Phone only only for a camera with
  `selfUpload`; viewers and guests see the Alerts tile only. A tile without a
  value means "unknown": the cloud gets 8 s, then the tile says nothing and the
  sheet says why. Never show a guess, never a spinner that stays. The label
  for the hub's recording is "Hub recording" so it can't be read as the cloud's.
  The tiles are read again (`readTilesAgain`) after a sheet closes (`_then`)
  and on every way back: `CameraView` does it when nothing covers it any more
  (`TickerMode`), so a new button that pushes a page needs nothing of its own.
  Back from the phone's settings, the alerts alone are read again.
  The Alerts tile follows `AlertsState.access` (the phone's permission, read
  with the settings): Off when it may not alert, whatever the camera says.
  Off wins over a snooze, on the tile and in the sheet.
- **The alerts switch never loses or widens a person's picks** (2026-12-15,
  `alerts_own_picks_test.dart`): a camera that goes silent (the switch, its
  last tick) keeps its picks in `KeptAlerts` (per hub and camera, on the
  device); on restores them, else the hub defaults. Only the hub's answer to
  a save that leaves the camera on forgets them, never a read: a read can be
  older than the choice (`AlertsCubit._version`, `_busy`) and then isn't
  shown either. `AlertsCubit` follows `AlertsChanged`, so a save here doesn't
  put back another page's old quiet hours or snooze. A refused save shows what
  the hub has or last said, and a toast. An older hub (only lists) is switched
  with `mutedCameras` alone, its other lists untouched under it; when those
  have every kind off (`canSwitch`) the sheet has no switch.
- **The demo's old ended plan** on the Front Door: `DemoRecording(doorEnded:
  true)` and `DemoHub.cloudRecording(doorEnded: true)`.
- **Tile columns come from `tileColumns(count, width, big:)`**: as many as fit
  (1 to 3, wider tiles at large text), then the fewest rows, so 5 tiles are 3
  and 2 (the last row's tiles share it), never 3 and a lone one. Test any new
  tile with 1 to 6 tiles at 2x text.

## Traps: clips and History

- **Clip routes need `ClipRouteArgs`.** Without `extra`, the router
  deliberately sends stale links to History. A new recording's Open action
  must pass the completed clip and camera name; checking that the toast
  appears is not a playback test. Manual recording continues on the hub
  after leaving live view, and its status is reloaded on resume.
- **Trim is allowed for members; delete is owner-only.** The native remote
  journey only makes a trim copy with an owner pairing so it can delete its
  own copy afterward. A member journey checks deletion of an absent id is
  403.
- **History merges two paged sources** (clips and events): `HistoryFeed`
  only shows items down to the newer of the two oldest loaded items, so
  rows don't jump as pages arrive; `nextSource` says which to page.
- **History's timeline is another `ClipItem`**: `history_feed.dart` has a
  `ClipItem` too, so the timeline's items are `TimelineClip`,
  `TimelineContinuous`, … (`timeline_dto.dart`).
