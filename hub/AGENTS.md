# Hub — agent guide

The home hub: a single Rust binary (`camstead-hub`) that talks to cameras on
the LAN, restreams them over WebRTC, records events and serves the app API
(`contracts/hub-api.md`). Read the root `AGENTS.md` first: its rules,
commands and notes hold here too and aren't repeated.

**All camera compatibility lives here** (ADR 0017). The app (phone-only mode)
and the cloud (hubless alerts) reuse these crates instead of reimplementing
drivers, so keep drivers, setup and event parsers free of hub-server
assumptions where you can.

This file is what most hub tasks need. The rest is in `hub/agent-notes/`
(index at the end). **Before changing an area, read its note's sections
for your change**: list them with `grep -n '^## '
hub/agent-notes/<note>.md` and Read those line ranges. Read the whole note
when the change spans the area or you can't tell which sections apply.

## Crates

One line per crate: the root's `agent-notes/repository-map.md`. Which file
of a crate holds what (a `## <crate>` each): `hub/agent-notes/crates.md`.
`camstead-hub` is the binary and library (`lib.rs::start` wires it for
`main.rs` and the tests); `camstead-core` holds the wire types, the driver
traits (`CameraDriver`, `DriverFactory`) and `Clock`. What the driver
protocol carries too (`Capabilities`, `StreamId`, `DriverError`…) is in
the Apache-2.0 `camstead-driver-types`, re-exported by `camstead-core`:
a new field on one of those goes there.

## Commands

From `hub/`:

| Goal | Command |
|---|---|
| Everything CI checks | `make check` (fmt check, clippy `-D warnings`, all tests) |
| Dependency licences (`deny.toml`, ADR 0105) | `make deny` (cargo-deny; CI runs it too) |
| Run the hub | `make run` → API on `https://<lan-ip>:8443`, hub console on `http://127.0.0.1:8181` |
| Hub console with demo cameras (no camera, no data touched) | `make demo` → `http://127.0.0.1:8182`; `?theme=<id>` previews a theme, `#themes` opens the picker |
| After app theme, font or demo picture changes | `make web-assets APP=<the app's folder>` (the app's `make themes` runs it too) |
| New pairing link + QR (while running; once the hub has an owner it asks for access, ADR 0107) | `make pair` (`-- pair --owner` on the binary: the scanning phone becomes owner) |
| Hub id, addresses, cert fingerprint | `make info` |
| Simulate a detection (drives events, snapshot, clip, push) | `curl -X POST http://127.0.0.1:8181/dev/cameras/<id>/simulate/person` (dev page only; ends after 6 s, or `?seconds=1`…`60`) |
| Time-to-first-frame benchmark | with the hub running: `google-chrome-stable --headless=new --user-data-dir=/tmp/cs-bench --autoplay-policy=no-user-gesture-required 'http://127.0.0.1:8181/?bench=sub&n=8'`, results in the hub log (`dev report`) |

- **`make check` needs 10 % free where `TMPDIR` points** (else `409 disk_full`
  in the exports test): `hub/agent-notes/qa-tools.md` "Traps: a nearly full
  disk".
- **`cargo build --examples` doesn't rebuild the binary**; rebuild `-p
  camstead-hub` before restarting the hub or you test stale code.
- **Killing the hub:** `pgrep -f` patterns also match the shell that started
  it; find the PID with `ss -ltnp | grep :8443` and kill that.
- **The dev page uses port 8181**, as 8080 is often taken.
- **Every other command** (the hub library for the app, macOS and Windows,
  Docker and the add-on, probes on the test camera, a brand's fakes, QA
  scripts) is in its area's note: a `## Commands: …` section, or the brand's
  own section. Journeys that need the app, a phone or emulator (live video and
  PTZ on a phone, HD pans, away access, UnifiedPush) are run from the app's
  side.

## Rules for hub code

- **Anything that changes who sees what must call `access_changed()`**
  (a role, a scope, a group, a camera, a device): sockets keep their
  `Grant` until then, and the MQTT bridge learns a removal from it;
  `enforce_access()` is the matching step for live sessions.
- **The store**: new columns go in `ADDED_COLUMNS` (NULL keeps the old
  meaning); a new secret `meta` key goes in `SECRET_META`
  (`secret_meta_keys_are_sealed`). A new field on `Device`,
  `InviteRequest` or the patch leaves out its default
  (`skip_serializing_if`), or older fixtures fail their round trip.
- **HTTP clients** come from `crate::http::client_builder()` (reqwest's
  `rustls` feature fails on Android inside the app).
- **Time zones** only through `camstead_core::zones::get`, never
  `TimeZone::get` (macOS's database lags).
- **The hub inside the app runs on 32-bit ARM**: `usize::try_from` and
  `checked_add` for sizes and offsets from files or the network. A new
  dependency's iOS break shows only on a Mac
  (`hub/agent-notes/platforms.md`).
- **Tests stay off the real network**: anything that sends probes takes
  the hub's own interfaces (`s.reach.interfaces().lan`: loopback in
  tests), and mDNS goes to a fake's responder, never multicast.

## Traps

Each area's traps are under `## Traps: <area>` in its note (`grep -rn
'^## Traps' hub/agent-notes/`); code and docs that cite "hub/AGENTS.md,
Traps" mean those. By symptom:

- a test hangs (a `Mutex` guard, a `watch`), or passes alone and fails
  beside others (it reads logs) → `rust.md`;
- clips and segments vanish a minute after they're written, or
  `409 disk_full` → `qa-tools.md` (the disk guard);
- minutes that don't join up, sound early, late or missing in a file →
  `recording.md`;
- the E1 Pro slow, frozen, pausing its video (keyframes every 4 s after a
  reset), or reading back masked settings → `reolink.md`;
- a Digest login refused over `algorithm=MD5`, ONVIF faults and timeouts →
  `lan-drivers.md`;
- "Expected rtptime on PLAY", packets but no frames in Chrome, str0m as a
  receiver → `media.md`;
- duplicate-DTS warnings, the test pattern's sound offset, "address
  already in use" from mediamtx → `qa-tools.md`;
- "error initialising Rustls" (an X.509 v1 certificate) → `recording.md`;
- a build that fails only on iOS, Windows or 32-bit ARM → `platforms.md`.

## Index of hub/agent-notes/

Code and docs cite `hub/AGENTS.md` "Commands" and "Traps", both above (a
command not in the table is in its area's note); any other cited title is
a `## ` heading in a note: `grep -rn '^## <title>' hub/agent-notes/`.

| Note | Read before working on |
|---|---|
| `crates.md` | which file of a hub crate holds what |
| `media.md` | live view and WebRTC, sources and camera status, H.264/H.265, pictures from a keyframe (camstead-picture), sound and G.711, RTSPS, frame sources, retina, the hub's motion zones, the hub's local AI (camstead-ai) |
| `recording.md` | events, clips, manual recordings, recording to the hub, cloud recording and the FTPS ingest, time lapse, exports, clip copies |
| `access-and-remote.md` | roles and scopes, pairing, remote access, the relay allowance, push, what Cloud AI describes and doorbell rings, the Camstead account, claims, backups, alert history |
| `reolink.md` | the Reolink driver, NVRs and Home Hubs, PTZ, the SD card, the E1 Pro's quirks, probes on the test camera |
| `camera-settings.md` | camera administration and network, camera time from the hub, Wi-Fi, card, sounds and picture, email alerts and FTP uploads |
| `lan-drivers.md` | brand presets and discovery, ONVIF, talk, Hikvision, Dahua, Xiongmai, UniFi Protect, Tapo, HomeKit, Matter, Kasa, DoorBird, ESeeCloud (bubble and its newer stream), GoPro, Creality |
| `cloud-drivers.md` | maker clouds: Xiaomi, eufy, Vivint, Ring, Arlo, Blink, Google Nest, Tuya, SimpliSafe, Wyze, Verkada, Roborock, Ivideon; TUTK (`camstead-tutk`: Wyze and Xiaomi at home, its DTLS) |
| `bridges.md` | bridges, servers that hold cameras (ADR 0074): `camstead-bridge`, Home Assistant, Synology, Frigate, Blue Iris, Flussonic, Milestone XProtect |
| `integrations.md` | external drivers, MQTT and Home Assistant, automations |
| `platforms.md` | the hub inside the app (embed build, iOS, 32-bit ARM, the desktop app's library), one hub per computer (`hub.lock`, the port), macOS and Windows, the release downloads (`hub/release/`), Docker and the add-on, the hub console |
| `qa-tools.md` | hub QA scripts: mediamtx, ffmpeg test patterns, headless Chrome, a nearly full disk |
| `rust.md` | a test that hangs or fails only beside others; `Mutex` and `watch` |

## Keeping these notes useful

Put new knowledge in the area's note (a brand's in its own sections), not
here: this file loads whenever an agent works in `hub/`. Each `## `
section stands alone: put a rule in the section it governs, and point to
another section rather than relying on the note's top. Traps go under
`## Traps: <area>`. Write the rule, the reason in a few words, the paths
and the command; leave out the story of how it was found. Keep `## `
titles stable: code and docs cite them.
