# Reolink NVR and Home Hub channels

Date: 2026-10-12. Status: built against fakes; not checked on a real NVR or
Home Hub.

## Context

Reolink NVRs and the Reolink Home Hub show several cameras behind one
address and one login. Each camera is a channel (0-based in the HTTPS API
and Baichuan, 1-based in RTSP paths). Battery cameras only stream through a
Home Hub. The driver assumed one camera on channel 0.

NVRs cap sessions, and they lock logins after too many tries. A hub that
logged in once per channel, and again for each channel after a reboot,
would run into both.

## Decision

1. **Detection** follows reolink_aio (MIT): `GetDevInfo` `exactType` or `type`
   NVR, WIFI_NVR or HOMEHUB. Channels and their state come from
   `GetChannelstatus`, or from `channelNum` when the firmware lacks it.
   Abilities come from `GetAbility` `abilityChn[n]` only. The recorder's own
   abilities at the top level don't count for a channel.
2. **API:** a camera is still one hub camera. `POST /v1/cameras` on an NVR
   or Home Hub without `channel` answers `409 choose_channel`, with the
   device and its channels in `error.device` (name, online, model, added,
   capabilities). The app shows a picker and adds each chosen channel with
   `channel: n`. "Already added" is per (host, channel). Discovery keeps such
   an address addable.
3. **One connection per device:** `ReolinkFactory` keeps one `ReolinkDevice`
   per (host, port, login), held by its cameras. That's one Baichuan session,
   one HTTPS token and one SD/HDD queue. The session subscribes to pushes
   once, and each camera keeps the alarms of its own channel. A failed login
   is remembered for 2 s, so channels reconnecting together log in once.
   The last camera closed logs out.
4. **Battery cameras** (`capabilities.battery`): their sub stream isn't kept
   open (the camera would never sleep, and a Home Hub ends previews after
   about 5 minutes). Snapshots are kept for 5 minutes, since each new one
   wakes the camera.
5. **Not offered on channels:** the SD card (an NVR's disk holds other files,
   so `sdCard` is off) and the camera's own webhook (Reolink says NVRs don't
   post them, so `alertWebhook` is off).

## Consequences

- Nothing here ran against real hardware; fixtures were built from reolink_aio
  and Reolink's API guide. The check to run on one is
  `docs/qa/2026-10-12-reolink-channels/README.md`.
- A battery camera's events only make a clip while someone watches, because
  nothing keeps its stream open.
- NVR main streams are often H.265. Like on single cameras, the media engine
  plays H.264 only: such a channel's HD doesn't play, and Standard does.
- External drivers can't list channels yet. Their protocol maps
  `choose_channel` to `unsupported`.