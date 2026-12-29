# The account, homes, plans and cloud recording
Read before working on the optional account (sign-in, phones, delete), homes (restore, rejoin, claims, backup), plans and store purchases, or cloud recording and its clip keys. Where each lives: `app/agent-notes/layout.md` "Features: account, plans, homes and cloud recording"; their journeys: `app/agent-notes/testing.md` "Journeys".

## Traps: signing in

- **An account sign-in must not carry a bearer token.** With one, the cloud
  links the new identity to the signed-in account instead of signing in.
  `CloudAccountRepository` marks sign-in calls `extra: {'auth': false}`.
- **Load what the signed-in screen needs when sign-in succeeds**, not only
  when the screen opens. The account screen opens signed out, and the email
  flow signs in on another route (or the phones never load).
- Without `CLOUD_URL`, Settings → Account is hidden; an integration test's
  `Env(...)` has no Google ids (`app/agent-notes/testing.md` "Traps:
  integration journeys").

## Traps: homes, restore and claims

- **Homes (contracts/homes.md) keep secrets where they belong.**
  - The recovery code never leaves the phone: the hub gets `K = HKDF(code,
    hubId)`, the cloud a key id. `RecoveryCodes.keychain()` stores it per
    account (iCloud Keychain on iOS; Keystore on Android, where the code
    shown once is the owner's copy). A new code is kept only after "Saved
    it".
  - A restore answers with a new pairing: `restoredHub` swaps it in
    (`HubSessions.replace`) only after the screen got its effect, because
    the swap rebuilds every screen of the hub (and closes their cubits).
  - The alert history key is cached per hub in SecretStore, so history
    still opens when the hub is down.
  - Join invites are sealed to the push X25519 key (`PushCipher.openInvite`,
    HKDF info `camstead-join:<id>`); notices (`kind: notice`) show on their
    own Android channel.
- **"Sign in" is on two pages.** The first page never comes back once "Get
  started" set up this phone (updates keep it), so the empty Cameras page of a
  phone-only home has it too (`cameras.emptySignIn`, to Settings → Account).
  "They can't see it" can also mean the phone is signed in already: an iPhone
  keeps `account.session` in its Keychain through a reinstall.
- **"Sign in" on the first page opens Restore** (`welcome.restore`; "Your homes"
  once signed in), whatever `kSignInOffered` says: someone back on a new phone
  looks for that word there.
- **An empty list asks the home's owner** (`AskHomeSection`, ADR 0127): "They
  signed in and see no homes" means their old phone never told the hub who they
  are (`HubAccountSync`, from 1.0.9). `NearbyHubFinder` finds the hub on the
  Wi-Fi without pinning, so what it finds is only a name to show. Pages get the
  cubit from `AskHomeScope`: null in a home already, and in tests that don't
  register it. Journeys never look at the real network (`Walk.nearby`,
  `atHome`).
- **An iPhone's first look at the network finds nothing**: it is what makes iOS
  ask. The cubit looks `looks` times before it says so, every second time at
  the rest of the /22 (`wider`: a hub at 192.168.4.x, the phone at 192.168.5.x).
  Refused, iOS says nothing to the app: the page names Local Network
  (`PlatformCaps.asksLocalNetwork`) and opens the app's settings.
- **A saved hub isn't a paired one without its key.** The list of hubs is in the
  app's database, which an iPhone's backup carries to a new phone; the keys are
  in the Keychain, which stays behind. `HubSessions.load` leaves a hub without
  its key out of `hubs` (the row stays, and a rejoin replaces it). Until
  2026-12-28 Restore said "On this device" for it with no way on, and Ask owner
  skipped it. Anything that asks "is this home on this phone?" reads
  `HubSessions.hubs`, never `HubStore.all`.
- **The restore pages live under `/welcome`** so the router lets them open
  with no hub; once a rejoin pairs one, the redirect moves to the grid.
- **The first run's sign-in question lives under `/pair`** (`HomesPaths.
  firstSignIn`): it opens before there's a hub and right after pairing one,
  and `/welcome` would send a paired phone to the grid. `offerSignIn` asks
  once (`LocalPrefs.kSignInOffered`); a journey or e2e that isn't about it
  launches with the flag set (`support.dart`, `walk.dart`).
- **`GET /v1/me/homes` lists other people's homes too** (ADR 0126,
  `Home.owner: false`): "this hub is my account's" needs `owner`, or a member
  is told they own the hub.
- **`HubAccountSync` tells each hub whose phone this is**, by itself, for every
  role. It keeps nothing on disk: the hub's answer says what it knows, and
  unlinking the hub makes it forget.
- **`ClaimState` is the claim sheet's cubit state**; the cloud's claim
  answer is `ClaimOutcome` (two `ClaimState`s in one test file don't
  compile).

## Traps: plans and store purchases

- **in_app_purchase uses StoreKit 2 on iOS** (in_app_purchase_storekit 0.4,
  checked 2026-10-12): `serverVerificationData` is the transaction's JWS (what
  `POST /v1/purchases/apple` wants as `signedTransaction`), and
  `PurchaseParam.applicationUserName` becomes `appAccountToken` **only when it
  parses as a UUID**; anything else is dropped silently. Account ids are
  UUIDs; keep it that way. Restored SK2 purchases come with status `restored`
  and are already finished.
- **A Play purchase names only its subscription** (`plus`, `relay.extra`), not
  the base plan. `StorePlanPurchases` remembers the base plan it just bought;
  a restored subscription is sent as its family's first id (`plus.monthly`,
  `relay.extra.25`), and the cloud reads the real base plan from the Play
  Developer API. Play lists a base plan and each of its offers as separate
  `ProductDetails`: the free month is the `free-month` offer's `offerIdToken`,
  and only accounts that can still get it see it.
- **The current plan's card comes from `Entitlements.productId`**
  (`plus.monthly`, `plus.yearly`…), and the grace line's date from
  `graceUntil`. An older cloud leaves both out: then both Plus cards say
  "Switch", and grace says to update the payment without a date.
  `PlansCubit.buy` passes the held product of the same group as `replacing`
  (Play's `ChangeSubscriptionParam`).
- **Cloud AI Max isn't on sale yet** (ADR 0123): its ids are in the catalogue
  (`PlanProducts.bundles`) and `Camstead.storekit` like the other bundles. The
  app asks the store for them, and its tab and the limit's "higher plan" row
  show only when the store answers (`PlansState.sellsAiMax`) or the account
  has it. The name and limits are in one place, `plans/domain/ai_plans.dart`;
  the price comes only from the store. Once Stripe has it, add its prices to
  `StripeCatalogue.usCents` and drop "not in Stripe yet" from its row in
  `contracts/purchases.md`: those are also the prices shown when the cloud
  doesn't answer, so before that it would be offered and then refused.
- **`ios/Runner/Camstead.storekit`** (local StoreKit testing) isn't in the
  Xcode project: a Mac's copy of `project.pbxproj` carries CocoaPods' changes.
  On a Mac, add it to the Runner group without a target, then pick it in
  Product → Scheme → Edit Scheme → Run → Options → StoreKit Configuration.
  `test/features/plans/storekit_config_test.dart` keeps it equal to the
  catalogue.

## Signing in on a computer

ADR 0111, contracts/accounts.md → "Signing in on a computer". Phones keep
Apple's and Google's sheets; macOS, Windows and Linux
(`PlatformCaps.browserSignIn`) sign in to both on Camstead cloud's page.

- **The listener** (`data/browser_sign_in.dart`):
  `BrowserSignIn.signIn` binds `127.0.0.1:0`, makes a state and a PKCE
  verifier, opens `<cloud>/v1/auth/browser?provider&port&state&challenge`
  with `Links.openExternal`, and answers only `GET /callback` with its
  state: a code is swapped (`finish`) while the browser waits, then the
  browser goes to `<cloud>/v1/auth/browser/done?result=…`. One at a time,
  10 minutes, then closed. Its rules (`browserSignInPage`,
  `parseBrowserCallback`, `pkceChallenge`) are plain functions tested
  against `contracts/fixtures/auth/browser_handoff.json`.
- **The repository:** `CloudAccountRepository(browser: …)` (set in
  `account_module.dart` from `PlatformCaps.browserSignIn`). With it,
  `appleAvailable`/`googleAvailable` read `GET /v1/auth/browser/providers`
  (asked once; again after a failure), and sign-ins swap the code at
  `POST /v1/auth/browser/exchange` without a bearer. Failures: `browser`
  ("Couldn't open your browser."), the cloud's `invalid_code`.
- **The screen:** `AccountState.browser` and `waitingInBrowser`:
  AccountSignInOptions swaps the buttons for "Finish in your browser" with
  Cancel (`account.browserWait`, `account.browserCancel`; the cubit's
  `cancelSignIn`). Signed out, `refresh()` asks for the providers again, so
  a computer that started offline gets the buttons once the cloud answers.
- No OAuth client id or secret in the app's env for computers
  (`GOOGLE_DESKTOP_*` and `APPLE_SIGN_IN_MACOS` are gone).

## Traps: signing in on a computer

- **Cancel doesn't cancel a swap in flight:** once the code is being
  swapped, its answer decides (a cancel would leave a session saved
  behind the screen's back). `stop()` checks `finishing`.
- **The journey can't use a browser** (none headless, no Google or Apple
  account): `integration_test/browser_sign_in_desktop_test.dart` plays
  both over HTTP against a local cloud's fake provider, and the cloud's
  pages were looked at in Chromium separately
  (`docs/qa/2026-10-27-browser-sign-in/browser/shots.sh`).
- **A computer's account buttons come from the cloud:** a test or golden
  for a computer seeds `AccountState(browser: true, …)`, and the fake
  repository's `browserSignIn` makes Apple and Google wait for
  `cancelSignIn` or `hold`.

## Stripe Checkout on a computer

ADR 0110, `contracts/purchases.md` → Stripe. Phones keep their store and
never link out to buy (store rules).

- **The store:** `PlatformCaps.stripeCheckout` (computers, with plugins)
  picks `StripePlanPurchases` (`features/plans/data/`), a `PlanPurchases`
  that sells `StripeCatalogue` (`plan_products.dart`) and is also a
  `BrowserCheckout` (`domain/browser_checkout.dart`): it opens pages with
  `Links.openExternal` and reports the app coming back (`returns`).
- **Buying:** `PlansCubit.buy` asks `PlansRepository.stripeCheckout`,
  opens the URL, then sets `PlansState.checkout` ("Finish in your
  browser", `CheckoutWaitCard`, on the Plus screen and Get more). It
  asks the cloud again on each return:
  - `camstead://plans` (mycamstead.com/plus/done's "Open Camstead"):
    at once, then after 1, 2, 3 and 5 s while Stripe's webhook reaches
    the cloud;
  - `camstead://plans?checkout=canceled` (/plus/canceled): once, then
    stops waiting;
  - the window regaining focus (Flutter reports it as `resumed`): once.
  `checkoutLanded` decides it went through (a Stripe Plus that renews,
  Lifetime Plus, the Extra relay size, more top-ups); then `purchased`.
  Refresh (⌘R or Ctrl+R) asks now; Cancel stops waiting.
- **Errors:** `plan_elsewhere` → the "Renews in the App Store" sheet
  (from the entitlements' `store`); `conflict` → "You have this already"
  with Manage; 502, 404 or 400 → "Not sold here"; a recording tier never
  reaches the cloud (`notSold`).
- **Manage** opens `stripePortal()`. It shows when
  `Entitlements.stripeCustomer` is true (`store == stripe` included) or a
  Checkout completed this session; the portal's 404 hides it (`noPortal`)
  until another account signs in. The free-month badge on Plus follows
  `Entitlements.trialEligible`.
- **Restore is Refresh** on a computer (`restore()` calls `refresh()`).
- **Phones with a Stripe plan:** the status card as for any store, the
  footnote "Change or cancel on your computer.", no link, and no Switch
  (`PlansState.renewsElsewhere`: it would pay twice). The same holds
  for Plus from the App Store or Play on a computer.
- **Deleting the account** while a Stripe plan renews: the sheet says to
  cancel it first (`accountDeleteRenews`).

## Traps: Stripe Checkout

- **Prices come from `GET /v1/plans/stripe/prices`, with `StripeCatalogue.usCents`
  as fallback:** the cloud caches active Stripe Prices by `lookup_key` for
  10 minutes; when Stripe isn't configured (`502`) or on a self-hosted
  helper (`404`), `StripePlanPurchases` falls back to `StripeCatalogue`.
  `test/features/plans/stripe_purchases_test.dart` keeps `StripeCatalogue`
  equal to `contracts/purchases.md` → Products in Stripe; Checkout shows the
  real price with its tax.
- **A link while Plus shows doesn't push a second Plus:**
  `IncomingLinks` opens routes through `openRoute` (skips the page on
  top) and also puts every link on `taken`, which `StripePlanPurchases`
  listens to. It reads `IncomingLinks` from GetIt only when a Checkout
  or the portal first opens (bootstrap registers it after the modules).
- **Spinners never settle:** a test or golden with `busy` or `checkout`
  set pumps frames (`precacheThenPump`), not `pumpAndSettle`.
- **The journey plays the browser** (`integration_test/
  stripe_desktop_test.dart`): headless there is none, so it opens the
  fake's page over HTTP and hands `camstead://plans` to the running app
  by starting the app's own binary again (D-Bus, as the desktop's URL
  handler would). How to run it: `docs/qa/2026-10-26-stripe-app/README.md`.

## Traps: cloud recording

- **A plan change reaches the hub in one place:** `HubPlanSync`
  (`features/plans/data/`) watches `PlansCubit`'s entitlements and calls
  `refreshCloudRecording()` on each hub this device owns when
  `Entitlements.hubTerms` differs from what that hub was last told
  (`LocalPrefs.kPlanTold`). A new way to buy needs nothing more than the
  entitlements showing it; don't refresh from a screen. Something new a hub
  acts on goes into `hubTerms`. Linking is the exception: it changes no
  entitlement, so `HubLinkCubit` and `AccountLinkCubit` refresh themselves.
- **The cloud saying "active" doesn't mean recorded:** it lists a camera as
  soon as the plan is paid, whether or not the hub knows. `CloudRecordingState`
  compares it with the hub's own state (`outOfStep`, `waiting`, `late`); off
  in the demo, whose cloud and hub never meet (`checksHub`).
- **Clip keys stay in the hub's memory only** (ADR 0035). `PhoneHubKeys`
  sends them when the hub inside the app becomes the active hub and on
  every `PhoneHub.started` (revive, Use as hub). A cloud clip that still
  answers `409 needs_key` makes `CloudClipsCubit` send them once more
  before it asks for the recovery code or a key file.
