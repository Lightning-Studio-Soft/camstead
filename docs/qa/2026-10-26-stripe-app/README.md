# Stripe Checkout in the desktop app and on the site — 2026-10-26

ADR 0110 (proposed), the owner's plan, phase 6b. The Linux desktop app
against a local cloud's **fake Stripe** (no Stripe account exists; nothing
touched real Stripe). A fresh test account (`stripe-<ms>@e2e.camstead.test`)
on the demo hub: no real camera, no real home (root rule 11).

## The journey (`app/integration_test/stripe_desktop_test.dart`)

- **Machine:** this one, NixOS x86_64, headless under Xvfb (1440×900, the
  app's window 1280×800), `nix develop .#desktop`, a debug build.
- **Cloud:** `cd cloud && TABLE_SUFFIX=stripeapp make local LOCAL_PORT=8797`
  (DynamoDB Local, `CAMSTEAD_DEV=1`: the fake Stripe at `/_local/stripe/*`,
  whose events go through the real webhook handler, signed).
- **Run** (from `app/`):
  ```bash
  ../docs/qa/2026-10-26-desktop-clients/linux/shots.sh ../docs/qa/2026-10-26-stripe-app/linux \
    integration_test/stripe_desktop_test.dart \
    --dart-define=CLOUD_URL=http://127.0.0.1:8797 --dart-define=E2E_EMAIL_CODE=424242
  ```
- **The browser is played by the journey** (there is none headless): it
  opens the fake's Checkout or portal page over HTTP, which pays (or does
  nothing) and answers Stripe's redirect. The done page's "Open
  Camstead" is the app's own binary started again with `camstead://plans`,
  as the desktop's URL handler would: GApplication hands it to the
  running app over D-Bus, where app_links reads it. Focus is the app's
  lifecycle going `inactive` then `resumed` (Xvfb has no window manager
  to move focus).

**Result:** `00:47 +1: All tests passed!` (`linux/results.txt`):

```
platform linux stripe true
signed in as a new account
Plus shows Refresh, no Restore, no Manage yet
Checkout opened: /_local/stripe/checkout/cs_fake01M5XRY1S6KQZTKX0Q1N53K849
the browser went back to https://mycamstead.com/plus/done
second launch with camstead://plans exited 0
plan plus trial store stripe
top-up: 10 GB left
Manage opened /_local/stripe/portal
the portal went back to https://mycamstead.com/plus
a second Plus: "You have this already", with Manage
Extra relay left on the cancel page: no longer waiting
the delete sheet says to cancel the plan first
account deleted
```

| # | Screen | File |
|---|---|---|
| 1 | Settings → Camstead Plus on a computer, free: Refresh, no Restore, no Manage, "Paid through Stripe" | `linux/01_plus_free.png` |
| 2 | Try free pressed: "Finish in your browser" (Refresh, Cancel), Monthly's spinner, the rest waits | `linux/02_finish_in_browser.png` |
| 3 | After `camstead://plans`: Plus in its free month (from the cloud), "Thanks, you're all set", Manage | `linux/03_plus_trial.png` |
| 4 | A top-up, back by focus: 10 GB of top-ups | `linux/04_topup.png` |
| 5 | Yearly while Monthly renews through Stripe: the cloud's `409 conflict` as "You have this already" with Manage | `linux/05_already_yours.png` |
| 6 | Extra relay, left on Stripe's cancel page (`camstead://plans?checkout=canceled`): waiting ends | `linux/06_canceled.png` |
| 7 | Delete account while the plan renews: "Cancel your plan first" | `linux/07_delete.png` |

Theme: Lagoon (the default). Goldens cover the rest (below).

## The site (`site/`)

`nix develop .#site -c make -C site media build`, then
`make -C site shots SHOTS=../docs/qa/2026-10-26-stripe-app/site "PAGES=plus plus/done plus/canceled terms privacy"`
(Chromium, the built site through `vite preview`): desktop 1280 wide and
a phone 390 wide, light and dark.

| # | Screen | File |
|---|---|---|
| 1–4 | `/plus`: what Plus is, US prices, where to buy, "not on sale yet", Open Camstead | `site/01…04_plus_*.png` |
| 5–8 | `/plus/done`: Thanks, Open Camstead (`camstead://plans`) | `site/05…08_plus-done_*.png` |
| 9–12 | `/plus/canceled`: No charge, Back to Camstead (`camstead://plans?checkout=canceled`) | `site/09…12_plus-canceled_*.png` |
| 13–16 | `/privacy` with the Stripe draft (owner's approval) | `site/13…16_privacy_*.png` |
| 17–20 | `/terms` with the Stripe draft (owner's approval) | `site/17…20_terms_*.png` |

## Goldens (`app/test/goldens/plans_golden_test.dart`)

- `desktop_plus.png`, `desktop_plus_waiting.png`, `desktop_plus_stripe.png`:
  a computer's window (Lagoon 1×, Lagoon Night 2×, Sunrise 1×), two
  columns.
- `plus_stripe.png`, `plus_stripe_waiting.png`: a computer in a narrow
  window, the rule 4 set (three themes, 1× and 2×).
- `plus_stripe_phone.png`: a phone with a plan bought through Stripe:
  its status, "Change or cancel on your computer", no link, Switch off.
- `wide_plus.png`: tablets and a desktop window, now in two columns.

## Not verified

- A real browser and real Stripe Checkout (no account).
- Focus coming back for real (Xvfb has no window manager), the URL
  handler of an installed app (`xdg-open camstead://plans` with the
  `.desktop` file installed), the Mac and the PC.
