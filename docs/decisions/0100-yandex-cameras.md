# Yandex: a QR sign-in, video through Yandex's cloud only when the owner says

**Withdrawn (2026-10-23): removed from Camstead; not offered.** Kept as
history: the code, preset, app screens, QA and notes it names are gone; ADR
0096 stays superseded by this one, now withdrawn, so Yandex is not built.

Date: 2026-10-23. Status: accepted under the decision on maker clouds
(2026-10-22, and 2026-10-23 for Yandex: YandexStation's QR sign-in and
go2rtc's live view, MIT, may be ported, as SimpliSafe's and Wyze's clients
were). **Supersedes ADR 0096.** The same exception to rules 1 and 2 as ADR
0061.

## Context

Yandex's IP camera (YNDX-00582, "Дом с Алисой") has no RTSP, ONVIF or other
local access anyone reports; its video, and that of other makers' cameras
Yandex's smart home shows, comes through Yandex's cloud only. Two MIT
clients cover it (no Yandex account, call or app was used):

- **YandexStation** (AlexxIT, 4e8567b) signs in with a QR code the owner
  scans in the Yandex app (its stable way; cookies or a pasted token are
  the others): Yandex ID's `pwl-yandex` page, `magic/code` and its status,
  `get_session`, then `token_by_sessionid` with a client id and secret
  written in its code, which gives an `x_token`. It also reads the smart
  home's devices, their updates socket, pictures, HLS for other makers'
  cameras and the camera's pan and tilt.
- **go2rtc** (`internal/yandex`, `pkg/yandex`, c245815) turns the
  `x_token` into a web session (`mobileproxy`'s `auth/x_token`), asks a
  camera's room (`webrtc/create-room`) and joins Yandex's video-call
  server ("goloom") over a WebSocket: the server offers WebRTC.

ADR 0096 stopped at the client's keys. The reasoning then: constants from
an MIT client aren't decompiling anything, as with SimpliSafe's Auth0
client and Wyze's web viewer's id.

## Decision

1. **Ring's opt-in, as is** (ADR 0061 §1–3, 5): `capabilities.cloudVideo`
   `yandex`, `cloudVideo` starts `ask`, nothing is asked of Yandex's
   rooms or streams while it's off, one session per camera for every
   viewer and recording, ended ~10 s after the last leaves.
2. **The QR sign-in.** The form asks for the Yandex ID login alone (it
   tells one account's cameras from another's; `yandex-` and a hash as
   the host). The hub starts the sign-in and answers a new `409
   maker_scan_needed` with the link the QR code holds; the app shows it
   (or opens it on a phone with the Yandex app) and sends the same request
   every few seconds, which asks Yandex whether it was confirmed (5
   minutes at most, then a new code). A code confirmed by another account
   than the login typed is refused (`400`); its token is dropped.
3. **Only Yandex's token is kept** (`ya1.`, the account's id beside it),
   sealed as each camera's password (rule 3, ADR 0044). The web session
   it opens and its CSRF token live in memory, made again when Yandex
   lapses them. **The token opens the whole Yandex account** (mail, disk,
   payments): it's sent only to Yandex's passport, never logged, shown or
   put in the camera's details; the smart home's calls carry the session's
   cookies only, to `*.yandex.ru` only. Removing the account's last camera
   drops it; the owner ends it for good with Yandex ID's sign-out of every
   device.
4. **The smart home's cameras** (every household's) are the account's
   channels. **Video**: Yandex's camera from its room (go2rtc's messages:
   `hello` receive-only, the server's `subscriberSdpOffer` answered by
   the hub's str0m client, every message acknowledged, `setSlots` once the
   media connects; go2rtc asks for no audio slot, the hub for one, for the
   camera's microphone); another maker's camera over the HLS link its
   `get_stream` gives (`camstead_cloudkeys::hls`), fetched without
   cookies.
5. **Events, pictures, PTZ**: motion and presence from the updates socket;
   the picture from the device's `snapshot_url`; pan and tilt one relative
   step at a time. Requests are spaced 200 ms apart per account, as
   YandexStation does. No talk, siren or light.

## Consequences

- **Yandex's terms** (yandex.ru/legal/rules) let Yandex forbid automated
  access (§3.1) and allow use only within what each service offers
  (§6.2); the client id and secret are Yandex's own app's, as
  YandexStation has them. Yandex may change or block this, or revoke the token.
- The token reaches far: the hub holds a key to the whole
  Yandex account, sealed, never logged.
- Verified only against a fake Yandex shaped from the references
  (`docs/qa/2026-10-23-yandex-ivideon`); never a real account or camera.
  Unverified: the QR status's states but `otp_auth_finished`, what
  `short_info` names (`display_login`), the room's `serverHello` and ICE
  servers, whether one audio slot brings the camera's sound, whether
  goloom needs the hub's candidates beyond its answer, motion events from
  Yandex's camera on the updates socket, the snapshot's format, other
  makers' HLS links.
