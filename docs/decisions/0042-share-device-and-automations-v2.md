# Share device v2 and automations v2

Date: 2026-10-17. Status: accepted (built 2026-10-17;
`contracts/hub-api.md` → "People", "Automations", "The camera's own
rules"; `contracts/mqtt.md` → device triggers).

## Context

Decided (2026-10-17): match the features of Reolink's app. Two rows of `docs/FEATURE_PARITY.md` were open. Share
device: roles, scopes, guests and invites existed (ADR 0009), but a person
saw live view and history alike, and nothing showed who was watching. Smart
linking: the hub's automations (ADR 0038) took one trigger and conditions
on the hub alone; "and/or" between triggers, conditions on another camera,
the camera's own rules and Home Assistant device triggers were left out.

## Decision

1. **Live view and history are separate permissions** on a member's,
   viewer's or guest's grant (`permissions`, both by default, at least one
   on; owners and admins always both). Live: live sessions, talk, the
   picture now, pan and tilt, manual recording. History: events, clips,
   the card, the timeline, cloud clips, exports, and alert pushes (an alert
   opens the event). A ring is answered live, so it follows live view.
   The hub enforces them on every route (`403 live_off`, `history_off`),
   WebSocket message and push, and closes live sessions at once when live
   view goes off. Full permissions are left out of the JSON, so older apps
   and hubs read what they did.
2. **Who's watching** is part of each device's listing (`watching`), from
   the hub's live sessions. Revoking (`DELETE /v1/devices/{id}`) already
   closed its WebRTC sessions; tests now prove it on a real one.
3. **A visitor for a day is a guest with `until` a day ahead** (the guest
   role already ends by itself within a minute); the invite link's own life
   stays separate. No new "time-limited member": guests cover it.
4. **A `combined` trigger** holds 2–5 detection or mode triggers: `any`
   (one cooldown for all) or `all` within 1–3600 s, optionally in order.
   Completion is decided by a pure `Windows` keyed by event id, at the
   hub's clock: each trigger needs its own detection, the thing just seen
   must be one of them, and a completed (or held) window starts afresh, so
   the same detections never count twice. Windows live in memory; a
   restart or a change starts them over. The `Gate` (cooldown, running,
   30 a minute, 3-deep mode chains) is unchanged and sits after it.
5. **Conditions on other cameras**: privacy on or off, online or offline,
   a detection kind seen (or not) within N s, from the camera's status and
   what the hub's events said. Removing the camera switches the rule off.
6. **The camera's own rules** are listed and switched, never edited
   (Reolink: Baichuan 685/668/667 as reolink_aio, where `supportIfttt` or
   `linkages` says so); the reply is sent back with only `enable` changed.
   Owners switch, admins read.
7. **Each rule with an `mqtt` step is a Home Assistant device trigger** on
   the hub's device (`device_automation`, type `ran`, the rule's name as
   subtype), kept in step like every other config.

## Consequences

- A live-only device gets no alerts and a history-only one no rings;
  the app says so in the person's page.
- An `all` rule waiting at a hub restart loses what it saw; a run held by
  the cooldown is not run later (as before).
- Cameras without rules of their own (the test E1 Pro: `supportIfttt`
  0, no `linkages`, 685 answers 405) show no row; switching was verified on
  fakes only.
