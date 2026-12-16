# Hub console — 2026-10-08

The loopback dev page (`--dev-http`) rebuilt as a themed hub console: camera
cards with pictures, status, activity and capabilities; live SD/HD with time
to first frame; snapshots; simulated detections; privacy mode; all 16 app
themes (plus Match system) with the app's fonts, radii and shadows.

## Screenshots (demo cameras)

`make demo` (examples/dev_demo.rs: four demo cameras using the app's demo
illustrations: online with a person, online, privacy on, offline), captured
with headless Chrome:
`google-chrome-stable --headless=new --force-prefers-reduced-motion --window-size=1280,1060 --screenshot=… 'http://127.0.0.1:8182/?theme=<id>'`
(phone: `--window-size=390,1700 --force-device-scale-factor=2`; picker: `…/?theme=sunrise#themes`).

| # | Screen | File |
|---|---|---|
| 01 | Cameras, Lagoon (default light) | [01_lagoon.png](01_lagoon.png) |
| 02 | Cameras, Lagoon Night (default dark) | [02_lagoon_night.png](02_lagoon_night.png) |
| 03 | Cameras, Sunrise | [03_sunrise.png](03_sunrise.png) |
| 04 | Cameras, Neon (Space Grotesk, tighter corners, glow) | [04_neon.png](04_neon.png) |
| 05 | Phone width, Lagoon Night | [05_phone_lagoon_night.png](05_phone_lagoon_night.png) |
| 06 | Theme picker over Sunrise | [06_theme_picker.png](06_theme_picker.png) |

## Real camera (no screenshots kept)

A second hub on a copy of the dev database (separate ports, deleted
afterwards) against the test E1 Pro, benchmark mode
`http://127.0.0.1:8183/?bench=sub&n=4`: first frame 180, 165, 152 and 155 ms
(offer 120–135 ms, answer 132–148 ms), 896×512. Each restart closed the
previous hub session at once through `DELETE /dev/live/{session}`. The playing
card (LIVE pill, SD · 896×512, Stop, stats) was checked privately.

## Checks

- `cd hub && make check`: 102 tests, including `dev::tests` (themes and fonts
  equal `app/assets`, every listed theme embedded, CSS names only embedded
  fonts) and `hub_console_serves_page_themes_fonts_and_controls`.
