# Canary: not built, its live view isn't reachable from outside its apps

Date: 2026-10-22. Status: accepted: build Canary only if its service and live
view still run. Nothing of Canary is built.

## Context

Canary (Canary Pro, Flex, View) has no local video: every client goes
through Canary's cloud. Canary was considered with Ring's opt-in
(ADR 0061), if its service still runs and its live view can be had.
Findings, from public pages and open-source code only (no Canary account,
API call or app was used):

- **The service runs.** status.canary.is was "All Systems Operational"
  for 8–22 Oct 2026; the iOS app's 9.1.0 shipped 2026-09-02, Android's
  9.1.1 2026-09-24; Canary answered reviews through 2026-10-15.
- **Arlo owns Canary's products since 2026-03-11.** Arlo's 10-Qs for Q1
  and Q2 2026 name an Asset Purchase Agreement with Canary Connect, Inc.,
  a Transitional Service Agreement under which Canary keeps serving its
  customers, and a "Platform Transformation Agreement"; canary.is says it
  is "operated by Canary Connect, Inc. as a service provider to Arlo".
  No move into Arlo's app has been announced. The backend is expected to
  change.
- **Third-party live view is gone.** The only open-source client,
  py-canary (MIT, behind Home Assistant's `canary` integration), starts a
  watch-live session (`my.canary.is/api/watchlive/<uuid>/session`, then
  an HLS `stream.m3u8`); since August 2026 it answers `403 Forbidden`
  (Home Assistant issue #179519, open). Home Assistant's camera has shown
  no video for most users since 2024 (#115530, closed as stale). Canary's
  web app moved to another flow (`watchlive2/<device>/start`, then an
  `rtsps://` link handed to an HLS broadcaster) that one user saw in a
  browser's developer tools on 2026-10-17; no open-source code speaks it,
  nobody else has confirmed it, and its codecs and hosts are unknown.
- **A plan.** Live view off the phone (the web app, which is what
  third-party clients copy) is Premium Service only (US$24.99 a month for
  the first camera); in Canary's apps, Basic has 30-second sessions.
  py-canary has no two-step verification (Canary's optional SMS code).

## Decision

1. **No Canary driver, preset or app flow.** A driver would rest on one
   person's observation of Canary's web app, with nothing to check it
   against but a fake shaped from that observation, for a backend Arlo
   is about to transform, and only for owners paying for Premium. That
   isn't a feature Camstead can verify (rule 6) or describe truthfully.
2. **Canary stays in "Not reachable"** in `docs/cameras.md`, with this
   ADR's reason; no store listing or site page names Canary.
3. **What would change it:** an open-source client (MIT, BSD or Apache)
   that plays Canary's current live view, or Canary or Arlo publishing an
   API, or Canary cameras moving to Arlo's cloud, where ADR 0065's driver
   might reach them. Then a new ADR, with Ring's opt-in.

## Consequences

- Canary owners can't add their cameras. Login, locations, modes and
  sensor readings still work for third-party clients, but without video
  they aren't what Camstead is for, and modes are a security system's
  arming (never touched by Camstead).
- Nothing about Canary was sent anywhere or kept.
