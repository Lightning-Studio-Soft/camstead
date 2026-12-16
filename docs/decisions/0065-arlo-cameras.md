# Arlo: video through the maker's cloud, only when the owner says

Date: 2026-10-22. Status: accepted (2026-10-22, for Nest, Arlo and Blink, with Ring's opt-in, ADR 0061). The same exception to rules 1 and 2 as
ADR 0061.

## Context

Arlo's cameras and doorbells have no local video for anyone but Arlo's
apps; only a base station's HomeKit bridge reaches them locally (ADR 0062,
the `arlo-homekit` preset), and Wi-Fi cameras without a base station have
no such way. Every third-party client (pyaarlo, Scrypted, ha-eisenberg,
go-arlo, arlo-rs) goes through Arlo's cloud: a sign-in on
`ocapi-app.arlo.com`, the app API on `myapi.arlo.com`, an MQTT event
broker, and `startStream`, whose link is RTSP over TLS from Arlo's media
servers.

## Decision

1. **Ring's opt-in, as is** (ADR 0061 §1–3, 5): `capabilities.cloudVideo`
   `arlo`, `cloudVideo` starts `ask`, the app asks once ("Video through
   Arlo"), nothing reaches Arlo's media servers while it's off (no
   `startStream`, live view and recordings answer `409 cloud_video_off`),
   one Arlo stream per camera for every viewer and recording, stopped
   (`activityState: idle`) ~10 s after the last one leaves. Arlo's cloud
   down: offline within ~15 s.
2. **The sign-in** (ported from ha-eisenberg and go-arlo, MIT): the email
   and the password (base64) to `/api/auth`; when Arlo wants a code (it
   hasn't since 2026-10-06, `MFA_State: DISABLED`; kept for when it comes
   back), the text factor, else email (its app's approval can't be waited
   for), through `maker_code_needed` and `makerCode`; then the hub is made a
   trusted browser (`startPairingFactor`), whose cookie skips the code
   next time and which Arlo turns over at each use.
3. **The password is kept.** Arlo's tokens last two hours and Arlo gives
   no refresh token: every reference signs in again with the password, and
   so must the hub, unattended, or each camera would stop after two hours.
   So the hub keeps the account's password, with its random device id and
   the trusted-browser cookie, as each camera's password (base64 JSON
   `arlo1.…`, sealed with the phone's key in Phone only, ADR 0044), sent
   only to Arlo's sign-in, never logged, never in a reply. The newest
   cookie replaces the old (`login_updates`). A sign-in the hub makes by
   itself never asks Arlo for a code: when Arlo wants one (the trusted
   browser lapsed or was removed) the camera shows "Sign in to Arlo again"
   (`auth_failed`, `PUT /v1/cameras/{id}/password` with the code).
4. **The account's cameras are channels** (`choose_channel`, kind
   `account`): cameras on a base station (named with it) and cameras and
   doorbells on Wi-Fi alone, in their ids' order. Commands go to the
   camera's base station (or itself), with its `xCloudId`.
5. **Events from Arlo's MQTT broker** (`mqttUrl`, WebSocket or TLS), one
   connection per account: `motionDetected`, `buttonPressed` (a 5 s
   visitor), the smart feed's person, vehicle and animal (Arlo Secure).
   Base stations are told to publish every minute; a camera on Wi-Fi alone
   is never pinged (a battery camera would wake).
6. **Snapshots are Arlo's last picture** (`presignedLastImageUrl`, from
   Arlo's domains only): a fresh one wakes a battery camera, so the hub
   never asks for one.
7. **Video:** `startStream` asked as Arlo's iPhone app (a browser gets
   DASH), its `rtsp://<address>:443/…?egressToken=…` read as RTSPS through
   `camstead_rtsps::open_trusted` and retina: H.264 and AAC-LC into the
   media engine as the camera's frame source (ADR 0059). **TLS is checked,
   never turned off:** the chain to the Mozilla roots and, since the link
   names an address, a name in Arlo's domains (`arlo.com`, `arloxcld.com`)
   that rustls' web PKI verifier checks as if the link had named it
   (`camstead_cloudkeys::tls`; the broker's TLS too).
8. **Not built:** talk (a WebRTC push-to-talk with Arlo's peer, or SIP for
   newer models), the WebRTC/SIP live path (doorbells and Essential models
   that may need it), sirens and lights, modes.

## Consequences

- **Arlo's terms forbid apps that interact with its services without its
  written consent** (§8) and headers that disguise a client's origin; the
  hub sends Arlo's iPhone app's user agent for `startStream`. Arlo may
  change or block this at any time, or close the account.
- The hub keeps the Arlo password (§3), which ADR 0061 avoided for Ring;
  the app says so by the password field.
- Arlo sees every stream, and a battery camera drains while watched.
- One reference reports that Arlo's media server certificate doesn't name
  its address; whether it chains to a public root and names an Arlo
  domain is unverified. If it doesn't, live view fails with a TLS error;
  the check is not relaxed.
- Verified only against a fake Arlo cloud shaped from the references'
  code (`docs/qa/2026-10-22-arlo-blink`); never a real Arlo account or
  device. Unverified: the reply shapes beyond the references', Arlo's
  firewall's view of rustls, the smart feed's message, the base-station
  ping's exact lapse, models with H.265 or no sound.

- **Decided 2026-10-22:** it stays in the app, knowing the terms
  above (with Nest, Arlo and Blink together). Store listings and the site
  name it only once it has worked with a real account (AGENTS.md rule 6).
