# Blink: video through the maker's cloud, only when the owner says

Date: 2026-10-22. Status: accepted (2026-10-22, for Nest, Arlo and Blink, with Ring's opt-in, ADR 0061). The same exception to rules 1 and 2 as
ADR 0061.

## Context

Blink's cameras (Outdoor, XT, Wired Floodlight on a Sync Module), Minis and
Video Doorbells have no local video for anyone but Blink's apps. Third-party
clients (blinkpy behind Home Assistant, Homebridge plugins) sign in to
Blink's cloud and play live view through Blink's own protocol, "immis": TLS
to a live-view server, a login header, then MPEG-TS in framed messages.
Blink pushes no events to third parties.

## Decision

1. **Ring's opt-in, as is** (ADR 0061 §1–3, 5): `capabilities.cloudVideo`
   `blink`, `cloudVideo` starts `ask`, the app asks once ("Video through
   Blink"), no live-view command is sent while it's off, one view per
   camera for every viewer and recording (`camstead_cloudkeys::session`),
   ended (`0x07`, the command marked done) ~10 s after the last one
   leaves. Blink's cloud down: offline within ~15 s.
2. **The sign-in** (ported from blinkpy, MIT): OAuth 2.0 with PKCE as
   Blink's iPhone app signs in since 2025-11 (`authorize`, the page's CSRF
   token, the email and password, the PIN Blink sends by text or email
   through `maker_code_needed`/`makerCode`, the code, the token), with the
   hub's random UUID as `hardware_id`. **The password isn't kept:** only
   Blink's refresh token and the hardware id, as each camera's password
   (`blink1.…`, sealed in Phone only, ADR 0044); Blink turns the token
   over on refresh and the hub keeps the newest. A revoked token: "Sign in
   to Blink again".
3. **The account's cameras are channels** (`choose_channel`, kind
   `account`): cameras (named with their Sync Module), Minis, doorbells, in
   their ids' order, from the homescreen.
4. **Events by polling** the account's clips (`media/changed`, every 30 s
   as blinkpy, one poll per account): a camera's clip is `motion` 15 s; a
   doorbell's clip from a press is a 5 s `visitor` (which `source` a press
   has is unverified). Events come once Blink has the clip.
5. **Snapshots are Blink's last thumbnail** (the homescreen's, at most
   every 30 s): a new one wakes a battery camera, so the hub never asks.
6. **Video:** the live-view command (cameras `v6`, Minis and doorbells
   `v2`), then immis (blinkpy's `livestream.py`): the 122-byte login header,
   keepalives every 10 s, latency stats every second, pongs, the command
   polled every `polling_interval`; MPEG-TS with H.264 and AAC through
   `camstead_tapo::ts` into the media engine as the camera's frame source.
   **TLS is checked, never turned off** (blinkpy checks nothing): the
   Mozilla roots and, since the link names an address, a name in Blink's
   domains (`immedia-semi.com`, `blink.com`), as Arlo's (ADR 0065). Blink's
   own roots (one client takes them from the decompiled app) aren't used.
7. **Live view's terms, as the app says them** (one line in the first-view
   sheet): **no Blink plan is needed**; without Extended Live View (a plan,
   and only in Blink's app) a view lasts about five minutes, after which
   Blink ends it and the hub starts the next while someone still watches
   (a short gap). Each view wakes a battery camera and costs its battery.
8. **Not built:** talk (no third-party client has it), the older
   cameras' RTSPS live view (`rtsps://lv2-…`: refused as unsupported),
   arming, sirens, the floodlight.

## Consequences

- Blink's terms (Amazon's Conditions of Use) forbid reverse engineering
  and bypassing security; there's no clause on third-party clients. Blink
  may change or block this at any time.
- If Blink's live-view servers show certificates from Blink's own
  authority rather than a public one (as one client's notes suggest), live
  view fails with a TLS error: the check isn't relaxed.
- Blink sees every view; events are late (a poll, after the clip).
- Verified only against a fake Blink cloud and immis server shaped from
  blinkpy's code (`docs/qa/2026-10-22-arlo-blink`); never a real Blink
  account or device. Unverified: the reply shapes beyond blinkpy's, a
  press's clip `source`, the audio codec Blink sends (AAC assumed), the
  PIN step on accounts that need extra verification after the token,
  regions' hosts beyond `rest-{tier}`.

- **Decided 2026-10-22:** it stays in the app, knowing the terms
  above (with Nest, Arlo and Blink together). Store listings and the site
  name it only once it has worked with a real account (AGENTS.md rule 6).
