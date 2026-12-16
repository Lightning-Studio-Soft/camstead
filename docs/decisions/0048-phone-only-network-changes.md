# Phone only follows the phone's network

Date: 2026-10-18. Status: accepted. Refines
ADR 0018 (the hub inside the app) and ADR 0032 (what needs a hub at home).

## Context

On a real iPhone in Phone only:

- Away from the home's Wi-Fi the camera didn't connect, and its tile said
  "Offline". That's expected: the hub inside the app reaches cameras on the
  home network only, and Reolink's P2P stays off (ADR 0018, 0043). The
  screen didn't say so.
- Back on the Wi-Fi, the camera came back only "after a while". On an
  emulator (a test-pattern RTSP camera, mobile data that can't reach it,
  as away from home) the hub had it online again 10 to 27 s after the
  network came back (median 19 s), and the tile said "Offline" until then.
- In Phone only, a live view that froze when the Wi-Fi went said
  "Camstead couldn't start. Reopen it.", the words for the hub inside the
  app not starting.

Where the delay came from: the hub's backoff, not the app. The app talks
to the hub on loopback, so its link never moved. Away from home, each RTSP
try waits out a 10 s DESCRIBE timeout (a connection to the home address
goes out the mobile network and is never answered), then 10 s of backoff.
Getting home lands anywhere in that 20 s cycle. The events loop has the
same backoff, and Reolink's driver remembers a failed login for 2 s. The
tile only said "Offline" 15 to 20 s after the video stopped.

## Decision

1. **The app watches the phone's network** (`NetworkWatch`,
   connectivity_plus 7.3.1: Android's default network callback, iOS's
   NWPathMonitor). Reports within 700 ms are one change (3 s at most while
   it flaps); Wi-Fi gone and back within that time still counts; the app
   coming back to the front counts too.
2. **On each change with a network, the cameras are tried again now**
   (`NetworkReconnect`):
   - the hub inside the app gets `camstead_hub_network_changed` (a 13th C
     symbol): it reads its interfaces again, then every camera that isn't
     online shows as connecting and is tried again at once. A stream still
     connecting starts over; its events loop and its stream skip the
     backoff and start it over. Streams that deliver and online cameras
     are left alone, and so is a refused login (the camera's lockout).
   - the active hub's link checks itself: at home, `GET /v1/hub` within
     3 s, and a fresh connection if it doesn't answer (a dead socket was
     kept until two missed pings, 40 s); away, home is tried and the
     working remote session stays until it answers (as `nudge`).
   A home hub's own network watch does the same for its cameras when its
   addresses change.
3. **Phone only says why away from home.** When no camera answers (every
   one offline, or, off the Wi-Fi, still trying), the cameras tab shows
   "Away from home? / Cameras need your Wi-Fi" with an info button. Its
   sheet (`HubOnly.awayViewing`) says a hub at home lets you watch from
   anywhere: a computer, or an old Android phone with Use as hub (never
   "this phone", which is the one away). Tiles and the live view say "Out
   of reach", not "Offline" or "Reopen it". With a hub at home none of
   this shows.
4. **Live view follows the camera back**: a view that failed because the
   camera didn't answer says "Connecting" while the hub tries it again,
   and opens the video as soon as it's online, without Retry.

## Consequences

- Measured the same way: online 7.5 to 9.6 s after the network came back
  (median 8.4 s), 0.9 to 1.6 s after the app saw the Wi-Fi; the rest is
  the emulator's Wi-Fi joining again. "Out of reach" shows 3 to 5 s
  after the network goes (was "Offline" after 19 to 24 s).

- No location permission: "home" is a guess from the cameras, certain
  only off Wi-Fi. A camera that's really off, alone at home, also reads as
  "Away from home?", phrased as a question.
- The iOS library needs `tool/build_native.sh ios` on the Mac for the new
  symbol; an older library would fail at run time.
- connectivity_plus is held at 7.3.1: 7.3.2 needs dbus 0.8, which
  geolocator_linux can't share (the same reason network_info_plus is held).
