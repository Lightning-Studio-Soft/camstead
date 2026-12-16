# Google and Apple sign-in on a computer, through the browser

Date: 2026-10-27. Status: accepted. Replaces ADR 0109's "Google in the
browser" (a Desktop OAuth client, loopback with PKCE) and its Apple sign-in on
the Mac (the native sheet with a Developer ID profile). Built.

## Context

ADR 0109 signed in to Google on a computer with a "Desktop app" OAuth client:
Google's page in the browser, the code back to the app on loopback with PKCE,
and the app exchanging it with Google. Google asks a desktop client for a
"secret" in that exchange and says an installed app can't keep it, so either
the secret shipped in the binary (an exception to root rule 10) or a cloud
endpoint did the exchange. Apple worked only in the Mac's signed release, with
a provisioning profile that doesn't exist yet, and never on Windows or Linux.
A web page in the browser can do it there and hand the provider's ID
token back to a loopback listener.

## Decision

1. **The cloud serves the page.** Camstead has no web app, so the API does:
   `GET /v1/auth/browser?provider&port&state&challenge` (contracts/accounts.md
   → "Signing in on a computer"). A small HTML page with a strict Content
   Security Policy.
2. **Google: Google Identity Services on the page**, with the existing web
   OAuth client (the one phones already name as their server client). GIS
   gives the page an ID token in its popup with no client secret, and the page
   posts it back to the cloud. Chosen over an authorization-code flow because
   it needs no secret at all (not even one in SSM), and the client already
   exists: it only needs the API's origin among its JavaScript origins. Its
   cost: one third-party script on the page (allowed by the CSP, with Google's
   own frames), and one more click (Google wants its own button pressed).
3. **Apple: Sign in with Apple's web flow with a Services ID**, grouped with
   the App ID `com.mycamstead.app`: the page sends the browser to Apple's
   authorization page, which `form_post`s the ID token, a code and (the first
   time) the name back to the cloud. No Apple script on our page. The code is
   exchanged as the Services ID, with the same Sign in with Apple key, so
   deleting the account revokes it (the profile now keeps which client a
   refresh token belongs to).
4. **What reaches the app is a one-time code, never the ID token.** The cloud
   verifies the token (its audience only the browser's client, its nonce the
   page's) and hands the app a 256-bit code by a `303` to
   `http://127.0.0.1:<port>/callback?state&code`. The app swaps it with its
   PKCE verifier (`POST /v1/auth/browser/exchange`) for a session. A code in
   the address bar is harmless: it lasts 2 minutes, works once (the first try
   spends it), only with the verifier that never left the app, and is stored
   only as its hash.
5. **Bindings.** A ticket (HMAC-SHA256 with a key derived from the existing
   OTP pepper, so no new secret; 10 minutes) seals the provider, the port, the
   state, the challenge and the nonce. The ID token must carry that nonce, the
   code is bound to that challenge, and the app accepts a hand-off only with
   its own state, once. The cloud never redirects anywhere but `127.0.0.1`
   (and Apple's own page): no address parameter exists.
6. **The app** (`BrowserSignIn`): on macOS, Windows and Linux
   (`PlatformCaps.browserSignIn`) the Apple and Google buttons open the page
   and wait ("Finish in your browser", with Cancel); phones keep the
   providers' sheets. The buttons show what the cloud offers (`GET
   /v1/auth/browser/providers`), so a provider turns on with the cloud's
   settings, not a new build. One sign-in at a time, over after 10 minutes.
   The app's Desktop OAuth client id and "secret" and the Mac's
   `APPLE_SIGN_IN_MACOS` are gone.
7. **Turning it on** is a deploy setting per provider
   (`BrowserGoogleClientId`, `BrowserAppleServicesId`; empty is off), so
   nothing shows until Google's and Apple's consoles are set up for it. Apple
   also needs the API's custom domain (its return URL): dev has none yet.

## Consequences

- No OAuth secret in any app binary (rule 10), and Apple sign-in on Windows
  and Linux.
- Signing in on a computer needs the browser and the cloud; it was never
  offline (rule 1: the email code and everything at home stay as they were).
- The cloud serves HTML for the first time: its pages, their CSP and their
  copy live in `cloud/crates/auth/src/browser.rs` and
  `crates/auth/browser/en.json`.
- The ID token goes from Google's popup to the page's script and then to the
  cloud by a form post; only a one-time code ever reaches the app's port or
  the address bar.
- Safari and Firefox weren't tried (a form post and redirects to `127.0.0.1`).
  A browser that refuses the loopback redirect leaves the app waiting until
  Cancel.
