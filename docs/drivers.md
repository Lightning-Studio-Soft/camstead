# Writing a camera driver

Camstead supports a camera brand through a **driver**. Over 30 camera drivers
and NVR bridges (Reolink, ONVIF, RTSP/RTSPS, Hikvision, Dahua, Tapo, UniFi
Protect, HomeKit, Matter, Frigate, Synology, Blue Iris, Home Assistant and
more — see [`cameras.md`](cameras.md)) are built into the hub. Any other brand
can be added **without changing the hub**, as an external driver: a separate
program, in any language, that the hub starts and talks to over stdin and
stdout (ADR 0021).

A driver only does what's brand specific: log in, describe the camera, say
where its RTSP stream is, take snapshots, move it, report what it detects.
The hub does the rest: live video over WebRTC, recording, events, alerts,
Home/Away, the app.

## The pieces

| What | Where |
|---|---|
| The protocol (JSON-RPC 2.0 over stdio) | [`contracts/driver-protocol.md`](../contracts/driver-protocol.md), examples in [`contracts/fixtures/driver/`](../contracts/fixtures/driver/) |
| A Rust SDK: implement two traits, call `run()` | `hub/crates/camstead-driver-sdk` |
| The camera types the protocol carries (capabilities, streams, PTZ, errors), shared with the hub | `hub/crates/camstead-driver-types` |
| The test kit: does my driver work? | `hub/crates/camstead-driver-kit` |
| Sample drivers that pass the kit | Rust: `hub/crates/camstead-driver-sdk/examples/sample.rs`; Python (standard library only): [`hub/drivers/sample-python/`](../hub/drivers/sample-python/README.md) |
| The hub's side | `hub/crates/camstead-extdriver` |

## Licence

What a driver builds on is Apache-2.0, unlike the hub and the app
(MPL-2.0) and the cloud (AGPL-3.0-only; ADR 0105): the protocol and its
fixtures (`contracts/`), the SDK, the test kit and the Python sample, each
with its own `LICENSE`, and this guide's protocol text ("The protocol in
one minute" and the code in "In Rust: the SDK"). An external driver is its
own program, talking to the hub over stdin and stdout, so it can use any
licence. A built-in driver crate in `hub/crates` is part of the hub, so it
is MPL-2.0.

The driver kit's tree is permissive (Apache-2.0). The SDK, its camera
types (`camstead-driver-types`, shared with the hub) and the kit link no
hub crate, only Apache-2.0, MIT and similar crates, so a Rust driver
built on the SDK can use any licence too.
`camstead-driver-kit/tests/licences.rs` checks every crate they link.

## The protocol in one minute

- The hub starts your program and writes one JSON-RPC request per line to
  its stdin; you write one answer per line to stdout. **Log to stderr** (the
  hub copies it to its log); never print anything else to stdout.
- `initialize` → your brand id (`acme`), a display name, maybe a discovery
  port.
- `connect {camera, host, username, password, options}` → the camera's name,
  model, capabilities and streams, and an `extra` you'll get back in
  `restore`. The hub chooses `camera` (the handle); later calls name it.
- `restore {camera, host, username, password, extra}` → `{}`, after the hub
  or your driver restarts. Don't contact the camera here.
- `streamSource {camera, stream}` → `{url}`: an `rtsp://` URL without
  credentials. The hub pulls the video itself, so you never handle video.
- Optional: `discover`, `probe`, `snapshot`, `ptz`, `siren`, `privacy`,
  `setPrivacy`, `light`, `setLight`, `subscribe`. Answer `-32601` (method
  not found) for what you don't do.
- After `subscribe`, send `{"method":"event","params":{"camera":…,"detections":["person"]}}`
  with **every** detection active now, and `[]` when it's clear.
- Errors carry `data.kind`: `auth_failed`, `offline`, `unsupported`,
  `invalid_setting`, `unknown_camera` or `other`.
- Exit when stdin closes.

If your driver crashes, the hub starts it again (1 s, then longer waits) and
restores its cameras.

## In Rust: the SDK

```rust
use camstead_driver_sdk::*;

struct Acme;

#[async_trait::async_trait]
impl Driver for Acme {
    fn about(&self) -> About { About::new("acme", "Acme cameras") }
    async fn connect(&self, req: Connect) -> Result<(Arc<dyn Camera>, CameraInfo), DriverError> { … }
    async fn restore(&self, req: Restore) -> Result<Arc<dyn Camera>, DriverError> { … }
}

#[async_trait::async_trait]
impl Camera for AcmeCamera {
    async fn stream_source(&self, stream: StreamId) -> Result<StreamSource, DriverError> { … }
    // snapshot, ptz, siren, privacy, light, subscribe: optional
}

#[tokio::main]
async fn main() -> std::io::Result<()> { camstead_driver_sdk::run(Acme).await }
```

The SDK does the framing, the handles, unknown methods, invalid params,
panics (answered as errors) and shutdown. `Camera::subscribe` gets an
`Events` handle: call `events.detections([Detection::Person])`, and stop
when `events.is_active()` turns false. The sample
(`cargo run -p camstead-driver-sdk --example sample`) is a complete driver in
under 250 lines.

## In another language

Read a line, parse JSON, answer by `id`. The Python sample is one file and
the standard library: copy it and replace the test pattern with your
camera's API. Keep stdout for messages only (in Python, log with
`print(..., file=sys.stderr)`), and guard stdout with a lock if threads send
events.

## Check it with the test kit

```sh
cd hub
cargo build -p camstead-driver-kit
target/debug/camstead-driver-kit --host 192.168.1.20 --username admin --password '…' -- ./my-driver
```

It starts your driver and prints one line per check, then a summary; the
exit code is 0 only when nothing failed:

- the handshake, unknown methods, bad params and broken lines;
- `discover` and `probe` within the hub's time limits;
- a wrong password gives `auth_failed` (`--skip-bad-password` for cameras
  that lock you out);
- `connect` gives a name, H.264 streams and capabilities; `extra` holds no
  password;
- each stream's URL answers an RTSP DESCRIBE with H.264 or H.265 video,
  sent as the hub's RTSP client sends it (an `rtsps://` URL is skipped:
  the hub checks it when the camera is added);
- the snapshot is a JPEG; events after `subscribe` are well formed;
- PTZ answers a stop within 3 s (the camera isn't moved); privacy and the
  light are only read;
- the siren only with `--allow-siren` (never near people without asking);
- `restore` gives the same stream; a closed camera is refused;
- stdout held only JSON-RPC, and the password showed nowhere;
- `shutdown` is answered and the process exits.

Without `--host`, only the driver itself is checked. `--options` passes what
the user would type (`'{"mainUrl":"rtsp://…"}'`), `-v` shows your driver's
log.

## Run it in the hub

```sh
camstead-hub --driver /path/to/my-driver run      # repeat --driver for more
CAMSTEAD_DRIVERS=/opt/a,/opt/b camstead-hub run   # or comma separated
```

The hub asks Reolink first, then the external drivers in the order given,
then ONVIF and RTSP, and refuses a brand that's already taken. A driver
that doesn't start is left out (its cameras stay stored and come back once
it starts). In the Home Assistant add-on, put
the executable in the add-on's config folder and set the `drivers` option
(`hub/DOCS.md`); the add-on image has no Python, so there a driver must be a
single executable.

The app needs nothing new: discovery shows your brand's cameras, and an
address typed without a brand goes to the first driver whose `probe` says
yes.

## What version 1 can't do yet

Talk, SD card playback, camera settings, alert webhooks, PTZ position and
Wi-Fi signal stay with built-in drivers for now. The app has no field for
driver options beyond the RTSP URLs (`mainUrl`, `subUrl`).
