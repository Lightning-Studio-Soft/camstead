# The drivers other brands use, on a real camera, 2026-10-21

The test E1 Pro also speaks plain RTSP and (when enabled) ONVIF, so it
stands in for the cameras of other brands that reach Camstead through the
generic drivers. A fresh hub (`--no-cloud`, no time zone set: nothing
written to the camera), with the camera's login from the environment, under
the camera lock:

```sh
nix develop .#rust -c app/tool/lock.sh camera docs/qa/2026-10-21-other-drivers-real/real_drivers_qa.sh <out> <camera>
```

| Part | Result |
|---|---|
| 1. ONVIF driver (ADR 0051), first run | skipped: ONVIF was off on the camera (`GetNetPort`: `onvifEnable` 0; a reset E1 Pro ships that way) |
| 2. RTSP driver with the camera's own links (ADR 0052's pasted link) | added in 3.1 s as `rtsp`; streams main H.264 2880×1616 and sub H.264 896×512, sound on |
| live view, sub, 20 s (headless Chrome) | 212 frames, connected; 991 Opus packets, 946,080 samples, 86,351 concealed (9.1 %) |
| live view, main, 20 s | 360 frames, connected; 901 Opus packets, 875,040 samples, 11,246 concealed (1.3 %) |
| the password in the hub's log | 0 lines |

`failures: 0`. No PTZ move, no sound played, no setting written; the camera
was removed from the hub at the end.

**The sub stream's 9.1 % was a start-up blip:** a 60 s run right after
(`SOAK_SECS=60`) gave sub 598 frames, 2,991 Opus packets, 4,784 of
2,871,360 samples concealed (0.17 %), and main 1,175 frames, 2,948
packets, 561 of 2,819,520 concealed (0.02 %), in line with the Reolink
driver on 2026-10-19 (0.34 %, `docs/qa/2026-10-19-reolink-sound`).

## ONVIF on (2026-10-21)

ONVIF was then turned on, with one `SetNetPort` and every other field written back as read: the only
changed field was `onvifEnable` (0 → 1); port 8000 answered after. Then the
same script, `SOAK_SECS=30`:

| Part | Result |
|---|---|
| ONVIF driver: added | 6.4 s, model "Reolink E1 Pro"; main H.264 2880×1616 20 fps, sub H.264 896×512 10 fps |
| capabilities | snapshot, audio, talk, PTZ pan and tilt with presets (no zoom), detections motion, person, vehicle, pet |
| snapshot | HTTP 200, 142,439 bytes, a JPEG |
| presets (read only) | 0 saved, no error |
| live view, sub, 30 s | 299 frames, 1,497 Opus packets, 1,239 of 1,428,960 samples concealed (0.09 %) |
| live view, main, 30 s | 578 frames, 1,456 packets, 8,916 of 1,395,840 concealed (0.64 %) |
| events | a `person` event from the camera's ONVIF pull point during the run (ADR 0051's item names) |
| RTSP driver, again | sub 298 frames (0.20 % concealed), main 569 frames (0.91 %) |

`failures: 0`.

## After the Tapo driver was added (2026-10-22)

ADR 0059 changed the media engine's source (a driver's frame source beside
RTSP), so the same script ran again, `SOAK_SECS=30`, with the machine loaded
(load average 40–52):

| Part | Frames in 30 s | Sound concealed |
|---|---|---|
| ONVIF, sub | 294 | 6,958 of 1,416,000 (0.49 %) |
| ONVIF, main | 513 | 15,432 of 1,244,640 (1.24 %) |
| RTSP, sub | 305 | 7,379 of 1,430,880 (0.52 %) |
| RTSP, main | 586 | 14,516 of 1,415,040 (1.03 %) |

`failures: 0`. An earlier attempt on the same tree failed (main 241 frames,
56 % concealed, then "no answer from the RTSP server"): the camera had
dropped off the network, every port closed for 12 minutes, and came back by
itself. The
script now prints the hub's error when an add fails.
