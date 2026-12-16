# Accounts v1: the optional Camstead account (ADR 0002, ADR 0014)

Camstead works at home with no account. The app's Settings → Account signs
in to Camstead cloud with Apple, Google or an emailed code. The account
holds hub ownership and restore, camera claims, backups, settings sync and
alert history (`homes.md`), subscriptions (`plans.md`) and later the Cloud
setup. The
auth service is Camstead's own (ADR 0002) and is part of Camstead cloud
(hosted only); its wire types are in `cloud/crates/domain/src/auth.rs`.
A self-hosted helper has no accounts.

Base URL: `https://api.mycamstead.com` (prod), or the dev stack's
`ApiUrl`. JSON uses `camelCase`. Timestamps are RFC 3339 in UTC. Errors
have the form `{"error":{"code","message"}}`
(`fixtures/auth/error_invalid_code.json`).

## Headers the app sends

- `x-camstead-platform`: `ios` or `android`.
- `x-camstead-device-name`: the phone's model ("iPhone", "Pixel 9"). It is
  shown in the account's list of phones.
- `accept-language`: the language for the sign-in email.
- `Authorization: Bearer <accessToken>` on account calls, never on
  sign-in calls. With a bearer, a sign-in links the identity to the
  signed-in account instead of signing in.

## Signing in

Every sign-in answers `200` with a `Session` (`fixtures/auth/session.json`).
`isNewUser` is true when this sign-in created the account.

| Route | Body | Notes |
|---|---|---|
| `POST /v1/auth/email/start` | `{"email"}` (`email_start_request.json`) | `202 {"resendAfterSeconds"}` (`email_start.json`). It emails a 6-digit code that lasts 10 minutes. Errors: `invalid_email`; `rate_limited` within 30 s of the last code, past 5 codes an hour per address, or past 20 an hour per IP. |
| `POST /v1/auth/email/verify` | `{"email","code"}` (`email_verify_request.json`) | `invalid_code` for a wrong or expired code. After 5 wrong tries the code is locked (`rate_limited`). |
| `POST /v1/auth/apple` | `{"identityToken","rawNonce","authorizationCode"?,"displayName"?}` (`apple_request.json`) | Apple received `sha256(rawNonce)` hex as the nonce. The cloud checks the token for the bundle id `com.mycamstead.app` and exchanges the code so that deleting the account can revoke the Apple sign-in. iOS only. |
| `POST /v1/auth/google` | `{"idToken"}` (`google_request.json`) | The token's audience is one of `GoogleAudiences` (the web, iOS and Android OAuth clients). The app asks for the web client as its server client id. Phones only. |
| `POST /v1/auth/browser/exchange` | `{"code","verifier"}` (`browser_exchange_request.json`) | A computer's Apple or Google sign-in: below. |

## Signing in on a computer (ADR 0111)

On macOS, Windows and Linux, Apple and Google sign in on a page the cloud
serves, in the system browser, and hand the result back to the app on a
loopback address. No OAuth secret is in the app, and Apple works on
Windows and Linux too. The flow, with `browser_handoff.json`'s values:

1. **The app** listens on a free port of `127.0.0.1` (never another
   interface), makes a random `state` and a PKCE verifier (32 random bytes
   each, base64url without padding) and opens, in the system browser,
   `GET <cloud>/v1/auth/browser?provider=google|apple&port=<port>&state=<state>&challenge=<S256(verifier)>`
   (`page`). The verifier never leaves the app.
2. **The page.** The cloud checks the address (provider; port 1024 to
   65535; state 20 to 128 base64url characters; a 43-character
   challenge) and seals a **ticket** over the four and a random nonce
   (HMAC-SHA256, 10 minutes). Then:
   - `google`: an HTML page with Google's button (Google Identity
     Services, the web client `BrowserGoogleClientId`, the nonce). Google's
     ID token is posted, with the ticket, to `POST /v1/auth/browser/google`
     (a form: `credential`, `ticket`).
   - `apple`: `303` to Apple's page (`appleid.apple.com/auth/authorize`,
     the Services ID `BrowserAppleServicesId`, `response_mode=form_post`,
     `scope=name email`, the ticket as `state`, the nonce). Apple posts
     back to `POST /v1/auth/browser/apple` (`state`, `code`, `id_token`,
     and `user` with the name the first time).
3. **The hand-off.** The cloud verifies the ID token (signature, issuer,
   audience: only the browser's client, expiry) and that its nonce is the
   ticket's, keeps the identity under a one-time **code** (256 bits,
   stored as its SHA-256, 2 minutes, bound to the challenge) and answers
   `303` to `http://127.0.0.1:<port>/callback?state=<state>&code=<code>`
   (`callback`). If the person closed Apple's page, `…&error=cancelled`
   (`cancelled`). The cloud redirects nowhere else: the host is always
   `127.0.0.1`, the port and state come from the sealed ticket.
4. **The swap.** The app answers only `GET /callback` with its own state
   (anything else: `404`, or "expired"), then `POST
   /v1/auth/browser/exchange {"code","verifier"}` (no bearer) for a
   `Session`. The first swap of a code spends it, right verifier or not;
   an unknown, spent, expired or wrongly verified code is `400
   invalid_code`. The app then sends the browser to
   `<cloud>/v1/auth/browser/done?result=done|failed|cancelled|expired`
   (`done`) and closes the port.

| Route | Answer |
|---|---|
| `GET /v1/auth/browser/providers` | `{"providers":["google","apple"]}` (`browser_providers.json`): the ones set up here. A computer shows only these buttons (none while the cloud can't be reached). |
| `GET /v1/auth/browser?…` | Google's page (`200`, HTML), or `303` to Apple's. A bad address: `400`, a page "Open this from Camstead"; a provider not set up: `404` "Not available yet". |
| `POST /v1/auth/browser/google`, `/apple` | `303` to the app's port. A ticket that ended or is for the other provider: `400` "This sign-in has ended"; a token that doesn't check out: `400` "Not signed in". |
| `POST /v1/auth/browser/exchange` | `Session`, or `invalid_code`. |
| `GET /v1/auth/browser/done?result=` | The last page: "Signed in", "Not signed in", "Sign-in cancelled", "This sign-in has ended". |

The browser routes answer HTML pages, not JSON errors, with a strict
Content Security Policy (no script but Google's page's own, by hash, and
Google's; forms only to the cloud and `http://127.0.0.1:<port>`),
`Cache-Control: no-store`, no framing, and `Referrer-Policy` that never
sends the page's address. Rate limits: 60 pages, 60 returns and 60 swaps
an hour per IP (`429`, a page "Too many tries", or `rate_limited`).

`POST /v1/auth/guest` and `POST /v1/auth/merge` exist (silent guest accounts)
but the app doesn't use them.

## Staying signed in

- The access token lasts 15 minutes. The refresh token is kept in the
  Keychain or Keystore and lasts 60 days from its last use.
- `POST /v1/auth/refresh {"refreshToken"}` (`refresh_request.json`)
  answers a new `Session` and rotates the refresh token.
- A call that answers `401 token_expired` is refreshed once and retried.
  A refresh that answers `401` or `400` (`session_revoked`, or the account
  is gone) signs the phone out. Hubs, cameras and settings on the phone
  are never touched.

## The account

| Route | Answer |
|---|---|
| `GET /v1/me` | `User` (`fixtures/auth/user.json`): `id`, `kind` (`member`), `email`, `providers` (`apple` \| `google` \| `email`), `displayName`, `createdAt`, `terms` ("Accepting the terms"). |
| `GET /v1/auth/sessions` | `{"sessions":[SessionInfo]}` (`sessions.json`), most recently used first; `current` marks this phone. |
| `DELETE /v1/auth/sessions/{id}` | `204`: signs that phone out; its session is deleted. |
| `POST /v1/auth/logout` | `204`: signs this phone out; its session is deleted (device name, dates), not marked. Its refresh token then answers `session_revoked`, like any unknown one. The app clears its tokens even when offline. |
| `DELETE /v1/me` | `202`: deletes the account (App Review 5.1.1(v)). Sign-in stops at once, every session is deleted, an Apple sign-in is revoked with Apple, and the data is purged: the profile, purchases, synced settings, the linked hubs with their claims, backups, join requests, alert history and camera alert channels (`homes.md`, `alerts.md`), cloud recording and Cloud AI. Alert history and clips go in the next hourly purge. The app must be online and then signs out. |
| `GET /v1/me/export` | The account, its sessions and every service's data (not used by the app yet). |

## Accepting the terms

The terms' version is their effective date, `2026-12-16` now: one constant
in `camstead-domain` (`TERMS_VERSION`) and one in the app, each asserted
equal to `fixtures/auth/terms.json`'s `current`, and moved in the same
commit as the date on `site/terms.html`. Nothing is recorded for the
privacy policy.

| Route | Answer |
|---|---|
| `GET /v1/me` | `User` gains `terms` (`fixtures/auth/user.json`): `current`, the version in force; `accepted`, the version this account last accepted, or `null`; `acceptedAt`, when (UTC), or `null`. Older apps ignore it. |
| `POST /v1/me/terms` | `{"version":"2026-12-16"}` (`terms_accept_request.json`) → `200` `Terms` (`terms.json`). Only `current` is accepted; any other version answers `400` `terms_version`. Accepting the version already accepted keeps the first `acceptedAt`. |

- **Kept on the account** and deleted with it (`DELETE /v1/me`); listed in
  `GET /v1/me/export`.
- **Never a gate in the cloud.** No route refuses an account that hasn't
  accepted the current version: relay, push, recording, purchases and
  sync all keep working. The app asks; the cloud only records.
- **The app** records acceptance when the user taps the button the terms
  line sits above (signing in, the first-run step, the "We've updated our
  terms" sheet). With no account it keeps the version and time on the
  device, and posts them at the next sign-in.

## Fixtures

`fixtures/auth/*.json` are round-tripped by `camstead-domain`'s tests
(`auth.rs`) and parsed by the app's
(`test/features/account/account_repository_test.dart`). The error fixture
is checked against `ApiError::new(InvalidCode)` in `camstead-platform`.
`browser_handoff.json` (the page's address, the S256 challenge of RFC
7636's verifier, the hand-off, the cancel and the last page) is asserted
by `camstead-auth`'s `browser` tests and the app's
`test/features/account/browser_sign_in_test.dart`, which also checks that
the swap the app sends equals `browser_exchange_request.json`.
