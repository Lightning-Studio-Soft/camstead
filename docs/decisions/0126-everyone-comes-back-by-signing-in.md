# Everyone in a home comes back by signing in

Date: 2026-12-24. Status: accepted. Extends ADR 0028 §2 (rejoining as owner)
to the other people of a home, and asks new people whether they want to sign
in. The wire is `contracts/homes.md` §1a and §2.

## Context

- Restore (ADR 0028) brings back the owner only: the cloud lists the homes
  linked to the account that signs in, and the hub is linked to one.
- Anyone else in the home who got a new phone and signed in read "Rejoin works
  on home Wi-Fi" over "No linked homes yet". The hub knew the old phone, not the
  person. The way back was a new invite, which the screen didn't say.
- Nobody is asked to sign in. Restore only helps someone who had signed in
  before losing the phone, and who hadn't heard of it until then.

## Decision

1. **The hub remembers whose phone it is.** A signed-in app gives each hub it
   is paired with a member ticket from the cloud. The hub presents it with its
   own signature, and keeps the account's id with that phone. The cloud keeps
   which accounts belong to the hub, nothing about their role or cameras: the
   hub stays the authority on its people.
2. **The same way back as the owner's.** The home shows under Restore, and a
   rejoin token from the cloud works on the hub from the home network only. The
   new phone gets the role, cameras, hours and permissions that person's phone
   has now. A stolen account alone still isn't enough.
3. **Owner only through the linked account.** Anyone else who was owner comes
   back as an admin.
4. **Told and logged.** `rejoined` with the role in the activity log, and a
   notice to the other owners and admins.
5. **Removing ends it.** With the last phone of an account gone from People,
   the hub refuses the account and tells the cloud, which drops the home from
   that account's list. The hub sends its whole list each time, so a missed
   call is put right at the next daily one.
6. **Asked once, never required.** While Camstead is being set up, a phone
   that's signed out is offered Apple, Google or an email code, with "Not now"
   under them: on "Get started" (after the terms), or once a hub is paired. It
   isn't asked again; Settings → Account stays. An app built without accounts,
   and the demo, have no question; with no internet "Not now" goes on as ever.
   - On "Get started" the homes the account already has show next, to rejoin
     instead of starting over. With none, setting up goes on.
   - After pairing a hub as its owner, signed in, the app offers to link the
     hub to the account. Linking stays the owner's tap (ADR 0028), and nobody
     else's sign-in counts until it's done.
   - The first page itself has "Sign in" too, a button under "Get started" that
     is always there (amended 2026-12-26). As a small "Restore" link nobody
     found it, and the question comes only after "Get started", once. Signed in
     already, the button says "Your homes" ("Restore" in 1.0.10), and the page
     says as whom, with "Switch account": an iPhone stays signed in through a
     reinstall.
   - The first page doesn't come back once "Get started" set up this phone,
     and an update keeps that. So the empty Cameras page of a phone that is its
     own hub has "Sign in" too, until it has a camera (2026-12-26).
   - The first page shows "Sign in" without scrolling at every text size: with
     large text the picture goes and the three lines move under the buttons.
7. **An empty Restore says what to do:** ask the owner for an invite, with the
   button that scans it. Since ADR 0127 it finds the home on the Wi-Fi and asks
   its owner itself.

## Consequences

- Camstead cloud now learns which accounts belong to a home, not only its
  owner's. Someone who never signs in stays unknown to it. The privacy policy
  says so.
- It needs a hub linked to its owner's account: the hub checks tokens with the
  keys it pinned then. Unlinking forgets everyone's accounts, on the hub and in
  the cloud.
- People already in a home are covered once they open the new app, signed in,
  with an updated hub. Until then a new phone asks the owner (ADR 0127).
- "Phone only" can't be rejoined: the home was the old phone.
