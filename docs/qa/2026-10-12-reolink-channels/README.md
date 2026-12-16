# Reolink NVR and Home Hub channels (2026-10-12)

ADR 0024. A Reolink NVR or Home Hub is one address with several cameras.
Adding its address lists them; each chosen camera becomes one of the hub's
cameras. All of a device's cameras share one Baichuan session and one HTTPS
login.

**Not checked on hardware.** There was no NVR or Home Hub here, and the
owner's camera (a single E1 Pro) wasn't touched. What ran:
- the hub's Reolink driver against a fake NVR and a fake Home Hub
  (`hub/crates/camstead-reolink/tests/nvr.rs`: a Baichuan server and an
  HTTPS API answering from `tests/fixtures`, built from reolink_aio and
  Reolink's API guide);
- the hub API with a fake device (`tests/api.rs`,
  `an_nvr_is_added_one_channel_at_a_time`);
- the app against demo mode's NVR (`DemoHub.nvr`, address `192.0.2.40`
  in Add camera → Or type its address, any password).

## Screens

**Captured:** golden tests on Linux (`flutter test --tags golden`,
`test/goldens/add_camera_golden_test.dart`), with demo mode's NVR, in Lagoon,
Lagoon Night and Sunrise at 1× and 2× text. No real home is shown.

| # | Screen | File |
|---|---|---|
| 1 | Choose cameras: Driveway chosen, Back Garden already added, Shed (battery) not chosen, Side Path offline; empty channels hidden | [01_channels.png](01_channels.png) |
| 2 | Three cameras added | [02_done.png](02_done.png) |

## The owner's check on a real NVR or Home Hub

Use your own NVR or Home Hub, on the hub machine's network. Put anything
showing your home in `docs/qa/2026-10-12-reolink-channels/private/`
(gitignored). Never sound a siren.

1. **The device as the picker gets it** (read-only, but it switches on HTTPS
   and RTSP if they're off, like adding it does):
   ```bash
   cd hub
   NVR_PASS=… cargo run -p camstead-reolink --example nvr_probe -- <nvr-ip>
   ```
   Check that `kind` is `nvr` or `hub`, that every connected camera is
   listed with its name, model and `online`, that PTZ, siren, light and
   `battery` match what each camera has, and that empty channels are offline.
2. **Two channels on one session, snapshots and events per channel:**
   ```bash
   NVR_PASS=… cargo run -p camstead-reolink --example nvr_probe -- <nvr-ip> 0 1 \
     --snapshot ../docs/qa/2026-10-12-reolink-channels/private --listen 60
   ```
   - "logged in over Baichuan" is printed once, and "devices held: 1";
   - each `channel_N.jpg` shows that camera;
   - walking past one camera prints detections for its channel only;
   - the RTSP addresses end in `h264Preview_01_…` and `_02_…`. Check one
     plays: `ffprobe -rtsp_transport tcp 'rtsp://admin:…@<nvr-ip>/h264Preview_02_sub'`.
3. **In the app** (hub on the host, `make run` in `hub/`; app paired):
   - Add camera → the NVR's address → its password. Expect "Choose
     cameras", with every connected camera chosen.
   - Choose two and press Add. Expect "2 cameras ready".
   - Open each camera: live video (Standard) and a picture, from the right
     camera.
   - Add camera → the same address again. Expect those two marked "Added".
   - Pan or tilt a PTZ channel, if there is one.
4. **One login for all of them:** restart the hub (`make run`), then count
   the hub log's `logged in over Baichuan` lines for the NVR's address
   (expect one). Also check the NVR's own list of online users (Reolink app
   → Device settings → Users, or its web page): the hub shows once.
5. **Reconnects:** reboot the NVR. Each of its cameras goes offline, then
   online again by itself within about two minutes, after one login.
6. **Home Hub with a battery camera:**
   - It's listed with "Battery". Once added, the hub log shows no stream
     for it until someone opens it.
   - Its picture appears in the grid. Opening it starts live video within
     about 10 s.
   - A detection gives an event with a picture.
7. **Send back** the device's own replies so the fixtures can be corrected
   (`hub/crates/camstead-reolink/tests/fixtures`):
   ```bash
   NVR_PASS=… cargo run -p camstead-reolink --example nvr_probe -- <nvr-ip> \
     --raw ../docs/qa/2026-10-12-reolink-channels/private
   ```
   It saves `GetDevInfo`, `GetChannelstatus` and `GetAbility` (HTTPS on
   443) to `private/nvr_replies.json`. Remove serials and UIDs before
   sharing it.

Known limits (ADR 0024): an NVR's own disk isn't offered as SD recordings,
channels can't post the camera's own webhook, and H.265 main streams don't
play in HD (Standard does).
