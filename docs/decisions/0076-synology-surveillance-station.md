# A Synology's Surveillance Station cameras, through its Web API

Date: 2026-10-23. Status: built.
Builds on ADR 0074 (bridges), 0059 (frame sources) and 0049 (H.265).

## Context

Synology's Surveillance Station records the cameras of many homes (any
brand it supports, often hundreds of models), and Synology documents its
Web API: a DSM login, the cameras, a live view path on its own RTSP
server, snapshots and recordings. The live view path carries the account
and a stream key that expires (an hour by default), so a stored link
stops working.

## Decision

1. **`camstead-synology`, brand `synology`**, after Home Assistant in the
   hub and the hub inside the app, through the catalog's
   `synology-surveillance` preset (the usual user and password). Never probed.
2. **The address**: HTTPS on 5001 first, plain HTTP on 5000 at home only,
   each checked with `SYNO.API.Info` (no login); a NAS without
   Surveillance Station's APIs is refused. The NAS's self-signed
   certificate is pinned when its first camera is added (ADR 0074).
3. **One try**: `SYNO.API.Auth` `login` (POST, `session=SurveillanceStation`,
   `format=sid`); 400 or 401 holds the password 30 minutes for that NAS
   and account; 403/406 (2-step verification) asks for an account without
   it; 407 and 411 are `locked_out` (DSM's auto block); 402 says the
   account may not use Surveillance Station. A session that ended (105,
   106, 107, 119) logs in again once.
4. **Its cameras are channels** (`DeviceKind::Nvr`, by Surveillance
   Station's id); a disabled one is refused, a disconnected one offline.
   One DESCRIBE when a camera is added, for its codec and size.
5. **Live video read by the driver itself**: at each connect a fresh
   `GetLiveViewPath`, its host replaced with the address the owner typed
   (the path may name another of the NAS's networks), read with retina
   (`camstead_bridge::rtsp`) as the camera's frame source
   (`synology://host:port/…`): H.264 or H.265, AAC or G.711 as it came.
   A refused stream key isn't held (it was asked for just now). Main and
   sub are the one live stream: `single_stream`.
6. **Events from its recordings**: `Recording` `List` read every 4 s
   while the hub watches; a motion, alarm, custom, external, analytics,
   edge or action-rule recording is motion while it records; one that
   began and ended between two reads is a pulse; what ended before the
   first read isn't news. Reads ask from an hour before the newest
   recording seen (the NAS's clock, never the hub's).
7. **Snapshots** from `GetSnapshot` (`profileType` 0). No PTZ, siren or
   talk through it yet.

## Consequences

- Every camera Surveillance Station records reaches Camstead with one
  DSM account (a dedicated one with Surveillance Station only is advised).
- A camera that records only continuously gives no events: its
  recordings' reason is continuous. Action rules' webhooks aren't used
  (no public schema).
- Deep Video Analytics' people and vehicles are motion here
  (`IVA.Recording` isn't read).
- Checked against a fake only (`docs/qa/2026-10-23-bridges`), with
  mediamtx as its RTSP server checking each stream key; not a real NAS.
  Unverified: the order Recording List answers in, whether a fresh path
  has a fresh key, and the session's idle timeout.
