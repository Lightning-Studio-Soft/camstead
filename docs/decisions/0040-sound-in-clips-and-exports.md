# Sound in the hub's video, longer recordings and exports

## Context

Decided (2026-10-17): match the features of Reolink's app. After recording to the hub (ADR 0036) the
hub's clips, manual recordings and 24/7 minutes were still video only,
manual recordings stopped at 2 minutes and 60 MiB (the remote tunnel
answers at most 64 MiB), and 24/7 video could only be watched a minute at
a time. Live view already decodes the camera's AAC-LC to Opus for WebRTC;
ffmpeg is never a runtime dependency (ADR 0006).

## Decision

1. **The camera's AAC as-is.** The RTSP source hands every AAC-LC access
   unit to the recorders as it came (`AacFrame`, no decode), stamped on the
   video's clock: audio and video of one session count from the PLAY's
   start (RTP-Info), and each carries its session. Clips get a second
   track (`mp4a`/`esds`, the camera's AudioSpecificConfig, its sample rate
   as timescale).
2. **Placed by timestamps, kept contiguous.** Each frame goes where its
   timestamp says against the GOP it's written with. A file's (and an
   export part's) sound starts exactly where its first frame was heard
   (the fragment's `tfdt`), then runs on frame after frame; holes are
   silent AAC frames (one SCE/CPE with the zero codebook, checked by
   decoding), late frames are dropped, a drifting camera clock is put
   right a frame at a time. A frame may end half a frame past the video,
   so the one heard across a cut stays with its minute. (Rounding each
   file's start to the frame grid first cost ±32 ms a minute, and an
   export stacked two of those.)
3. **A minute takes the sound that comes after its cut.** The keyframe
   that ends a minute can arrive before the sound filmed just before it, so
   a cut segment keeps taking that sound (up to 1 s) before it closes. In
   the test, every frame landed in exactly one minute, within 32 ms.
4. **Who decides.** A camera with its own Record audio (Reolink `GetEnc`
   `audio`) decides: the hub reads it (every 10 minutes, and at once when
   it's changed through the hub) because the E1 Pro's RTSP keeps its sound
   with it off. The hub's `LocalRecordingPlan.audio` (on by default)
   leaves sound out of the hub's copies too. Cloud recording stays video
   only.
5. **Manual recordings run to 30 minutes and 2 GiB**, and stop by
   themselves on a full disk (Clip storage's rule) and privacy mode, saying
   why (`recordingStopped`). Files over 48 MiB download in 32 MiB `Range`
   parts, through the tunnel too (its frame's `range`); the hub streams
   files from disk instead of reading them whole.
6. **Exports are background jobs.** The hub joins one stream's minutes
   between two moments (at most an hour), cut at keyframes, rebuilding
   fragments with both tracks in step (`mp4::Joiner`, also the trims').
   Holes are left out and counted. Files are kept an hour, four at once.
7. **The card's week** is `GetRecV20`'s table per trigger, edited like the
   email and FTP weeks. Reolink records both streams to the card, so HD
   files are a `stream=main` listing, not a setting.

## Consequences

- Sound adds about 4 KB/s at 16 kHz mono: nothing next to the video.
- A trim or an export can lose the sound written in a fragment it leaves
  out (under a frame at each end).
- A 30-minute HD recording on the E1 Pro is about 700 MB: the disk guard
  and the app's parted download are what make that workable.
- Not done: cloud segments with sound, other audio codecs (G.711, Opus),
  exports across streams or picture sizes, thumbnails per export.
