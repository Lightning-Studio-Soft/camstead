# Pictures from a keyframe (2026-10-25, ADR 0106)

A camera with no picture of its own now gets its snapshot and its event
and alert pictures from one H.264 keyframe of its video, decoded by the
hub (OpenH264, built from source) into a JPEG. The pictures here are the
hub's own output from ffmpeg's `testsrc2`. No camera, phone or home is in
any file.

| # | Screen | File |
|---|---|---|
| 1 | A 640×360 testsrc2 keyframe (High profile) as the hub's JPEG: `camstead-picture`'s `keyframe_jpeg` example, release build, this machine (x86_64) | [01_testsrc2_640x360.jpg](01_testsrc2_640x360.jpg) |
| 2 | `GET /v1/cameras/{id}/snapshot` from the macOS download on a MacBook Air (macOS 26.6, arm64), for the fake ONVIF camera that refuses `GetSnapshotUri`: frame 10 of its 640×360 sub stream, its second keyframe | [02_mac_onvif_no_snapshot_address.jpg](02_mac_onvif_no_snapshot_address.jpg) |

## How they were made

1. The example:
   ```sh
   cd hub
   cargo build --release -p camstead-picture --example keyframe_jpeg
   target/release/examples/keyframe_jpeg <testsrc2 640x360 .h264> 01_testsrc2_640x360.jpg 10
   ```
   The pattern came from `ffmpeg -f lavfi -i testsrc2=size=640x360 -frames:v 1
   -c:v libx264 -profile:v high`. The best of 10 runs on this machine
   (32 threads, load about 30 from other builds), JPEG included:

   | Keyframe | Its bytes | The JPEG | Time |
   |---|---|---|---|
   | 640×360 | 13,073 | 20,572 | 3.0 ms |
   | 1920×1080 | 56,606 | 101,189 | 20.8 ms |
   | 3840×2160 | 196,692 | 369,222 | 84.2 ms |

2. The Mac: `hub/release/release.sh macos sums` at the branch's first commit
   (`2946ba3b`), then the download's own check,
   `docs/qa/2026-10-25-hub-downloads-mac/run.sh docs/qa/2026-10-25-keyframe-pictures 10`.
   Its numbers are in [`mac.txt`](mac.txt). Against the same run at
   `573bae9f` (`docs/qa/2026-10-25-hub-downloads-mac/mac.txt`):
   - the snapshot is `200 image/jpeg 20855` (it was `409`, "this camera has
     no snapshot address");
   - the hub's log has no "event snapshot failed" (10 before, one for each
     of the camera's events): every event got its picture;
   - the rest is as before: live view in headless Chrome, the camera's
     events, a 10.5 s recording, Ctrl+C.

## What this doesn't show

- The app with these pictures: no phone or emulator was used. The app
  hides pictures when `capabilities.snapshot` is false and shows them
  otherwise, which is what the hub now reports for these cameras.
- A real camera without a picture of its own (the test E1 Pro has its
  own and was off the network), and the hub inside the app on a phone.
