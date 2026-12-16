# Keep the hub's reads on the phone; ask the way that worked last

Date: 2026-12-09. Status: accepted. What started it: Settings → Hub showed
only skeletons on 5G with the hub set to Home only.

## Context

The app kept nothing it read from a hub: every screen asked again. Away from
home a read first tried the home address (5 s connect timeout), then probed
every address (3 s), and only then went through the helper: 8 s or more
before anything showed, and with a Home only hub the screen stayed on
skeletons (rule 1 asks for a short offline state).

## Decision

- **Stale while revalidate, in the repository.** `RealHubRepository` serves
  the reads screens open often through one helper (`_read`): hub info,
  cameras and each camera, people (`/v1/devices`), groups, Home/Away and its
  automation, this phone's notification settings, AI status, Away from home
  (`/v1/hub/cloud`), cloud alerts, storage, and the first page of events and
  clips. A kept answer comes back at once and is asked for again in the
  background (not within 5 s of the last answer). When the new answer
  differs, the repository emits `ReadsRefreshed`; screens that show kept
  reads load again (the `ReloadsKeptReads` mixin, the camera grid and
  History), getting the new value from the cache at once.
- **What's kept** (`HubReadCache`): the raw JSON by path and query, per hub,
  in memory and in `<app support>/hub-cache/<hub id>.json`; at most 200
  answers, 256 KB each and 4 MB in all, least recently used out. Never a
  secret: pairing codes and links, invites, join requests, ICE, live
  sessions, exports and cloud recording are refused by path, and any answer
  carrying a `token`, `password`, `secret`, `key`, `seed`, `code`… value is
  refused (checked again when the file is read). The hub inside this app
  keeps nothing (loopback is fast); nor does the demo.
- **Writes.** Every non-GET request drops the kept reads of its resource and
  of those it changes (a group changes cameras and people), before it goes
  and again when answered; an answer asked for before a write isn't kept.
  Socket events mark the reads they touch to be asked again.
- **Dropped** when the hub is forgotten, removes this device (401), is paired
  again, replaced by a restore, or this device's role on it changes.
- **Offline.** With something kept and no answer, `staleSince` (when the
  oldest kept read on screen was fresh) drives a one-line "Offline · updated
  5 min ago" (`HubStaleLine`/`HubStaleNotice`). With nothing kept, a read
  gives up after 5 s while the link isn't up (the request goes on; if it
  lands, the screen loads again), and the screen shows `HubOfflineState`
  (Hub out of reach, Try again). Settings → Hub keeps Version, Connection
  ("Offline") and Away from home offline; tapping Away from home then says
  "Change this on your home Wi-Fi".
- **Which way first.** The cache remembers whether the hub last answered on
  the home network (or VPN) or through the helper. When it was the helper,
  reads and the socket go there first and home is probed in the background
  (`_backHome`); if the helper fails, home is tried as before. Pinning on the
  LAN and the remote session's signed checks are unchanged.
- **Warm-up.** When the socket opens, hub info, cameras, people and mode are
  read (and so kept) in the background.

## Consequences

A screen opened before can show data from minutes ago for a moment; the
line says so when the hub doesn't answer. Forms (Away from home's editor,
camera settings) don't reload on `ReadsRefreshed`: it would overwrite an
edit. The camera grid's older camera cache (`CameraCache`) stays.
