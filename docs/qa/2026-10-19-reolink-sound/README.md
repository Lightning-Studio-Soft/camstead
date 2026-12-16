# A real Reolink's sound after G.711 (ADR 0050), 2026-10-19

ADR 0050 changed the AAC path too: the Opus encoder now runs at the
camera's own rate (the E1 Pro's 16 kHz) instead of a resample to 48 kHz.
Its own tests used test patterns only; this checks the test E1 Pro
(firmware v3.1.0.4417) through a fresh hub at 457dc19.

- `real_sound_qa.sh <out> [host]`, under the camera lock, in
  `nix develop .#rust`: a fresh hub (`--no-cloud`, no time zone set, so it
  writes nothing to the camera), the camera added with its test login
  (`CAM_USER`/`CAM_PASS` from `~/.config/camstead/cam.env`, never
  printed), then headless Chrome on the hub's console for 30 s on the sub
  stream and 30 s on the main one (the E1 Pro serves one at a time). Only
  counts are kept: no sound is stored. The camera is removed from the
  hub at the end.

| Stream | Video | Opus packets in 30 s | Samples played | Concealed |
|---|---|---|---|---|
| sub (896×512, 10 fps) | 296 frames | 1,488 | 1,428,960 | 4,900 (0.34 %) |
| main (2880×1616, 20 fps) | 514 frames | 1,287 | 1,227,840 | 5,593 (0.46 %) |

The hub's log: `audio=AAC-LC 16000 Hz, 1 channel(s)` for both streams.
`failures: 0`.
