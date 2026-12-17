<!-- The title becomes the squashed commit's: feat(app): …, fix(hub): …, docs: … -->

## What changes, and why

<!-- Closes #123 -->

## How you tested it

<!-- The commands you ran and on what, with the summary line of each `make check`. A camera change
     says which camera it was tested on (brand, model, firmware), or that only fakes were used. -->

- [ ] `make check` passes in every folder I changed (`hub/`, `cloud/`, `app/`, `site/`)
- [ ] `tools/privacy_check.sh --all` passes (no secrets, serials, MAC or IP addresses, real homes)
- [ ] A fix comes with a test that fails without it
- [ ] Screens: golden tests in the default light and dark themes and one other, at 1x and 2x text
- [ ] Wire payloads: `contracts/fixtures/` updated and checked from Rust and Dart
- [ ] The docs say what the code now does
- [ ] Every commit is signed off (`git commit -s`)
- [ ] No maker SDK code, no documents under NDA, no keys or secrets from a maker's app or firmware

## Screenshots

<!-- A change anyone can see: before and after, from demo mode or the goldens, never a real home.
     Drag the pictures here, or run `tools/pr_screenshots.sh <number> --goldens`. Otherwise: None. -->
<!-- screenshots:start -->
<!-- screenshots:end -->
