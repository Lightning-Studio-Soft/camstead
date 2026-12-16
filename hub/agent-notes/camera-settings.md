# Camera settings through the hub
Read before working on the hub's routes that change a camera: administration and its network, camera time from the hub, Reolink's cloud connection, the camera's Wi-Fi, its card, sounds and picture, email alerts and FTP uploads. The E1 Pro's quirks and the probes: `hub/agent-notes/reolink.md`.

## Camera administration and advanced network

- **Camera administration and advanced network** (2026-10-17, ADR 0041;
  `src/admin.rs` routes and the flows, `camstead_core::admin` /
  `::network` the types and checks, `camstead_core::random` the injected
  randomness: `HubOptions.random`, `admin::SystemRandom` in the binaries,
  `FakeRandom` in tests; Reolink `admin.rs`, `network.rs`).
  - Owners write, owners and admins read; `capabilities.admin` per camera
    (Reolink: cameras on their own).
  - **Secure** (`change_login`): the new password goes to
    `cameras.pending_password` first (`Store::set_pending_password`), then
    `CameraDriver::change_login_password`, then
    `DriverFactory::check_login` (a fresh login, outside Reolink's shared
    `Devices`) with the serial checked. Only then
    `commit_pending_password` and `CameraManager::restart_with` (a new
    driver from the factory; the engine keeps the camera's sources, so
    viewers and writers carry on). Otherwise `which_works` keeps the one
    that logs in; neither keeps both, and `admin::resume` (at start) settles
    it later.
  - **Network**: `NetworkSettings::after` checks the patch, `check_move`
    what only the hub knows (its LAN from `Reach::interfaces`, other
    cameras, `address_in_use`). The driver writes services, then the link
    (`None`: it may have moved). `follow` looks at the new address, then
    the neighbour table for the MAC (`/proc/net/arp`; `arp` on macOS and
    Windows) and the brand's discovery, one login
    per other device, the serial checked, before `restart_with(host)`;
    `Admin::move_of` is what `GET …/network` shows as `moving`.
  - Firmware uploads are sent in the background (`installing.state`); one
    change per camera at a time (`Admin::busy`). A factory reset removes
    the camera as `DELETE` does (`api::remove_camera`).

## Camera time from the hub

- **Camera time from the hub** (2026-10-17, ADR 0043; `src/camera_time.rs`,
  `camstead_core::hub_time`). The hub's zone is Home & Away's `timeZone`
  unless it's the default `UTC` nobody chose (`meta` `hub_time`:
  `syncCameras`, `zoneChosen`); `PUT /v1/hub/time` and
  `PUT /v1/mode/automation` change the same one.
  - A pass every 5 s (`Timing`, tests shorten it; due times on the
    injected clock) notes cameras that came online (first since start,
    or after `Offline`/`AuthFailed`; `Connecting` blips don't count) and
    checks due ones one at a time, holding `Admin::busy`.
  - A check: `camera_time` read, `zone_target` (this year's transitions
    from jiff, checked with `CameraTime::offset_at` at every change of
    either up to the year's end), a write only when `in_step` says no,
    then the clock if more than 30 s off, once. `nearest` targets are
    checked again just after the zone's next change.
  - `GET …/time` carries `follows`; `PUT …/time` refuses zone edits while
    it's there (`follows_hub`).

## Reolink's cloud connection

- **Reolink's cloud connection** (ADR 0043): `NetworkPatch.p2p`, Reolink
  `SetP2p` with only `enable` (the UID never leaves `network.rs`), read
  back like UPnP; a failed `GetP2p` read says nothing either way.

## The camera's Wi-Fi

- **The camera's Wi-Fi** (2026-10-18, ADR 0045; `src/wifi.rs`,
  `camstead_core::wifi`, Reolink `wifi.rs`). `capabilities.admin.wifi`;
  owners and admins read and scan, the owner switches. A switch:
  `WifiChange::check`, `Admin::busy`, a fresh read (its revision covers
  the network and the link, not the signal), the MAC from `network()`
  when the hub has none, the camera's own `test_wifi` when `canTest`
  (`409 wifi_test_failed` changes nothing), `set_camera_wifi` (an
  `Offline` answer counts as taken). On a cable it ends `saved` at once.
  Otherwise `follow_switch` waits `wifi_settle` (10 s; tests shorten it
  with `set_wifi_settle`), then `admin::find` (the ADR 0041 search,
  sharing one `tried` set) and reads the camera's Wi-Fi where found:
  `joined`, or `stayed` after 3 finds on the old network; `lost` when the
  follow time runs out. `Admin::wifi_of` keeps what the camera had and the
  switch (`GET` answers that while it's going or lost, and turns `lost`
  into how it ended once a read answers), forgotten 10 minutes after it
  ended. The password is never stored, logged or audited, and logs never
  name the network.

## The camera's card, sounds and picture

- **The camera's card, sounds and picture** (2026-10-17, `src/media.rs`,
  `camstead_core::{card, sounds}`; Reolink `card.rs`, `sounds.rs`,
  `settings.rs` → `display`). Read and written like the other settings
  (fresh read, revision, only what changed, read back). A format names
  the card the owner saw (its revision leaves free space out) and makes
  the hub forget the card's recordings it had read (`forget_card`).
  An encoder change (`settings::changes_encoder`) restarts the streams,
  then `follow_encoder` reads `CameraDriver::encoder_streams` (Reolink:
  `GetEnc` alone) 5 s later, else `refresh_info`, and
  `CloudRecording::encoder_changed` forgets the measured bit rates. Every
  file is one picture: `segment::picture_size` sizes the MP4 from the
  keyframe's SPS, a keyframe with other parameter sets cuts 24/7 and cloud
  segments, ends event clips, stops a manual recording
  (`StreamChanged`) and moves a time lapse to a new clip.

## Email alerts and FTP uploads

- **Email alerts and FTP uploads** (ADR 0037, `contracts/hub-api.md`;
  `src/delivery.rs` routes, `src/mail.rs` the hub's own mail,
  `camstead_core::delivery` the types and checks). The camera's own are
  read and written like detection settings (fresh read, revision, only
  what changed, read back; masked logins replaced, never written back).
  The hub's mail: `AwayAlerts`' notifier hands each alert it pushes to
  `HubMail::alert` (so Away and rings apply), which checks the settings'
  cameras, kinds and quiet hours, then `MailGate` (an interval per camera,
  20 a minute, 500 a day), waits ≤ 10 s for the event picture and sends
  with lettre (rustls, webpki roots; `none` with a login only to a server
  at home). Settings in `meta` `hub_email` with the password; the hub
  inside the app in Phone only has `available: false`. Cloud recording
  without a hub shares the camera's one FTP destination:
  `SelfSet.taken` says the hub wrote it (`uses_camera_ftp` → `GET …/ftp`
  `cloudRecording`, `409 ftp_in_use`); a camera whose own FTP is on with a
  server the hub didn't set waits with `OWN_FTP` instead of being
  overwritten, and an owner's `PUT …/ftp` pokes the sync.

## Traps: camera time

- **A year's transitions aren't always that year's rule** (2026-10-17):
  jiff's database has Morocco pausing summer time for Ramadan in
  February–March 2026, then at +00 for good from 2026-09-20. `zone_rules`
  made a Ramadan-shaped rule that was wrong from September on. A camera
  target is checked against the zone from now to the year's end
  (`hub_time::agrees`), and a zone that never changes again takes its
  offset now as exact.
- **Camera time tests note the camera online before moving the fake
  clock** (2026-10-17): the settle is counted from the pass that first sees
  it online, so a test that advances the clock first, then runs a pass,
  waits forever (`tests/camera_time.rs` runs one pass in `add_camera`).
- **macOS's time zone database lags** (2026-10-18): retina turns on jiff's
  default features, so `TimeZone::get` reads the system's zoneinfo before
  the bundled copy. macOS 26.6 has 2025b (no Morocco change of
  2026-09-20), and `an_irregular_year_is_caught` failed only there. Every
  lookup goes through `camstead_core::zones::get` (bundled on macOS);
  never call `TimeZone::get` directly.
