# One connection status for the whole app

Date: 2026-12-09. Status: accepted. Follows ADR 0120 (the read cache).

## Context

With the hub's reads kept on the phone (ADR 0120), screens show something
while the hub doesn't answer. But nothing said, in one place, whether the hub
was reached, how, or why not. The Cameras header pill said only "Connecting"
or "Offline", Settings named the hub, and Settings → Hub had a "Connected
via" row in the middle of the list. Rows that need the hub disappeared while
it couldn't be reached, without saying why.

## Decision

- **One status, derived, never stored.** `HubStatus.of(hub)` maps the
  repository's `HubLink` and `HubRoute` to `HubReach`: at home (LAN), VPN,
  away (the helper, the cloud route), connecting, can't reach (with *last
  seen*) and signed out (a 401). The demo and the hub inside this app
  (`HubRepository.onDevice`) have no status: they say nothing.
- **Last seen** is `HubRepository.lastSeen`: the last time the hub answered
  (a read, the socket opening, the link leaving online), or, after a restart,
  the newest read the phone kept (`HubReadCache.newest`). Nothing new is
  written to disk.
- **No answer within 5 s is "can't reach".** A read with nothing kept that
  times out after `offlineAfter` while the link isn't up now sets the link
  offline, as a failed call already did. Screens and the status agree.
- **The likely reason** (`hubWhy`): the phone has no network; else the hub's
  kept Away from home setting is off (Home only, so "Change this on your
  home Wi-Fi"); else the hub may be off or offline. Away and VPN say how
  they're connected.
- **One set of components** (`core/widgets/hub_status.dart`): the dot and
  words for each state, `HubStatusBuilder` (follows `LinkChanged`,
  `StaleChanged` and `ReadsRefreshed`; last seen moves each minute),
  `HubStatusPill`, `HubStatusRow`, `HubNeededRow` and the sheet
  (`showHubStatusSheet`: the state, the reason in one line, what to do, Try
  again).
- **Where it shows:** Settings' Hub row (a dot and a short word, the hub's
  name under the title); Settings → Hub's first row, whatever loads (it
  replaces the "Connected via" row and the offline line there); the Cameras
  header pill, now tappable and also shown, quietly, when connected away
  from home. Nothing at home or through a VPN in the header.
- **Dimmed, not gone.** In Settings → Hub, the account rows (Account,
  Backup, Alert history) show dimmed with "Needs the hub" while it can't be
  reached; a tap opens the sheet. `CsRow` gained `dimmed` and
  `valueLeading`.

## Consequences

- The main Settings list hides nothing by reachability (its rows depend on
  the role and the cloud), so only its Hub row changed. The pages behind it
  show the phone's kept copy (ADR 0120).
- Screens left as they were: the Notifications and Away from home screens
  (done apart), the camera grid's own offline banner, and the hub
  settings' Version and relay rows (shown only with a kept answer).
