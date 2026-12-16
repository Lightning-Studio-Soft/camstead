# App foundation QA: 2026-10-04

Recaptured 2026-10-05 after the Events tab became History (tabs: Cameras ·
History · Settings).

Android emulator (AVD `camstead_api36`: Pixel-size phone, 1080×2400 at 420 dpi,
Android 16 / API 36, Google APIs x86_64; a second, read-only instance on
`emulator-5580`), **debug build**, English, **demo mode** ("Try demo": the
bundled demo hub; every picture and clip is drawn by
`app/test/tool/demo_assets_test.dart` and `app/tool/render_demo_clips.sh`, no
frame from a real camera). The emulator's animation scales are 0, which
Android reports as "remove animations", so the app ran in reduce-motion mode
(it doesn't change a still frame).

Captured with `make screenshots DEVICE=emulator-5580
SHOT_THEMES=lagoon,lagoon_night,sunrise,neon SHOT_OUT=build/shots4`: the
journey `app/integration_test/screenshots_test.dart` drives the app and prints
a marker per screen; `app/tool/capture_shots.sh` takes `adb exec-out
screencap` at each marker. Frames scaled to 50% (540×1200).

| # | Screen | File |
|---|---|---|
| 1 | Welcome (Lagoon, the default light theme): one headline, Pair hub, Try demo | `01_welcome.png` |
| 2 | Cameras, 2-column grid: hub name, Demo pill, Home/Away, activity badges, picture times, an offline camera | `02_cameras_grid.png` |
| 3 | Camera view: live (demo engine), LIVE dot, HD chip, PTZ joystick, Snapshot, hold-to-confirm Siren, recent events | `03_camera_view.png` |
| 4 | History (All): kind and camera chips, clip cards by day (thumbnail, length, what was seen), events without video as compact rows, an ongoing one | `04_history.png` |
| 5 | Clip player: the clip playing, scrubber, 1×/2×, Save · Rename · Trim · Share · Delete, details | `05_clip_player.png` |
| 6 | Settings | `06_settings.png` |
| 7 | Appearance: live preview tile, theme strip, accent, font | `07_appearance.png` |
| 8 | Theme gallery: every theme as a live miniature, Auto first | `08_theme_gallery.png` |
| 9 | Hub: name, role, version, paired phones | `09_hub.png` |
| 10 | Invite family: QR code of a fresh pairing link, expiry, Share | `10_invite_family.png` |
| 11 | Pair your hub: viewfinder (the headless emulator's camera is black), Paste link | `11_pair_hub.png` |
| 12 | Add a camera: network scan, address, Other camera (RTSP) | `12_add_camera.png` |
| 13 | Cameras, large single-column layout | `13_cameras_large.png` |
| 14 | Cameras, compact list layout | `14_cameras_list.png` |
| 15–26 | Screens 1–12 in Lagoon Night (the default dark theme) | `15_welcome_night.png` … `26_add_camera_night.png` |
| 27 | Welcome in Sunrise | `27_welcome_sunrise.png` |
| 28 | Cameras in Sunrise | `28_cameras_grid_sunrise.png` |
| 29 | Camera view in Sunrise | `29_camera_view_sunrise.png` |
| 30 | History in Sunrise | `30_history_sunrise.png` |
| 31 | Appearance in Sunrise | `31_appearance_sunrise.png` |
| 32 | Cameras in Neon (sharp corners, Space Grotesk) | `32_cameras_grid_neon.png` |
| 33 | Camera view in Neon | `33_camera_view_neon.png` |
| 34 | Clip player in Neon | `34_clip_player_neon.png` |
| 35 | Theme gallery in Neon | `35_theme_gallery_neon.png` |
| 36 | Customized: Lagoon with a rose accent, Manrope, round corners | `36_cameras_custom.png` |
| 37 | Appearance with those settings selected | `37_appearance_custom.png` |

Golden images of the same screens (Lagoon, Lagoon Night and Sunrise at 1× and
2× text) are in `app/test/goldens/goldens/linux/`.

## Against the real hub

`app/integration_test/real_hub_test.dart` on the same emulator, against the
hub on this machine (`https://192.0.2.10:8443`, the test Reolink E1 Pro),
with a link from `cd hub && make pair`: pairing over the pinned certificate
2.0 s; first live frame (sub stream, WebRTC) 1.9 s; HD swap without a gap
2.7 s (the SD session closed after the HD first frame); PTZ right then left
(the camera ends where it was); events with snapshots; an event clip fetched
through the pinned client and playing. The siren was never sounded. Those
frames are from a real camera and are kept out of git (rule 11).
Today `make pair` pairs only a hub's first device: on this hub, which has
an owner, re-run with an invite instead (Share on the owner's phone, or
`POST /v1/pairing-codes` with the owner's token).

One hub-side issue found: when an offer has an audio m-line the hub rejects
it as `m=audio 0 UDP/TLS/RTP/SAVPF ` with no payload type, which Android's
libwebrtc refuses to parse ("SessionDescription is NULL"). The app now offers
video only.
