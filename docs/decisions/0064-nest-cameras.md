# Google Nest: the owner's own Device Access project, video through Google

Date: 2026-10-22. Status: accepted (2026-10-22, for Nest, Arlo and Blink).
The same exception to rules 1 and 2 as Ring's (ADR 0061).

## Context

Nest cameras and doorbells have no local video Camstead can reach (no
RTSP, ONVIF or local API; `docs/research/2026-10-18-camera-brands.md`).
Google's one official way in is the Smart Device Management (SDM) API,
through Device Access. Its Sandbox terms are for personal use; Google
isn't taking new Commercial Development applications (2026-10). Home
Assistant's Nest integration therefore has each owner bring their own
Device Access project (Google's one-time US$5), OAuth client and Pub/Sub
topic. Google's own event topics end 2026-11-30: only an owner's topic
works after that.

## Decision

1. **The owner's own project, client and subscription.** Add camera →
   Google Nest asks for the Device Access project id (the user name), the
   OAuth client's id and secret (a *Web application* client whose
   redirect URI is `https://www.google.com`, as Google's own SDM quick
   start has it) and the Pub/Sub pull subscription
   (`projects/…/subscriptions/…`; none: no events).
2. **Consent in the phone's browser, the address pasted back.** The hub
   answers `409 maker_consent_needed` with Google's Partner Connections
   Manager page (`nestservices.google.com/partnerconnections/{project}/auth`,
   scopes `sdm.service` and `pubsub`, `access_type=offline`, a random
   `state`). The app opens it in the system browser (never a web view:
   Google blocks them); after Allow, Google shows `www.google.com/?…code=…`,
   which the owner copies and pastes (Paste). The hub checks the `state`
   and exchanges the code once. Out-of-band codes ended in 2023; a loopback
   redirect would reach the phone, not the hub.
3. **Kept: the refresh token with its client**, as each camera's password
   (`nest1.` + base64url JSON, sealed with the phone's key in Phone only,
   ADR 0044), never logged; the client's secret is needed for every
   refresh, so it's kept with it. Google's refresh tokens don't turn over.
   Revoked (access removed, the secret changed, a consent screen left in
   "Testing" expires them after 7 days): `auth_failed`, "Sign in to Google
   again", the consent page again through `PUT /v1/cameras/{id}/password`
   (`oauth: {}`, then `oauth.code`). Passwords may be up to 512 characters
   so a kept login moves from Phone only to a hub.
4. **Video only once the owner says, per camera** (ADR 0061's
   `cloudVideo`, "Video through Google"; nothing asked of Google while it
   isn't on). Newer cameras: the hub is the WebRTC client (str0m), its
   offer audio (receive only), video, then a data channel, as Google
   requires; Google's answer is fixed for str0m (candidates' missing
   foundation, `sendrecv`), as python-google-nest-sdm does. Older ones:
   `GenerateRtspStream`'s `rtsps://` link, its certificate checked with
   web PKI (Mozilla's roots; ADR 0055's bridge in a mode that never pins
   and never skips the check), read with retina (H.264, AAC). One stream
   per camera for every viewer and recording, extended a minute before
   Google's five minutes run out (battery cameras can't: the stream plays
   until Google ends it), stopped 10 s after the last viewer.
5. **Events from the owner's subscription:** one pull per account,
   acknowledged, deduplicated (at least once): motion, person, a chime as
   a 5 s `visitor`; sound has no Camstead detection. Event pictures
   (`GenerateImage`, within 30 s) for the RTSP cameras; WebRTC cameras
   have none, and no camera has a picture on demand. **No talk-back**: the
   API requires receive-only audio. Device lists are shared for 20 s
   (5 a minute per user); commands are 10 a minute per user and 100 an
   hour per camera.

## A studio-owned commercial project would change

One Camstead client with Google's verified consent screen and a
`mycamstead.com` redirect back into the app: no owner setup or fee. But
Google isn't accepting applications, certification adds a security
assessment and audits, the client's secret can't ship in an open-source
app (a studio token service would sit between every hub and Google), and
the commercial terms forbid storing the API's audio or video (recording
to the hub). Not pursued now.

## Consequences

- Setting it up is a Google Cloud chore, so it needs a guide.
- Google sees every stream; at most 25 users across 5 homes per owner.
- Verified only against a fake Google (`camstead_nest::fake`) shaped from
  Google's documentation and Home Assistant's issues; never a real account,
  project or device.

- **Decided 2026-10-22:** it stays in the app, knowing the terms
  above (with Nest, Arlo and Blink together). Store listings and the site
  name it only once it has worked with a real account (AGENTS.md rule 6).
