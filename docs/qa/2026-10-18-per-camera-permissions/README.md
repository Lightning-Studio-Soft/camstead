# Per-camera permissions (2026-10-18)

Reolink parity row "Share device" (`docs/FEATURE_PARITY.md`; ADR 0046;
`contracts/hub-api.md` → People, `CameraPermissions`): live view and
history camera by camera for the people a hub is shared with.

- **Hub:** this branch's `camstead-hub` (debug build), a fresh data dir,
  `--no-cloud`, Clip storage set to keep 1 % free (the shared disk is
  nearly full; hub/AGENTS.md Traps).
- **No camera of the owner's:** test patterns and fakes only. No frames of
  a real home: the screens are golden renders of demo mode.

## Screens

Golden renders (`app/test/goldens/per_camera_golden_test.dart`, and
`screens_golden_test.dart` for the hub's page): demo mode, the Linux
golden renderer, each PNG with Lagoon, Lagoon Night and Sunrise at 1×
(top) and 2× text (bottom). Demo data: Mum's iPad sees the Outside group
(Front Door, Backyard) with live view and history on Front Door and
history only on Backyard.

| # | Screen | File |
|---|---|---|
| 1 | Mum's page: Can see (the default: both), By camera (Front Door: Live, History; Backyard: History only, its last one on can't go off), "New cameras follow the switches above" | `01_person_by_camera.png` |
| 2 | Invite a viewer: the Outside group and the Garage, By camera with Backyard history only and the Garage live only | `02_invite_by_camera.png` |
| 3 | Settings → Hub → People: Mum's row says "By camera" | `03_people.png` |
| 4 | History on Mum's phone with Backyard's history off: "No history from Backyard", Front Door's events and clips | `04_history_some_off.png` |
| 5 | Backyard's page on a phone with its history off: live view, then "No history from this camera" | `05_camera_view_history_off.png` |
| 6 | Backyard's page on a phone with its live view off: "Live view is off", no Snapshot, its recent events | `06_camera_view_live_off.png` |

## Test patterns (`per_camera_qa.sh`)

```sh
CARGO_INCREMENTAL=0 nix develop .#rust -c docs/qa/2026-10-18-per-camera-permissions/per_camera_qa.sh docs/qa/2026-10-18-per-camera-permissions/pattern
```

mediamtx and three ffmpeg test patterns (Porch, Garden, Shed; 640x360
10 fps, keyframe 1 s) added as `rtsp` cameras, over the hub's HTTPS API.
People are the hub console's simulated ones. Live sessions use a
browser-like H.264 offer (`offer.sdp`): the hub opens a viewer for it,
which is what `watching` and closing sessions count (no video plays).
Output: [pattern/qa.txt](pattern/qa.txt), the devices as the hub answered,
the activity log, the hub's access lines.

| Check | Result |
|---|---|
| Mum invited with the fixture (`invite_request_camera_permissions.json`) | her own view: `cameraPermissions` Garden `{live: false, history: true}`, no `permissions` (the default is both) |
| Mum's live view | Porch 200, Garden **403 `live_off`**; the picture now: Porch 409 `unsupported` (an RTSP camera has none, not a refusal), Garden 403 `live_off`; watching: Porch |
| Mum's history | events and clips of Porch and Garden |
| Sam, a member of every camera, live only on Garden | events and clips: Porch only (the owner's: both); Garden's events, event picture, clip video, timeline and a manual recording **403 `history_off`**; Porch's 200 (its event picture 404: an RTSP camera's events have none) |
| Sam watches both, then Garden's live view goes off | watching Porch, Garden; PATCH answered in 73 ms; watching then **Porch**; the hub's log: "live session closed: no longer allowed" for Garden's session only; Garden's live again 403 `live_off`, its events now 200 |
| An older app's patch, `permissions` alone | `{live: true, history: false}`, `cameraPermissions` gone (every camera) |
| Shed, added after | live 200, its events 403 `history_off` (the default) |
| Garden removed | Mum's entries `{}` |
| Hub log | 0 errors |

## Tests

- Hub: `cargo test -p camstead-hub --test api -- cameras_session_only
  cameras_history_only older_apps_still_work` (a real viewer session per
  camera, events and clips, pushes to a UnifiedPush distributor, a camera
  added later, the old patch), `--lib access` (WebSocket messages camera by
  camera), `cargo test -p camstead-store camera_permission`, and
  `camstead-core --test fixtures`.
- App: `test/features/sharing/per_camera_test.dart` (the draft, the
  cubits with bloc_test, the person's page, History and live view on a
  limited phone, the demo hub), `test/contracts/hub_fixtures_test.dart`.

## Not verified

- On a phone or the emulator (the screens are goldens and widget tests).
- With an older app against this hub, beyond the JSON and patch rules the
  tests cover.
