# Camera time from the hub, and Reolink's cloud connection (2026-10-17)

The hub keeps a camera in its own time zone, and can turn the Reolink
cloud connection (P2P) off. ADR 0043;
`contracts/hub-api.md` → "Camera time from the hub", "Advanced network".

## On the test E1 Pro (reset: admin, no password)

Camera: E1 Pro ("E Series E330"), firmware v3.1.0.4417, at 192.0.2.157
on Wi-Fi. The run held the shared camera lock and used one client at a
time: the probe, a fresh hub, a second fresh hub, the Baichuan probe, the
RTSP dump, the probe again. Raw replies and the script's output are kept
out of git: they have the camera's identifiers and its zone.

Never done on it: a sound, a reboot, a reset, firmware, the admin's
password, its address or ports.

```sh
CAM_PASS= HUB_ZONE=<IANA zone> nix develop .#rust -c app/tool/lock.sh camera \
  docs/qa/2026-10-17-time-p2p/real_camera_qa.sh <out> <camera>
```

One run, exit 0.

### Time: before and after

| | Before (raw `GetTime`) | After the hub set it |
|---|---|---|
| `timeZone` (seconds west) | 28800 (UTC-8, as reset) | the hub's zone's offset |
| Summer time | off; rule Mar 2nd Sun 02:00 → Oct last Sun 02:00 | on, +1 h, with the hub's zone's rule |
| `isDst` | 0 | 1 |
| Clock | right for UTC-8, 1 s slow | right for the hub's zone, 1 s slow |
| NTP | on (pool.ntp.org) | on |
| Weekly restart (`GetAutoMaint`, the camera's local time) | Sunday 02:00 in UTC-8 | Sunday 02:00 in the hub's zone |

How it got there, through the feature only:
1. A fresh hub, `PUT /v1/hub/time {"timeZone":"<zone>"}` (what the app's
   `HubZoneSeeder` sends from the hub owner's app).
2. `POST /v1/cameras` (admin, no password): online 2 s later.
3. 20 s after it came online the hub checked it, found UTC-8 without
   summer time, and wrote its zone's offset and rule with the clock in one
   `SetTime`. `GET /v1/hub/time`, 27 s after the add: `inStep`,
   `changedAt` = `checkedAt`, `nextCheckAt` a day on. The clock was 1 s off
   after the zone write, so no clock write.
4. `GET /v1/cameras/{id}/time`: the zone's `utcOffsetMinutes` and rule,
   `dstNow` true, `driftSeconds` -1, `follows` the hub's zone, `inStep`.
5. Activity: `hubTimeChanged` with the zone by the owner,
   `cameraSettings` `timeZone` by "Hub time".
6. The second fresh hub (the same zone) checked it and wrote nothing
   (`inStep`, no `changedAt`, 0 writes by "Hub time"): the daily check's
   case.

The camera stays on the hub's zone: the intended end state.

### Reolink cloud connection (P2P): before and after

| | Before | After |
|---|---|---|
| `GetP2p` `enable` | 1 | 0 |

`PUT /v1/cameras/{id}/network {"revision":…,"p2p":false}` (owner) answered
`p2p: false`, no `moving`; read again: false, the camera still online. (The
driver sends only `SetP2p {"P2p":{"enable":0}}`, without the UID: the
Reolink tests.) It stays off.

### Still on the LAN with P2P off

| Check | How | Result |
|---|---|---|
| A fresh hub sees it | A second fresh hub, `POST /v1/cameras`: HTTPS login, Baichuan login and push subscription, RTSP | online 3 s after the add |
| HTTPS | the second hub's time check and network read; the probe's 12 raw reads after | `inStep`; `p2p` false, HTTPS, RTSP and Baichuan on; all 12 answered code 0 |
| Baichuan | the hub's Wi-Fi signal (115) and picture (109); `bc_probe` for 15 s on its own | signal -29; a 30 033-byte JPEG; 1 login, 1 subscription, 7 pushes: the state pushes on subscribing (alarm, privacy off), then detections |
| RTSP through the hub | a manual recording of the sub stream, 10 s pressed | a kept clip of 6.58 s, 243 650 bytes (capture starts at the next keyframe; the reset E1 Pro's sub has one every 4 s); ffprobe: H.264 896×512, 66 frames |
| RTSP straight from the camera | `dump_h264` (our depacketizer), 5 s of sub | 896×512, 36 frames |

The script's line for the recording printed `null`s (its `jq` read the
stop answer's top level instead of `.clip`; fixed in the script); the
figures above are the second hub's `clips` row and ffprobe of the file it
served.

## Against fakes only

| What | Where | Result |
|---|---|---|
| Zone to camera rule, checked against the zone: New York (US rule, across the November change and into March), Sydney (summer across the new year, checked in the southern winter too), Kolkata (+5:30, no summer time; the camera's own rule kept, switched off; a camera without summer time settings), Lisbon, Paris on its change day, Chatham (+12:45/+13:45), a transition day needing no write; zones that don't fit: Lord Howe's 30-minute summer time (`dstStep`, the next write at its April change), a camera without summer time in New York (`noDst`), Kiritimati +14 (`offsetRange`, +13), Morocco in June 2026 (`irregular`: this year's rule misses its 2026-09-20 change) and in October (exact: +00 for good); a rule a week off is caught; UTC and unknown zones; the 30 s clock tolerance; a hub clock before 2026 | `camstead-core` `hub_time.rs` unit tests | 10 passed |
| The hub end to end with fake cameras on the injected clock: a camera added (checked once it settles, one write, `follows`, the activity log); the daily check (nothing before a day, a read and no write after, New York's November change by the camera's own rule, a zone changed on the camera put back); Sydney then Kolkata then Lisbon through `PUT /v1/hub/time` and `PUT /v1/mode/automation`; a camera that reads the clock in the new zone (the zone write, then the clock alone); clocks 25 and 20 s off left, 45 s off set; a hub that doesn't know its zone (`noZone`, the clock only; `UTC` chosen counts); Lord Howe's write at its change; a camera back after being offline with its clock a day off (checked after it settles and the 5-minute spacing); the switch, roles, `follows_hub`, a camera without time settings; a hub clock in 1970 | `camstead-hub` `tests/camera_time.rs` | 10 passed |
| P2P: off and on as the owner, admins refused, a camera without it (`unsupported`), read back; Reolink: only `SetP2p {"P2p":{"enable":0}}`, the UID never in the API type | `camstead-hub` `tests/admin.rs`, `camstead-reolink` `tests/admin.rs` and `network.rs`, `camstead-core` `network.rs` | pass |
| Fixtures from Rust and Dart | `contracts/fixtures/hub/`: `hub_time.json`, `hub_time_unknown.json`, `hub_time_patch.json`, `camera_time_follows.json`, `network_patch_p2p.json` | pass |
| App: HubTimeCubit, CloudOfferCubit, NetworkCubit.setP2p, HubZoneSeeder; the screens | `app/test/features/admin/time_p2p_test.dart` (22), `admin_cubits_test.dart`, `admin_screens_test.dart`, `settings_screens_test.dart` | pass |

## Screens (goldens: demo data, Lagoon, Lagoon Night and Sunrise at 1× and 2× text)

Rendered by `app/test/goldens/time_p2p_golden_test.dart` (and
`admin_golden_test.dart`, `screens_golden_test.dart` for the changed
pages) on Linux with the Flutter test renderer.

| # | Screen | File |
|---|---|---|
| 1 | Settings → Hub → Camera time: on, a camera in step, one not answering, one with a zone it can't follow, one without time settings | `01_hub_time.png` |
| 2 | Camera time on a hub that doesn't know its zone ("Clock only") | `02_hub_time_unknown.png` |
| 3 | A camera's Time page following New York | `03_camera_time_follows.png` |
| 4 | Network with the Reolink cloud connection switch | `04_network_cloud.png` |
| 5 | "Turn on Reolink cloud?" | `05_cloud_on_confirm.png` |
| 6 | Users: Secure this camera, with "Turn off Reolink cloud" | `06_secure_cloud.png` |
| 7 | Add camera's last step, with the same offer | `07_add_camera_secure.png` |
| 8 | Settings → Hub with the Camera time row | `08_hub_settings.png` |
