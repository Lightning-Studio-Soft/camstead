# Clip storage (NAS folder or bucket) — 2026-10-09

ADR 0010. The hub copies finished clips to a NAS folder or an S3-compatible
bucket, drops its own copy `hubDays` later, and plays the copy back.

## Setup (all local, no real camera or home)

- **Camera:** an ffmpeg test pattern (`testsrc2`, 896×512 H.264 at 10 fps)
  published to `mediamtx` 1.20.1, added to the hub as an `rtsp` camera.
- **Detections:** simulated from the hub console
  (`POST /dev/cameras/{id}/simulate/person`, 6 s each).
- **Bucket:** `rclone serve s3` (rclone 1.75.1) on a scratch folder, with a
  throwaway key. MinIO is marked insecure in nixpkgs.
- **Hub:** `camstead-hub` from this tree on a scratch data dir, with
  `--cloud-url` pointing at the in-memory rendezvous
  (`cloud/crates/rendezvous/examples/memory_rendezvous.rs`).
- **Target:** `{"kind":"s3","endpoint":"http://127.0.0.1:9100", "bucket":"camstead-qa","prefix":"hubqa", …}`,
  `retentionDays` 7, `hubDays` 0 (the hub keeps nothing once copied).

The commands are in `hub/AGENTS.md` (Commands).

## Hub (real recording pipeline)

| Check | Result |
|---|---|
| `PUT /v1/storage/target` (probe file written, read back, deleted) | 200, `hasSecret: true`, secret not in the response |
| 4 simulated detections, 22 s apart (after the fix below) | 4 events, each with `endedAt`; 4 clips of 9.0 s, ~1.85 MB each |
| Copier (30 s tick) | `status: {pending: 0, copied: 5, lastError: null}`; 5 `.mp4` under `hubqa/camstead/<camera>/2026/10/09/` |
| `hubDays` 0 | `clips/` on the hub empty |
| `GET /v1/clips/{id}` | 200, 1,843,820 bytes, `cmp` identical to the bucket object |
| `Range: bytes=0-1023` | 206, `content-range: bytes 0-1023/1843820` |
| ffprobe of the played file | h264 896×512, 9.0 s |

**Bug found on the way:** the first run produced one event that never ended,
and the next three detections merged into it. A generic RTSP camera lists no
detection kinds, and the hub only ended the kinds a camera lists. Fixed in
`apply_detections`, with the regression test
`a_kind_the_camera_does_not_list_still_ends`, which failed without the fix.

API tests (`cd hub && make check`):
- `clips_copy_to_a_folder_and_play_back_from_it`: copy, drop, `Range`
  playback, trim restore and re-copy, delete.
- `bucket_targets_need_a_secret_and_never_return_it`.
- `clips_copy_to_a_bucket_and_play_back_from_it`: the same against rclone;
  opt-in with `--ignored`; passed. It found that rclone ignores `Range`; the
  hub now falls back to reading the whole object and cutting.

## A week of clips, days passing (injected clock)

`a_week_on` in `hub/crates/camstead-hub/tests/api.rs` runs nine days on an
injected clock. Settings: `retentionDays` 7, `hubDays` 2. Each day at noon a
clip is recorded, then the copier, the hub cleanup and retention run as the
hourly maintenance would. After day 8:

- **Day 0** (eight days old) is gone from the hub and from the target.
- **Days 1–8** are listed, and all eight are on the target byte for byte.
- **The hub** keeps only days 7 and 8 (two days); days 1–6 live only on the
  target.
- **Playback:** every one of the eight plays back unchanged through
  `GET /v1/clips/{id}`.
- **Status:** `copied` 8, `pending` 0.

It runs against a folder in `make check`
(`a_week_of_clips_plays_back_from_a_folder`) and passed against the rclone
S3 server (`a_week_of_clips_plays_back_from_a_bucket`, opt-in: 8 objects in
the bucket afterwards). What it can't show is a real week on your own NAS
or bucket.

## App against that hub (emulator)

`camstead_api36` (Android 16, API 36, `emulator-5584`), debug build from this
tree, Flutter 3.47.5. Captured with:

```sh
tool/capture_shots.sh emulator-5584 <out> integration_test/storage_real_hub_test.dart \
  --dart-define-from-file=env/storage-qa.json   # gitignored: PAIR_URI, HUB_HOST=10.0.2.2
```

The journey pairs as the owner, checks the target, plays a clip that exists
only in the bucket, opens Settings → Clip storage, then unpairs itself.

```text
CAMSTEAD_RESULT target: bucket, copied 5, waiting 0
CAMSTEAD_RESULT bucket clip ready to play after 163 ms
00:26 +1: All tests passed!
```

| # | Screen | File |
|---|---|---|
| 01 | History: clips from the test camera | [01_history.png](01_history.png) |
| 02 | Player: a clip that only the bucket has, playing (0:03 / 0:09) | [02_clip_from_bucket.png](02_clip_from_bucket.png) |
| 03 | Settings: the owner-only Clip storage row | [03_settings.png](03_settings.png) |
| 04 | Clip storage: bucket form, secret "Saved" | [04_clip_storage.png](04_clip_storage.png) |
| 05 | Keeping clips and copy status (5 copied, 0 waiting) | [05_clip_storage_status.png](05_clip_storage_status.png) |

Goldens (three themes, 1× and 2× text):
`app/test/goldens/goldens/linux/clip_storage.png` (folder) and
`clip_storage_bucket.png` (bucket with a copy problem).

## Not covered

- **A NAS or bucket over a real network, with a week of real clips.** This
  is the Phase 2 done-when.
- **A folder target on a real SMB/NFS mount.** The API test uses a local
  folder, which goes through the same code.
- **iOS.**
