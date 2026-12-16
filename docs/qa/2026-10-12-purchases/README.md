# Plans and purchases, the app (2026-10-12)

Phase 4a in the app (ADR 0016, `contracts/purchases.md`): Settings →
Plus, the "Get more" sheet, live view at the relay limit, and the plan
rows in Settings and Account.

**Captured:** no device. These are the golden images of
`app/test/goldens/plans_golden_test.dart`, `account_golden_test.dart`
and `settings_golden_test.dart` (alchemist, Linux, the bundled fonts),
from this tree (`02af9db` plus uncommitted changes), copied here as they
are. Each file holds six scenarios: Lagoon, Lagoon Night and Sunrise at
1× (top row) and 2× text (bottom row). Prices are the US App Store's
from ADR 0016 (a fake store); every plan state comes from the cloud's
fixtures (`contracts/fixtures/plans/`). Nothing was bought: real store
purchases need the stores' products and sandbox testers.

```bash
cd app
nix develop .. -c make goldens   # or: flutter test --tags golden --update-goldens test/goldens/plans_golden_test.dart
```

| # | Screen | File |
|---|---|---|
| 1 | Plus, a free account: the free month on Monthly, the Founder price of Lifetime Plus (988 left, until Jan 10), Extra relay and the top-up, Restore, "When a plan ends" | `01_plus_free.png` |
| 2 | Signed out: the plans show, with "Sign in to buy" first; the Founder offer before the launch date is known ("For the first 1,000 buyers") | `02_plus_signed_out.png` |
| 3 | Plus monthly in its free month (`trial`, from `purchase_result.json`): Monthly is Current, Yearly switches; the Founder offer closed, so Lifetime Plus is $79.99 | `03_plus_trial.png` |
| 4 | Plus yearly whose renewal failed (`entitlements_grace.json`): "Payment failed. Fix by Oct 26" (`graceUntil`) in the warning color, Yearly Current, Monthly switches; 10 GB of top-ups left | `04_plus_grace.png` |
| 5 | Plus `expired` (`entitlements_expired.json`): back to 1 GB, its 3 GB of top-ups kept | `05_plus_expired.png` |
| 6 | Lifetime Plus with Extra relay 25 GB (`entitlements_lifetime.json`): no Plus to buy, the Extra relay size checked | `06_plus_lifetime.png` |
| 7 | "Get more" sheet at the relay limit: top-up, Extra 25 and 100 GB, Plus, All plans | `07_get_more.png` |
| 8 | Live view at the relay limit, as the hub's owner on Camstead cloud: "Get more" | `08_live_get_more.png` |
| 9 | Live view after buying: "Relay added. Back within a minute" while it tries again (every 15 s, 6 times at most) | `09_live_relay_back.png` |
| 10 | Account, signed in: the Plan row (Plus) | `10_account_plan_row.png` |
| 11 | Settings in a build with Camstead cloud: the Camstead Plus row under Account | `11_settings_plus_row.png` |

The sheet in 7 is drawn in place (`CsSheet` on the screen), so it has
no drag handle or rounded top; in the app it's a `showCsSheet`.
