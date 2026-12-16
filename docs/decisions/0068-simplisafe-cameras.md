# SimpliSafe: video through the maker's cloud, only when the owner says

Date: 2026-10-22. Status: accepted (2026-10-22, with Ring's opt-in, ADR 0061). The same exception to rules 1 and 2 as ADR 0061.

## Context

SimpliSafe's cameras (SimpliCam, Wireless Indoor Camera, Outdoor Camera,
Video Doorbell Pro and Series 2) have no local video for anyone but
SimpliSafe's apps, and SimpliSafe is an alarm system. Third-party clients
(simplisafe-python behind Home Assistant, homebridge-simplisafe3 and
scrypted-simplisafe, all MIT) sign in to SimpliSafe's Auth0 as its iPhone
app does and stream one of three ways, chosen per camera: FLV over HTTPS
from SimpliSafe's media servers (the older cameras), WebRTC through
SimpliSafe's own LiveKit servers (`mist`), or WebRTC signalled through
Amazon Kinesis Video Streams (`kvs`). SimpliSafe moves cameras between the
last two; the live-view reply's shape says which.

## Decision

1. **Ring's opt-in, as is** (ADR 0061 §1–3, 5): `capabilities.cloudVideo`
   `simplisafe`, `cloudVideo` starts `ask`, nothing is asked of SimpliSafe's
   media servers while it's off, one session per camera for every viewer
   and recording, ended ~10 s after the last leaves.
2. **The sign-in, on SimpliSafe's own page** (simplisafe-python): Auth0's
   authorization code with PKCE and the iPhone app's client, redirect and
   parameters; the app asks for the email alone (`consent` in the
   catalog) and the hub answers `409 maker_consent_needed` with the page.
   The page ends on `com.simplisafe.mobile://…?code=…`, which a phone hands
   to SimpliSafe's app, so the app sends the link to a computer (Share or
   Copy link); there the owner signs in (password and SimpliSafe's code go
   to SimpliSafe's page only) and copies the address the browser couldn't
   open, from its console, as Home Assistant's instructions have it. The
   code is exchanged once with the verifier; an id token naming another
   email than the one typed is refused. **Kept: SimpliSafe's refresh token
   and the user id** (`ss1.`, sealed in Phone only, ADR 0044); the newest
   if SimpliSafe turns it over. Revoked: "Sign in to SimpliSafe again",
   the page again.
3. **The cameras** of every system are the account's channels, named with
   their system's location (`"SimpliCam, Home"`).
4. **Events** from SimpliSafe's event socket, one per account: camera
   motion (`1170`) is `motion`, a doorbell's press (`1458`) a 5 s
   `visitor`. No person event is known. Every other event (an arming, the
   alarm) only makes the cameras read their system again.
5. **Never the alarm.** Nothing arms, disarms, sounds or changes anything;
   the alarm's mode is read only to honour the owner's **privacy
   shutter**: while it's closed for the current mode the camera is in
   privacy mode for the hub, and nothing is asked that would open it.
6. **Pictures** never wake a camera: the media server's MJPEG for the
   older, wired cameras while their shutter is open, else the newest
   event's picture (from SimpliSafe's domains only, with the token).
7. **Video:** FLV demuxed by the hub (H.264, AAC); LiveKit as a subscriber
   (its signalling in Protocol Buffers, the hub's str0m answering the
   server's offer, through LiveKit's TURN relay when the server is reached
   no other way: a TURN client over UDP of the hub's own); Kinesis as a
   viewer of SimpliSafe's signed channel (the hub offers, with a data
   channel). Opus becomes G.711. SimpliSafe's LiveKit token lasts ten
   minutes: the session ends and the hub opens the next while someone
   watches. A battery camera may need SimpliSafe's wake, which wakes a
   whole system: sent only when it's the system's only battery camera.
8. **No plan is needed** for live view (SimpliSafe's plans page lists it
   without one): the first-view question says so in one line.
9. **Not built:** talk (LiveKit's microphone track), TURN over TLS and ICE
   over TCP, SimpliSafe's recordings, sirens, lights, arming.

## Consequences

- **SimpliSafe's terms** (§30) license its app only to control and monitor
  the service and forbid reverse engineering it; they name no API. Other
  clients do the same; SimpliSafe may change or block it at any time.
- Adding needs a computer's browser and its developer tools: awkward, and
  the one way SimpliSafe allows outside its app. An in-app web view could
  catch the redirect instead (a new dependency; not decided).
- SimpliSafe sees every session; a battery camera drains while watched;
  events come when SimpliSafe sends them.
- Verified only against a fake SimpliSafe cloud shaped from the
  references' code and issues (`docs/qa/2026-10-22-simplisafe-canary`);
  never a real SimpliSafe account or device. Unverified: whether
  SimpliSafe's LiveKit servers answer over UDP TURN (or only `turns:`),
  whether a Kinesis master wants the data channel, a doorbell press's
  payload, the id token's email, SimpliSafe's gateway's view of the hub's
  user agent (`Camstead-Hub/…`), the refresh token's lifetime.
