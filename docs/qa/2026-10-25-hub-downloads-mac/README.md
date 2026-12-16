# The hub's macOS download on a Mac (2026-10-25)

**Before you run the scripts:** `export MAC=user@mac-host` (the Mac over SSH; the scripts stop if it is unset).

The macOS hub tested on a Mac: the
download itself, `camstead-hub-0.1.0-macos-arm64.tar.gz` from
`hub/release/release.sh macos sums` at `573bae9f` (MPL-2.0, ADR 0105), run
the way the site's `/hub` page and the archive's `README.txt` say, on a
MacBook Air (macOS 26.6, Apple silicon). The camera is the fake
ONVIF camera with a test pattern: no real camera or home is in any file here.

```sh
docs/qa/2026-10-25-hub-downloads-mac/run.sh docs/qa/2026-10-25-hub-downloads-mac 10
```

[`run.sh`](run.sh) (this machine) makes two H.264 test patterns with
ffmpeg (`testsrc2`, 1280x720 at 20 fps and 640x360 at 10 fps; the Mac has
no ffmpeg), builds `fake_onvif_camera` and `pattern_rtsp` on the Mac in the
release folder with its own Rust (`~/dev/camstead-hub-release`, the same
commit's sources), copies them, the download and `SHA256SUMS` to a fresh
`~/camstead-hub-dl-qa`, runs [`mac_run.sh`](mac_run.sh) there and deletes
the folder. The numbers are in [`mac.txt`](mac.txt); the hub's log, the
clip and the patterns are in `private/` (gitignored).

`mac_run.sh`, like a user: marks the archive as Safari's download
(`com.apple.quarantine`), checks it against `SHA256SUMS`, unpacks it with
`tar`, asks Gatekeeper (`spctl -a -t exec`, no dialog on the screen),
follows `README.txt`'s step (`xattr -d com.apple.quarantine camstead-hub`),
then runs the unpacked `camstead-hub` (`--no-cloud`, its own data folder,
the API on `:8443`, the dev console on `127.0.0.1:8181`): pairs as the
owner, adds the camera, a snapshot, 15 s of live view in headless Chrome
over WebRTC, the camera's own events, a 10 s recording and its download,
then Ctrl+C.

| # | Check | Result |
|---|---|---|
| 1 | The archive | checksum OK; `LICENSE` (MPL-2.0), `NOTICE`, `README.txt`, `camstead-hub` |
| 2 | The binary | Mach-O arm64, macOS 11.0 or newer, ad-hoc signature (not Developer ID) |
| 3 | Gatekeeper | quarantined after `tar`, "rejected"; `README.txt`'s `xattr` step removes the mark, and it runs |
| 4 | Start, pair | the API answered; paired as `owner` through `camstead-hub pair` and `POST /v1/pair` |
| 5 | The camera | ONVIF "Fakecam FC-1" online, main and sub H.264 |
| 6 | Live view | headless Chrome, WebRTC `connected`, 640x360, 152 frames in 15 s (the sub pattern is 10 fps) |
| 7 | Events | `motion` and `vehicle` from the camera's pull point |
| 8 | Recording | 10.2 s, 565012 bytes; the download 200 `video/mp4`; ffprobe here: H.264 640x360, 10.2 s |
| 9 | Stop | Ctrl+C: exit 0, "shutting down" once |
| 10 | Its files | `hub.db`, `identity.pk8`, `tls/key.pem` all `-rw-------` |

## What this run doesn't show

- **The snapshot answered 409** ("this camera has no snapshot address"):
  the fake ONVIF camera refuses `GetSnapshotUri` on purpose, so the hub's
  answer is right, and the camera's event pictures failed the same way.
  On 2026-10-18 the hub on this Mac took a 200 JPEG from the owner's
  camera (`docs/qa/2026-10-18-hub-macos-windows`). In this build (`573bae9f`)
  an ONVIF camera with no snapshot address got no pictures. Since ADR 0106
  the hub makes them from an H.264 keyframe of the camera's video, so the
  same camera now gets a snapshot and event pictures (the same run,
  `docs/qa/2026-10-25-keyframe-pictures`).
- **Chrome showed 112 of the 152 frames it decoded** (`droppedVideoFrames`
  40, none in seconds 5 to 8). The decoded count rose a steady 10 a
  second, so every frame reached the browser; the drops are headless
  Chrome's rendering. The 2026-10-18 run with the real camera dropped 2.
- **`pattern_rtsp` doesn't answer keepalives once it plays**, so the hub's
  RTSP session dropped after 30 s and started again ("Server failed to
  respond to keepalive"); the run carried on. A test server's limit, not
  the hub's.
- The x86_64 download: this Mac has no Rosetta, so it was checked with
  `file` and `otool` only (Mach-O x86_64, macOS 11.0).
- A phone on the home network, the macOS firewall (off on this Mac), a
  signed and notarized build, the default data folder (the run used its own).
