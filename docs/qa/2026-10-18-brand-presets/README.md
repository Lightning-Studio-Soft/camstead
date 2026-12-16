# Brand presets (2026-10-18)

ADR 0052. Add camera → **Other camera** opens a searchable list of brands
(and the names other makers sell them under); a brand with several kinds
asks which; its form shows what to do on the camera first, the address,
a recorder's channel and the login with its lockout. The hub fills the
brand's RTSP paths, tries its native driver or ONVIF where the catalog
says so, and stops at the first refused login.

**Test patterns only.** No camera of any of these brands was used, and
never the test camera. mediamtx serves the patterns at the brands' own
paths behind a digest login (`qa-brand` / `Pattern-1`, made up), on this
machine at :18990. The hubs ran with `CAMSTEAD_BRAND_SCAN=off`, so they
sent no brand probes to the home network.

## The hub (a fresh hub, every preset through its API)

```bash
nix develop .#rust -c docs/qa/2026-10-18-brand-presets/presets_qa.sh camera start
nix develop .#rust -c docs/qa/2026-10-18-brand-presets/presets_qa.sh hub docs/qa/2026-10-18-brand-presets/hub
```

The whole output is in [`hub/qa.txt`](hub/qa.txt), and the hub's preset
lines are in `hub/hub_presets.log`. Results (hub at 14dca9b):

- **The catalog** lists 58 brands and 89 presets. With `?all=true` it
  lists 107.
- **Added by preset:** 12 of 12 were added and played. These are
  hikvision, hikvision-nvr channel 2, dahua, dahua-nvr channel 2, tapo,
  foscam, axis, uniview, swann channel 1, wansview, i-pro and yi-hack.
  - Each add took 56 to 153 ms.
  - The headless viewer (`live_probe`, sub stream, 4 s) got 39 to 69
    H.264 frames from each.
  - i-PRO's main stream is H.265 and its sub stream H.264. Both were
    added.
- **A wrong password** (dahua-nvr channel 3): `409 camera_auth_failed`,
  "camera rejected the login (3 wrong tries lock it for 30 min)".
  mediamtx logged **1** refused login: the sub stream wasn't tried.
- **Nothing at the brand's paths** (milesight, whose `/main` isn't
  served): `409 no_stream`.
- **Nothing at the address** (tapo at `127.0.0.1:9`): `409 camera_offline`,
  "nothing answered at 127.0.0.1:9".
- **A pasted link with its login inside** (eufy,
  `rtsp://qa-brand:…@127.0.0.1:18990/live0`): `201`, named "eufy". It
  played (64 frames).
- **What the hub stored:**
  - Every link is stored without its login.
  - 0 links or details hold the password.
  - 0 of the hub's log lines hold it.
  - The hub logged 0 errors.

mediamtx treats `cam/realmonitor?channel=1&subtype=0` and `…subtype=1` as
the same path, so Dahua's sub stream reads 1280×720 here (hub/AGENTS.md,
Traps).

## The app (Phone only, two brands)

**Captured:** `presets_qa.sh journey`. It runs
`integration_test/brand_presets_test.dart` under the emulator lock. Setup:

- **Device:** the `camstead_presets_api36` emulator, its own AVD in
  `app/build/avd-presets`: `emulator-5602`, Android 16 (API 36, x86_64,
  Google APIs).
- **Build:** a debug build of this branch, with the hub library rebuilt
  from it (`make native`).
- **Theme:** the default Lagoon theme.
- **Mode:** Phone only. The hub runs inside the app and reaches the test
  camera at `10.0.2.2:18990`.

The journey adds a Hikvision camera, found by searching. Then it adds
channel 2 of a Dahua recorder, after one wrong password. Then it opens live
view on each camera. Results (`results.txt`):

```text
Hikvision camera added at 10.0.2.2:18990
Dahua recorder: a wrong password, said once
Dahua recorder channel 2 added
Gate: live
Yard: live
```

| # | Screen | File |
|---|---|---|
| 1 | Add a camera (Phone only, nothing found) | `01_add_camera.png` |
| 2 | Other camera: Which brand?, search, Paste link | `02_brands.png` |
| 3 | Searching "hik" | `03_brand_search.png` |
| 4 | Hikvision: Which kind? | `04_brand_lines.png` |
| 5 | Hikvision's form: its setup line, address, login with the lockout | `05_hikvision_form.png` |
| 6 | Added | `06_hikvision_added.png` |
| 7 | Dahua recorder, channel 2: Wrong camera password | `07_dahua_wrong_password.png` |
| 8 | The right password | `08_dahua_form.png` |
| 9 | Added | `09_dahua_added.png` |
| 10 | Both cameras | `10_cameras.png` |
| 11 | Gate, live | `11_live_gate.png` |
| 12 | Yard, live | `12_live_yard.png` |

```bash
nix develop -c docs/qa/2026-10-18-brand-presets/presets_qa.sh emulator
(cd app && make native)
nix develop -c docs/qa/2026-10-18-brand-presets/presets_qa.sh journey docs/qa/2026-10-18-brand-presets
```

Run the journey with `TMPDIR` and `JAVA_TOOL_OPTIONS=-Djava.io.tmpdir=…`
on the real disk when `/tmp` is full. The goldens for these screens are in
`app/test/goldens/brand_presets_golden_test.dart`: Lagoon, Lagoon Night
and Sunrise, at 1× and 2× text.

## Not verified here

- **No real camera of any brand.** Paths, ports and lockouts come from the
  makers' documents or community sources (`docs/research/2026-10-18-camera-brands.md`).
- **The discovery probes** (SADP, DHIP, port sweeps, HTTP banners, MAC
  prefixes) ran only against recorded replies and loopback fakes in
  `cargo test -p camstead-presets`.
- **The native Dahua and Hikvision paths and ONVIF-first** ran only
  against fakes (`cargo test -p camstead-hub --test presets`).
