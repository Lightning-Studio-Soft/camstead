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

## `async-io` 2.6.0 (Apache-2.0 or MIT, `async-io/LICENSE-*`)

Why it's patched: rs-matter waits for its sockets with `poll_readable` and
`poll_writable`, and those could miss every event. The Matter session then
had data waiting and never read it: no live view, no events, or a snapshot
that timed out. Any system can hit it; Windows did in about 1 test run in 6
with two cores (2026-12-24).

- **Cause:** a poll notes the reactor's current tick and ignores an event
  from that tick, which may be older than the poll. It noted a new tick on
  every poll. A task that polls once the reactor is waiting again gets its
  event in the tick it just noted, ignores it, notes the next, and so on.
- **The patch:** `Source::poll_ready` (`src/reactor.rs`) keeps the first
  poll's ticks until it reports an event, so it can ignore only one.
  `Ready`, behind `readable()` and `writable()`, already did.
- **Test:** `crates/camstead-matter/tests/async_io.rs` fails every time
  without the patch, on any system.
- **Upstream:** smol-rs/async-io issue 78 (open since 2022) and pull
  request 79, not merged.

To update it, do as for `nix`, or drop the copy once that test passes
without it.
