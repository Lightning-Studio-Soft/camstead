# External drivers, MQTT and automations
Read before working on external drivers (`camstead-extdriver`, the driver SDK and kit, `contracts/driver-protocol.md`), the MQTT bridge and Home Assistant, or automations.

## External drivers

- **External drivers** (ADR 0021): `main.rs` starts each `--driver` after
  Reolink and Dahua and before ONVIF and RTSP (`initialize` must succeed,
  the brand must be free); one that fails is left out and its cameras wait
  in the database.
  `ExtFactory::restore` is synchronous, so it registers the camera with the
  URL stored in `extra.streams` and the camera's password, and restores it
  in the driver in the background; `ExtCamera` calls wait (up to their
  timeout) until that's done. `cameras.rs::refresh_sources` re-reads each
  stream's source after every `events()` and re-registers a changed one
  (a no-op for built-in drivers). A dead or hung driver is started again
  (1, 2, 5, 10, 30 s), every camera restored, events resubscribed by the
  event loop. `shutdown` is sent when the API server stops.

From `hub/`:

| Goal | Command |
|---|---|
| Check an external driver | `cargo run -p camstead-driver-kit -- --host <camera> --username … --password … [--options JSON] [--allow-siren] [-v] -- <driver command>`; the samples: `-- target/debug/examples/sample` (`cargo build -p camstead-driver-sdk --example sample`) or `-- python3 drivers/sample-python/driver.py`, password `test-pattern` |
| Run the hub with external drivers | `cargo run -p camstead-hub -- --driver <executable> [--driver …] run` (or `CAMSTEAD_DRIVERS=a,b`; add-on option `drivers`) |

## Traps: external drivers

- **The driver kit's tree is permissive (Apache-2.0)**: the SDK,
  `camstead-driver-types` and the kit link no hub crate. A dependency on
  `camstead-core`, `camstead-extdriver`, `camstead-rtsp` or any crate
  that isn't Apache-2.0, MIT, BSD, ISC or similar, dev-dependencies too,
  fails `camstead-driver-kit/tests/licences.rs`. Code they share with the hub
  goes in `camstead-driver-types` (plain types) or the SDK's `client`
  feature (the hub's side of the protocol). The kit's stream check
  (`describe.rs`) follows `camstead_rtsp::describe`: change both together.
- **A driver's stdout is the protocol.** One stray `print` (Python's default
  is stdout) corrupts it: the hub ignores the line, the kit fails `stdout`.
  Drivers log to stderr. The hub reads a line up to 16 MiB (a snapshot is
  one line of base64).
- **Ctrl-C in a terminal reaches the whole process group.** A driver in the
  hub's group would die with the hub's SIGINT before the hub could shut it
  down, and the supervisor would start it again mid-shutdown. `Conn::spawn`
  puts each driver in its own process group; when the hub dies anyway, the
  driver's stdin closes and it exits.
- **Tests need the Rust sample built, but `CARGO_BIN_EXE_*` only covers the
  package's own binaries.** `tests/kit.rs` and `tests/external_driver.rs`
  run `$CARGO build -p camstead-driver-sdk --example sample` themselves
  (nested cargo works while `cargo test` runs; it's a no-op when fresh).
- **`pgrep -f driver.py` also matches the hub** (its command line has
  `--driver …/driver.py`). Match the interpreter: `pgrep -f "python3 .*driver.py"`.
- **The kit's password check needs a distinctive password.** With the
  sample's old password `sample` (also its brand and log prefix), the kit
  reported a leak in every line. The kit skips passwords under 6
  characters; the samples use `test-pattern`.
- **A restored external camera answers within milliseconds.** A test that
  asserts the state before the driver's answer (the stored stream URL) races
  it; assert only the end state.

## MQTT and Home Assistant

- **MQTT and Home Assistant** (`--mqtt-url`, ADR 0022, `src/mqtt.rs` +
  `camstead-mqtt`): a forwarder turns `WsMessage::Camera`/`Event`/`Mode`
  into `Update`s, and `access_updates()` (or a lagging socket) into
  `Resync`, which is how a removal is seen. The bridge rebuilds every
  retained message from what it knows and publishes only differences; a
  reconnect or Home Assistant's birth sends everything. Floodlights are read
  back every 2 min, everything every 60 s. Commands are the API's calls,
  audited as `Home Assistant (MQTT)`.

From `hub/`:

| Goal | Command |
|---|---|
| MQTT and Home Assistant against mosquitto / a real Home Assistant (demo cameras) | `cd .. && nix develop .#rust -c docs/qa/2026-10-12-mqtt/mqtt_qa.sh <out>` / `ha_qa.sh <out>`; by hand: `CAMSTEAD_MQTT_URL=mqtt://… cargo run -p camstead-hub --example dev_demo` (`remove <name>` on stdin removes a camera) |

## Traps: MQTT and Home Assistant

- **rumqttc refuses packets over 10 KiB by default, both ways**, and an
  outgoing one that's too large ends the connection rather than one
  publish. The bridge raises the limits (8 MiB out for event pictures,
  256 KiB in) and skips a larger picture itself.
- **A retained MQTT publish reaches current subscribers without its retain
  flag** (MQTT 3.1.1), so it runs as a command at once. The bridge's guard
  (retained commands are ignored) only matters on (re)subscription, where
  the broker sends it again with the flag set.
- **Removing a camera sends no WebSocket message.** The MQTT bridge learns
  it from `access_changed()` and its 60 s resync; keep calling
  `access_changed()` on removal.
- **mosquitto 2.1 publishes its clients' last wills when it shuts down**:
  `camstead/status offline` appears while a broker restarts, then the hub
  says `online` again.
- **rumqttd (the tests' broker) sends at most `max_inflight_count` retained
  messages on a subscription** and silently drops the rest: the tests set
  500.
- **nixpkgs' Home Assistant keeps extra components' Python packages in
  `passthru.pythonPath`**; `hass` alone doesn't see them (the NixOS module
  sets `PYTHONPATH`). `docs/qa/2026-10-12-mqtt/home-assistant.nix` wraps it.
- **Not every discovery object id is `<camera>_<leaf>`** (2026-10-17):
  `ha::split_object` read a device trigger's `automation_<id>` as camera
  "automation", and the sweep would have cleared a made-up camera's
  topics. `Bridge::sweep` stops at `ha::AUTOMATION_OBJECT` first; a new
  hub-level config needs the same.

## Automations

- **Automations** (ADR 0038, `src/automations.rs`,
  `camstead_core::automation`): rules in the `automations` table (JSON,
  secrets in it; backups carry it). `automations::spawn` follows the live
  updates: an event's first message (deduplicated by id) sets off the
  detection rules for its camera and kind, a `mode` message the mode rules
  (only on a change; an automation's own mode change is handled where it's
  made, one level deeper, at most 3). Conditions at the hub's clock, then
  `Gate` (not while running, not within the cooldown from start or finish,
  30 a minute). Each run is a task: steps in order after their delays,
  through `CameraManager` (light, preset, privacy, siren), the automations'
  own alert-pipeline `PushClient` (a notice when there's no event),
  `HubMail::automation`, `Recorder::record_for` (an event-like clip from the
  pre-roll, `hold_until`), reqwest for webhooks (10 s, no redirects, only
  the host logged), the MQTT bridge's channel. A floodlight's off is a task
  the run waits for before its cooldown starts. `lastRun` and an
  `automationRan` line at the end. A removed camera leaves every rule
  (`forget_camera`); one left without its camera is switched off.
  - **v2** (ADR 0042): `sets_off` asks the trigger which of its leaves the
    detection or mode change meets (`Trigger::matches`); a `combined`
    `all` one goes through `Windows::observe` (keyed by event id, or
    `mode:<mode>:<since>`), before the conditions and the `Gate`.
    `facts()` gives camera conditions each camera's status and
    `last_seen` (every event's start or end, kept in `Automations`).
    `changed(id)` forgets a rule's window and tells the MQTT bridge, which
    reads `mqtt_rules` for its device triggers on each resync. A condition
    on a removed camera switches its rule off.

From `hub/`:

| Goal | Command |
|---|---|
| Automations and time lapse: a fresh hub, two test-pattern cameras, a webhook receiver (a simulated person → a webhook and a clip on the other camera; a time lapse checked with ffprobe) / the test camera (presets, the day and night stimulus, a time lapse; under `../app/tool/lock.sh camera`, never a sound) | `cd .. && nix develop .#rust -c docs/qa/2026-10-17-automations/automations_qa.sh <out> [minutes] [interval]` / `CAM_USER=… CAM_PASS=… nix develop .#rust -c app/tool/lock.sh camera docs/qa/2026-10-17-automations/real_camera_qa.sh <out> [host] [minutes] [interval]` (README there) |

## Traps: automations

- **A QA script's exit must turn the camera back before it deletes the
  preset that does it** (2026-10-17). The first automations run on the E1
  Pro stopped at a check while the rule waited to turn the camera back,
  and killing the hub left it at the "away" preset (7360, 577); the
  presets were deleted before anyone looked, and `home` needed 81 pulses
  to land on (5201, 577) again. `real_camera_qa.sh` restores from its exit
  trap: rule deleted, preset gone to and checked, then presets deleted.
- **An automation's `lastRun` is written when the run ends**, after its
  delays and its last step, not when it starts (`at` is the start). A
  script that waits for it and then reads the camera sees the end state.
- **The E1 Pro's own turn during a run makes no second motion event**
  (2026-10-17): the motion that started the run was still going, so the
  pan merged into that event and nothing reached the rule's cooldown.
  Don't count "held back" lines as the proof of loop safety on hardware;
  the hub tests with fakes show it.
