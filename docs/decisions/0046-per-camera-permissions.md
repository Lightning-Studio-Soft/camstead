# Live view and history per camera

Date: 2026-10-18. Status: accepted (built 2026-10-18;
`contracts/hub-api.md` → "People", `CameraPermissions`).

## Context

ADR 0042 made live view and history separate permissions, but for a
person's whole scope. Reolink's Share device sets them camera by camera
(live view, playback), and `docs/FEATURE_PARITY.md` kept that open
(2026-10-17). The case to
cover: live view and history on the porch, history only on the garden,
nothing else.

## Decision

1. **A per-camera map on top of the default.** A device and an invite
   keep `permissions` (ADR 0042) as the default, and add
   `cameraPermissions`: camera id → `{live, history}` for the cameras that
   differ. A camera without an entry, one added later included, follows the
   default. "Nothing else" stays the scope's job; each entry has at least
   one on. Owners and admins have none.
2. **Saved minimal.** Entries that say what the default says, or name a
   camera outside the scope (groups resolved), are left out; removing a
   camera removes its entries. They live in `permissions_json` next to the
   default (`{"live","history","cameras":{…}}`); NULL still means both
   everywhere, and an older hub reads the default alone.
3. **Enforced camera by camera, everywhere ADR 0042 is.** `Grant::watches`
   and `looks_back` read the camera's own, so every route
   (`403 live_off` / `history_off`), live session start, WebSocket message,
   push and cloud alert follows it, and `enforce_access` closes only the
   sessions on cameras whose live view went off. `/v1/events` and
   `/v1/clips` list only the cameras it may look back at, and answer `403
   history_off` when none of them, or the `cameraId` asked for, allows it.
   MQTT has no per-device view, so nothing changes there.
4. **Older apps keep working.** JSON without entries is unchanged. A
   patch with `permissions` and no `cameraPermissions` (an older app's)
   sets every camera to it. A patch with neither keeps the entries.
5. **The app.** Under "Can see", the two switches are the default (for
   every camera without its own and cameras added later); "By camera"
   lists the cameras picked, each with Live and History. A switch never
   turns another camera's on. A limited phone says what's off in one line:
   live view's "Live view is off", "No history from this camera" on the
   camera's page, "No history from Backyard" in History; People say "By
   camera".

## Consequences

- An older app shows the default only (a person with the garden history
  only reads "both"); the hub still refuses the garden's live view.
- A phone can't tell from its permissions alone that history is off on
  every camera it sees (the default may cover none of them); History asks
  and shows the hub's `history_off`.
- Group changes don't rewrite entries: one for a camera that leaves a
  group waits, unused, until it comes back.
