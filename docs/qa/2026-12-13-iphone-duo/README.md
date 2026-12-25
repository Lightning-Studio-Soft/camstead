# The iPhone Duo, closed, upright and on its side (2026-12-13)

ADR 0122, `app/agent-notes/layout.md` "The iPhone Duo".
The app in demo mode on the iPhone Duo simulator (iOS 27.1, Xcode 27.1), held
and pressed by `app/tool/duo_strip/run.sh` (XCTest). Every picture is the
demo's own art. Dark ones are Lagoon Night, the light ones Lagoon.

| Picture | Shows |
|---|---|
| `01_before_after.png` | Rows 1 and 3 before the change, rows 2 and 4 now. Upright: Cameras, live view, a clip, Settings. On its side: Cameras, live view, live view full screen |
| `02_closed_light.png`, `03_closed_dark.png` | Closed and upright: Cameras, live view, History, a clip, the Trim sheet, Settings, Appearance |
| `04_side_light.png`, `05_side_dark.png` | The same, closed and on its side |
| `06_full_screen.png` | Full screen: live view and a clip with its controls |
| `07_case_edge.png` | 2026-12-22, the narrower screen iOS's "Shift Left Edge" makes (`CASE_EDGE=5`): Cameras, live view, a camera's alerts |

The phone open, the strip on the left and an ordinary iPhone on its side are
goldens: `app/test/goldens/goldens/linux/duo_*.png`.

## Measured in the running app

| Held | Window | Left | Top | Right | Bottom |
|---|---|---|---|---|---|
| Closed, upright | 466×678 | 0 | 0 | 84 | 34 |
| Closed, on its side | 678×466 | 0 | 0 | 84 | 34 |
| The same, turned the other way | 678×466 | 84 | 0 | 0 | 34 |
| Upright, "Shift Left Edge" on (a real phone, iOS 27.4) | 461×678 | 0 | 0 | 84 | 34 |

## What the pictures found, and its fix

- Before, the clock lay on a clip, and full screen's Close on the LIVE label.
- A header's wash ended in a hard edge at the strip: it now runs on under it.
- A clip had no full screen. It has one now, with the scrub bar and Play.
- The Trim sheet on its side filled the display. Nothing was left to tap, and
  pulling its handle opened Notification Center. A long sheet now leaves 48
  points above it on any phone on its side.

## Not tried

- App lock beside the strip has a test and no picture. The ring sheet has
  neither of its own.
- This app on a real iPhone Duo with iOS's "Shift Left Edge" on: the size above
  is that phone's, the pictures are the Simulator's.
- That setting with the phone on its side, which is how a full-screen video is
  held: nobody has measured it.
- The phone open: no script opens the simulated one. Its sizes are the
  display's, its safe area is worked out from the closed one.
- flutter/flutter#195401 (a black screen on a cold start with the phone
  open): the app makes its engine the way that is reported to work there, which
  only the phone can prove.
