# camstead-driver-sdk

Write a Camstead camera driver in Rust: implement `Driver` and `Camera`,
then call `run()`. The guide is [`docs/drivers.md`](../../../docs/drivers.md);
a complete driver is in [`examples/sample.rs`](examples/sample.rs).

The camera types (`Capabilities`, `StreamId`, `DriverError`…) come from
[`camstead-driver-types`](../camstead-driver-types), which the hub uses
too. The `client` feature is the hub's side of the protocol (start a
driver, call it); the hub and the test kit use it, drivers don't need it.

Apache-2.0 ([`LICENSE`](LICENSE)), so drivers can use any licence. Its
dependency tree is permissive (Apache-2.0, MIT and the like) and links no
hub crate: `camstead-driver-kit/tests/licences.rs` checks it.
