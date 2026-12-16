# Share device v2 and automations v2 (2026-10-17)

Reolink parity rows "Share device" and "Smart linking"
(`docs/FEATURE_PARITY.md`; ADR 0042; `contracts/hub-api.md` → People,
Automations, The camera's own rules; `contracts/mqtt.md` → device
triggers).

- **Hub:** this branch's `camstead-hub` (debug build), a fresh data dir,
  `--no-cloud`, Clip storage set to keep 1 % free (the shared disk is over
  90 % full; hub/AGENTS.md Traps).
- **Owner's camera:** the Reolink E1 Pro ("E Series E330", fw
  v3.1.0.4417) at 192.0.2.157, reset (admin, empty password), under the
  shared lock (`app/tool/lock.sh camera`), one request at a time, read
  only. **Never a sound.**
- No frames of a real home: the screens are golden renders of demo mode;
  the camera's raw replies stay in the gitignored `private/` folder.

## Screens

Golden renders (`app/test/goldens/sharing_golden_test.dart`,
`automations_golden_test.dart`, `camera_rules_golden_test.dart`,
`screens_golden_test.dart` for the hub's page): demo mode, the Linux golden renderer, each
PNG with Lagoon, Lagoon Night and Sunrise at 1× (top) and 2× text
(bottom). No camera frames.

| # | Screen | File |
|---|---|---|
| 1 | A person: last seen, paired, watching now; role, cameras, Can see (live view on, history off, "No clips, events or alerts for them"), guest access for 24 hours | `01_person_limited.png` |
| 2 | Invite a guest: Front Door only, live view only, guest access 24 hours, the link works a day | `02_invite_guest_day.png` |
| 3 | Settings → Hub → People: each phone's role, cameras, "Live only", "Watching now", last seen; Remove | `03_people.png` |
| 4 | The builder with a combined trigger: All of (Front Door, then Backyard), within 30 s, in order; two camera conditions | `04_automation_combined.png` |
| 5 | Add: the templates, with Someone walks up, Cover a camera, Inside is private | `05_templates.png` |
| 6 | Camera settings → Camera's own rules: each with its switch (one saving) | `06_camera_rules.png` |
| 7 | The same for a camera without rules | `07_camera_rules_none.png` |

## Test patterns (`sharing_automations_qa.sh`)

```sh
nix develop .#rust -c docs/qa/2026-10-17-sharing-automations/sharing_automations_qa.sh docs/qa/2026-10-17-sharing-automations/pattern
```

mediamtx and two ffmpeg test patterns, Porch and Driveway (640x360 10 fps,
keyframe 1 s), added as `rtsp` cameras. People are the hub console's
simulated ones (`POST /dev/cameras/{id}/simulate/person?seconds=2`, the
real event path), on the hub's own clock. Output: [pattern/qa.txt](pattern/qa.txt),
the rules as saved, the run, the activity log, the hub's automation lines.

| Check | Result |
|---|---|
| "Someone walks up": all of {person on Porch, then on Driveway} within 30 s, in order → a webhook | saved as sent (`rule_walk.json`) |
| Porch alone | no run; the hub's log: "one of its triggers was met; it waits for the rest" |
| Driveway 8 s later | **ran 59 ms after it** (polled every 250 ms): `webhook ok`, cause "person on Driveway"; 1 webhook |
| Porch, then Driveway 35 s later (outside the window) | **no run**, still 1 webhook |
| Driveway, then Porch 6 s later (the wrong order) | **no run**, still 1 webhook |
| "Porch, if Driveway saw a person in the last 20 s": Porch with Driveway's last person over 20 s ago | no run |
| Driveway, then Porch 5 s later | ran, `webhook ok` |
| Any of {Porch, Driveway}, cooldown 10 s: Driveway, Porch 4 s later, Porch past the cooldown | ran (Driveway); held back ("its cooldown"); ran (Porch): 2 webhooks |
| A guest for 24 h, Porch only, live view only, through a one-hour link | paired as `guest`, `until` a day ahead, `permissions` `{live: true, history: false}` |
| Live only | cameras 200; Porch's snapshot 409 (`unsupported`: an RTSP camera has none, not a refusal); events and clips **403 `history_off`**; Driveway 404 (out of scope) |
| The owner's list | the guest with its permissions, end date, last seen |
| History only (`PATCH` permissions) | snapshot **403 `live_off`**; events 200 |
| Both off | `400 invalid_request` |
| Removed | its token **401** at once; activity log `deviceRemoved`, `accessChanged`, `paired`, `inviteCreated` |
| Hub log errors | 0 |

## The camera's own rules on the test E1 Pro (`rules_probe`)

```sh
cd hub && cargo build -p camstead-reolink --example rules_probe && cd ..
CAM_PASS= app/tool/lock.sh camera hub/target/debug/examples/rules_probe 192.0.2.157 docs/qa/2026-10-17-sharing-automations/private/camera-rules
```

```
HTTPS GetAbility supportIfttt: ver 0
Baichuan 199 linkages (channel 0): false
Baichuan 685 (the rules' ids): camera answered cmd 685 with status 405
result: no rules of its own on this camera
```

The E1 Pro has no rules of its own (its 199 abilities have `IOTLink`, no
`linkages`), so the hub gives it no `cameraRules` capability and the app
shows no row; nothing was switched (`toggle <id>` is there for a camera
that has some). Listing and switching were checked against the driver's
parsing of reolink_aio's message shapes (`camstead-reolink` `rules` unit
tests: the 667 body is the 668 reply with only `enable` and the list's
name changed) and through the hub with a fake camera
(`tests/automations.rs`).

## Tests (fakes and a fake clock)

- `camstead-core` (`automation.rs`): windows in and out of order, at the
  edge, a later first trigger keeping it going, overlapping triggers (one
  detection never counts twice), a three-step chain, a clock set back,
  any-of with a mode change, conditions on cameras, what can't be saved,
  the wire format, and windows and the gate together (a floodlight's own
  detections can't run it again: running, then cooldown).
- `camstead-hub` `tests/automations.rs`: two cameras in and out of the
  window and order, held by the cooldown then starting afresh; any of;
  conditions (seen within 60 s, privacy on); a removed camera switching
  rules off; the camera's own rules (owner switches, admin reads, member
  403, unknown 404, a camera without 409); device triggers on a real
  broker (made, renamed, cleared).
- `camstead-hub` `tests/api.rs`: live only / history only on every route,
  WebSocket and live session (closed on the change); pushes (alerts need
  history, rings live); revoking a phone with a real WebRTC session (DTLS
  and SCTP over UDP): both its sessions closed before `DELETE` answered,
  the data channel silent, the token 401, the rendezvous refusing it; a
  guest for a day ended by the minute check at its `until` (fake clock),
  its link expired after an hour.
- App: bloc_test and widget journeys (`share_device_test.dart`,
  `smart_linking_test.dart`, `camera_rules_test.dart`) with the fake hub.

## Not checked here

- A phone: no emulator or device run (the journeys are widget tests).
- Switching a real camera's own rule (the E1 Pro has none).
- A real Home Assistant listing the device triggers (a real broker in the
  tests; `docs/qa/2026-10-12-mqtt/ha_qa.sh` can be run for it).
