# Agent Guide — `app/` (Flutter)

The app: iOS and Android, and macOS, Windows and Linux as clients and as the
hub (ADR 0109). Read the root `AGENTS.md` first: its rules, Definition of done
and commands apply here. Then `contracts/hub-api.md` (the API this app codes
against). The design system and themes follow ADR 0004
(`docs/decisions/0004-app-design-system.md`).

This file is what most app tasks need. The rest is in `app/agent-notes/`
(index at the end). **Before changing an area, read its note's sections
for your change**: list them with `grep -n '^## ' app/agent-notes/<note>.md`
and Read those line ranges. Read the whole note when the change spans the
area or you can't tell which sections apply.

## Commands

From `app/`, inside the root's `nix develop`: `make` targets or
`fvm flutter …` (Flutter 3.47.5, `.fvmrc`), never bare `flutter`.

| Goal | Command |
|---|---|
| l10n + codegen + analyze + every test (goldens included) | `make check` |
| Regenerate goldens (open the PNGs before committing) | `make goldens` |
| Themes from `tool/generate_themes.dart` (refuses failing contrast) | `make themes` |
| Demo pictures and clips (`assets/demo`, needs ffmpeg) | `make demo-assets` |
| Run on the emulator | `make run` (`DEVICE=emulator-5556`) |
| Demo journey on the emulator | `make e2e-android` |
| QA screenshots (3 themes) | `make screenshots SHOT_OUT=…` (another journey: `SHOT_TARGET=integration_test/<x>_shots_test.dart`) |
| Debug APK | `make apk` |
| The hub library (before phone builds, after any `hub/` change) | `make native` (`tool/build_native.sh ios` on a Mac); computers: `tool/build_native.sh linux`, `windows`, `macos` (builds-and-release.md "The hub library") |
| The desktop downloads (DMG on a Mac, installer on a Windows PC, AppImage on Linux; nothing uploads) | `release/desktop.sh linux`, `macos`, `windows`, `sums` (`release/README.md`) |

Journeys against a real hub, a cloud or the test camera, and the iOS
Simulator: `app/agent-notes/testing.md` "Journeys". Store builds:
`app/agent-notes/builds-and-release.md` "Store builds".

- **Format only the files you changed, by name** (`fvm dart format
  <file>`): `make check` doesn't check formatting, and the tree isn't all
  formatted (`dart format lib test` rewrote 10 files nobody had touched).
  `git checkout --` the rest if a wider run touched them.
- `env/local.json` is created from `env/local.example.json` by `make env`
  (`CAMSTEAD_ENV`, `DEV_MENU`, `DEMO_LIVE_EVENTS`). Nothing secret goes in
  it. `env/prod.example.json` is the store build: the prod cloud for
  remote access, push and the account (`CLOUD_URL`), with the dev menu off.
  Without `CLOUD_URL`, Settings → Account is hidden. The Google OAuth
  client ids default to the real ones (`Env.fromDefines`,
  `docs/SECRETS.md`).

## Patterns

- **DI**: get_it. `registerCore` (core) then `registerFeatureModules`.
  Tests pass `CoreOverrides` (memory DB and secrets, fixed clock, fake demo
  hub…). Per-hub cubits are `registerFactoryParam<Cubit, HubRepository,
  void>`; screens build them inside `ActiveHubBuilder`, which rebuilds
  everything when the user switches hub or enters/leaves demo mode.
- **State**: Cubits, immutable Equatable states with `copyWith`;
  `isClosed` after every await; one-shot UI effects as `effect` +
  `effectId` (`listenWhen: (a, b) => a.effectId != b.effectId`). The next
  `copyWith` clears `effect` (`copyWith(keepEffect: true)` keeps it).
  Screens create a cubit in `BlocProvider(create:)` and load it there, so
  the listener is mounted before any answer (tests:
  `app/agent-notes/testing.md` "Traps: cubit tests").
- **Network**: every hub call returns `Result<T>` (`Ok`/`Err(AppFailure)`),
  never throws. `failureText(l10n, failure)` words it; `showFailure`
  toasts it. **Never replay mutations after a lost response.** Only read
  calls retry on another LAN address or remote route. A timed-out
  trim/PTZ/pairing request may already have run. The remote adapter sends
  no bearer token.
- **Security**: `pinnedHttpClient(pin)` trusts no root CA and accepts only
  a certificate whose base64url(SHA-256(DER)) equals the pin, so the
  handshake fails before a request (or token) is sent. The same client
  backs dio and the WebSocket. Tokens and the Ed25519 seed live in
  `SecretStore` (flutter_secure_storage); `Log.redact` strips tokens, codes
  and passwords.
- **Time**: inject `Clock` (`GetIt.I<AppClock>()`); never `DateTime.now()`
  in lib.
- **Strings**: only from `context.l10n`; keys start with the feature name
  (core: `app`/`nav`/`common`/`error`/`offline`/`dev`/`time`/`kind`/`mode`/
  `link`/`gallery`). The legal name lives in `core/legal/legal.dart`. A
  fragment's keys start with its own name (`tool/merge_arb.dart`):
  `brand_presets_en.arb` takes only `brandPresets…` keys, so an `error…` or
  `cameras…` string for that feature still goes there under
  `brandPresets…`; `make l10n` refuses anything else.

## Design system rules

- Colors, gradients, radii, text styles: `context.cs` only (`CsTokens`).
  No hex, no `TextStyle(fontSize:)` from scratch, no `Colors.*` except
  `transparent`.
- Durations and curves: `CsMotion` / `CsSprings`. Reduce motion (system or
  Settings → Motion) makes every animation a 150 ms cross-fade: components
  check `CsMotion.reduce(context)`.
- Spacing on the 4-pt grid (`CsSpace`); page padding through
  `CsLayout.inset`.
- Tablets, foldables and desktop windows (ADR 0108): breakpoints
  (`CsWindow`), the rail, two panes (`CsListDetail` for a tab that opens
  one item of a list), hover, focus and keys: `app/agent-notes/layout.md`
  "Adaptive layout: breakpoints, panes and keys". Key screens get a
  `wideGolden` too.
- Themes are data: edit `tool/generate_themes.dart`, run `make themes`. It
  checks every rule in `contrastRules` (text 4.5, icons/live dot 3.0) and
  that the defaults' primary is teal; nothing is written while one fails.
- Components: CsButton, CsCircleButton, CsCard, CsChip, CsSegmented,
  CsSheet / showCsSheet / showCsConfirm / showCsTextSheet, CsToast,
  CsEmptyState, CsSkeleton / CsShimmer, CsSpinner (a wait with no shape),
  CsLiveBadge, CsActivityBadge, CsClipBadge, CsPop, CsEntrance, CsHoldButton, CsGroup / CsRow /
  CsSwitchRow, CsTickGrid (rows of ticks, a column a mode),
  CsSectionHeader, CsFootnote, CsNotice (the read-only line at the top of
  a settings page). Gallery: dev menu (7 taps on the version in Settings →
  About).
- Copy: root rule 4's limits (`docs/qa/2026-10-18-copy-pass`):
  - No semicolons, parentheticals, "Note:" or exclamation marks, and no
    helper that repeats its title. "·" only between two short values.
  - No dashes in UI text. Ranges go through `commonRange` ("8:00 to
    17:00", "Mon to Fri"); an empty value is `commonNotSet` or its row is
    left out; `joinDot` drops empty parts and placeholders ("-", "N/A").
  - In Phone only (`phoneOnlyActive()`) the hub is this phone: a string
    that names the hub gets a `…Phone` variant or words true in both
    modes. `test/features/phone_only_copy_test.dart` scans the main
    screens for "hub".
- At 2× text: give any fixed step room to grow (it scrolls,
  `SingleChildScrollView`); in a card with a headline and a helper, put
  the button under the words; `CsSegmented` wraps a label it can't fit
  ("Timelin/e", so History's segment is "Day"): check the 2× goldens.
- Stable `Key('<feature>.<thing>')` on interactive widgets (tests use them).
- Every screen: a golden in Lagoon, Lagoon Night and Sunrise at 1× and 2×
  text.

## Traps

Each area's traps are under `## Traps: <area>` in its note
(`grep -rn '^## Traps' app/agent-notes/`). By symptom:

- the joystick keeps turning or the page scrolls under it, a frozen
  picture, `RtpTransceiver has been disposed`, HD or H.265, a History row
  → `live-and-history.md`;
- "Couldn't resolve native function", a phone build stopped by the build
  hook, an ABI without the hub, Gradle or the read-only SDK, CocoaPods'
  Ruby, a Mac's project files, Xcode signing or export, icons →
  `builds-and-release.md`;
- "Can't reach your hub" in Phone only, Use as hub after a reboot, a hub
  in UTC, the phone's Wi-Fi name or network changes, a computer as the
  hub (the tray, the window at login or on close, a Mac's window that
  never shows) → `phone-hub.md`;
- no UnifiedPush or FCM alert, a notification action that does nothing,
  X25519 test keys, emulator geofences → `connection-and-push.md`;
- a test that hangs for 10 minutes, goldens that change with the zone,
  journey taps that do nothing, a stuck alert over iOS Simulator
  screenshots, `Slider` or painter semantics, black screenshots, "No space
  left on device", reading a phone's logs → `testing.md`;
- a sign-in linking accounts, Google or Apple on a computer (the
  browser and the loopback listener), StoreKit or Play purchases, Stripe
  Checkout on a computer,
  `Camstead.storekit`, clip keys → `account-and-cloud.md`;
- Add camera presets and NVR channels, the BLE Wi-Fi setup, a Camera
  settings row, a role's 403 → `cameras-and-settings.md`;
- a Linux link that can't find libfontconfig, a headless Linux app with
  no first frame, the Linux keyring, NASM on Windows, goldens off Linux,
  a Mac's screen over SSH, the macOS keychain → `builds-and-release.md`
  "Traps: desktop builds".
- **A platform check** is a `PlatformCaps` getter, never `Platform.is*`
  (`layout.md` "Desktop: platforms and windows").

## Index of app/agent-notes/

Code and docs cite `app/AGENTS.md` "Design system" and "Traps", both
above; any other cited title is a `## ` heading here or in a note:
`grep -rn '^## <title>' app/AGENTS.md app/agent-notes/`.

| Note | Read before working on |
|---|---|
| `layout.md` | where something lives: `lib/core/`, every feature folder, assets, tests; the adaptive layout (breakpoints, panes, keys); the iPhone Duo and phones on their side; computers (PlatformCaps, the window, the menu bar) |
| `phone-hub.md` | Phone only and Use as hub: the hub inside the app, its key, the phone's network; the desktop hub (tray, login item, Pair a phone) |
| `live-and-history.md` | the camera grid, live view (WebRTC, PTZ, manual recording, privacy mode), the live grid, clips, History |
| `connection-and-push.md` | reaching a hub (the helper, the remote session, the socket), presence and geofences, alerts and push, a computer's alerts |
| `cameras-and-settings.md` | Add camera (presets, channels, Wi-Fi setup), Camera settings pages, automations, roles |
| `account-and-cloud.md` | the account, homes and restore, plans and store purchases, cloud recording's keys |
| `testing.md` | widget, golden, cubit and integration tests; journey commands; emulators, iPhones and the iOS Simulator |
| `builds-and-release.md` | FVM, the hub library, Gradle and Xcode, held-back packages, store builds, the app icon and signing; desktop builds (Linux, macOS, Windows) |

## Keeping these notes useful

Put new knowledge, traps included, in the area's note (or a new note added
to the index), not here: this file is loaded into every app session.
Agents read a note by section, so each `## ` section stands alone: put a
rule in the section it governs, and point to another section rather than
relying on the note's top. Write the rule, the reason in a few words, the
paths and the command; leave out the story of how it was found. Keep `## `
titles stable: code and docs cite them.
