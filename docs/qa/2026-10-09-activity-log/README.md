# Activity log — 2026-10-09

`GET /v1/audit` (owner) lists who did what, newest first, kept 90 days. The
app shows it in Settings → Hub → Activity.

## Real hub binary

The recording QA hub from [clip storage](../2026-10-09-clip-storage/README.md),
with a fresh owner device "Audit QA". Read back with
`GET /v1/audit` (device and camera ids elided):

```text
"actor":"Audit QA","action":"clipDeleted","subject":"Test pattern","detail":null
"actor":"Audit QA","action":"cameraRenamed","subject":"Test pattern","detail":null
"actor":"Audit QA","action":"cameraRenamed","subject":"Driveway","detail":null
"actor":"Audit QA","action":"mode","subject":null,"detail":"away"
"actor":"Audit QA","action":"paired","subject":null,"detail":"owner"
```

The deleted clip's bucket copy was also removed: 4 copies left, down from 5.

## Tests

- **Hub:**
  - `the_activity_log_says_who_did_what`: devices and the hub itself
    ("Sam is home" after the household rule), owner-only, paging.
  - `sd_card_recordings_list_in_utc_and_play_with_range`: playback from the
    SD card is logged as `watched`/`sd`.
  - Store: `audit_pages_newest_first_and_ages_out`.
- **App:** `test/features/settings/activity_test.dart`. Every action has a
  short line and an icon. Unknown actions from a newer hub survive a round
  trip. Paging.
- **Golden:** `app/test/goldens/goldens/linux/activity.png` (three themes,
  1× and 2×).
