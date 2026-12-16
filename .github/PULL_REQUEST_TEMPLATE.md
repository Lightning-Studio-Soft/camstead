## Summary

<!-- What does this PR change and why? Link the issue if one exists (e.g. Closes #123). -->

## Areas Touched

- [ ] `hub/` (Rust hub / drivers / media engine)
- [ ] `app/` (Flutter mobile & desktop app)
- [ ] `cloud/` (Self-hosted helper / cloud crates)
- [ ] `contracts/` (Wire specs & cross-language fixtures)
- [ ] `docs/` / `site/`

## Verification

<!-- Paste the summary output of `make check` for every workspace you touched. -->
- [ ] Ran `make check` in every modified workspace (`hub/`, `cloud/`, `app/`)
- [ ] Ran `tools/privacy_check.sh --all` (no secrets, serials, MACs, IPs, or real-home images)
- [ ] Every commit is signed off under the DCO (`git commit -s` -> `Signed-off-by: Name <email>`)
- [ ] If UI changed: updated/verified golden tests (light, dark, and a third theme at 1x and 2x text scale; no hard-coded colors/sizes)
- [ ] If wire payloads changed: updated `contracts/fixtures/` and asserted from both Rust and Dart

### Hardware Testing (if applicable)

<!-- If this touches a camera driver, preset, or media stream, note whether it was tested on real hardware (brand, model, firmware) or against fakes/fixtures. -->

## Never Include

- [ ] This PR has no maker SDK code, no documents under NDA, and no keys or secrets taken from a maker's app or firmware.
