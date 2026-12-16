# The camera's Wi-Fi: read, switch, follow

Date: 2026-10-18. Status: accepted (built 2026-10-18; `contracts/hub-api.md`
→ "The camera's Wi-Fi"). Builds on ADR 0041 (following a camera to a new
address).

## Context

Reolink parity asks for the camera's Wi-Fi page: the network it's on, its
signal, and a switch to another network. A switch is a move the hub can't
watch: the camera leaves the network the hub reaches it on, may get
another address there, and a wrong password leaves it on no network at
all. The password is a home secret like the camera's own (rule 3).

## Decision

1. **Read** (owners and admins): the network name, Wi-Fi or cable, the
   signal as 0 to 4 bars with the camera's own value and dBm when it says,
   the band where it says, and the networks it sees. Reolink: `GetWifi`,
   `GetWifiSignal`, `GetLocalLink`'s `activeLink`, `ScanWifi` (HTTP API
   guide v8, 3.3.21 to 3.3.25), dBm from Baichuan 115 (reolink_aio, MIT).
   `capabilities.admin.wifi` from the `wifi` ability; `canTest` from
   `wifiTest`. `GetWifi`'s `freq` 1 or 2 is read as 2.4 or 5 GHz: neither
   the guide nor reolink_aio names it, so this is an inference, unchecked
   on a camera whose band is known.
2. **Switch** (owner only): checked as Wi-Fi allows (a name of 1 to 32
   bytes, no password or 8 to 63 printable ASCII characters or 64 hex
   digits). Then the camera's own test (`TestWifi`) where it has one:
   nothing changes when it can't join. Then `SetWifi`. A lost answer
   counts as taken. A camera on its cable keeps the network for later and
   stays where it is (`saved`).
3. **Follow, as ADR 0041.** 10 s after the switch the hub looks: its MAC
   in the neighbour table, the brand's discovery, where it was; a fresh
   login and its serial at each, every other device tried once in all.
   Found, it starts the camera there and reads its Wi-Fi: `joined`, or
   `stayed` once found on its old network 3 times (it may not have left
   the first time). Not found in 3 minutes: `lost`, kept where the hub
   knew it; `POST …/locate` looks again, and the next read that answers
   says how it ended. One change per camera at a time (`Admin::busy`).
4. **The password goes to the camera and nowhere else.** Never answered
   (Reolink's masked one isn't read), stored, audited (detail `wifi`) or
   logged; the logs don't name the network either (tests read every log
   line at trace level for both). It reaches the cloud only inside the
   end-to-end tunnel, as every API body does, and never a backup.

## Consequences

- The hub must be on the new network (in Phone only, this phone): the app says
  so when a network is picked. A camera moved to a network the hub isn't on is
  `lost`; Reolink's app or a reset brings it back.
- Without a test (`canTest` false) a wrong password is found out only when the
  camera doesn't come back.
- Other drivers (ONVIF, RTSP, external) answer `unsupported`: ONVIF has no
  Wi-Fi settings in Profile S.
- Verified against fakes only: the test E1 Pro couldn't be logged into on
  2026-10-18, so nothing was read from or written to it. The reply shapes are
  the guide's and the E1 Pro's recorded `GetWifi`, `GetWifiSignal` and
  abilities from 2026-10-05.