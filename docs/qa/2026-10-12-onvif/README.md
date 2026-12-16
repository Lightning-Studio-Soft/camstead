# ONVIF driver (2026-10-12)

ADR 0020. Any ONVIF (Profile S) camera with H.264 can now be found, added,
watched, recorded and moved, and can send its detections, with no code of its
own: brand `onvif` (`contracts/hub-api.md`). Checked on a Reolink
E1 Pro (fw 3.1.0.4417) through ONVIF alone. No siren was sounded.

There are no screens: the app adds an ONVIF camera like any other, through
discovery or by address. The results are text.

## How it was checked

**The driver alone** (`hub/crates/camstead-onvif/examples/onvif_probe.rs`),
on this machine:

```bash
cd hub && CAM_PASS=… cargo run -p camstead-onvif --example onvif_probe -- <camera> --pan --events 25
cargo run -p camstead-onvif --example onvif_probe -- --discover          # WS-Discovery
```

It reads what the hub would and fetches a snapshot. It pans right and left,
pulls events and restores the camera from the saved details. It prints no
serial and no password.

**Through a fresh hub** (`onvif_qa.sh`, from the dev shell):

```bash
CAM_PASS=… [BRAND=reolink] docs/qa/2026-10-12-onvif/onvif_qa.sh <camera> <out>
```

It runs a new hub (no cloud) on this machine, pairs as its owner, then:
1. lists discovery;
2. adds the camera as `onvif` and waits for its stream;
3. takes a snapshot through the hub API;
4. pans right and left and stops;
5. records a clip from a simulated person (frames through the media engine
   from the ONVIF stream address);
6. restarts the hub and checks the camera comes back from what was saved;
7. removes the camera.

The snapshot and the logs are kept out of git. The run's
output, without a password or serial, is [`results.txt`](results.txt)
(the run on main with NVR channels merged, the camera less busy than in
the first runs).

`BRAND=reolink` runs the same journey with the Reolink driver: the
regression check after its NVR and Home Hub rewrite (ADR 0024), in
[`results-reolink.txt`](results-reolink.txt). `PORT`, `UDP` and `DEV_PORT`
move the hub when another QA hub runs.

## Results

| # | Check | Result |
|---|---|---|
| 1 | ONVIF found by WS-Discovery (multicast and each address of the /24) | `192.0.2.157`, name `IPC-BO`, model `E1Pro`, 2.1 s |
| 2 | Through the hub, Reolink claims it first (its port 9000) | `"brand":"reolink"` in discovery: the right driver for this camera |
| 3 | Added as `onvif` | 5.2 s (41 s while the camera was busy); model "Reolink E1 Pro", firmware read; main 2880×1616 @20, sub 896×512 @10; PTZ pan and tilt; snapshot; motion, person, vehicle, pet |
| 4 | Streams from the ONVIF address (`/Preview_01_sub`) | streaming |
| 5 | Snapshot through the hub (port 80 → HTTPS redirect, Digest) | 200, 158,371-byte JPEG in 0.7 s (24 s while busy) |
| 6 | PTZ right, stop, left, stop | 204 ×4 |
| 7 | Clip from a simulated person | 168 frames, 16.8 s |
| 8 | The camera's own detection, through the pull point | `pet` during the pan |
| 9 | After a hub restart | online, streaming again |
| 10 | Removed | 204 |
| 11 | The Reolink driver, same journey (`BRAND=reolink`) | added in 2.3 s, a 26 KB snapshot in 1.1 s (Baichuan), PTZ 204 ×4, 110-frame clip, back after a restart, removed |

## What the camera did

The E1 Pro was busy throughout: another hub was streaming from it, and this
QA added a second one. Its ONVIF calls swung between 50 ms and 15 s. It
sometimes answered `GetStreamUri` with a bogus fault (`NoProfile`,
`InvalidArgVal`) for a token it had just listed, then gave the address when
asked again. A whole add took 3 s to 96 s. Its web server took up to 22 s per snapshot (TLS alone up to
18 s). The driver now:
- opens a connection per SOAP call;
- waits 15 s for an answer, and asks again once after a timeout (and the
  two address calls after a fault);
- assumes pan and tilt when the PTZ details time out;
- keeps a slow snapshot address.

The app waits 45 s for an add. The traps are in `hub/agent-notes/lan-drivers.md`.

## A camera that isn't a Reolink

Phase 3's "a non-Reolink camera works without code", checked with an ONVIF
stack unrelated to Reolink's: a test pattern (mediamtx and ffmpeg, main
1280×720, sub 640×360, JPEG snapshots) wrapped as an ONVIF device by
[daniela-hase/onvif-server](https://github.com/daniela-hase/onvif-server)
(MIT, Node.js; Profile S with no PTZ or events; it reports itself as "Onvif
Cardinal").

```bash
git clone https://github.com/daniela-hase/onvif-server ~/dev/onvif-virtual/src
git -C ~/dev/onvif-virtual/src checkout 7aa2c541b67b1a2760887a1706d7a5e45e5ae1a4
(cd ~/dev/onvif-virtual/src && nix shell nixpkgs#nodejs -c npm install --ignore-scripts --omit=dev)
nix develop .#rust -c docs/qa/2026-10-12-onvif/virtual_onvif_qa.sh ~/dev/onvif-virtual/src <out>
```

Output: [`results-virtual.txt`](results-virtual.txt). Since 2026-10-18
(ADR 0051) both scripts also read the presets, the home position and the
codec through the hub (step 6b), and the virtual one asks WS-Discovery at
this machine for the maker and model; that run is in
[`../2026-10-18-onvif-v2/results-virtual.txt`](../2026-10-18-onvif-v2/results-virtual.txt).

| # | Check | Result |
|---|---|---|
| 1 | The driver alone (`onvif_probe`) | recognised in 2 ms, connected in 35 ms; main and sub read from the profiles; a 17 KB JPEG snapshot; restored |
| 2 | Found by the hub's discovery | `192.0.2.10`, brand `onvif` (WS-Discovery) |
| 3 | Added as `onvif` through a fresh hub | 0.1 s; capabilities say no PTZ and no detections, as the device offers none |
| 4 | Streams through the device's RTSP address | streaming |
| 5 | Snapshot through the hub | 200, a 17 KB JPEG |
| 6 | PTZ on a camera without it | 409, as expected |
| 7 | Clip from a simulated person | 84 frames, 8.4 s |
| 8 | After a hub restart, then removed | online and streaming again; 204 |

## Not checked

- A real camera of another brand: none here (the virtual one above is
  another ONVIF stack, not another maker's firmware). Each brand's quirks
  get a fixture when someone reports them.
- A person or vehicle detection by the camera itself. Its `pet` detection
  came through in the last run.
- The app's discovery list with an ONVIF-only camera: the only camera here
  is a Reolink, which the Reolink driver claims first.
