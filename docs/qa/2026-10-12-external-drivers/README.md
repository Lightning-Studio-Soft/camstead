# QA: external camera drivers (2026-10-12)

ADR 0021, protocol in `contracts/driver-protocol.md`. Text results only: no
phone, no camera, no images.

- **Machine:** the dev machine (NixOS), inside an isolated sandbox namespace, everything
  on loopback.
- **Build:** debug, from the commit on top of `40b1a23`.
- **Camera:** a test pattern. mediamtx (`nix shell nixpkgs#mediamtx`) on
  RTSP port 8564, fed by ffmpeg's `testsrc2` (896×512, 10 fps, H.264).
- **Drivers:** the Rust sample (`camstead-driver-sdk --example sample`) and
  the Python sample (`hub/drivers/sample-python/driver.py`, Python 3.14),
  password `test-pattern`.

## How to run

```sh
nix develop .#rust -c docs/qa/2026-10-12-external-drivers/external_drivers_qa.sh <out>
```

The script:

1. serves the test pattern;
2. runs the driver test kit against each sample (`kit_rust.txt`,
   `kit_python.txt`);
3. starts a fresh hub (data in `private/`, port 18443, `--no-cloud`) with
   both drivers, pairs a device with curl, adds one camera per driver,
   checks events, snapshots, PTZ, the clips recorded from the stream and the
   drivers' log lines, then kills the Python driver with `-9` and checks it
   comes back.

It never calls `GET /v1/discovery`: the built-in Reolink driver would scan
the home network (port 9000) and reach real cameras. Discovery through an
external driver is checked in `hub/crates/camstead-hub/tests/external_driver.rs`,
which runs no built-in driver.

## Results

| # | Check | File | Result |
|---|---|---|---|
| 1 | The Rust sample through the kit | [kit_rust.txt](kit_rust.txt) | 22 passed, 0 failed, 2 skipped (siren not sounded, no light) |
| 2 | The Python sample through the kit | [kit_python.txt](kit_python.txt) | 22 passed, 0 failed, 2 skipped |
| 3 | A hub with both drivers | [results.txt](results.txt) | 22 checks, 0 failed |

What the hub run showed ([results.txt](results.txt)):

- Both drivers started (`external driver started`, brand, name, version).
- An address added without a brand went to the driver whose `probe`
  recognised it; a wrong password came back as `camera_auth_failed`.
- Each camera came online, its motion became hub events, its snapshot was
  the sample's 512-byte JPEG, and a PTZ move reached the driver (the hub's
  own stop followed 2 s later).
- The hub pulled both RTSP streams itself (`streaming` for each sub stream)
  and recorded event clips from them: 10.7–10.8 s, about 2.2 MB each.
- The drivers' stderr reached the hub's log, tagged with their brand, with
  no password in it.
- The Python driver, killed with `-9`, was started again after 1 s
  (`external driver started again … cameras=1`). Its camera stayed online
  meanwhile, on its video (the hub pulls RTSP itself), and new events came
  after the restore. A camera with no video leaves `online` instead
  (checked in `tests/external_driver.rs`).
- Stopping the hub (SIGINT) shut both drivers down: none was left running.

## Tests in `make check`

- `camstead-driver-sdk`: protocol encoding, error kinds both ways, lenient
  camera info, bounded lines, the server over an in-memory pipe, and every
  fixture in `contracts/fixtures/driver/` round-tripped.
- `camstead-extdriver`: the client against drivers written in `sh` (answers,
  errors, notifications, a dying driver, a driver's own request refused),
  secrets redacted, stream URLs checked.
- `camstead-driver-kit/tests/kit.rs`: both samples pass the kit (a fake RTSP
  server answers DESCRIBE); a silent driver, a driver that prints to stdout
  and a built-in brand fail it.
- `camstead-hub/tests/external_driver.rs`: the Rust sample as a real process
  through the API: discovery, add by probe, a wrong password, capabilities,
  snapshot, PTZ, events, privacy, a `kill -9` and restart, removal, a hub
  restart restoring the camera, and a stale stored stream URL replaced by
  the driver's answer.
- `hub/drivers/sample-python/test_driver.py`: the Python sample's answers
  against the same fixtures.
