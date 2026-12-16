# External camera drivers

Date: 2026-10-12. Status: built.

## Context

Phase 3 opens the hub to other brands. A driver written in Rust inside the
hub needs our review and a new release. People with a Tapo, Hikvision or
Wyze camera often have a library for it already, in Python or Go. Research
§5 planned a third way to add a device: an external process speaking a
driver protocol, like LSP servers or Terraform providers. WebAssembly was
deferred: WASI sockets are too young for RTSP and raw camera protocols.

## Decision

1. **A child process per driver, JSON-RPC 2.0 over stdio, one message per
   line** (`contracts/driver-protocol.md`, version 1). Stdout is for messages,
   stderr is the driver's log. Any language with JSON and a pipe works; no
   port, no socket, no auth to set up.
2. **The methods mirror `DriverFactory` and `CameraDriver`**: `initialize`,
   `discover`, `probe`, `connect`, `restore`, `streamSource`, `snapshot`,
   `ptz`, `siren`, privacy, light, `subscribe`, `close`, `shutdown`. Events
   come as notifications with the full active set, like `DriverEvent`.
   Errors carry `data.kind`, which maps onto `DriverError`.
3. **Drivers never touch video.** `streamSource` returns an RTSP URL; the
   hub's media engine pulls it as for any camera.
4. **The hub picks camera handles.** A restarted driver gets the same
   handles back through `restore`, so nothing needs remapping.
5. **The hub supervises.** Per-call timeouts (3 s for PTZ, 30 s for
   connect). A driver that exits or hangs is started again with backoff
   (1 s up to 30 s) and its cameras restored; meanwhile they show
   reconnecting.
6. **Stream URLs are stored, stream passwords aren't.** The URL is kept
   with the camera so video starts at once after a hub restart; the hub
   asks again after each restore and applies a changed answer.
7. **Reolink comes first, then external drivers, then the generic ONVIF
   and RTSP drivers**: a driver installed for a brand knows it better than
   ONVIF does. A driver can't take a brand already in use.
   `--driver <executable>` (repeatable, `CAMSTEAD_DRIVERS`) and the add-on's
   `drivers` option start them.
8. **A Rust SDK, a test kit and two samples.** The SDK
   (`camstead-driver-sdk`) holds the protocol's types, which the hub's
   client (`camstead-extdriver`) uses too. The kit (`camstead-driver-kit`)
   checks a driver with the hub's own client and RTSP probe. A Rust and a
   standard-library Python sample pass it.

## Consequences

- Anyone can support a brand without changing the hub, and check it with
  one command. "A sample external driver passes the driver test kit" is a
  test in `make check`.
- A driver runs with the hub's rights and sees camera passwords. The hub
  redacts known passwords from its log and errors, and the kit fails a
  driver that leaks one, but users must trust what they install.
- Version 1 has no talk, SD card, camera settings or alert webhooks; those
  stay with built-in drivers until the protocol grows.
- The add-on image has no interpreter: there, drivers must be single
  executables.
- The app has no field for driver options beyond `mainUrl` and `subUrl`.
