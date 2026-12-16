# Google Play store listing graphics, draft (2026-10-13)

Drafts for the owner's review. Nothing here has been uploaded to a store
or the website. Every picture is demo mode or the app's own icon, so no
real home and no camera footage (AGENTS.md rule 11). The theme is Lagoon,
the default teal one.

| # | Asset | File | Size |
|---|---|---|---|
| 1 | App icon | `01_icon_512.png` | 512 × 512, 32-bit PNG (RGBA), 54 KB |
| 2 | Feature graphic | `02_feature_graphic.png` | 1024 × 500, 24-bit PNG (no alpha), 136 KB |
| 3 | Phone: Cameras (Home mode, Outside / Indoors sections) | `03_phone_01_cameras.png` | 1080 × 1920, 24-bit PNG, 393 KB |
| 4 | Phone: live view (Living Room: LIVE, HD, record, joystick, snapshot, siren) | `03_phone_02_live.png` | 1080 × 1920, 24-bit PNG, 359 KB |
| 5 | Phone: History (clips and events, filters) | `03_phone_03_history.png` | 1080 × 1920, 24-bit PNG, 364 KB |
| 6 | Phone: Settings → Home & Away (presence, household, schedule) | `03_phone_04_home_away.png` | 1080 × 1920, 24-bit PNG, 190 KB |
| 7 | Phone: Settings → Camstead Plus (free account, the plans) | `03_phone_05_plus.png` | 1080 × 1920, 24-bit PNG, 215 KB |
| 8 | Phone: Welcome (Pair hub, Phone only, Try demo) | `03_phone_06_welcome.png` | 1080 × 1920, 24-bit PNG, 286 KB |

Play's limits, all met: icon 512 × 512 32-bit PNG up to 1 MB; feature
graphic 1024 × 500 JPEG or 24-bit PNG; 2 to 8 phone screenshots, JPEG or
24-bit PNG, 320 to 3840 px, at most 2:1 (these are 9:16, 1080 px wide).

## How they were made

**Icon (1)** is the launcher icon's source, `app/assets/icon/icon.png`
(1024 px, the glyph on the Lagoon gradient), scaled to 512 px. It is not
redrawn. It stays full-bleed and square because Play rounds the corners
itself.

**Feature graphic (2)** is `feature_graphic.svg`: Lagoon's primary
`#0B7A72` fading to `#053F3B`, rings like the Welcome hero, "Camstead"
in Plus Jakarta Sans 800 and the App Store subtitle "Your cameras, kept at
home" in Inter 500 (`#CDEEEA`). The text uses the app's own fonts.
`make_graphics.sh` adds the real `icon.png` as a 200 px rounded tile with
a soft shadow.

**Phone screenshots (3 to 8)** were rendered without a device by
`app/test/store/store_shots_test.dart`:
- It builds the whole app (core, every module, the router) the way the
  other whole-app tests do (`test/helpers/test_app.dart`). It taps
  **Try demo** and goes through the screens with real taps.
- The pictures are the drawn demo scenes (`assets/demo`).
- The Plus screen is the one exception: a seeded plans cubit stands in for
  the cloud and the store (a signed-in free account, ADR 0016's US prices
  from `test/features/plans/plans_fakes.dart`, no launch offer). The app
  then pushes `/settings/plus` itself.
- The view is a 411 dp phone at 2.625 (1080 × 1920 px), on Linux with the
  bundled fonts and real shadows. A drawn status bar sits on top: the
  test clock (2026-10-04 20:20 UTC = 4:20 PM in America/New_York) and full
  Wi-Fi, signal and battery. There is no gesture bar.
- The test captures the frame at full resolution and compares it with the
  files here, which are its golden files. `make_graphics.sh` then removes
  the alpha channel, which is opaque, so the pixels stay the same and the
  test still passes.

```bash
# from the repo root
cd app
TZ=America/New_York TMPDIR=$PWD/build/tmp nix develop .. -c \
  fvm flutter test --update-goldens test/store/store_shots_test.dart
cd ..
nix develop .#site -c docs/qa/2026-10-13-store-listing/make_graphics.sh
# check: the same test without --update-goldens passes (6 tests)
```

`TZ` matters: the times on screen are local, like every golden
(`app/Makefile` pins the same zone).

## For the owner to decide

- **Which screenshots, and in what order.** Play shows the first 3 or 4
  before a tap. Suggested order: Cameras, live view, History, Home & Away.
  Plus and Welcome are optional.
- **Captions or not.** These are plain screens. Captioned frames (a
  headline of 5 words or fewer above a smaller screen) would need a second
  render. Say which you want.
- **The "Demo" pill** on Cameras is honest (it is demo mode) but unusual
  in a listing. A render with a fake non-demo hub would hide it.
- **One camera is offline** (Garage, at the bottom of Cameras). That's
  the demo data. Leave it, or crop it out with a different layout.
- **Prices on the Plus screen** ($1.99 a month, 1 month free, $19.99 a
  year, $79.99 Lifetime Plus) are ADR 0016's US prices from a fake store.
  Play shows each buyer their local price, and these may change.
  Consider leaving this screen out of the listing.
- **Welcome is scrolled.** The screen is taller than 9:16, so the top of
  the hero is cut off under the status bar to show every button. Drop it
  if that looks wrong.
- **Status bar time** is 4:20, to match the times in the app, not the
  usual 10:00.
- **Feature graphic style.** This one is deep teal. A light version in
  the website's style (mint gradient, dark text, like `site/src/og.svg`)
  is also possible. If you add a promo video later, Play puts a play
  button in the middle of this graphic.
- **Keep the test?** `app/test/store/store_shots_test.dart` is tagged
  `golden`, so if it's committed:
  - `make check` compares these files;
  - `make goldens` rewrites them (run `make_graphics.sh` after that).
  Leave it out if the listing images shouldn't follow every UI change.
- **Not made:** tablet screenshots, a dark-theme set, a promo video.
