# Accounts in the app (2026-10-11)

Settings → Account: the optional Camstead account (ADR 0014,
`contracts/accounts.md`). It offers Continue with Apple (iOS), Google or
email. Signed in, it shows the account, its phones (sign one out), Sign out
and Delete account (App Review 5.1.1(v)).

**Captured:** `integration_test/account_test.dart` on the Android emulator
`emulator-5560` (`sdk_gphone64_x86_64`, API 36), debug build of this tree,
Lagoon theme, demo mode, against the deployed **dev** cloud:

```bash
cd app && tool/lock.sh emulator tool/capture_shots.sh emulator-5560 \
  ../docs/qa/2026-10-11-accounts integration_test/account_test.dart \
  --dart-define=CLOUD_URL=<dev ApiUrl> \
  --dart-define=E2E_EMAIL_CODE=<SSM /camstead/dev/e2e/email_code>
```

The dev cloud signs in `@e2e.camstead.test` addresses with the SSM code and
sends no email. The journey uses the real Google client ids. On a phone,
Google needs a Google account on the device, and Apple shows on iOS only.

| # | Screen | File |
|---|---|---|
| 1 | Settings, Account first ("Sign in") | `01_settings.png` |
| 2 | Account, signed out | `02_sign_in.png` |
| 3 | Sign in with email | `03_email.png` |
| 4 | The code step | `04_code.png` |
| 5 | Signed in: the account and this phone | `05_signed_in.png` |
| 6 | Delete your account? | `06_delete.png` |
| 7 | Deleted, signed out | `07_deleted.png` |

## Results

Android (`results.txt`):

- offers Google and email;
- code sent in 2345 ms;
- signed in in 445 ms;
- this phone is in the account's list;
- account deleted; signed out;
- the same address now makes a new account (the cloud forgot it);
- cleaned up (the second account deleted too).

**iOS Simulator** (`Camstead QA`, iPhone 18,3, iOS 27.0, on the Mac): the
same journey passed. It offered Apple, Google and email; the code was sent
in 585 ms, sign-in took 453 ms, then the same steps. Its screenshots aren't
here: a system "Allow Camstead to access your camera?" prompt covered every
one, even after a `simctl privacy` grant (`app/AGENTS.md` → Traps).

The first run failed at step 5. After signing in, the list of phones never
loaded: the screen only loaded it when it opened, which was while signed
out. Every sign-in now loads the list (`AccountCubit`), with a bloc test and
a widget test.

## Goldens

`test/goldens/account_golden_test.dart`: `account_signed_out`,
`account_signed_in`, `account_email`, `account_email_code`.
`test/goldens/settings_golden_test.dart`: `settings` (Account row) and
`about` (the app's mark; Privacy policy, Terms of service, Support). Each is
in Lagoon, Lagoon Night and Sunrise, at 1× and 2× text. At 2× text the
provider buttons wrap to two lines instead of cutting "Continue with A…".

## Not checked here

- Sign in with Apple and Google on real phones (they need the phones'
  accounts).
- The prod cloud end to end (it accepts the Google client ids since the
  2026-10-11 deploy; the store builds use it).
