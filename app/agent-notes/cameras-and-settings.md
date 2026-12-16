# Adding cameras, camera settings and roles
Read before working on Add camera (brands, presets, NVR channels, the camera's Wi-Fi setup), the Camera settings pages and their editors, automations, or what each role sees. Where each feature lives: `app/agent-notes/layout.md`; the hub's side of brands: root `agent-notes/brands.md`.

## Traps: adding a camera

- **A sign-in preset's id isn't always its driver's** (`wyze-cloud` →
  `wyze`, ADR 0070): the demo hub's cloud-account path maps it before it
  looks the maker up, or the preset falls through to the RTSP presets.
- **Every override of `HubRepository.setCameraPassword` takes every named
  parameter**: a new one (`makerKey`, ADR 0070) breaks the test fakes
  that override it (`ring_sign_in_test.dart`, `camera_passwords_test.dart`,
  `tuya_test.dart`, `nest_test.dart`, `simplisafe_test.dart`) until they
  pass it on.

- **The demo hub refuses an empty password before it looks at the
  brand**: `FakeHubRepository.addCamera` answers `camera_auth_failed` to
  any request without one, so a brand added with no password (Matter's
  code, SimpliSafe's page) is handled above that check, or its form never
  reaches its next step.
- **Other camera is two taps to a link now** (ADR 0052): journeys that
  paste an RTSP link tap `add.other`, then `add.paste`, then wait for
  `add.rtspMain`. `pick` is async (a fingerprinted device loads the catalog
  first): await it before `tryFactoryLogin` or a test's next check.
- **The demo catalog is a copy** (`core/hub/demo_catalog.dart`): after
  `catalog.json` changes, run `tool/demo_catalog.sh`; camstead-presets'
  tests fail while the copy differs.
- **Only Reolink's preset jumps to its driver's login step**
  (`choosePreset`: `credentials`, user and password, with no setup line).
  Every other driver preset (an `apiKey` one like UniFi Protect, ADR 0056;
  the bridges and LAN protocols, ADR 0074 to 0081) opens the brand's form
  instead, so its setup line shows and its fields have its words; the channel
  picker's adds carry the driver's brand (`forChannel(brand:)`): without it
  the request had neither preset nor brand, and the hub guessed by probing
  and fell back to Reolink (2026-10-19).
- **`choose_channel` is a 409 that carries data, not an error to show.**
  Adding an NVR's or Home Hub's address answers it with the device's
  cameras; `failureFromDio` puts them in `AppFailure.detail`
  (`DeviceChannels`, from `error.device`). Check the code and the detail's
  type before wording a failure (`AddCameraCubit.submit`). The demo hub's
  NVR (`DemoHub.nvrHost`) answers the same way. The NVR's password stays in
  the cubit, never in its state.
- **Don't hang up after the BLE Wi-Fi command** (2026-10-13: the camera
  never joined). Wait for the camera's answer (`ReolinkBleProvisioning`
  waits 45 s, as the reference does). Also, the logger masks anything after
  the word "code" (pairing codes), so `code ${x}` logs as `code ***`; word
  such lines otherwise.
- **A brand fragment's strings** (`brand_presets_en.arb`) take only
  `brandPresets…` keys: `app/AGENTS.md` "Patterns", Strings.
- **On iOS, Matter has no code field** (ADR 0102, App Store guideline
  2.5.17). Apple's MatterSupport sheet starts the pairing, so never add
  a typed or scanned Matter code back for iOS.
  - The cubit decides by `AddCameraCubit.apple`, which is registered on
    iOS only. Tests pass a fake `AppleMatter` for the iOS step and none
    for Android's.
  - The setup code that comes back from the extension (`ApplePending`)
    stays in the add request only, as a typed one did.
  - Never send the add again after `AppleUnknown`: the hub may already
    be commissioning.
  - **In Phone only on iPhone the hub's catalog has no Matter** (the iOS
    library leaves it out, ADR 0102). A test of that step needs a hub
    whose catalog drops Matter, plus `phoneHub: true`: the demo hub
    still lists Matter, so it shows nothing new.
    (`apple_matter_test.dart`'s `_NoMatter`).

- **"Get it ready" lives in the catalog, not in `.arb`.** A brand's steps
  and the maker's page are `ready` in `hub/crates/camstead-presets/catalog.json`
  (with `popular`, the Popular section's order), next to the `setup` lines
  the form already takes from the hub; so a hub and the app say the same,
  and a brand is one entry. The sheet's own words (title, buttons, section
  names) are `brandPresetsReady…` and `brandPresetsPopular` in
  `brand_presets_en.arb`.
  - The sheet sits in `BrandList` (`askReady`), not in the cubit: a test
    that calls `chooseBrand` skips it, a tap on a brand row doesn't (tap
    `add.ready.done`; journeys call `readyUp`). A hub that predates `ready`
    sends none and the row goes straight on.
  - The link shows only when `CatalogReady.guide` is set: an https `url` and
    `high` or `medium`. A `low` brand has no `url`: the hub refuses one
    (its general page is in `notes`) and the app shows no link. Reolink's has none: Camstead
    does that setup, and its button says "Continue".
  - After editing `ready`, run `tool/demo_catalog.sh` (the steps may not hold
    a `$` or a backslash), then `make goldens` for the brand list and the
    sheet. `Catalog::problems` refuses a step over 9 words or with a
    semicolon, a parenthesis or `!`, and a brand with no `ready`, more than six steps and a `low` one with a `url`.
  - The pages were read by search and fetch on 2026-12-04; only the
    `high` ones were checked against the steps. Wyze, UniFi Protect, Amcrest,
    Swann, Annke, Lorex, Hanwha, Imou, Aqara, Yi and the brands outside the
    top 25 have steps from the catalog's own `setup` text: check them against
    the maker's page before relying on them.
- **"ONVIF" and "RTSP" aren't brands in the catalog**: `BrandList._generic`
  adds rows for them to a search (`add.generic.onvif` asks for the address,
  as "Or type its address"; `add.generic.rtsp` is Paste link). A new
  protocol-only entry goes there, not in `catalog.json`.
- **A discovered preset reaches the login form** as
  `AddCameraState.foundPreset` (an ONVIF camera's, ADR 0052). Tapo's camera
  lines (`cameraAccount`) start with an empty user (admin never works), the
  Camera Account hint and Show how (the brand's `ready` steps).

## Traps: camera settings pages

- **Camera settings: hide what a camera hasn't got, explain what needs a
  hub** (2026-10-17, `docs/qa/2026-10-17-settings-ux`).
  - The page is sections, each a builder on `_Section`. A row goes in with
    `addIf(has: …)`: a missing row is counted for the one quiet line at the
    end, and never listed.
  - Rows that need a hub in Phone only, or that the hub does for the
    camera, stay with their one line (`showNeedsHub`).
  - A row left out for the role or the build isn't counted as missing: use
    `add`, guarded by an `if`.
  - Pages a camera reaches only by link follow the same rule (Pan and
    tilt). A section that failed to load says so with Retry, never "not on
    this camera".
- **Settings → Cameras → Camera settings exposes allowlisted controls with
  ranges from the camera.** Group cubits are keyed by camera and section so
  moving between groups cannot retain the previous form. After a failed
  write, reload to learn what actually changed; never replay it. Units
  belong on numeric values and choices. Who may: "Traps: roles and
  permissions".
- **A masked camera field is handed back unchanged by its text sheet**
  (2026-10-17): the sheet opens with what the camera shows (`ca**ra@…`),
  and the same text back means "keep it" (`CameraEmailCubit.setUsername`,
  `setRecipient`); only a different text or `''` is sent. Passwords open
  empty and are write-only.
- **A page that shows a hub's ongoing work reads it again** (2026-10-17).
  Time lapse and Record to the hub loaded once, so a time lapse said
  "Waiting for video · 0 frames" while it took frames, and 24/7 said
  "Waiting for the schedule" while it recorded: a save's answer can predate
  the change (the hub's recorder takes the plan a moment later).
  `TimelapseCubit` and `HubRecordingCubit` take `refreshEvery` (5 s from
  their modules, none in tests unless asked) and read again while one runs.
- **A painted grid must keep its own copy while the finger moves**
  (2026-10-17, the siren's week): a stroke's pointer events can arrive
  before the parent rebuilds, so painting from `widget.hours` dropped all
  but the last cell, and a fast stroke skipped the cells between events.
  `WeekGrid` keeps the hours it painted and fills every cell along the
  stroke.
- **A Settings or Camera settings row far down isn't in their goldens**
  (2026-10-17): the settings golden has no active hub (no role, so no owner
  rows), and Camera settings' list builds lazily at 844 px, so a block
  added near the bottom changes neither. Check new rows in their own widget
  test (`automations_screens_test.dart`) instead of trusting the unchanged
  goldens (the Time lapse row has one).
- **An automation's step is a `StepAction`, not an `Action`**
  (2026-10-17): Flutter's widgets library exports `Action` (shortcuts and
  intents), so a DTO named `Action` clashes in every screen that imports
  material. `automation_dto.dart` uses `StepAction` and
  `AutomationTrigger`.

## Tune this camera (ADR 0123)

`/camera/:id/tune`, `features/detection/`: `TuneCubit` holds each step's
answer until it is confirmed; a step confirmed without a change writes
nothing. Pictures: `docs/qa/2026-12-15-ai-tune/`.

- **The area is for the kinds picked** (2026-12-15): chips over the picture, all picked at first, at least one always.
  Each kind has its own draft (`TuneState.areas`). The picture shows the
  picked kinds' union (`shownArea`), and a stroke, All or Clear changes each
  picked kind's own area, so what wasn't painted stays as it was for each.
  Only kinds whose draft changed are written. One zone (a camera with one
  kind, or the hub's) shows no chips.
- **A kind erased until nothing is left** blocks Save ("No area yet: Pets"):
  it would never be seen. Switching a kind off is the step before.
- **The hub's path has no kinds step** (it sees motion only), unless Cloud AI
  describes this camera: then the step asks only that. Saving there also
  turns the hub's motion zone on.
- **A failed write isn't sent again by itself:** the guide reloads the
  camera's settings and keeps the answer on the screen. On the area, one kind
  refused doesn't stop the others, the toast names it, and Save then sends
  only it. Out of reach (`TuneCubit._forAll`), the rest aren't tried.
- **Tuned and dismissed dates are this device's** (`TuneLog` in
  `LocalPrefs`), so another phone can still show the busy row or no result.
- **Event counts come from `GET /v1/events/counts`.** Demo mode's are fixed in
  `core/hub/demo_counts.dart` and higher than its History shows.

## Traps: roles and permissions

- **Camera settings are for owners and admins** (`role.manages`; the hub
  agrees).
  The camera page's Cloud and Alerts tiles split differently (Cloud: the
  owner with an account; Alerts: any role, it is per phone):
  `live-and-history.md` "Traps: the live grid and camera tiles".
- **Viewers and guests get `403` for Home/Away, the light and manual
  recording.** Screens check `role.controls` before fetching them, not
  after a failure.
- **A phone's default permissions don't say History is off everywhere**
  (2026-10-18, ADR 0046): with the default both on and every camera it sees
  having its own without history, `historyAnywhere` is still true. History
  asks and shows the hub's `history_off`; the demo hub answers the same (it
  checks the cameras it sees), and History reloads when a camera's own
  change (`_loadedWith`).
- Demo journeys for every role: `app/agent-notes/testing.md` "Traps:
  integration journeys".
