# camstead-driver-kit

The driver test kit: runs an external camera driver and checks that it
speaks the [driver protocol](../../../contracts/driver-protocol.md) the way
the hub needs. How to run it: [`docs/drivers.md`](../../../docs/drivers.md),
"Check it with the test kit".

Apache-2.0 ([`LICENSE`](LICENSE)): it runs your driver as a separate
program, so the driver can use any licence. It calls the driver with the
hub's client (the driver SDK's `client` feature). Its dependency tree is
permissive (Apache-2.0, MIT and the like) and links no hub crate
([`tests/licences.rs`](tests/licences.rs) checks).
