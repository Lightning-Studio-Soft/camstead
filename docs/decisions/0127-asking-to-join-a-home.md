# Someone the hub doesn't know asks its owner to join

Date: 2026-12-26. Status: accepted. Extends ADR 0126. The wire is
`contracts/homes.md` §2a.

## Context

- ADR 0126 brings anyone of a home back by signing in, once their phone told
  the hub whose it is. That needs the new app, signed in, on the *old* phone.
- Whoever got a new phone before that signs in and reads "No linked homes yet".
  The only way on was an invite made on the owner's phone and scanned from its
  screen. The page reads like a sign-in that didn't work.
- They're at home, next to the hub, signed in to an account with a checked
  address. Everything needed to ask is there.

## Decision

1. **The app finds the home by itself.** With no homes to restore it asks each
   address of the Wi-Fi it's on for `GET /v1/hub`, and shows the hubs that
   answer by name. Not mDNS: a hub in a container can't announce itself.
2. **One tap asks the owner**, through the account: the request "Belongs to
   another home" already made (ADR 0014 §5), now also for a whole home. The
   cloud emails the owner and keeps who asks, by a checked address.
3. **The owner chooses what they get**, in Settings → Account → Requests, with
   an invite's own choices (role, cameras, live view, history, guest hours),
   starting at a viewer. Their app makes the invite on the hub and seals it to
   the asking phone. The cloud can't open it.
4. **The asking phone joins by itself** when the answer comes, also after the
   app was closed.
5. **Offered where they are:** the page behind "Your homes" and "Sign in", the
   first run's sign-in, and Settings → Account of a phone that is its own hub.
   Not on a phone that is already in a home.
6. **Scan invite stays**, for a hub nobody linked and for someone away from
   home.

## Why not

- **A request straight to the hub** (ADR 0107's, without a code): it would give
  the owner a push instead of an email. But the phone has no pinned
  certificate, so someone on the Wi-Fi could stand between the two and be the
  one let in, and every hub would need an update first. This way needs new apps
  and the cloud only.
- **Letting in whoever is on the Wi-Fi:** guests are on it too.
- **Matching homes by the public address:** it tells the cloud who shares a
  network, and many homes share one address.

## Consequences

- Works with any linked hub, whatever its version. Knowing the person the next
  time (ADR 0126) still needs a hub from 1.0.9 on.
- Both people need the new app. An older one doesn't list the request; the
  email says to update.
- The owner hears by email and sees the count in Settings → Account. No push:
  the cloud can't send one, only the hub can.
- An iPhone asks to use the local network the first time, so the app looks
  again a few times before it says nothing is there.
- The app looks at the phone's /24, then at the rest of the /22 around it
  (2026-12-28: eero and Deco routers use one), on the hub's port (8443) and an
  old phone's that is the hub (47443). A hub elsewhere, behind a second router
  say, isn't found; its invite works.
- iOS doesn't tell the app that Local Network is off: the hub just never
  answers. So an iPhone that finds nothing names the switch and opens its page.
