# Patched dependencies

Each folder is a crate from crates.io, patched for Camstead and used through
`[patch.crates-io]` in `hub/Cargo.toml`. Every change is marked with a
`// Camstead (hub/vendor/README.md)` comment. Drop the copy once a release
upstream has the fix.

## `nix` 0.31.3 (MIT, `nix/LICENSE`)

Why it's patched: rs-matter (Matter cameras, ADR 0063) turns on nix's `net`
feature. Two of its items are under `cfg(apple_targets)`, which covers
macOS, iOS, tvOS and watchOS:
- `sockopt::UtunIfname`;
- `SockProtocol::KextControl`.

Both use `libc::SYSPROTO_CONTROL` (and the first `libc::UTUN_OPT_IFNAME`),
which libc 0.2.191 defines for macOS only. So the hub inside the iPhone app
(`camstead-embed` for `aarch64-apple-ios`) failed to build (2026-10-22).

The patch: both items are under `cfg(target_os = "macos")`, and so are
`GetCString` and the `CString` import, which only `UtunIfname` uses (nix
denies unused code, and a path dependency's lints aren't capped). Nothing
else changed. Camstead uses none of them.

Since 2026-10-25 the iOS library has no Matter (ADR 0102).
`camstead-matter` is a `cfg(not(target_os = "ios"))` dependency of
`camstead-embed` and `camstead-hub`, so no iOS build compiles rs-matter.
App Store guideline 2.5.17 wants any Matter component in an iOS app,
other than Apple's SDK, certified by the CSA.
- iOS still builds this nix, through object_store (`camstead-hub`'s
  cloud recording), but without `net`, so the two patched items aren't
  compiled there.
- The patch is kept for when Matter, and `net` with it, returns to the
  iOS library after certification.
- Every other target builds nix from here as before.

To update it, copy the new release from `~/.cargo/registry/src/*/nix-<version>`
without `Cargo.toml.orig`, `.cargo_vcs_info.json` and `Cargo.lock`, then
make the same changes, or drop the copy if upstream has fixed it.
