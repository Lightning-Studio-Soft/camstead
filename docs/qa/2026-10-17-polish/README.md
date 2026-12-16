# A polish pass: the SD card, masks, History → Day (2026-10-17)

Four things the iOS Simulator run
(`docs/qa/2026-10-17-ios-sim`, "Seen, not fixed") and the day's merges
showed.

- **Frames:** golden renders, not a device. The Linux golden renderer
  (`cd app && make check`), demo data, no camera frames.
- **Themes:** Lagoon, Lagoon Night and Sunrise, at 1× and 2× text, in each
  file.
- **No device run:** no emulator or Simulator here. Behaviour is checked
  by the widget and bloc tests named below.

| # | Screen | File |
|---|---|---|
| 1 | Camera settings: one "SD card" row in Recording, where three were | `01_camera_settings.png` |
| 2 | The SD card page: state and space, Recording, Schedule, Storage, Format | `02_sd_card.png` |
| 3 | The SD card page with a new card: Format first, nothing to record yet | `03_sd_card_new_card.png` |
| 4 | Privacy masks just saved: the camera's picture is being taken again | `04_masks_updating.png` |
| 5 | History → Day, with Show list | `05_day.png` |
| 6 | Show list: the day's videos, newest first | `06_day_list.png` |
| 7 | The card didn't answer: "Card busy, retrying…" | `07_day_card_busy.png` |
| 8 | Still no answer after the retries: "Card not reachable now", Retry | `08_day_card_unreachable.png` |

## 1. One row for the camera's card

- **Before:** Camera settings → Recording had three rows for the card:
  - "Record to its card" (the camera's `recording` section);
  - "Card schedule" (the week);
  - "Camera's card" (space, overwrite, format).
- **Now:** one row, "SD card · Recording, schedule, space". It shows for
  a Reolink with a card slot or recording to a card. One page, top to
  bottom:
  1. **The card:** its state and space.
  2. **Recording:** the camera's own switches (record to card, around
     the clock), then before and after events.
  3. **Schedule:** the week per trigger. Rows open the week editor; Save
     shows once a week changed.
  4. **Storage:** overwrite when full, and what it records.
  5. **Format,** last, behind its two steps (the owner's).
- **What a camera lacks:**
  - A card that can't record yet (none, new, unreadable) shows only what
    it is (its one line says why). The rest isn't even read.
  - A part the camera hasn't got is left out, with "Some settings aren't
    on this camera" once.
  - A part that failed to load says why, with Retry.
- **The same cubits:** CardCubit, the `recording` section's
  CameraControlsCubit (rows through CameraSettingTile) and
  SdScheduleCubit (SdScheduleWeeks).
  - They're read one after another, the card first: the E1 Pro's HTTPS
    is slow.
  - When full is said once: the card's switch, not the section's
    `overwrite`.
  - Around the clock is in both the switch and the week. A change to one
    reads the other again.
- **Tests:** `test/features/card/card_screen_test.dart` (order, reads, the
  switch and the week reading each other, a part that failed, a new card
  formatted, no card, no slot), `test/features/cameras/media_rows_test.dart`
  (one row).

## 2. Privacy masks: the camera's own picture after a save

- **Before:** the page kept the picture it opened with.
- **Now:** after a save (adding, moving, removing, switching masks off),
  the cubit takes the camera's picture again, twice: 2.5 s after, then
  4 s more.
  - The hub serves a snapshot from its cache for 2 s.
  - The camera blacks out a mask a moment after it answers.
  - A small spinner sits in the picture's corner meanwhile; screen
    readers hear "Updating the picture".
- **Tests:** `test/features/detection/detection_screens_test.dart` (a save,
  then a removal: the picture is replaced; a closed page takes none) and
  `detection_cubits_test.dart` (one effect, then the picture).

## 3. History → Day: short runs and clips

- **Before:** a 2-minute 24/7 run is about half a pixel on a 270 px bar,
  and a tap played the nearest video in time. That was often a card
  recording on another row.
- **Now:**
  - **Taps:** a tap reaches the video under it on its own row, or the
    nearest one within 24 px (a 48 px target however short it is).
    `DayBar.hitAt` picks a moment in that video, and the best source at
    that moment plays: the hub's, then the cloud's, then the card's, as
    before.
  - **Screen readers:** each video is a button, "24/7 video, 2:42 PM,
    2 min 50 s", at least 48 px wide (the painter's semantics).
  - **Show list:** every video of the day, newest first, one row each
    (what, when, how long, where kept). A row plays that video.
- **Tests:** `test/features/hub_recording/day_bar_test.dart` (the hit
  test, a finger 12 px off, the card's row, semantics and its tap, the
  list) and `timeline_cubit_test.dart` (a video picked from the list
  plays even where the cloud has the moment).

## 4. "Card not reachable now"

### What it was

The Day asks the hub for the card on its own. In 2 of 4 runs on the
Simulator the hub answered "unavailable"; separate reads were fine.

- **The hub's limit:** `CameraManager::recordings` gave the whole listing
  20 s: the card's turn, `Search`, then `GetTime`, two HTTPS requests.
  - 20 s is also one request's own limit in `HttpApi::query_slow`, so its
    retry could never run.
  - The hub's notes say a busy E1 Pro takes up to 10 s for a TLS
    handshake, and a search took 7.7 s.
  - That evening the camera was slow at times (20 s timeouts in other
    runs). A listing then fails after one try.
- **Logged at debug:** the hub inside the app logs at info, so the
  failure was never seen. Whether a run timed out or got an error back
  isn't known.
- **Racing 24/7:** a search pauses the E1 Pro's video, so a request right
  after 24/7 meets a camera that's busier still. A second search while
  one ran (a retry) would have waited for the card's turn inside the
  same 20 s.
- **The idle camera** answers fast. `sd_listing_probe`, read only, under
  the camera lock, 2026-10-17 23:0x:

  ```text
  card listing of 2026-10-17, 4 rounds
  round 1: Search 1643 ms (119 files), GetTime 125 ms (ok)
  round 2: Search 414 ms (119 files), GetTime 54 ms (ok)
  round 3: Search 403 ms (119 files), GetTime 76 ms (ok)
  round 4: Search 327 ms (119 files), GetTime 75 ms (ok)
  ```

  So it's the busy camera, not the request. It wasn't reproduced here:
  loading the camera would mean two requests at once.

### The fix

- **The hub:**
  - `SD_LISTING_WAIT`, 45 s (under the app's 60 s), leaves room for the
    search's retry.
  - **The camera's clock** is read once every 5 min
    (`ReolinkDevice::clock_now`, forgotten after a time write through the
    hub), so a listing is one request. reolink_aio keeps the zone it read
    too.
  - **`SdListings`:** one search per camera at a time (a request that
    comes meanwhile gets the same answer), and the last listing when the
    camera doesn't answer (younger than 30 min). A failure is logged as a
    warning, with how long it took.
  - **Tests:** `local_recording::tests::sd_listings` (kept a while, one
    search for two requests, the last listing on a failure, none when too
    old or the card is gone) and `sd::tests` (the clock reading).
- **The app:**
  - A card that doesn't answer is read again on its own, after 5, 15 and
    30 s: "Card busy, retrying…".
  - Then "Card not reachable now" with Retry.
  - Another day, or leaving the page, stops the retries. Each search
    pauses the camera's video, so there are only a few.
  - **Tests:** `day_bar_test.dart` ("History → Day") and
    `timeline_cubit_test.dart` ("a busy card").

## Commands

```sh
cd app && TMPDIR=$PWD/build/tmp nix develop .. -c make check
cd hub && CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=6 nix develop ..#rust -c make check
# The camera's card listing, read only, under the camera lock (reset camera: empty CAM_PASS)
cd hub && nix develop ..#rust -c cargo build -p camstead-reolink --example sd_listing_probe
CAM_PASS= app/tool/lock.sh camera hub/target/debug/examples/sd_listing_probe 192.0.2.157 2026-10-17 4
```
