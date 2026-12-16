# Access requests: the hub's own code asks an owner or admin

Date: 2026-10-26. Status: accepted (2026-10-26). Changes ADR 0009 (a console
code no longer gives a member who sees every camera) and corrects ADR 0014
§4's sentence about rejoining with the QR.

## Context

- Until now, once a hub had an owner, its console code (the first-run QR,
  `camstead-hub pair`, the app's own hub's `pair_link()`) let the next phone
  straight in as a **member who sees every camera** (`people.rs::pair_device`,
  `role: None`).
- Anyone who saw the QR for ten minutes (a photo, a screen share, a visitor)
  became a member, with live view, history, Home/Away and camera controls, and
  nobody was asked.
- Invites (ADR 0009) already give a role, a scope, guest hours and
  permissions, but someone has to make one first. The goal (2026-10-26) is
  that new people **request** access, and an owner or admin approves and picks
  the role.

## Decision

1. **`POST /v1/pair` with a console code:**
   - no owner yet: the device becomes owner, as before;
   - an owner exists, from an app that sends `"requests": 1` and the hash
     of a token it made itself (`tokenHash`, as pairing away from home
     already does): `202 {requestId, expiresAt, hub}`. The code isn't used
     up: it starts up to 5 requests within its 10 minutes;
   - an owner exists, from an older app: `403 approval_needed`.

   Invites (`POST /v1/invites`, `/v1/pairing-codes`), rejoining as owner
   through the account (`homes.md` §2) and Phone only's `unpairAll()` then
   owner path pair directly, as before.
2. **The asking phone waits:**
   - at home, `GET /v1/pair/requests/{id}?wait=25` with its own token as
     Bearer, a long poll; `{state, role?, deviceId?}`. Once approved that
     token is its device token: it never travelled, the hub has only its
     hash. `DELETE` cancels;
   - away from home, through the rendezvous: the `pair` message gets
     `requests: 1`, the hub answers a signed `requested`, and the phone
     asks with `{kind: "pairStatus", requestId}` signed with the key it
     asked with: every 10 s while the pair screen is open, every minute
     after (`PendingPairWatcher`);
   - the request (link, id, token) is kept in the phone's secret store
     and picked up again at launch; with no hub yet the app opens on the
     pair screen, waiting.
3. **Owners and admins answer:**
   - `GET /v1/pair/requests`; `POST …/{id}/approve` with an invite's body
     (role, scope, guest hours, permissions; `expiresInMinutes` unused),
     checked by the invite's own rules (`can_grant`: an admin never makes
     an admin) → `201 Device`; `POST …/{id}/deny` → `204`. A second
     answer is `409 request_closed`;
   - WebSocket `pairRequest` and `pairRequestClosed`, to owners and admins
     only;
   - a push notice `pairRequest` ("Wants to join") to owners and admins
     with push, as a rejoin's;
   - the activity log: `pairRequested`, `pairApproved` (with the role) or
     `pairDenied`, then the existing `paired`.
   - The app: a Requests row in People, the list (live), and an approve
     sheet with the invite's access editor, Approve and Deny. It starts on
     a viewer of every camera.
4. **Limits:**
   - pending 24 h; denied, expired and approved ones stay readable a day,
     then the guests' tick (every 30 s) deletes them;
   - at most 5 pending per hub (`429 rate_limited`);
   - one per device key: asking again replaces the old request;
   - a new table, `pair_requests`, never in a backup.
5. **Recovery without the owner's phone or an account:**
   `camstead-hub pair --owner`. Shell access counts as owner: the phone
   that scans that code becomes the owner, and the old owner an admin, as
   in a rejoin. The Home Assistant add-on has no easy shell for it (its
   console is the add-on's own); there the account's rejoin is the way.
6. **Naming:** `pair…` everywhere (routes, messages, kinds, code).
   `join…` stays the cloud's camera-claim flow (`homes.md` §3).

## Why

- A code on a screen is something people photograph and share; a person
  who must say yes isn't. The approver also chooses the least access that
  works, which the old member default never did.
- Reusing the invite's body and checks means one set of rules for what
  someone may be given, wherever it's given.
- The token the phone makes itself (as pairing away from home already
  does) means the hub never has to hand a secret to a phone that hasn't
  been approved, and the long poll needs no account, no push and no new
  secret.
- The approver's push is a notice, not an alert: it carries the asking
  phone's name only, sealed like every push (`push.md`).

## Consequences

- A second phone can no longer pair with `make pair`, a QA script's console
  code or the first-run QR: QA scripts and journeys that pair a second phone
  use invites (`POST /v1/pairing-codes` gives what the console code used to);
  tests use `api::next_pairing_code`.
- Older apps scanning a hub that has an owner get a refusal: they need an
  invite, or the newer app.
- A request asked away from home can't be cancelled at the hub (the rendezvous
  carries no `DELETE`): the phone forgets it, and it expires.
- The wording that matters: ADR 0014's corrected sentence, and the app's
  strings ("Waiting for approval", "Ask the owner of {hub}", "Request
  declined", "Wants to join", "Only approve phones you know").

Contracts: `hub-api.md` "Pairing" and "Access requests", the WebSocket
section, the activity kinds; `signaling.md` "Waiting for approval away
from home"; `push.md` "Notices". Fixtures: `hub/pair_request*.json`,
`pair_requested.json`, `ws_pair_request*.json`,
`error_approval_needed.json`, `signaling/pair_status.json`,
`push/notice_pair_request.json`.
