# Camera feature parity and hub fallbacks

## Context

The first version covers the live controls and settings the Reolink app has.
Camera models and firmware expose different native features; an HTTP success
can even contain placeholder settings for absent hardware. Cameras remain
LAN-only, with the hub as their client and remote access through Camstead.

## Decision

Expose supported native controls through a typed, allowlisted driver boundary
with camera-reported ranges, owner authorization, fresh read/modify/write,
stale-edit checks and readback. Never forward raw vendor configurations or
stored passwords to the app. Treat successful reads separately from verified
writes, and keep per-feature hardware evidence in the parity matrix and QA.

Decided 2026-10-05: the hub provides email alerts, FTP uploads, time lapse and
smart linking when the camera doesn't have them. Native capabilities may be
used where they satisfy the same behavior and local-first/security
requirements. Avoid dependence on Reolink UID/P2P or vendor cloud services.
New hub integrations will keep credentials on the hub.

## Consequences

Parity is an expanded workstream, tracked in `docs/FEATURE_PARITY.md`, rather
than a claim about the existing MVP. Native SD playback, privacy/masks,
schedules/zones and hub automations need separate implementations and tests.
Unsupported hardware is represented clearly. SMTP/FTP delivery destinations
and linking actions require explicit user configuration; tests must not send
messages or activate alarms on existing destinations without authorization.
