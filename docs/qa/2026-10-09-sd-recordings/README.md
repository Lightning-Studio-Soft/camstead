# SD card recordings and the day timeline — 2026-10-09

The hub lists and proxies what a camera saved on its own SD card. The app
shows it as days, a 24-hour timeline and a list, and plays a recording.
ADR 0011. There are no screenshots here: frames from a real camera are
kept out of git. The demo screen is in the goldens (`app/test/goldens/goldens/linux/recordings.png`).

## The test camera (E1 Pro, fw 3.1.0.4417), straight from the HTTP API

Read with the dev hub's stored credentials (never printed); only metadata
was shown.

| Check | Result |
|---|---|
| `GetHddInfo` | one card, mounted, its size and what's used |
| `Search` (status) for a month | the days that have files |
| `Search` (files, sub stream) for a day | files of about 30 s, about 0.9 MB each, names `Mp4Record/<date>/RecS0A_DST…mp4`, local times |
| `Download` with `Range: bytes=0-65535` | 206, `Content-Range: bytes 0-65535/897029`, MP4 (`ftyp mp42`); content type `apolication/octet-stream` (sic) |

## Through the hub (dev hub on `hub/.data`, a temporary member device)

| Check | Result |
|---|---|
| Camera | `capabilities.sdCard: true` |
| `GET …/recordings/days?month=…` | the same days in 1.0 s |
| `GET …/recordings?date=…` | the day's recordings (about a hundred) in 0.6–1.7 s; camera-local times with summer time become the right UTC, the day's last ones on the next UTC day |
| `GET …/recordings/{id}` | 200, 897,029 bytes in 1.7 s; ffprobe: H.264 896×512 plus AAC, 29.8 s |
| `Range: bytes=100-199` | 206, `content-range: bytes 100-199/897029` |

The camera serves its card slowly: 1.1 MB in 2–3.8 s, about 300–550 KB/s.

## App against the dev hub (emulator)

`integration_test/recordings_real_hub_test.dart` on `camstead_api36`
(`emulator-5584`), paired with a fresh link and reaching the hub at
`10.0.2.2`. It opens the camera, then SD card recordings, plays the newest
recording, then the oldest one of the day before, and unpairs itself.
Screenshots went to a private scratch folder and were deleted after review.

Final run (counts and dates left out):

```text
CAMSTEAD_RESULT days listed after 857 ms
CAMSTEAD_RESULT newest recording ready after 15862 ms (856386 bytes)
CAMSTEAD_RESULT older day: oldest ready after 2135 ms
00:38 +1: All tests passed!
```

Over seven runs, the first recording was ready after 4–23 s. Later ones
took about 2 s. It depends on how busy the camera is: the hub's always-on
sub stream, and any other client of the camera.

### What the runs found (fixed)

1. **Garbled replies under load.** With live video open, the card search
   came back as "error decoding response body". The camera's HTTP server
   garbles replies when requests overlap, and RTSP stalls at the same moment
   ("no video frames for 8 s").
   - The driver now makes one SD request at a time per camera, holding it
     until a download's last byte.
   - Searches get 20 s and two retries.
   - A download's first request is retried once.
2. **Live video competed with the card.** The camera view now pauses live
   video while Recordings is open, and resumes on return.
3. **Two month searches at once** became one after the other. Switching
   days no longer starts a download nobody chose.
4. **The app's 15 s timeout** was too short for a busy card. The SD list
   calls now allow 60 s; downloads already allowed 90 s.

## Not covered

- A camera without a card (`409 unsupported`; API test only).
- Main-stream (HD) files: the hub lists sub-stream files only.
- Recordings older than last month: the app asks for this month and the
  last.
- iOS.
