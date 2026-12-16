# Camera settings in sections; one look for the new pages (2026-10-17)

A UX pass after the day's Reolink-parity features. App only: no hub, cloud
or contract change.

- **Frames:** golden renders, not a device. The Linux golden renderer
  (`cd app && make check`), demo data, no camera frames.
- **Themes:** Lagoon, Lagoon Night and Sunrise, at 1× and 2× text, in each
  file.
- **Tests:** `test/goldens/camera_settings_golden_test.dart` and the
  goldens of the other screens below. Rows per capability, mode and role
  are in `test/features/cameras/camera_settings_test.dart`.

| # | Screen | File |
|---|---|---|
| 1 | Camera settings, a camera with everything (owner, with a hub and Camstead cloud) | `01_camera_settings_full.png` |
| 2 | Camera settings, a plain RTSP camera: what it hasn't got is hidden, one quiet line | `02_camera_settings_rtsp.png` |
| 3 | Camera settings in Phone only (an ONVIF camera): what needs a hub says so | `03_camera_settings_phone_only.png` |
| 4 | Live view's presets with Edit (owners, admins) | `04_live_presets_edit.png` |
| 5 | Pan and tilt on a camera with nothing to set | `05_ptz_nothing_to_set.png` |
| 6 | The needs-a-hub sheet, its reason in one line | `06_needs_a_hub.png` |
| 7 | Email alerts in Phone only, "See how" | `07_email_phone_only.png` |
| 8 | Settings → Email in Phone only | `08_hub_email_phone_only.png` |
| 9 | Email alerts read only (an admin): the notice at the top | `09_email_read_only.png` |
| 10 | Detection read only (an admin) | `10_detection_read_only.png` |
| 11 | A week of hours (email, FTP) | `11_email_week.png` |
| 12 | History → Day | `12_history_day.png` |

## Camera settings

The sections, most used first. Each one shows only if it has a row.

1. **Name, Groups.** No header (the page title says it). Members see
   these two read only, with "Only owners and admins change these".
2. **Recording:**
   - Record to the hub ("Record to this phone" in Phone only).
   - Cloud recording (the owner, in a build with the cloud).
   - **Record to its card** (new; a Reolink with a card): the camera's
     own recording settings, one tap instead of three.
3. **Detection and privacy:** Detection, Privacy masks.
4. **Controls:** Pan and tilt, Siren, Floodlight.
5. **Alerts and uploads:** Email alerts, FTP upload.
6. **Advanced:** On the camera (Reolink). Its line no longer says "its
   recording": that's row 2's.

Then "Some settings aren't on this camera" if anything was left out, and
Remove camera.

**Hidden** when the camera can't (counted for the quiet line, never
listed):

- detection settings, masks
- pan and tilt with nothing to set: no presets, guard, patrol, tracking or
  calibration (turning is live view's)
- siren, floodlight settings, FTP
- the card, the camera's own settings
- email when the camera can't mail and reports no detections: the hub
  only mails detections

**Kept, with their line:**

- Phone only: "Record to this phone · Records only while Camstead is
  open".
- Phone only: cloud recording and the hub's email say "Needs a hub at
  home" and open the needs-a-hub sheet.
- With a hub: "Email alerts · Sent by your hub" (the hub mails for a
  camera that can't).

**Not counted as missing:** a row left out for the role or the build
(cloud recording for an admin, or without the cloud). Nothing is missing
from the camera there.

**Admins:** for a camera that can't mail, Email reads "Sent by your hub,
set by the owner" with no chevron. That page is the owner's, and it used to
open on a lock.

**Code:** each section is one builder in `camera_settings_screen.dart`
(`_recording`, `_detection`, `_controls`, `_delivery`, `_advanced`) on a
small `_Section` with `add` and `addIf(has: …)`. A new row (Time lapse) is
one `addIf` in its section.

## Long press and live view

Every common action takes one or two taps:

- **Settings:** a long press, or live view's gear.
- **Rename, groups:** a long press.
- **Presets:** a chip under the joystick.
- **Siren:** hold to confirm.
- **Light:** its switch.

What changed:

- **Presets → Edit** (owners and admins) opens Pan and tilt to rename or
  delete them. Renaming used to take three taps through settings. The
  presets reload when it closes.
- **Long press → Settings** now passes the camera, so the page shows at
  once, like from live view and Settings → Cameras. It used to wait on a
  spinner.

## The new pages

**Copy:**

| Was | Now | Why |
|---|---|---|
| "This camera has no privacy masks" | "No masks on this camera" | headline was 6 words |
| "This camera can't upload to FTP" | "No FTP on this camera" | headline was 6 words |
| "Only the owner can change these" | "Only the owner changes these" | headline was 6 words |
| the four needs-a-hub sheet lines | "Uploads need a hub that stays on." etc. | each took 2 lines |
| "Cloud recording takes the camera's FTP. Yours stops." | "Cloud recording uses the camera's FTP" | two sentences |
| "Pair hub", which opened the sheet | "See how" | the button said something else |
| "Unsaved changes", "Changed elsewhere, reloaded", "Tap or drag to switch hours" | "Discard changes?", "Changed elsewhere; reloaded", "Tap or drag the hours" | these differed between pages |

**Read-only states, one look:**

- A new `CsNotice` (design system: a lock and one line, at the top) on
  Detection, Privacy masks, the zone editor, Email, FTP and the week
  editor. It replaces two private copies, and the centred captions under
  the picture or grid.
- The week editor no longer tells the owner "Only the owner…" while a
  save or test is running. The weeks just wait.
- Admins see cloud recording's FTP notice, but no way into the owner's
  plan.
- Record to the hub has the same lock page as its sibling pages for a
  member's deep link. It used to give a 403 with a Retry that couldn't
  work.

**Dead ends:**

- **Pan and tilt:** a section that fails to load (offline, timeout) now
  shows the reason and Retry. It used to say "Not on this camera". What
  the camera lacks is left out, with the quiet line. A camera with nothing
  to set says "Nothing to set here · Turn it from live view".
- **Email for a camera reached by link:** Retry when the camera doesn't
  load. Also, the request no longer reruns on every rebuild.
- **The hub's mail for a camera with no detections:** a row saying so,
  not an empty card.
- **History → Day:**
  - the camera list failing shows the reason and Retry, not "No cameras
    yet"
  - a skeleton while it loads
  - no camera chip with nothing to pick
  - "Record 24/7 in camera settings" only for owners and admins
- **Day's player:** Retry after a failed video.
- **Record to the hub:** Retry shows the skeleton again.
- **Floodlight:** no empty "Turns on" card when there are no modes.
- **Switches that wait for a server** now say so:
  - Email and FTP: "Set a server first"
  - Settings → Email: "Needs a server, sender and recipient"

**Tokens:** the week editor's hour cells and the Day bar's marks and
legend took fixed radii. They now come from `t.radii.xs`, so they follow a
theme's radius scale (Sunrise).

**Strings removed:** the five "Not on this camera" strings, now unused.

## Left for later

- **Two week grids:** siren's (`week_grid.dart`) and email/FTP's
  (`week_editor_screen.dart`) still differ: start of the week, labels,
  buttons, Save. They should share one grid.
- **History's segmented control at 2× text:** it still puts "Saved"'s icon
  above the label (frame 12).
