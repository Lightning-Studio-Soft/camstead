# Verkada: the organization's API key, video through Verkada's cloud

Date: 2026-10-23. Status: accepted, under the decision on maker clouds
(2026-10-22: support as many brands as can be reached, each maker cloud an
opt-in exception; ADR 0061 for video through the maker's cloud). ADR 0061's
exception to rules 1 and 2, as Ring's, Google Nest's, Arlo's, Blink's, Tuya's,
SimpliSafe's and Wyze's.

## Context

Verkada sells business cameras managed from its cloud, Command. They keep
their video in Verkada's cloud and on the camera; Verkada's official,
documented API (apidocs.verkada.com) gives an organization's cameras, their
thumbnails, events, and live and archived video as HLS through its Streaming
API, to anyone holding an API key the organization's admin made in Command.
Verkada's API Use Policy lets an organization use the API "including through
third-party integrations" with its own key; integration partners "developing,
testing, or demonstrating interoperability functionality" need a separate
agreement with Verkada. Cameras can also send RTSP on the LAN ("Low-Latency
RTSP Streaming"), but only once a site admin turns it on per camera in
Command; whether a stream that needs the maker's cloud to switch it on fits
rule 1 isn't decided (the same question as Meraki's).

## Decision

1. **The organization's id and an API key**, made in Command (Admin, API &
   Integrations) with the cameras' read permission and live streaming: the
   add's user name and password; no address, the organization's cameras
   its channels, in the order Verkada added them. The `verkada` preset is
   a sign-in (`signIn`, driver `verkada`), no code. The key's region (US,
   the second US, EU, AU, GovCloud) is found by asking each region for a
   token, the organization's last one first; a key refused by every region
   is held 30 minutes.
2. **Kept: the API key alone**, as each camera's password (sealed with the
   phone's key in Phone only, ADR 0044), never logged or shown; the
   region and Verkada's camera id in the camera's details. **Not kept**:
   the API token (`POST /token`, 30 minutes, made again from the key) and
   the streaming token (one for the organization: Verkada limits how many
   are alive). A key given again for one camera serves every camera of the
   organization (`login_updates`). The key goes only to Verkada's API
   address; the streaming token only there too, completed into the
   playlist's links (Verkada's hosts elsewhere get no secret, other hosts
   nothing).
3. **Video only through Verkada's cloud, only once the owner says** (ADR
   0061: `cloudVideo` asked at the camera's first live view, "Not now"
   kept, the switch in its settings): the Streaming API's live HLS (fMP4;
   H.264 asked, Verkada's default HEVC when H.264 isn't served; main
   `high_res`, sub `low_res`), read and paced by
   `camstead_cloudkeys::hls` and restreamed by the hub; AAC sound when the
   camera's audio is on. One HLS session per stream shared by its viewers
   and recordings, ended 10 s after the last; nothing is fetched while
   nobody watches or records. The LAN RTSP line stays unlisted
   (`verkada-rtsp`) until that is decided.
4. **Events polled**: Verkada pushes only to webhooks, which need a public
   address with a CA-signed certificate. The hub reads `/v2/events` per
   organization every 10 s (6 of Verkada's 1,000 requests a minute):
   motion, with a person or a vehicle when its objects name one; people
   and plates of interest, crowds and loitering. Verkada makes events for
   the alert rules set in Command only.
5. **The picture is Verkada's latest thumbnail** (hi-res where Verkada
   makes them, for the main stream), cached 30 s.
6. **Rate**: a `429` holds every call of the organization, 5 s doubling to
   60 s; the camera list is shared by an organization's cameras.
7. **Nothing is written to Verkada**: no setting, alert rule, PTZ, audio or
   webhook call. Not built: talk (a separate Camera Audio key), PTZ (only
   in an unpublished API), archived video, access control, helix events.

## Consequences

- Live video depends on Verkada's cloud, its Streaming API and the key's
  permission; HLS adds seconds of delay, more than a LAN camera's.
- Nothing here has run
  against Verkada's real API: it's checked against a fake API only
  (`docs/qa/2026-10-23-vivint-verkada`).
- A key scoped to some sites reaches only their cameras; a camera moved out of
  the key's scope goes offline in the hub.
