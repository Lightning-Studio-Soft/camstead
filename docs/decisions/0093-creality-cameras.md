# Creality K2 printers' cameras over their WebRTC

Date: 2026-10-23. Status: built.

## Context

Creality's K2 series (K2, K2 Plus, K2 Pro) serves its camera from
Creality's own `webrtc_local` on port 8000: its page `POST`s a complete
offer to `/call/webrtc_local` as base64 of `{"type":"offer","sdp":…}`
and gets the answer back the same way (go2rtc's issue 1600). go2rtc's
`creality` client (MIT) does this, and fixes the answer: its first video
codec isn't the one sent, and a second `fmtp` with `x-google` parameters
trips SDP readers. No login. Other Creality printers stream MJPEG.

## Decision

1. **`camstead-creality`, brand `creality`, the `creality` preset**
   (`noLogin`, ADR 0091): the printer's address alone; its page calling
   `/call/webrtc_local` is the check. Never probed.
2. **One complete, video-only offer** through `camstead_cloudkeys::webrtc`
   (a new `audio` switch in its config), no STUN or TURN, the answer fixed
   as go2rtc fixes it and only home-network candidates kept. H.264.
3. **One session per printer**, shared by every viewer and recording
   (`camstead_cloudkeys::session`, ended a while after the last); main and
   sub are the same.
4. No sound, pictures or events; the page read every 15 s is its
   presence.

## Consequences

- A K2 printer's camera joins the hub's cameras on the home network.
- MJPEG printers (K1, Ender) aren't reached: the hub doesn't take MJPEG.
- Checked against a fake only (`docs/qa/2026-10-23-more-sources`), from
  one owner's report (the catalog's `community`). Unverified: how many
  sessions the printer serves at once, whether its answer always has the
  first-codec quirk (the fix is skipped when the answer has one codec).
