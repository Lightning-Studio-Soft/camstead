# camstead-driver-types

The camera types the [driver protocol](../../../contracts/driver-protocol.md)
carries: capabilities, streams, PTZ and light requests, detection kinds and
the errors a driver returns. The hub (`camstead-core`, which re-exports
them) and the driver SDK (`camstead-driver-sdk`) both use them, so the SDK
links no hub crate.

Apache-2.0 ([`LICENSE`](LICENSE)), so drivers can use any licence.
