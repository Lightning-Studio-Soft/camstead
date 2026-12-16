# Cloud AI where it counts, guided camera setup, and a higher AI plan

Date: 2026-12-15. Status: **accepted** for the rule, the reserve and the guide
(2026-12-15), and for the higher plan: its name, limits and price were decided
the same day. It isn't on sale yet: no store has the products. Amends ADR 0116
§8 (caps) and ADR 0118 (plans); builds on ADR 0019 (spells, moments), 0112
(zones) and 0113 (local AI).

## Context

- The hub sends every event to Cloud AI. A doorbell that faces a street can
  raise well over a thousand events a day, nearly all of them motion and cars.
  The day's 500 descriptions are gone within hours, and people have none after
  that.
- The limit isn't the problem so much as what uses it: cars and leaves take
  what people need.
- Joining events 1.5 s apart (a moment, ADR 0019) saves only a few percent.
  The alert spell rule (quiet 2 minutes, a reminder every 15) on such a day
  gives about a tenth of the descriptions, with every person, pet and ring
  more than 30 s apart still described.
- Zones, sensitivity and kinds exist (ADR 0112, the Detection page), but
  nobody is told which camera needs them or led through them.

## Decision

1. **The hub describes scenes, not events.** Per camera:
   - The events of one moment (`notify::Moments`) are one description, of
     the moment's most telling event: ring, person, pet, vehicle, motion.
     The others share its caption (`also`, 3 below).
   - **First kinds** (ring, person, pet, package): always, except the same
     kind again within 30 s.
   - **Busy kinds** (vehicle, motion): when the camera had no busy moment
     in the last 2 minutes, or its last description is 15 minutes old. The
     constants are the alert rule's.
   - In memory, with the injected clock. Alerts, events, clips and the
     local AI don't change.
2. **Per camera, what AI describes** (the camera's AI settings, owner
   only): `everything` (default, with the rule above), `vehicles` (first
   kinds and vehicles) or `people` (first kinds only), beside the on/off
   that exists. `PUT /v1/cameras/{id}/ai` gains the optional `describe`.
3. **Hub to cloud** (`contracts/ai.md`, additive; an older cloud ignores
   it, an older hub doesn't send it): `DescribeRequest.also`, up to 4 event
   ids that share the caption, and `skipped`, the events by kind not sent
   since the camera's last description, so summaries and Ask still count
   them.
4. **Part of the day is kept for first kinds.** Busy kinds may use at most
   60 % of the day's descriptions and of its spend ceiling. The cloud
   decides from `kind`, so it helps hubs that haven't updated too.
5. **The limits come from the plan**, not a constant: descriptions,
   questions and the spend ceiling per tier. `GET /v1/ai` says today's use,
   the limit and when it starts over, and the app shows it.
6. **"Tune this camera"**, a guide of four short steps, each skippable,
   over the settings that exist (the camera's own where the driver has
   them, else the hub's): what matters (kinds, and what AI describes), the
   area (painted on a fresh picture, for the kinds the person picks), the sensitivity, done. It
   opens from the Detection page, from the end of Add camera (optional,
   never in the way) and from a busy camera's row.
   - **A busy camera** (300 events or more in 24 hours) gets one quiet row
     on its settings and on the Cloud AI page, with the count. Dismissed,
     it stays away 30 days. Never an alert.
   - A day after tuning, the Detection page shows events a day before and
     after, counted by the hub (`GET /v1/events/counts`).
   - All of it works on the home network with no account (rule 1); only the
     AI choice needs Cloud AI.
7. **A higher plan (decided 2026-12-15), not on sale yet:
   Cloud AI Max.** Everything in Cloud AI, 2,000
   descriptions and 200 questions a day, $24.99 a month or $249.99 a year
   (`cloud.ai.max.monthly` / `.yearly`), level 1 of the Plus group. The
   app offers it on the plans screen and where the day's limit is reached,
   and only when the store sells it. On the wire it is `tier: "ai"` with
   `max: true`: apps up to 1.0.6 read an unknown tier as no bundle at all.

## Costs

Measured 2026-12-15, a description costs little, and Max's limits and spend
ceiling keep an account at its limit every day under what the plan brings in
after the store's fee. Storage is Unlimited 180's, on top.

## Rejected

- **Only raising the limit.** The same cars would use it up.
- **Dropping motion from AI by default.** Many cameras only report motion;
  it would leave them with nothing.
- **Changing zones or sensitivity for the owner.** A guide asks; a missed
  person is worse than a busy camera.
