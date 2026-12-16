# Camera groups, scoped sharing and app lock

## Context

Members today see every camera on a hub: pairing gives a role (owner or
member) and nothing narrower. Asked for (2026-10-08): sharing only some
cameras with other people, arranging cameras in folders that can be shared as
a whole, and locking the app behind a PIN, a pattern or Face ID.

## Decision

Add phase **2c. Shared cameras & app lock** to the plan (research §8).

1. **Groups are labels, shown as folders.** A group has a name and an order;
   a camera can be in several (a front door can be both "Outside" and
   "Shared with Mum"). Only owners create, rename or delete groups.
2. **Access is a scope on the device grant, enforced on the hub.** A
   member's grant is *all cameras*, or a set of groups plus a set of
   cameras. Every camera route, live session, snapshot, event, clip,
   WebSocket message and push is filtered by it, so a modified app learns
   nothing more. Owners always see everything. Sharing a group shares the
   cameras added to it later; removing a camera from it removes access.
3. **Invites carry the scope.** An owner makes a one-time invite (QR or
   link, short expiry) with a role and a scope. It pairs on the LAN like
   today, and away from home through the rendezvous (or route 2b) with the
   certificate fingerprint pinned from the invite itself.
4. **App lock is on the phone only.** PIN (4–6 digits, stored as a salted
   hash in the platform's secure storage), a pattern on Android, and
   biometrics through the OS (`local_auth`). It locks after a chosen time in
   the background, blurs the app switcher, and can drop snapshots from
   lock-screen notifications. A forgotten PIN means unpairing on the phone
   and pairing again; the hub isn't involved.

## Consequences

The hub's authorisation moves from "role" to "role + scope", which every
handler must check; a shared helper makes that one call per route, with
tests that a scoped device gets 404 (not 403) for cameras outside its
scope, so it can't learn they exist. Push must be fanned out per device
instead of per hub. App lock protects a lost or borrowed unlocked phone, not
a compromised one; the device token stays the real secret.

## Roles (added 2026-10-09)

Each paired person has one role, and owners can change it at any time. A
scope (all cameras, or some groups and cameras) narrows what the role
applies to.

| Role | Can |
|---|---|
| Owner (one per hub, transferable) | everything, including roles and transferring ownership |
| Admin | add, remove and configure cameras; storage; automation; invite members, viewers and guests |
| Member | live view, history, PTZ, siren, light, privacy, Home/Away, keeping and trimming clips |
| Viewer | live view and history only |
| Guest | a viewer with an end date and, optionally, set hours (a dog walker on weekdays 9–5) |

The hub enforces every permission, and role changes go to the activity log.

## As built (2026-10-09)

The contract (`contracts/hub-api.md` → "People", "Camera groups";
`signaling.md` → "Pairing away from home") has the details. These are the
choices made while building:

- **Who manages what:**
  - Admins manage groups as well as cameras; the plan above said only
    owners.
  - Viewers and guests can't read or set Home/Away, and their presence
    never counts. Members can't see the activity log or storage.
  - Members, viewers and guests list only their own phone, so a guest never
    sees who is home.
- **Invites and pairing:**
  - An invite lasts 10 minutes to 7 days (1 day by default).
  - The first device on an empty hub is always the owner, invite or not.
  - Owners hand ownership over; the old owner becomes an admin.
- **Pairing away from home:**
  - The phone proves it knows the invite code with an HMAC keyed by its
    hash, and picks its own token, sending only the token's hash.
  - The rendezvous can't pair in its place or learn a secret.
  - The answer is signed by the hub's key, which the invite link carries
    (`k=`).
- **Taking effect at once:**
  - The hub closes live sessions, WebSockets and remote sessions that a
    change revokes, and sends the affected phone an `access` message.
  - The app's live view re-checks its camera on `access` or `groups` and
    stops at once.
  - Guest hours are checked every 30 s, and on every request and message.
- **App lock:**
  - The PIN or pattern is stored as an Argon2id hash (19 MiB, 2 passes), in
    the platform's secure storage.
  - After 5 wrong tries the app waits 30 s, doubling up to 1 h; the count
    survives restarts.
  - "Hide pictures on the lock screen" is on by default (notifications had
    no picture yet). Android's `MainActivity` is now a
    `FlutterFragmentActivity` for `local_auth`.
