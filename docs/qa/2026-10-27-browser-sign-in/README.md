# Google and Apple sign-in on a computer, through the browser — 2026-10-27

ADR 0111. Camstead cloud serves the page; the app listens on 127.0.0.1 and
swaps the one-time code it gets back for a session. No real Google or
Apple account was used and no console was changed: the cloud ran locally,
its ID tokens from the fake provider (`/_local/id-token`).

## The app's journey (`linux/`)

`app/integration_test/browser_sign_in_desktop_test.dart`.

- **Machine:** NixOS x86_64, headless under Xvfb (1440×900, the
  window 1280×800), `nix develop .#desktop`, a debug build.
- **Cloud:** the local server, `CAMSTEAD_DEV=1`, on its own port and
  tables (`PORT=8813 TABLE_SUFFIX=browserapp DYNAMODB_ENDPOINT=http://localhost:8000
  CAMSTEAD_DEV=1 cloud/target/debug/camstead-cloud`): its browser clients
  are `local-google-browser` and `local.camstead.signin`.
- **Run** (from `app/`):
  ```bash
  ../docs/qa/2026-10-26-desktop-clients/linux/shots.sh ../docs/qa/2026-10-27-browser-sign-in/linux \
    integration_test/browser_sign_in_desktop_test.dart --dart-define=CLOUD_URL=http://127.0.0.1:8813
  ```
- **The browser, Google and Apple are played by the journey** (none
  headless): it opens the page the app asked for, takes the ticket and
  nonce from it (Google) or from Apple's address (Apple), mints the
  provider's ID token with that nonce, posts it back as Google's button or
  Apple's form post would, and follows the cloud's `303` to the app's own
  port. The listener, its state check, the swap and the screen are the
  app's real code.

**Result:** `00:25 +1: All tests passed!` (`linux/results.txt`):

```
platform linux browser sign-in true
a computer offers Apple, Google and email (from the cloud)
opened /v1/auth/browser?provider=google
the cloud sent the browser to http://127.0.0.1:39915/callback
the app sent the browser to http://127.0.0.1:8813/v1/auth/browser/done?result=done
signed in with Google
the port is closed after the hand-off
account deleted
Cancel: back to the buttons, the port closed
closed on Apple's page: the app stopped waiting
signed in with Apple, on Linux
account deleted
```

| # | Screen | File |
|---|---|---|
| 1 | Settings → Account on Linux: Apple and Google (what the cloud offers) and email | `linux/01_sign_in_options.png` |
| 2 | Continue with Google: "Finish in your browser", Cancel | `linux/02_finish_in_browser.png` |
| 3 | Signed in with Google (a made-up `@example.com` account) | `linux/03_signed_in_google.png` |
| 4 | Continue with Apple: "Sign in with Apple there." | `linux/04_finish_in_browser_apple.png` |
| 5 | Signed in with Apple on Linux, the name from Apple's first answer | `linux/05_signed_in_apple.png` |

Theme: Lagoon (the default). Goldens cover the others
(`app/test/goldens/account_golden_test.dart`: `account_browser_waiting.png`
in Lagoon, Lagoon Night and Sunrise at 1× and 2×, and
`desktop_account_browser_waiting.png` on a computer's window).

## The cloud's pages (`browser/`)

`browser/shots.sh` (Chromium 155 headless, `nix develop .#site`, against
the same local cloud), light and dark, with Chromium's console in
`browser/console.txt`.

| # | Page | File |
|---|---|---|
| 1, 2 | Google's page: Google's real button (from accounts.google.com) | `browser/01_google_page.png`, `02_google_page_dark.png` |
| 3, 4 | "Signed in" | `browser/03_done.png`, `04_done_dark.png` |
| 5 | "Not signed in" | `browser/05_failed.png` |
| 6 | "Sign-in cancelled" | `browser/06_cancelled.png` |
| 7 | "This sign-in has ended" | `browser/07_expired.png` |
| 8 | A bad address: "Open this from Camstead" | `browser/08_invalid.png` |

The first run's Content Security Policy allowed styles only by hash, as
Google's CSP list suggests: Chromium refused Google's script's inline
styles and the button fell apart (a page-wide G). The Google page now
allows inline styles (`'unsafe-inline'` in `style-src` only; scripts stay
the page's own by hash and Google's). The console then shows no refusal,
only Google's "The given client ID is not found." for the local fake
client, which a real client on a registered origin doesn't get.

## Cloud tests

- `cargo test -p camstead-auth` (in `make check`): tickets, the page's
  address, the contract's hand-off (`contracts/fixtures/auth/browser_handoff.json`),
  the pages and their CSP, the routes up to storing a code, rate limits.
- `make test-integration` (DynamoDB Local): Google signs in once with the
  verifier, a wrong verifier spends the code, a code past 2 minutes is
  refused, codes are stored hashed; Apple's form post, its cancel, the
  code exchanged and revoked as the Services ID.
- `make e2e` (a local server): `local_only_browser_sign_in_google_and_apple`.

## Not verified here

- A real Google or Apple account (needs a person and the makers' consoles).
- Google's personalized button in its iframe on a registered origin, and
  Apple's real page and `form_post`.
- A real browser following the cloud's `303` to `127.0.0.1` after the
  form post, in any browser. The macOS and Windows builds weren't run (the same Dart
  code; the listener is `dart:io`).
