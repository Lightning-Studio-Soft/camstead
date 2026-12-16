# Automations ("when this, do that"), run by the hub

## Context

Decided (2026-10-17): match the features of Reolink's app. Reolink's app has
*Smart linking*: rules on the camera that sound the siren, light the
floodlight or record when it detects something. Decided (2026-10-05, ADR
0005): the hub provides what a camera can't. Only some Reolink firmware has
rules (`supportIfttt` or the Baichuan `linkages` ability), and reolink_aio can
only list them and switch them on or off (Baichuan 685, 668, 667); it never
reads their triggers or actions. ONVIF, RTSP and external drivers have nothing
like it. Home & Away already switches itself (ADR 0012's modes).

## Decision

1. **The hub runs the rules, for every camera and driver.** A rule is a
   trigger (a detection on some cameras or any, or the hub switching to
   Home or Away), conditions (only in Home or Away; only in set hours, a
   guest's hours' rules: local times in a time zone, past midnight,
   DST-safe) and up to 10 steps in order, each after an optional delay:
   push, the hub's email, a clip on a camera, the floodlight for a while, a
   PTZ preset, privacy mode, Home/Away, a webhook, an MQTT message, the
   siren. `contracts/hub-api.md` → "Automations".
2. **Where events are processed.** The rules read the hub's live updates:
   an event's first message, a mode message. Steps go through the calls
   the API and the MQTT bridge use, so every camera check applies, and
   what changes the home is in the activity log as `Automation: <name>`.
3. **No loops, no storms.** A rule doesn't run while it runs (a delay, a
   light still on) or within its cooldown (10 s at least, 60 s by default)
   after it started or finished: a floodlight that sets off motion, or a
   preset that turns the camera, can't set the same rule off again. A mode
   change made by an automation sets off others at most 3 deep, and the hub
   runs at most 30 a minute. A rule held back isn't run later. Time comes
   from the hub's `Clock`.
4. **Pushes keep each phone's choices.** A `push` step sends the alert
   through the alert pipeline's client (scope, muted cameras and kinds,
   quiet hours, pictures, the cloud alert history); in Away the alert went
   anyway, so the step is skipped. A mode rule or a test sends a notice.
5. **Webhooks carry a write-only secret.** It's stored with the rule (in
   backups, like camera passwords), sent only in its header to the address
   it was saved for, never shown back or logged; redirects aren't followed.
6. **The siren is the owner's choice, and loud.** The app marks the step;
   the Test button runs every step but never sounds it.
7. **Owners and admins** read and change rules, like Home & Away's
   automation and the camera settings.
8. **Phone only runs them while the app runs**; the app says so.
9. **The camera's own rules aren't used yet.** Listing and switching the
   Reolink rules made in its app is possible, editing them isn't
   documented.

## Consequences

- Rules work the same for a Reolink, an ONVIF camera or an external
  driver, and with the camera's own rules off.
- A webhook sends what happened (a detection's camera and kind, a mode
  change) outside the hub, to an address the owner or an admin chose.
- A detection the hub doesn't see (a camera offline, an event the
  driver doesn't report) runs nothing. Runs held back by a cooldown are
  only in the hub's log.
- Not done here: the camera's own rules (list and switch), conditions on
  another camera's state, "and"/"or" between triggers, Home Assistant
  device triggers for runs. All four came with ADR 0042 (2026-10-17).
