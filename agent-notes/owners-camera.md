# The test camera
Read before any probe, QA run or journey that talks to the test Reolink E1 Pro, and before changing how the Reolink driver logs in or changes the camera's settings.

## Owner's camera

These rules fit any real camera used for tests; the numbers are those of the
camera the Reolink driver was built against: an E1 Pro ("E Series E330",
firmware v3.1.0.4417) on a test LAN (`$CAM_HOST`; a Reolink has TCP 9000
open). Main 2880×1616 H.264 @20 fps (keyframe every 2 s), sub 896×512 H.264
@10 fps (keyframe every 1 s). **Never sound the siren without asking first.**

A **Reolink Video Doorbell WiFi** (D340W) goes by the same rules with its
own lock (`app/tool/lock.sh doorbell`) and login (`DOORBELL_USER`,
`DOORBELL_PASS`): never admin or a factory login (so never the app's Add
camera on it: it tries admin with no password first), never a sound at the
door or on its chime without asking (siren, talk, quick replies, a chime test
ring). Tools and findings: `docs/qa/2026-12-05-v1/reolink-doorbell/README.md`.

Give the camera two admin-level users:

- **`admin`**: its owner's. **Never** log in as admin (no guess, no blank
  factory login; Add camera tries one by itself, see "Traps: the test
  camera"), never change or delete it.
- **`test`**: for probes and tests. Its login is in a file outside the
  repository, `~/.config/camstead/cam.env` (`CAM_USER=test`, `CAM_PASS=…`),
  which `tools/privacy_check.sh` reads to refuse the password in a commit.
  Never print it, change it or delete the user.

Every probe, QA script and real-camera journey takes `CAM_USER` (default
`admin`) with `CAM_PASS`. Source `cam.env` inside the locked command, so
the password reaches no command line or log:
`app/tool/lock.sh camera bash -c 'set -a; . ~/.config/camstead/cam.env; set +a; exec "$0" "$@"' hub/target/debug/examples/<probe> <host> …`.
Journeys take the same file with `--dart-define-from-file`; on another
computer, pass the login through ssh's stdin, never on a command line. The
camera locks logins for 5 minutes after 10 failed tries (`GetSysCfg`); none
of its replies names a session limit, and 4 sessions were open at once
(`docs/qa/2026-10-18-cam-user`).

## Traps: the test camera

- **Never send AudioAlarmPlay (siren) over the camera's HTTP API.** On the E1
  Pro (fw 3.1.0.4417) it never answers and wedges the HTTPS API *and* RTSP
  until a reboot. Use Baichuan cmd 263. A raw Baichuan reboot (cmd 23)
  recovers a wedged camera in ~50 s.
- **HTTP-FLV and RTMP don't work on the E1 Pro.** Use RTSP
  (`/h264Preview_01_main`, `/h264Preview_01_sub`).
- **The camera reboots itself** (weekly maintenance: `GetAutoMaint`,
  Sunday 02:00 in its own zone) and drops off Wi-Fi now and then.
  Everything that talks to it must reconnect on its own. A reboot at an
  odd hour is the camera's time zone, not a 12-hour bug: a reset leaves it
  in another one (its `timeZone` is seconds *west* of UTC; a reset E1 Pro
  read 28800, UTC-8). Since 2026-10-17 the hub keeps every camera's zone in
  step with its own (ADR 0043).
- **The E1 Pro's `SetTime` reads the clock's fields in the zone it had
  before the write** (2026-10-17): a zone change sent with the new zone's
  local time left its clock 4 h off until NTP fixed it. The driver sends
  the hub's time in the camera's current zone.
- **The E1 Pro's `ModifyUser` takes `newPassword`**, not the `password`
  older API guides name (`-4 param error`); with or without `oldPassword`.
  Test password changes on a temporary user (`admin_network_probe users`),
  never on admin.
- **Panning raises the raw motion flag but no alarm push.** Use a person
  walking past to test events, not PTZ.
- **The camera lock lives in the `flock` process, not in its command**
  (2026-10-17): `tool/lock.sh` runs `flock -o`, so killing a queued or
  running wrapper frees the lock while the command it started keeps
  talking to the camera. Stop the command (its process group), not just
  the wrapper.
- **Add camera tries admin with no password first** (2026-10-18): after an
  address, the add flow logs in once per camera with the factory login
  (`AddCameraCubit.tryFactoryLogin`) before it asks. On the test camera,
  whose admin is secured, every real-camera journey (Phone only, record
  always, organize, the Simulator's and the iPhone's) costs one failed
  admin login before it types `CAM_USER`, and the camera locks logins
  after 10 failed tries for 5 minutes. Run them one at a time, never in a
  loop. A fresh hub's `POST /v1/cameras` (the QA scripts) tries only the
  login it's given.

## Probes on the test camera

Run each as "Owner's camera" says: under the camera lock, the `test` login
sourced from `cam.env` inside the locked command, one run at a time. Never
a siren sound without asking. Real-camera runs of hub features and app
journeys are in `agent-notes/qa.md`; ONVIF in `agent-notes/brands.md`.

| Goal | Command |
|---|---|
| Reolink NVR / Home Hub check (your own NVR; not run on a real one yet) | `cd hub && NVR_PASS=… cargo run -p camstead-reolink --example nvr_probe -- <host> [<channel>…]` (steps in `docs/qa/2026-10-12-reolink-channels/README.md`) |
| Camera time from the hub and Reolink's cloud connection on the test camera (ADR 0043; raw reads before and after, a fresh hub sets its own zone, P2P off through the API, then HTTPS, Baichuan and RTSP checked from a second fresh hub; leaves the hub's zone and P2P off) | `CAM_USER=… CAM_PASS=… nix develop .#rust -c app/tool/lock.sh camera docs/qa/2026-10-17-time-p2p/real_camera_qa.sh <out> [host]` (README there) |
| Camera users, time, firmware and network on a real camera (ADR 0041; read, temporary users, a time zone round trip, `CheckFirmware`, a Secure dry run; never the admin's password, the address, firmware, a reset or a reboot) | `cd hub && CAM_USER=… CAM_PASS=… ../app/tool/lock.sh camera cargo run -p camstead-reolink --example admin_network_probe -- <host> <private dir> read\|wifi\|sessions\|users\|time\|check-firmware\|secure-dry-run` (`wifi`: the Wi-Fi read only, ADR 0045; `sessions`: who is logged in, `GetOnline`) (`cleanup` deletes leftover `csqa-*` users; README in `docs/qa/2026-10-17-admin-network`) |
| The camera's own settings, and recording around the clock on its card (no hub; ADR 0033) | `cd hub && CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example controls_probe -- <host> [--roundtrip] [--record-always]` (each change is read back and undone; empty `CAM_PASS` for a reset camera) |
| Detection settings and privacy masks on the test camera: read / round trip / a zone check; then through a fresh hub's API | `cd hub && CAM_USER=… CAM_PASS=… ../app/tool/lock.sh camera cargo run -p camstead-reolink --example detection_probe -- <host> ../docs/qa/2026-10-17-detection/private/<run> [--roundtrip] [--zone-check --stimulus daynight]`; `CAM_USER=… CAM_PASS=… app/tool/lock.sh camera nix develop .#rust -c docs/qa/2026-10-17-detection/hub_api_qa.sh <out> <host>` (build first; README there) |
| Email alerts and FTP uploads on the test camera: the driver, then a fresh hub's API with the hub's own SMTP (mail and FTP sinks on a computer the camera reaches; restores and compares) | `docs/qa/2026-10-17-email-ftp/mac_sinks.sh start`, then `CAM_USER=… CAM_PASS=… app/tool/lock.sh camera nix develop .#rust -c docs/qa/2026-10-17-email-ftp/run_all.sh <host> [<Mac address>] [wait s]`, then `mac_sinks.sh clean` (README there) |
| PTZ presets, guard and tracking, siren and light settings on the test camera: read / round trip (a preset saved, turned away, gone back to, renamed, deleted; guard time, tracking, siren volume and schedule; the raw configuration checked identical) / back to a pan and tilt; then through a fresh hub's API. Never a sound | `cd hub && CAM_USER=… CAM_PASS=… ../app/tool/lock.sh camera target/debug/examples/ptz_siren_light_probe <host> ../docs/qa/2026-10-17-ptz-siren-light/private [read\|roundtrip\|home <pan> <tilt>\|undo <saved.json>]` (build the example first); `CAM_USER=… CAM_PASS=… nix develop .#rust -c app/tool/lock.sh camera docs/qa/2026-10-17-ptz-siren-light/hub_api_qa.sh <out> <host>` (README there) |
| The camera's card, sounds and picture (2026-10-17): the driver on a real camera (read / a round trip of the speaker volume, the sub stream's bit rate, frame rate and keyframe interval and the brightness, compared after / put back from a saved reading / compare only; never a format or a sound), a test pattern changing resolution under a fresh hub (24/7, event clips, a manual recording, a time lapse, a headless viewer), and the test camera through a fresh hub (two frame-rate changes with 24/7 and a viewer) | `cd hub && CAM_USER=… CAM_PASS=… ../app/tool/lock.sh camera target/debug/examples/media_storage_probe <host> ../docs/qa/2026-10-17-media-storage/private/<run> read\|roundtrip\|restore\|compare` (build the example first); `nix develop .#rust -c docs/qa/2026-10-17-media-storage/pattern_qa.sh <out>`; `CAM_USER=… CAM_PASS=… nix develop .#rust -c app/tool/lock.sh camera docs/qa/2026-10-17-media-storage/real_camera_qa.sh <out> <host>`; the format only against fakes: `cargo test -p camstead-reolink --test media_storage`, `cargo test -p camstead-hub --test media` (README there) |
