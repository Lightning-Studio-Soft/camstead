# A quick link when someone is waiting

Date: 2026-12-20. Status: accepted. App only: it works with every hub and
helper already out there. Amends ADR 0023 (the ring's race) and ADR 0120
(which way first).

## Context

The goal: the first live picture within 2 to 3 s of a tap on an alert, away
from home. What stood in the way:

- The hub ends a remote session 10 s after its phone went silent. A phone
  that slept longer came back believing it was online, and everything asked
  went into the dead session until WebRTC noticed or the request timed out.
- Only a ring tried home and the helper at once. Any other alert, a launch
  and a return to the app waited out home's timeouts (5 s, then 3 s) first.
- A session opened in series: ask the helper where its rendezvous is, gather
  the offer, connect to the rendezvous, exchange, subscribe to live updates.
- A try under way when the phone fell asleep, or begun in the background
  (Android cuts the network there), fails or hangs once it wakes. The tap
  joined that try, and the video failed with it. Live updates then came back
  only at the end of their own backoff, up to 10 s later, and the video waits
  for them to open again: 19.8 s to the first frame on an emulator whose app
  really slept.
- A request sent to the old way (home's 5 s timeout) and failing after the new
  link was up marked that link offline.
- On a cold start the video's offer could be gathered before the saved relay
  credentials were read, and so without a relay candidate.

## Decision

- **A quiet session is checked, never trusted or dropped.** Back in front,
  opened from an alert, after a network change, or when the grid comes back:
  a session that heard nothing for 8 s gets one tiny read (`GET /v1/mode`),
  with a new session opening beside it (at once for an alert, else after
  400 ms). The first one up is kept and the other closes. Requests wait for
  that answer, so none goes into a dead session. After a network change,
  anything not heard from since it settled is checked.
- **Every alert, launch and return races home and the helper** (`hurry`). An
  alert starts both at once; a launch or return gives home a 400 ms head
  start, so a phone at home opens no session through the helper. A home that
  answers with another certificate ends it: the helper isn't tried. Home
  answering after the helper won takes the route back; the session closes
  once what it carries is answered. The hub's VPN address counts as home.
- **Reads don't wait for the race**: they're asked at home at once, and again
  through the helper if it wins. **Actions wait for it and are sent once.**
  One already sent on a session that turned out dead fails, as before.
- **The session opens side by side**: the offer is gathered while the
  rendezvous connects, and requests go as soon as the channel is up. Only the
  link's "online" waits for the live updates.
- **Gathering stops** once the offer has a relay and a direct candidate. It
  waits 300 ms more for a direct one if the relay came first, and 100 ms with
  STUN alone.
- **A waking phone starts its own try.** `hurry` starts one more beside a try
  more than 500 ms old, by the clock, and the first one up is kept. For 5 s
  after it, a helper that can't be reached is tried again after 300 ms. No
  request goes through a session before it's up, so none is repeated.
- **Live updates move to a new session at once**, not at the end of their
  backoff.
- **A failure counts only against the link it was sent on** (`_linkUps`), and
  an answer with live updates open puts the link back online.
- **The helper's rendezvous is kept between launches** (`RendezvousMemory`,
  the app's preferences): used at once, asked for again behind it, and asked
  for again before giving up when it can't be reached. A kept one must be a
  WebSocket, and a secure one for an `https` helper.
- **The live view's offer** waits for the saved relay credentials, reads its
  ICE servers once, and waits 150 ms at most for a camera this phone kept
  nothing of. The hub still refuses what it refused (privacy, cloud video).

Pinning, the signed offer and answer, and the order of WebRTC calls
(`PeerCalls`) are unchanged.

## Consequences

- An alert tapped at home can open a session through the helper that closes
  unused, as a ring's already did.
- A second try may reach the hub as well; its session closes unused.
- A live session that takes longer to answer than a new one takes to open is
  replaced. Nothing is lost but what was in flight.
- Still in series: the session, then the video's own connection (a second
  offer and answer and a second ICE and DTLS), then the wait for a keyframe.
  Relay credentials that ran out cost one more exchange with the hub first.

## Not chosen

- Sending the video's offer inside the signalling message, or reusing the
  session's connection for the video: both need a hub and contract change.
- Dropping any session after a long sleep without asking: a working one would
  go too, with what it carries (the PTZ stall of 2026-10-10).
