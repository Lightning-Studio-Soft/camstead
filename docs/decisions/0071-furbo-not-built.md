# Furbo: not built, its live view isn't reachable without a decompiled app

Date: 2026-10-23. Status: accepted, under the decision on maker clouds
(2026-10-22: as many brands as can be reached with live view, each with Ring's
opt-in, ADR 0061, and only from documents and permissively licensed code,
never a decompiled app). Nothing of Furbo is
built.

## Context

Furbo (Tomofun) makes dog and cat cameras with a treat tosser: the Furbo
360° Dog Camera, 360° Cat Camera, Mini 360° and Mini, and the older Furbo
Dog Camera (`FB002`, the "Furbo 2" and "2.5T"). Findings, from public pages
and open-source code only (no Furbo account, API call, app or device was
used):

- **No API.** Furbo's own description of its products for AI assistants
  (`furbo.com/llms-full.txt`) names two integrations, Amazon Alexa (voice:
  a treat toss, schedules, the camera on or off, routines on barking) and
  Apple Watch (alerts), and says the cameras are "all managed through the
  Furbo mobile app". No developer program, partner API, RTSP, ONVIF,
  HomeKit, Matter or Google Home. The live view itself is free in Furbo's
  app (Furbo's help centre); its Nanny plan adds recordings and alerts.
- **No local stream.** The only open-source client, ha-furbo (MIT,
  github.com/willbeeching/ha-furbo, started 2026-09), says it: "Furbo
  cameras have no local RTSP or ONVIF; every live view goes through
  ThroughTek's proprietary TUTK/Kalay P2P protocol". The only reports of
  an RTSP service on a Furbo are security research into the older Furbo 2
  and 2.5T's firmware (Somerset Recon, 2020–2021: CVE-2020-24918,
  CVE-2021-32452), a service owners have no login for; iSpy's
  crowd-sourced `/stream` entry says itself it may be wrong.
- **The one working live view rests on a decompiled app.** ha-furbo's
  bridge add-on states that its protocol is "taken from the decompiled app
  in apk/decompiled". It loads ThroughTek's closed TUTK library (a binary
  it downloads at build time from docker-wyze-bridge's repository, with no
  licence to redistribute it), signs it on with the licence key copied out
  of Furbo's Android app, then connects with the device's credentials from
  Furbo's cloud over TUTK's DTLS (PSK-AES128-CBC-SHA256), with Furbo's own
  control codes. Its cloud sign-in (the emailed code) and alert reading
  come from the same app.
- **Nothing to port.** No open implementation of Furbo's TUTK flavour
  exists in any language; go2rtc's pure-Go TUTK (MIT) speaks Wyze's
  flavour (ADR 0060), and would still need Furbo's credentials from an API
  known only from the decompiled app.

## Decision

1. **No Furbo driver, preset or app flow.** Every route to Furbo's video
   goes through facts taken from a decompiled vendor app, a closed vendor
   binary and a licence key lifted from that app. Camstead uses none of
   those (the rules for this work: our own code, ported only from MIT,
   BSD or Apache-2.0 sources), and a binary SDK couldn't ship in the
   phone's hub anyway.
2. **Furbo stays in "Not reachable"** in `docs/cameras.md`, with this
   ADR's reason; no store listing or site page names Furbo.
3. **What would change it:** Furbo publishing an API, or adding Matter
   1.5, HomeKit or RTSP to its cameras (then the drivers of ADR 0062, 0063
   or a preset reach it with no new code), or an open-source client whose
   protocol facts come from Furbo's documents or the device's own traffic
   rather than a decompiled app. Then a new ADR, with Ring's opt-in.

## Consequences

- Furbo owners can't add their cameras. Treat tossing and Furbo's alerts
  aren't what Camstead is for without the video.
- Nothing about Furbo was sent anywhere or kept.
