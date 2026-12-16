# Rust traps: locks, tests and crates
Read when a hub test hangs or fails only beside other tests, or before holding a `std::sync::Mutex` or `tokio::sync::watch` in shared state, checking logs in a test, or upgrading reqwest or quick-xml.

## Traps: locks and channels

- **A `std::sync::Mutex` guard in a `match` scrutinee lives through every
  arm**: `match f(&state.lock().opts) { … => handler(state) }` deadlocked
  the HomeKit fake (the handler locks too), and `match
  self.accounts.lock()…get(host)… { _ => self.account(…) }` locked the
  Nest driver's map again inside an arm, so the second channel's add hung
  for good (2026-10-22). Bind the value first (`let held = …; match held`).

- **Two `std::sync::Mutex` guards of the same lock in one statement
  deadlock** (2026-10-21): `assert_eq!(fake.state().a, fake.state().b)`
  holds the first guard until the statement ends, so the test hung. Take
  one guard in a block, read both fields, drop it.
- **`tx.send(*tx.borrow() + 1)` on a `tokio::sync::watch` deadlocks**
  (2026-10-21): `borrow()` holds the value's read lock while `send` waits
  for the write lock, on the same thread, forever; a Tokio worker blocked
  that way stalls every task on it (the hub test hung after a Ring
  re-sign-in bumped a camera's `retry`). Use `send_modify`.
- **`watch::Sender::send` keeps nothing when no one listens** (2026-10-18):
  it returns an error and leaves the old value, so a `Source`'s state read
  with `borrow()` stayed `Idle` in a test with no subscriber, and
  `retry_now` would have misread it. The source uses `send_replace`, which
  always stores the value.

## Traps: tests

- **A test that captures logs needs a test binary of its own** (2026-10-21):
  `tracing::subscriber::set_default` is per thread, and with other tests
  running beside it in the same binary the callsites' cached interest left
  it with nothing (the Xiaomi and eufy log tests passed alone, failed
  together). They're `tests/logs.rs`, sharing `tests/common/mod.rs`.
- **A scoped tracing subscriber misses events in parallel tests**
  (2026-10-18): a test that checked its log with
  `tracing::subscriber::set_default` passed alone and failed one run in
  three with the others: a callsite another test thread hit first kept
  the interest it cached without a subscriber. Tests that read logs install
  one process-wide subscriber once (`set_global_default` in a `Once`,
  writing to a static buffer: `tests/admin.rs` in `camstead-hub` and
  `camstead-reolink`), and only look for their own strings.

Tests and the real network (brand scans, mDNS): `hub/AGENTS.md` "Rules for hub code".

## Traps: crates

- **`reqwest` 0.13 renamed** `danger_accept_invalid_certs` to
  `tls_danger_accept_invalid_certs`; quick-xml 0.42 is `&str`-based
  (`AsRef<str>` on names, `xml10_content()` on text).
