# Roles and feature journeys (2026-10-11)

Two on-device journeys in demo mode, for the cases that had none:

- `integration_test/roles_test.dart` runs demo mode as each role (owner,
  admin, member, viewer, guest), then a guest outside their hours. It
  checks what each screen shows or hides, following the role table in
  `contracts/hub-api.md` ("People: roles, scopes and guests").
- `integration_test/features_test.dart` runs as the owner: siren, talk,
  snapshot, light, clip rename and share, a guest invite, a Home & Away
  rule, the clip storage folder and a camera rename.

**Captured:** Android emulator `emulator-5560` (`sdk_gphone64_x86_64`,
API 36, 1080×2400), debug build of this tree (`d88ce24` plus uncommitted
changes), Lagoon theme (light), 1× text, demo mode only. Screenshots come
from `tool/capture_shots.sh` when a journey prints `CAMSTEAD_SHOT`:

```bash
cd app
nix develop ..# -c tool/lock.sh emulator tool/capture_shots.sh emulator-5560 \
  <out> integration_test/roles_test.dart
nix develop ..# -c tool/lock.sh emulator tool/capture_shots.sh emulator-5560 \
  <out> integration_test/features_test.dart
```

How the journeys run:

- `launchApp` (`integration_test/support.dart`) takes `demoRole` and
  `demoScope`. Demo mode then runs as that role, with a share of the
  cameras. The app itself doesn't change.
- Scopes used: the member sees Indoors plus the Backyard, the viewer sees
  both groups, and the guest sees the Living Room only.
- Shares stop where the system share sheet would open: the journeys pass
  the app's `RecordingSharer`.
- The siren journey fails before it sounds anything unless the active hub
  is the demo hub. It never reaches a real camera.

| # | Screen | File |
|---|---|---|
| 1 | Owner: cameras, Add and Home/Away | `01_owner_cameras.png` |
| 2 | Owner: live view with every control | `02_owner_live.png` |
| 3 | Admin: invite roles (no Admin) | `03_admin_invite.png` |
| 4 | Member: two cameras, Home/Away, no Add | `04_member_cameras.png` |
| 5 | Member: live view with controls | `05_member_live.png` |
| 6 | Member: Home & Away, read only | `06_member_home_away.png` |
| 7 | Viewer: three cameras, no Home/Away | `07_viewer_cameras.png` |
| 8 | Viewer: watch, sound, snapshot, SD card | `08_viewer_live.png` |
| 9 | Viewer: a clip, Share only | `09_viewer_clip.png` |
| 10 | Viewer: Settings → Hub, no invite | `10_viewer_hub.png` |
| 11 | Guest: live view, watch only | `11_guest_live.png` |
| 12 | Guest: camera settings locked | `12_guest_camera_settings.png` |
| 13 | Guest outside hours: access paused | `13_guest_paused.png` |
| 14 | Guest outside hours: back at a time | `14_guest_back_at.png` |
| 15 | Guest outside hours: History | `15_guest_history.png` |
| 16 | Guest outside hours: Settings → Hub | `16_guest_hub.png` |
| 17 | Siren on, with Stop | `17_siren_on.png` |
| 18 | Talking | `18_talk_on.png` |
| 19 | Clip renamed | `19_clip_renamed.png` |
| 20 | Guest invite: the QR code | `20_invite_qr.png` |
| 21 | New rule with no day: Save off | `21_rule_no_days.png` |
| 22 | Clip storage: a folder it can't use | `22_storage_unreachable.png` |
| 23 | Clip storage: folder saved | `23_storage_saved.png` |
| 24 | Camera renamed to "Lounge" | `24_camera_renamed.png` |

## Results

Both files passed: roles 6 of 6, features 8 of 8. The full lines are in
`results.txt`.

**Roles**

| Check | Owner | Admin | Member | Viewer | Guest |
|---|---|---|---|---|---|
| Cameras on the grid (scope) | 4 | 4 | 2 | 3 | 1 |
| Add camera | ✓ | ✓ | – | – | – |
| Home/Away switch (switched and back) | ✓ | ✓ | ✓ | – | – |
| Joystick, siren, talk, record, privacy | ✓ | ✓ | ✓ | – | – |
| Light (Backyard) | ✓ | ✓ | ✓ | – | not in scope |
| Snapshot, sound, SD card | ✓ | ✓ | ✓ | ✓ | ✓ |
| Clip: share | ✓ | ✓ | ✓ | ✓ | ✓ |
| Clip: keep, rename, trim | ✓ | ✓ | ✓ | – | – |
| Clip: delete | ✓ | ✓ | – | – | – |
| Settings: Home & Away | edit | edit | read | – | – |
| Settings: Clip storage | ✓ | ✓ | – | – | – |
| Camera settings (also by link) | ✓ | ✓ | locked | locked | locked |
| People: everyone, remove, invite | ✓ | ✓ | only this phone | only this phone | only this phone |
| Invite roles | admin, member, viewer, guest | member, viewer, guest | – | – | – |
| Rename the hub | ✓ | – | – | – | – |

The demo hub also refused the same calls a real hub refuses: PTZ, Home/Away,
camera settings, storage, invites, the hub's name and away access, each by
role as in the table.

**Guest outside their hours**

- With no hours left, Cameras says "Access paused" and shows no camera.
- With hours later today, it says "Back at …".
- History says "Outside your hours".
- Settings → Hub marks this phone "Outside hours".
- When the hours start, Retry brings the camera back.

**Features (owner)**

- Siren: a tap does nothing; a full hold sounds it; Stop turns it off.
- Talk: on, then off. In demo mode no microphone is used.
- Snapshot: shared as `camstead-living-room-<time>.jpg`.
- Light (Backyard): on, then off.
- Clip: renamed (spaces trimmed), shared as `camstead-<clip id>.mp4`, and
  an empty name goes back to what was seen.
- Invite a guest: with no camera picked, Create link is off. With the
  Backyard picked, it shows the QR code, shares the link, and New link
  goes back to the form.
- Home & Away: a rule with no day can't be saved. A weekend Home rule is
  added, then deleted.
- Clip storage: the folder `backup` is refused and nothing is saved. The
  folder `/mnt/backup/camstead` is saved, and its clips wait to be copied.
- Camera rename: a blank name changes nothing. "Lounge" shows in Settings
  and on the grid.

## Bugs found (all fixed the same day)

The screenshots show them as found. After the fixes both journeys passed
again (roles 6/6, features 8/8), and the role journey now checks that a
phone's own row names its cameras.

- **1:** every role loads its groups (`HubSettingsCubit`).
- **2:** History shows a clock when outside hours, and Wi-Fi off only when
  offline.
- **3:** the copy says "Only owners and admins change these" and "Owner or
  admin access needed".
- **4:** Clip storage says "Check the path, bucket and keys"; the hub's own
  words stay in the logs.


1. **Wrong camera count on your own row in Settings → Hub.** Members,
   viewers and guests whose cameras come from groups see the wrong count.
   - Steps: demo as a viewer with the Indoors and Outside groups (three
     cameras), then Settings → Hub.
   - Expected: "Viewer · Indoors, Outside".
   - Actual: "Viewer · No cameras" (`10_viewer_hub.png`).
   - Cause: `HubSettingsCubit.load` only fetches groups for owners and
     admins, and `scopeLabel` needs them to name groups. A hub lists the
     groups a phone can see to every role.
2. **History outside hours looks like a lost connection.** It shows the
   Wi-Fi-off icon and "Outside your hours". Cameras shows a clock and when
   access comes back (`15_guest_history.png`, `14_guest_back_at.png`).
3. **"Owner" where admins can too.** Members read "Only the owner changes
   these" on Home & Away, and camera settings say "Owner access needed".
   Admins can change both.
4. **A raw hub message under Save in Clip storage.** It reads "the test
   file could not be written" (`22_storage_unreachable.png`).

## Not checked here

- **A real hub's own refusals.** These journeys use the demo hub, which
  copies the role table. A real hub as a viewer is in
  `integration_test/sharing_test.dart`. The demo hub lets every role read
  Home/Away, and doesn't check scope for snapshots and PTZ. The app never
  asks for these out of role, so the screens are unaffected.
- **A guest's hours on the demo hub.** The outside-hours journey uses a
  small test-only demo hub in `roles_test.dart`. `FakeHubRepository` has
  no hours.
- **An admin facing the owner's phone.** In demo mode this phone takes the
  role, so there is no other owner to refuse.
- **The microphone, the share sheet and a real siren.** Talk over WebRTC
  (and its permission prompt), the system share sheet, and a real camera's
  siren are not run.
- **Other themes, 2× text and iOS.** The goldens cover the themes and text
  sizes.
