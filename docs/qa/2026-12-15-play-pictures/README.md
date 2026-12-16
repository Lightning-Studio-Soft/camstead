# Google Play pictures in the App Store set's look (2026-12-15)

The Play phone and 10" tablet pictures: a headline above the real app in our own
thin frame, the same fonts, colours and spacing as the App Store set
(`docs/qa/2026-12-13-store-media/frames/frames.py`). The pictures and the scenes'
videos are kept out of git.

## What is drawn

`app/test/store/play_shots_test.dart` draws the whole app with its own widgets in a
widget test, as an Android phone (1080 x 1920 at 2.625) and a tablet on its side
(2560 x 1600 at 2.0, 1280 x 800 dp: the rail and two panes), under a drawn
Android status bar at 9:41. Lagoon (Lagoon Night for the dark ones), time zone
America/New_York, "now" is Monday 14 December 2026, 9:41.

- Not demo mode: a paired fake hub (`FakeHubRepository`, the demo hub's data) with four
  online cameras, Front Door, Driveway, Backyard and Living Room, no demo banner,
  nothing offline, no groups, the setup guide dismissed, alerts allowed on the phone.
  The hub is on Away (a real tap on "I'm away"), keeps clips on itself, with an
  Away-in-office-hours and Home-at-night schedule.
- The cameras' pictures, their live view and the events' pictures are frames of the
  computer-made scenes (`scenes.sh`), served to the app by an asset bundle in place
  of `assets/demo/*.png`. Live view shows a still that drifts slowly, as the demo does.
- No Android lock screen: 06 is the app's own Snooze (1 hour) on Backyard's alerts page
  in the dark theme.

| # | Headline | Screen | Ground |
|---|---|---|---|
| 01 | All your cameras together | Cameras (tablet: Driveway live beside the list) | dark |
| 02 | See who's at the door | Front Door live | light |
| 03 | Only the alerts you want | Backyard alerts (tablet: Settings, Alerts) | light |
| 04 | Find the moment | History (phone only) | light |
| 05 | Home and Away, automatic | Home & Away | light |
| 06 | Quiet for an hour | Backyard alerts, snoozed, dark (phone only) | dark |
| 07 | Recordings stay on your hub | Clip storage | light |
| 08 | Light or dark | Cameras in the dark theme | dark |

The tablet set has 01, 02, 03, 05, 07 and 08: its History opens a clip in the second
pane (a video, not drawn here), and Snooze is on a full-width page.

## Make them again

```bash
cd app   # needs ffmpeg, chrome and python3 (FFMPEG=, CHROME= to say which)
export TZ=America/New_York TMPDIR=$PWD/build/tmp
S=$PWD/build/tmp/scenes R=$PWD/build/tmp/raw
../docs/qa/2026-12-15-play-pictures/scenes.sh <scene videos folder> $S   # frames of the scenes
CAMSTEAD_STORE_SCENES=$S CAMSTEAD_STORE_OUT=$R nix develop .. -c \
  fvm flutter test test/store/play_shots_test.dart                           # raw screens
cd .. && python3 docs/qa/2026-12-15-play-pictures/frames.py app/build/tmp/raw <out folder>
```

(Use the repo's absolute paths for the `<…>`.) Without the two variables the test skips,
like off Linux. `frames.py` writes `android_phone/03_phone_NN_name.png` (the pattern
`cloud/infra/stores/play_listing_images.sh` reads) and `android_tablet10/04_tablet10_NN_name.png`,
1080 x 1920 and 2560 x 1600, 24-bit PNG without alpha, and a `contact.jpg` in each.

Traps: the scene bundle must read files synchronously (a real file read never completes
under fake async); a hub that is not demo mode needs the lock offer answered, the setup
guide dismissed and an `AlertPermission` fake, or Cameras opens a sheet and two cards.
