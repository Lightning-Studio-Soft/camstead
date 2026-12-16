# The Reolink driver and the E1 Pro
Read before working on `camstead-reolink`, NVRs and Home Hubs, PTZ, privacy mode, the SD card, the camera's settings, or anything that talks to the test E1 Pro (how to reach it, and its rules: the root's `AGENTS.md` "Owner's camera" and `agent-notes/owners-camera.md`).

## NVRs and Home Hubs

- **NVRs and Home Hubs** (ADR 0024): each channel is one hub camera
  (`StoredInfo.channel`; "already added" is per host + channel). `POST
  /v1/cameras` without a channel answers `409 choose_channel` with the
  listing; the manager fills in `added`. The Reolink factory shares one
  `ReolinkDevice` among a device's cameras: one login, one push
  subscription (each camera filters its channel), a failed login remembered
  for 2 s, a logout when the last one closes. Battery cameras
  (`capabilities.battery`) keep no warm sub stream and a 5-minute snapshot.

## Commands: probes on the test camera

Run each as the root's "Owner's camera" says. From `hub/`:

| Goal | Command |
|---|---|
| Probe a Reolink camera | `CAM=<camera> CAM_USER=… CAM_PASS=… make probe` (Baichuan login, ports, info, snapshot) |
| Baichuan pushes for N seconds | `CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example bc_probe -- <camera> 20` |
| A Reolink NVR or Home Hub: its channel listing / channels on one session, snapshots, events (real hardware; README in `docs/qa/2026-10-12-reolink-channels`) | `NVR_PASS=… cargo run -p camstead-reolink --example nvr_probe -- <host> [<channel>… --snapshot <private dir> --listen <s>]` |
| Privacy mode state (read-only) / on-off round trip | `CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example privacy_probe -- <camera> [--round-trip]` (the round trip moves the E1 Pro's lens and restores the original state) |
| The camera's own email and FTP: what it has / set to a sink, its test mail (plain, STARTTLS) and test upload, put back and compared (real camera, under `../app/tool/lock.sh camera`; sinks: `docs/qa/2026-10-17-email-ftp/sinks.py`) | `CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example email_ftp_probe -- <camera> <private dir> [--sink <address> [--wait <s> --stimulus daynight]]` (README in `docs/qa/2026-10-17-email-ftp`) |
| Camera users, time, firmware and network: what the camera has / temporary users round-tripped (and one changing its own password) / a time zone round trip / `CheckFirmware` / a Secure dry run on admin (real camera, under `../app/tool/lock.sh camera`; never the admin's password, the address, firmware, a reset or a reboot) | `CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example admin_network_probe -- <camera> <private dir> read\|wifi\|sessions\|users\|time\|check-firmware\|secure-dry-run\|cleanup` (`wifi`: the driver's Wi-Fi read, never a scan, test or switch; `sessions`: `GetOnline` by user, the others' entries as a digest) (README in `docs/qa/2026-10-17-admin-network`) |
| Camera time from the hub and Reolink's cloud connection on the test camera (ADR 0043): raw reads before and after, a fresh hub set to `America/New_York` sets the zone itself, P2P off through the API, a second fresh hub checks HTTPS, Baichuan and RTSP (leaves that zone and P2P off) | `cd .. && CAM_USER=… CAM_PASS=… nix develop .#rust -c app/tool/lock.sh camera docs/qa/2026-10-17-time-p2p/real_camera_qa.sh <out> [host]` (README there) |
| Detection settings and privacy masks: what the camera has / each changed, read back and restored / a zone that leaves out the picture (real camera, under `../app/tool/lock.sh camera`) | `CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example detection_probe -- <camera> <private dir> [--roundtrip [--only motion,person,pet,masks]] [--zone-check --stimulus daynight]` (raw before/after in the `private/` dir; README in `docs/qa/2026-10-17-detection`) |
| The camera's own rules (ADR 0042): what it says it has (`supportIfttt`, 199's `linkages`), what 685/668 list / one switched and put back, its reply compared byte for byte (real camera, under `../app/tool/lock.sh camera`; only a rule the owner agreed to) | `CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example rules_probe -- <camera> <private dir> [toggle <rule id>]` (README in `docs/qa/2026-10-17-sharing-automations`) |
| PTZ presets, guard, tracking; siren and light settings: what the camera has / a round trip that puts everything back (the raw configuration compared) / turn to an exact pan and tilt / put preset slots back from a saved reading (real camera, under `../app/tool/lock.sh camera`; never a sound) | `CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example ptz_siren_light_probe -- <camera> <private dir> [read\|roundtrip\|home <pan> [<tilt>]\|undo <file>]` (README in `docs/qa/2026-10-17-ptz-siren-light`) |
| The camera's card, sounds and picture: what the camera has / a round trip (speaker volume, sub bit rate, frame rate and keyframe interval, brightness) compared after / what a lost answer left, put back from `before.json` / compare only (real camera, under `../app/tool/lock.sh camera`; never a format or a sound) | `CAM_USER=… CAM_PASS=… target/debug/examples/media_storage_probe <camera> <private dir> read\|roundtrip\|restore\|compare` (build `--example media_storage_probe` first; README in `docs/qa/2026-10-17-media-storage`) |
| How long a day's card listing takes: `Search` and `GetTime`, timed, a few rounds (real camera, read only, under `../app/tool/lock.sh camera`) | `CAM_USER=… CAM_PASS=… target/debug/examples/sd_listing_probe <camera> [<YYYY-MM-DD>] [rounds]` (build `--example sd_listing_probe` first; `docs/qa/2026-10-17-polish`) |

## Traps: NVRs and sessions

- **An NVR's channels must share one session** (ADR 0024). NVRs cap
  sessions and lock logins after too many tries; a login per channel, and
  again for each after a reboot, would hit both. Don't build a
  `ReolinkCamera` with its own `ReolinkDevice` in the hub: go through
  `ReolinkFactory` (`Devices`). `BaichuanClient::subscribe` subscribes once
  per session; later calls only get a receiver.
- **Channel numbers differ by interface**: 0-based in the HTTPS API and
  Baichuan (the message id carries channel + 1), 1-based in RTSP paths
  (`h264Preview_02_sub` is channel 1), Home Hubs included.
- **An NVR's top-level `GetAbility` is the recorder's own** (its buzzer,
  say). A channel reads `abilityChn[n]` only (`Abilities::channel`); only a
  camera on its own falls back to the top level.
- **Without a channel, only a camera on its own counts as "already added"**:
  an NVR's address must reach the factory again so its listing can say
  which channels are added (`CameraManager::has`). Discovery's `added` is
  the same rule.
- **Reolink's factory shares a session per device and login** (`Devices`),
  so `factory.connect` with a login a camera already uses answers from the
  open session without logging in. Checking that a password works needs
  `DriverFactory::check_login` (a device of its own), or a changed
  password looks fine until the next reconnect (2026-10-17).
- **A typed port is Baichuan's** (2026-12-05): `192.168.1.20:9000` used to
  become `host:9000:9000`, so a Reolink couldn't be added by address with
  its port. `ReolinkFactory::split` takes the typed port for the login,
  keeps it in `extra.baichuanPort` when it isn't the factory's (the hub
  stores the host bare) and `restore` reads it back. The probe claims a
  typed port only when it is the factory's (9000): Reolink is asked first,
  and any open port would take another brand's camera (`tests/nvr.rs`
  `a_typed_port_is_the_baichuan_port`).

## Traps: the E1 Pro's HTTPS and load

- **The E1 Pro's HTTPS API is too slow for anything frequent** (2026-10-09):
  TLS handshakes took 1–10 s and some requests timed out, so a PTZ stop
  over HTTPS landed 5–9 s late (the camera kept turning). An HTTPS `Snap`
  under load was followed by 8 s or more without video. PTZ (cmd 18/19),
  its position (433), snapshots (109) and Wi-Fi signal (115) go over the
  Baichuan session, which is already open; HTTPS is for settings and SD
  downloads (`camera https` debug lines time each one).
- **The E1 Pro's TLS handshake is slow** (TLS 1.2, an RSA signature on a
  small CPU): 0.2–3 s idle, up to 10 s busy. The camera client's connect
  limit is 12 s (it was 5 s): a shorter limit abandons the handshake,
  retries, makes the camera pay again, and still fails. HTTPS-bound calls
  get 14 s (`CAMERA_HTTPS_WAIT`).
- **HTTPS can stop accepting connections while RTSP/Baichuan still work.**
  Seen during the 2026-10-05 settings work without an HTTP siren command.
  `service_probe` checks ports and privacy over Baichuan; restarting HTTPS
  did not recover this incident, but a Baichuan reboot did (~50 s). Do not
  classify this as a phone/firewall failure or silently replay setting writes.
- **The E1 Pro stops its RTSP for 15–30 s after any `SetEnc`** (a frame
  rate, a bit rate, a keyframe interval), and its HTTPS is slow for a
  while after: the write's own read back took 11 s, and a brightness
  written a minute later landed after the hub's 14 s limit (`409
  camera_offline`, "reload to check"). Recordings store it as a
  `no_video` gap; viewers wait and go on.
- **Don't read the whole camera right after an encoder change**
  (2026-10-17): `refresh_info` (six HTTPS calls, an RTSP probe,
  Baichuan) on top of the streams reconnecting left the E1 Pro's HTTPS
  unanswered for about a minute after the second change. The hub reads
  `GetEnc` alone, 5 s later (`encoder_streams`).

## Traps: the E1 Pro's streams

- **The E1 Pro pauses video by itself now and then** (7–10 s, audio still
  flowing), then catches up without a reconnect. The source waits 15 s for
  video while audio arrives (8 s when nothing arrives). A stream that isn't
  delivering and that nobody watches is stopped at once, not after the
  60 s idle wait: redialling it only adds load.
- **The E1 Pro freezes when it serves main and sub at once** (2026-10-10).
  HD opened main next to the always-on sub: 7 of 14 pans then stopped both
  streams, the camera's own SD recording and every command (Baichuan and
  HTTPS) for 5–25 s, and the camera turned to its end because no stop could
  land. Main alone: 1 of 54 (with the camera answering again after ~25 s);
  sub alone: 0 of 8. Ping stays normal, so it looks like the network but
  isn't. A frozen camera answers no position reads either, so "no reading"
  in a PTZ check isn't a pass. `CameraDriver::single_stream` (Reolink:
  the E1 family) makes the engine pause sub while HD has viewers and
  Standard has none, and drop main as soon as HD's last viewer leaves; the
  recorder and video health follow main meanwhile. A second phone watching
  Standard reopens sub (both streams again).
- **The reset E1 Pro's sub stream has a keyframe every 4 s**, not 1 s (seen
  2026-10-17 after the factory reset): minutes are 60 or 64 s, and
  anything that waits for a keyframe (24/7's first segment, a manual
  recording) can wait up to 4 s.

## Traps: PTZ

- **A camera keeps turning until it's told to stop**, so `ptz.rs` never
  lets a stop overtake its move. The old per-request generation counter
  could: a stop that reached the camera before a slow move made the move's
  auto-stop skip itself. The app also sends one PTZ request at a time,
  newest first.
- **`tokio::select!` picks randomly among ready branches.** A command
  queued behind a slow camera call and a deadline that passed meanwhile are
  both ready; `ptz.rs` uses `biased;` so the renewal wins.
- **Panning trips the camera's own motion detection** (an event, a clip,
  a push, and more load on the camera while it turns). Plain motion that
  starts within 3 s of a PTZ command isn't an event (`Ptz::turned_recently`).
- **A Reolink PTZ command fails fast** (`PTZ_TIMEOUT`, 3 s over Baichuan)
  and a timeout or an error status isn't retried over HTTPS: a frozen
  camera answers neither, and the 12 s HTTPS try only held back the next
  stop retry.
- **`SetPtzPreset` saves the name with the position the camera is at**
  (E1 Pro, 2026-10-17): a preset renamed after a turn went to where it
  was renamed, 1214 steps away. `ptz::rename_preset` turns to the preset
  first and renames it once two positions 0.4 s apart agree. A deleted
  slot (`enable: 0`) gets its factory name back by itself (`pos<id+1>`).
- **The E1 Pro lists a saved preset only a moment after `SetPtzPreset`
  answers** (2026-10-17): the first read back still showed the slot empty,
  so the save looked failed while the camera had it. Preset and guard
  writes read back up to 8 times, 0.5 s apart. Preset ids are the value's
  (0-63), not the range's `id` (1-64).
- **PTZ pulses can't land on a motor step.** At speed 1 a 5-20 ms pulse
  moved the E1 Pro 2-81 steps, unevenly (backlash), while going to a
  preset came back to the exact step. To put a camera back, save a preset
  where it is and go to it; for an exact pan without one, the probe's
  `home` pulses until it lands (5204 → 5201 took 16).

## Traps: the SD card

- **An SD card search stops the E1 Pro's video too**: `Search` took 7.7 s
  and both streams paused for ~10 s. Only the recordings screen searches.
- **The E1 Pro's SD card is slow and fragile under load.**
  - It serves files at about 300–550 KB/s.
  - It pauses RTSP while it searches.
  - It garbles HTTP replies when requests overlap.

  Keep SD requests behind `ReolinkCamera::sd_turn` (one at a time, held to
  a download's last byte) and use `HttpApi::query_slow` for searches. Its
  `Download` honours `Range` and answers `apolication/octet-stream` (sic).
  Check status codes, not the content type.
- **SD file times are camera-local.** `_DST` in a file name marks summer
  time. `camstead_core::recordings::to_utc` places them using the camera's
  `GetTime`, a reading kept 5 min (`ReolinkDevice::clock_now`; a time
  write through the hub forgets it), so a listing is one request.
- **A card listing's time limit must leave room for a retry**
  (2026-10-17, "Card not reachable now" on History → Day in 2 of 4
  journeys). `CameraManager::recordings` gave `Search` and `GetTime` 20 s
  together, one request's own limit in `query_slow`. A busy E1 Pro takes
  up to 10 s for a TLS handshake and 7.7 s for a search, so the retry
  never ran. It's `SD_LISTING_WAIT` (45 s, under the app's 60 s) now. The
  failure was logged at debug, which the hub inside the app never shows:
  `SdListings` warns, with how long the search took. An idle E1 Pro
  answers in 0.3–1.6 s (`examples/sd_listing_probe.rs`).

## Traps: settings, detection and privacy

- **The Video Doorbell WiFi (D340W, v3.0.0.6460) says it's a doorbell only
  in its abilities** (2026-12-05): no `visitor` in `GetAiState`, no
  `doorbellVersion`. `capabilities` also reads `supportVisitorLoudspeaker`
  and `supportDoorbellLight` (fixtures `tests/fixtures/doorbell_*.json`).
  Its presses still arrive as Baichuan `visitor` alarms. It has no
  wired-chime setting: Baichuan 483 `machineStateGet` answers 400 (only
  battery doorbells with `doorbellVersion` bit 1 have it, and reading it
  can rattle a wired chime). Its Reolink Chime: `GetDingDongList`,
  option 2 and 486 read, 487 writes a tune silently (checked on the real
  chime; never option 4, a test ring). `settings_probe … chimes|hardwired`.

- **Settings readback is not a complete capability test.** `settings_probe`
  keeps full value/range replies privately; `controls_probe` verifies the
  allowlisted API and optionally changes/restores only the status LED. An
  encoder range array must match the current resolution. Unknown fields are
  preserved on writes, and camera error details are never returned to clients.
- **Settings can return placeholders for absent hardware.** GetWhiteLed and
  GetPtzPatrol answer on the E1 Pro despite zero floodlight/patrol ability.
  GetEmail/GetFtp/GetWifi can return passwords: raw audit replies belong only
  in ignored `private/` files, never the app API or logs.
- **GetAiCfg's switches name kinds the camera doesn't have** (2026-10-17):
  the E1 Pro's `AiDetectType` says `vehicle: 1`, and `GetAiAlarm` for
  vehicles answers with ranges, but it has no vehicle detection
  (`GetAiState` `support` 0, no `supportAiVehicle`). `detection.rs` lists
  only the AI types `GetAiState` supports.
- **A short, slow pan didn't trip the E1 Pro's motion detection**
  (2026-10-17): right and back, 1.5 s each at speed 16, raised neither
  `GetMdState` nor an alarm push with the whole zone on. To make motion
  without a person, switch day and night to black and white and back
  (`detection_probe --zone-check --stimulus daynight`), then restore it.
- **The E1 Pro answers the floodlight task (Baichuan 289) with a
  placeholder too** (no floodlight; `duration` 180, a schedule, detect
  types). Floodlight settings follow `floodLight`/`supportFLswitch`, never
  a reply.
- **A mask's block is in the screen its writer sent.** The E1 Pro keeps
  any `screen` (1000 × 1000 worked; others' masks come in theirs), so read
  areas as fractions of their own screen, and write an area that was
  already there back as it was. `area: []` clears to `null`.
- **Privacy mode is Baichuan only on the E1 Pro** (HTTP `GetPrivacyMode` is
  unavailable). 574 reads it, 575 sets it; the camera pushes cmd 623 to every
  subscriber after each change, the hub's own included, and once on each
  subscription. After it is switched off, RTSP DESCRIBE answers 404 for about
  3–4 s: woken streams retry every second (video in ~6–7 s). The event loop
  matches every `DriverEvent`; a `while let` on one variant would end the
  camera's event subscription at the first privacy push.
- **The E1 Pro has no rules of its own** (fw 3.1.0.4417, 2026-10-17):
  `supportIfttt` ver 0, Baichuan 199 has `IOTLink` but no `linkages`, and
  685 answers status 405. `rules::list` reads a 405 as `unsupported`;
  don't take `IOTLink` for rules.

## Traps: email, FTP, Wi-Fi and network

- **The E1 Pro masks what it reads back** (2026-10-17): email `userName`
  and `addr1`…`addr3` come back as `ca**ra@…`, FTP `userName` as `ca**ra`,
  both passwords as `***********`. A `Set…V20` that leaves a field out
  keeps it (the password too), so writes send only what changed; a masked
  value written back would become the login. `TestEmail` / `TestFtp` with
  the masked object as read use the saved login (and, for FTP, the saved
  folder): the test is of what's saved. `TestFtp` without a login answers
  `-4 param error`.
- **The E1 Pro's email `ssl` 1 is STARTTLS**, not TLS from the first byte:
  a test to an SMTPS-only port answered `-483 email network err`.
- **The E1 Pro keeps `attachmentType` 2 (video) but sent no mail with it**
  for a real person event, while 1 (picture) mailed within seconds. Its
  range says `1`: offer what the range allows, not what `supportVideo`
  says.
- **The E1 Pro's FTP `streamType` is stream and content**: 1 uploaded the
  sub stream's video and pictures, 3 pictures only, 5 the sub stream's
  video only (around the clock, checked); 0 and 4 are main's. Camstead's
  self-upload uses 0/1 and so also sends pictures (the ingest drops them).
- **The camera's day and night switch raises the motion flag but no alarm
  mail** (2026-10-17, three tries): only real person and motion events
  mailed. Test alarm mail with someone walking past.
- **Reolink's `freq` isn't documented** (E1 Pro `GetWifi`, 2026-10-05:
  `freq` 2, `freqPolicy` 1, `protocol` 3, a reset camera's `initial` 0).
  The driver reads 1 and 2 as 2.4 and 5 GHz; check it on a camera whose
  band is known before trusting it.
- **`GetLocalLink`'s `initial` block has a new random MAC on every read**
  (E1 Pro, 2026-10-17); the camera's own is `value.LocalLink.mac`. Diff
  raw reads without it.
