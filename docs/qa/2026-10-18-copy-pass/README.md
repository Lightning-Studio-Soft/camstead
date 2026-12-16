# Copy pass, 2026-10-18

The owner, on iOS build 15 in Phone only (no hub): after Secure, the app
said "Only the hub knows its password". This pass makes every screen say
what's true in Phone only, takes the dashes out of the UI, and shortens the
copy.

## Rules applied

- **Mode-correct words.** In Phone only (`phoneOnlyActive()`), the hub is
  this app on this phone: lines say "this phone" or use a word true in both
  modes ("Camstead needs it"). On a real hub, and with Use as hub, nothing
  says "this phone" that isn't about the phone itself. Only lines that offer
  a hub or say what needs one name a hub in Phone only
  (`test/features/phone_only_copy_test.dart` scans six screens for it).
- **The Phone only trade-off, at the decision.** The Secure card adds one
  line in Phone only: "Deleting the app means resetting the camera".
- **No dashes.** No "—", "–", "--" or "---" in UI text. Ranges say "to"
  (`commonRange`: "8:00 to 17:00", "Mon to Fri"). An empty value reads
  "Not set" (`commonNotSet`) or its row is left out. `joinDot` drops empty
  parts and a camera's placeholders ("-", "—", "N/A").
- **Copy rules** (AGENTS.md rule 4): headlines up to 5 words, buttons up to
  2, helpers one line (about 45 characters beside an icon at 1×, checked in
  the goldens). No semicolons, no parentheticals, no "Note:" or "Tip:", no
  exclamation marks, no helper that repeats its title.
- **"·"** stays only between two short status values ("Live · HD",
  "This phone is full · Saved"). "Garage saw Person · 5 min" became
  "Garage saw Person in the last 5 min".
- **Terms:** Phone only, hub, the camera's card, cloud recording, Plus,
  relay, Home/Away, 24/7 (plans said "around the clock", the plan builder
  "24/7").
- **Kept:** ARB keys (values and a few `@` descriptions changed), prices,
  what needs a hub, what's lost.

## How many strings changed

2,113 strings in 41 fragments before, 2,128 after.

- **93 values changed.**
- **15 keys added:** 13 Phone only variants and two core helpers
  (`commonRange`, `commonNotSet`).

The full list is `git diff` of `app/lib/l10n/fragments/`.

## The 30 most important changes

| # | Key | Before | After |
|---|---|---|---|
| 1 | `adminSecuredNotePhone` (new) | Only the hub knows its password | Only this phone knows its password |
| 2 | `adminSecurePhoneNote` (new) | none | Deleting the app means resetting the camera |
| 3 | `adminSecuredNote` | Only the hub knows its password | Only your hub knows its password |
| 4 | `adminSecureFailed` | The camera kept its password | Couldn't set a new password |
| 5 | `adminHubLoginPhone` (new) | The hub signs in with it | This phone signs in with it |
| 6 | `adminResetConfirm2Phone` (new) | Remove it from the hub? | Remove it from this phone? |
| 7 | `adminResetConfirm2Helper` | It leaves the hub, with its clips | Its clips and history go too |
| 8 | `adminNeeded` | The hub needs it | Camstead needs it |
| 9 | `adminMoveHelper` | The hub follows it to its new address | Camstead follows it to the new address |
| 10 | `adminCantFollow` | The hub couldn't find it there | Couldn't find it at that address |
| 11 | `adminClockSynced` | Clock set from the hub | Clock synced |
| 12 | `timeP2pSyncPhone` (new) | Cameras follow the hub | Cameras follow this phone |
| 13 | `timeP2pFollowsPhone` (new) | Follows your hub's time zone | Follows this phone's time zone |
| 14 | `settingsHub` in Phone only (code) | Hub (page title) | This phone (as Settings calls it) |
| 15 | `clipAudioStoppedDiskPhone` (new) | The hub's disk is full · Saved | This phone is full · Saved |
| 16 | `automationsActionMqttOff` in Phone only (code) | The hub has no MQTT bridge | Needs a hub at home |
| 17 | `lockForgotTitle` | Remove your hubs? | Start over? |
| 18 | `lockForgotHelperPhone` (new) | Remove this phone's hubs to unlock. | You'll set up Phone only again. |
| 19 | `plansEndsLocal` | Nothing on your hub is lost | Your cameras and clips stay |
| 20 | `plansInfoRelayDirect` | Straight from your hub | Direct when it can |
| 21 | `adminTimeChanged` (and 7 more) | Changed elsewhere; reloaded | Changed elsewhere. Showing the latest |
| 22 | `adminPasswordProblem` | 6-31 characters, no spaces | 6 to 31 characters, no spaces |
| 23 | `settingsHomeAwayRange` | 9:00 AM – 5:30 PM | 9:00 AM to 5:30 PM |
| 24 | `automationsActionSirenHint` | Loud: sounds the siren. Tests skip it. | Loud. Tests never sound it |
| 25 | `plansRecordingTypical` | For a typical camera; yours is priced when you set it up | Typical prices. Yours depends on your setup |
| 26 | `cloudRecordingKeysCodeHelper` | It opens your keys on a new phone. We can't. | Only this code opens your keys on a new phone |
| 27 | `lockOfferHelperBiometric` | Face ID or a PIN to open it, so only you see your cameras | Face ID or a PIN keeps your cameras private |
| 28 | `pairingFeaturePrivate` | Video never leaves home | Recordings on your own storage |
| 29 | `settingsPhoneForgetHelper` | Cameras, passwords and clips on this phone are deleted. | Deletes this phone's cameras, passwords and clips |
| 30 | `camerasNameOptional` | Name (optional) | Optional name |

## Dash fixes

| Where | Before | After |
|---|---|---|
| Network → DNS, empty (`network_screen.dart`) | — | Not set |
| Firmware → Version, none reported (`firmware_screen.dart`) | — | row left out, like Build and Hardware |
| A camera's own settings, empty or "-" (`cameraSettingValue`) | the raw value | Not set |
| Model and address lines (`joinDot`, Add camera's channels) | "-" or an empty part | left out |
| History → Day gaps (`timeline_view.dart`) | 3:12 AM–3:20 AM | 3:12 AM to 3:20 AM |
| Home & Away days (`schedule_labels.dart`) | Mon–Thu | Mon to Thu |
| `historyTrimRange`, `settingsHomeAwayRange` | {start} – {end} | {start} to {end} |
| `settingsControlsRange`, `detectionPeriodRange` | {min}–{max} | {min} to {max} |
| `detectionSizeRange` | {min}–{max} % | {min} to {max} % |
| `adminPasswordProblem`, `adminPortProblem` | 6-31, 1-65535 | 6 to 31, 1 to 65535 |

The hub sends codes, not words, for its errors (`failureText`), so no hub
change was needed.

## Unsure

- **`settingsLocationDisclosureBody`** is still a sentence of 95
  characters: it is Google Play's prominent disclosure, and its wording
  (what, why, in the background) is what Play reviews.
- **`settingsVersionValue`** keeps "Version 0.1.0 (15)": the build number
  in parentheses is the platforms' own format.
- **Welcome's claims** ("No subscription needed." and "Private by design"): "Video never leaves home" wasn't true of live view
  away from home or of cloud recording, so it became "Recordings on your
  own storage". "No cloud. No subscription." became "No account or
  subscription needed."
- **`adminSecureWhy`** (decided 2026-10-18: "No password: open to your Wi-Fi") was "No password: anyone at home can sign in".
  "Anyone on your Wi-Fi" is more exact but wrapped a word at 1×.
- **`lockForgotHelper`** ("You'll pair your hubs again.") and its Phone
  only line assume a rejoin keeps the cameras, as `forgetAll` only forgets
  the pairings.
- **`settingsActivityHubRenamedPhone`** says "Changed the name": in Phone
  only that's the name on top of Cameras.

## Screenshots

Golden renders (`app/test/goldens/goldens/linux/`), Lagoon, Lagoon Night and
Sunrise at 1× and 2× text, 390 × 844 dp, demo data, `make goldens` with
`TZ=America/New_York`.

| # | Screen | File |
|---|---|---|
| 1 | Add camera, done: Secure offered, with a hub | [01_secure_offer_hub.png](01_secure_offer_hub.png) |
| 2 | The same after Secure: "Only your hub knows its password" | [02_secured_hub.png](02_secured_hub.png) |
| 3 | Add camera, done, Phone only: the trade-off line | [03_secure_offer_phone_only.png](03_secure_offer_phone_only.png) |
| 4 | The same after Secure: "Only this phone knows its password" | [04_secured_phone_only.png](04_secured_phone_only.png) |
| 5 | Camera settings → Users, secured, with a hub | [05_users_secured_hub.png](05_users_secured_hub.png) |
| 6 | Users, Phone only, before Secure | [06_users_offer_phone_only.png](06_users_offer_phone_only.png) |
| 7 | Users, Phone only, secured | [07_users_secured_phone_only.png](07_users_secured_phone_only.png) |
| 8 | Settings → This phone (titled "This phone", no longer "Hub") | [08_this_phone.png](08_this_phone.png) |
| 9 | Network: "Camstead needs it", the shorter UPnP line | [09_network.png](09_network.png) |
| 10 | Home & Away: ranges in words | [10_home_away_ranges.png](10_home_away_ranges.png) |

## Goldens and store screenshots

- **New goldens (6):** `add_camera_secure_phone`, `add_camera_secured`,
  `add_camera_secured_phone`, `admin_users_phone`, `admin_users_secured`,
  `admin_users_secured_phone`.
- **Changed goldens (56):** every screen whose words changed.
- **Store screenshots (2):** `03_phone_04_home_away.png` (ranges) and
  `03_phone_06_welcome.png` (Welcome's lines) in
  `docs/qa/2026-10-13-store-listing/`. The other four came back
  byte-identical. Play's listing keeps the old images until the owner
  uploads these (`cloud/infra/stores/play_listing_images.sh`).
- **Layout fix:** Add camera's done step scrolls now. At 2× text the
  Secure card, with the Phone only line, ran past the screen.

## Tests

- `test/features/phone_only_copy_test.dart`: Settings, Settings → This
  phone, Camera settings, Users, Add camera's done step and Add step,
  rendered in Phone only; no line names a hub except the offers of one.
- `test/features/admin/admin_screens_test.dart`: the Secure flow on Users
  and after adding a camera, with a hub ("Only your hub knows its
  password", no trade-off line) and in Phone only (the trade-off line,
  then "Only this phone knows its password", no "hub" on screen).
- `cd app && make check`: `No issues found!`, `All tests passed!` (1,803).

## Build 16 on the iOS Simulator

iOS 0.1.0 (16) from 0233f74, on the Mac's "Camstead QA" Simulator (iOS 27,
Xcode 27.1, 402 × 874 pt), a fresh install for each journey, before the
upload. The test camera no longer takes its factory login (they tapped
Secure on build 15), so this check used no camera.

| Journey | Result |
|---|---|
| `phone_only_first_run_test.dart` (new): Phone only, Add camera, Back | 1 passed: Welcome again, the hub inside the app erased; again a second time |
| `demo_journey_test.dart` | 1 passed |
| `roles_test.dart` | 6 passed (owner, admin, member, viewer, guest, guest outside hours) |
| `features_test.dart` | 8 passed |

Every shot was read with Vision (the Mac's text recognition): no "hub
knows", no "—", no " -- ". Frames and logs stay in the gitignored
`docs/qa/2026-10-17-ios-sim/private/b16-0233f74-demo*`.

The first runs failed in the tests, not the app. These journeys hadn't run
since 2026-10-11, and on this phone's height:

- "Try demo" is below the fold on Welcome: `enterDemo` and the shot
  journeys now scroll to it (`tapOn`);
- the roles journey scrolled to Snapshot, past the video, so the talk
  button on the video wasn't built: it checks talk and sound at the top
  now (a probe found `live.talk` there for the owner);
- Settings → Cameras opens the camera's settings since 8ecf65c: rename
  through `cameraSettings.name`, and check Picture and video
  (`cameraSettings.display`);
- Share leaves the snapshot sheet open (only a saved Download closes it):
  the features journey closes it before Back.
