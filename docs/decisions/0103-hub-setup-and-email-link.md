# Set up a hub: the ways to one, its page, and "Email me"

Date: 2026-10-25. Status: accepted and built.

## Context

Decided on 2026-10-25: that **live view away from home works through a hub**,
with no Reolink P2P (ADR 0012's remote-by-UID option stays unbuilt; it would
need Reolink's consent). Phone only already said "Live view away needs a hub"
(ADR 0048) and its sheet listed "A computer at home", which went straight to
Pair hub: nothing told a person how to get a hub running. The hub should be
much easier to understand and set up, from onboarding on, with a link or an
email to the computer it goes on. The phone is in hand and the hub goes on a
computer: the link has to cross from one to the other. What the person types
on the computer should be short; what reaches their inbox must not let anyone
mail strangers.

## Decision

1. **Welcome gets "Hub setup"** (a secondary button, "Watch from
   anywhere" under it) between Pair hub and Phone only. Copy rule 4 keeps
   buttons to 2 words, so the button is "Hub setup" and the screen it
   opens is titled "Set up a hub". The art shrinks at 1× text so "Try
   demo" still shows on a 6.3-inch iPhone.
2. **Set up a hub** (`/hub-setup`, open with no hub paired, like Welcome
   and Pair): "On a computer" (Mac, Windows or Linux, always on); "Use
   this phone" on Android when this phone can be the home's hub (Phone
   only's start, then Settings → Hub, where Use as hub is; already Phone
   only: straight there); otherwise "An old Android phone" as a line; and
   Pair hub for a hub that runs.
3. **On a computer** (`/hub-setup/computer`): `mycamstead.com/hub` as
   people type it, three steps, then **Email me**, Copy, Share and Pair
   hub.
   - **Signed in:** Camstead cloud emails the page and four steps to the
     account's own address (`POST /v1/me/hub-setup-email`,
     contracts/homes.md §8). The request carries no address, link or
     text; the address is the profile's, which only a verified source sets
     (an email code, Apple, Google's `email_verified`). 3 a day per
     account (UTC days), 20 an hour per source address; `202` with the
     masked address; `409 no_email` (or a `404` from a cloud without the
     route) makes the app open a draft instead.
     In the homes Lambda, which already reads profile emails, writes `RL#`
     counters and sends through SES: one new route, no IAM change.
   - **Signed out** (or a build without a cloud): a `mailto:` draft with
     the subject and the same steps, to any address the person picks; the
     share sheet when no mail app takes it. No server is involved.
4. **Away from home in Phone only**, the same screens offer it: Cameras'
   "Away from home?" card gets Hub setup under its words, live view's
   "Out of reach" gets Hub setup beside See how and Retry (at large text
   See how is left out, for room). Both open Set up a hub with `away=1`,
   where this phone isn't offered (it's with its owner). The needs-a-hub
   sheet's "A computer at home" opens On a computer instead of Pair hub.
5. **mycamstead.com/hub** ("Set up your hub"): an old Android phone, a
   Mac, a Windows PC, Linux or a Raspberry Pi (Docker compose, or the
   binary), then pairing. Downloads aren't published yet, so each computer
   section says so and points at support, with no link to a file that
   doesn't exist (studio rule 6).
6. **Downloads are prepared, not published**: `hub/release/` builds
   Linux x86_64 and arm64, macOS arm64 and x86_64 (on the build Mac, in
   a folder of its own), Windows x86_64 (a script for a Windows PC) and a Docker
   image, each with a version and SHA-256, for the site's bucket under
   `downloads/hub/<version>/`. Signing (Developer ID and notarization,
   Authenticode) and the upload are steps of a release, done by hand.

## Consequences

- The site, the cloud route and the downloads each ship on their own: until
  the site is deployed the app's link answers mycamstead.com's 404; until the
  route is deployed, Email me signed in gets a 404 and opens the mail draft
  instead. Deploy the site and the cloud before an app build with this screen
  ships.
- Accounts with Apple's hidden addresses get the email only once the sender is
  registered for Sign in with Apple's private relay.
- The email is English, like the other homes emails; the template is in
  `cloud/crates/homes/email/en.json`.
- QA: the app journey in `docs/qa/2026-10-25-hub-setup/`, the site's shots in
  `docs/qa/2026-10-25-hub-page/`.