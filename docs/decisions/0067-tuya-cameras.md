# Tuya and Smart Life: the owner's own cloud project, video through Tuya

Date: 2026-10-22. Status: accepted (2026-10-22, with Ring's opt-in, ADR 0061). The same exception to rules 1 and 2 as ADR 0061.

## Context

Tuya makes the firmware and the cloud behind thousands of white-label
cameras sold through the Smart Life and Tuya Smart apps. Some have ONVIF or
RTSP on the LAN (the catalog's local `tuya` and `tuya-ppstrong` presets);
most have no local video for anyone but Tuya's apps
(`docs/research/2026-10-18-camera-brands.md`, Tuya). Two ways in exist:

- **Tuya's IoT Development Platform** (documented, for developers): the
  owner makes a cloud project (Access ID and Access Secret, a data center),
  links their app account to it with the app's QR scan (the project's
  Devices tab, "Link App Account"), and calls the OpenAPI, every request
  signed with the secret. Its IoT Core and IoT Video Live Stream services
  are a free trial, extended on the platform every one to six months.
- **Home Assistant's "Smart Life" link** (a user code and a QR scan, no
  project): `apigw.iotbing.com/v1.0/m/life/home-assistant/qrcode/tokens`
  with Home Assistant's own client id and schema. It is undocumented for
  anyone else and registered to Home Assistant; using it would present the
  hub as Home Assistant. Not used.

## Decision

1. **Ring's opt-in, as is** (ADR 0061 §1–3, 5): `capabilities.cloudVideo`
   `tuya`, `cloudVideo` starts `ask`, the app asks once ("Video through
   Tuya", and a line that it uses the project's video service), nothing is
   allocated while it's off (live view and recordings `409 cloud_video_off`),
   one view per camera for every viewer and recording
   (`camstead_cloudkeys::session`), closed ~10 s after the last one leaves.
2. **The owner's own project** (the preset `tuya-cloud`, `signIn`): Add
   camera → Tuya → Cameras through Tuya's cloud asks for the Access ID (the
   user name) and the Access Secret (the password); the app says to link
   Smart Life to the project in Tuya's console and points to ONVIF for
   cameras that have it. The hub finds the data center itself: a token in
   each (simple mode, `GET /v1.0/token?grant_type=1`), the one whose linked
   devices are there wins, the phone's region first. No linked camera:
   `not_in_account`.
3. **Kept: the Access ID, the Access Secret and the data center**, as each
   camera's password (`tuya1.` + base64url JSON, sealed with the phone's
   key in Phone only, ADR 0044), never logged. The secret is needed for
   every request (each is signed with it; it is never sent), so it must be
   kept; the refresh token isn't (a new token always comes from the
   secret), so tokens stay in memory. A secret reset on the platform:
   `auth_failed`, "Sign in to Tuya again", the new secret through
   `PUT /v1/cameras/{id}/password`; every camera of the project takes it.
4. **The linked accounts' cameras are channels** (kind `account`): the
   categories `sp` and `dghsxj` from `/v1.0/iot-01/associated-users/devices`
   (paged), in their ids' order; a doorbell by its data points, a battery
   camera by its category or battery points. A device's `local_key` is
   never read.
5. **Video: RTSPS from the stream allocation**
   (`POST /v1.0/devices/{id}/stream/actions/allocate`, `{"type":"rtsp"}`):
   a link for one view with a login of its own (`echo:<password>@…`) and a
   signed query, played within ~30 s, read with retina through
   `camstead_rtsps::open_trusted_with_login` (new, additive: the link's
   login signs retina's Digest answers for Tuya's URI). H.264 or H.265 and
   AAC or G.711 into the media engine as the camera's frame source (ADR
   0059). **TLS is checked, never turned off**: Mozilla's roots and a host
   in Tuya's domains (`camstead_cloudkeys::tls::MakerTrust`). RTSPS over
   HLS (a demuxer we'd have to write, seconds of delay) and WebRTC (Tuya's
   MQTT signalling, a second protocol; go2rtc's choice, for two-way audio).
6. **Events from Tuya's message service** (Pulsar's WebSocket consumer,
   one per project, Failover: one hub per project gets them): motion
   (`movement_detect_pic`), a person (`alarm_message` `ipc_human`), a
   doorbell's press (`doorbell_pic`, `ipc_doorbell`, a 5 s `visitor`), a
   camera offline (protocol 20). AES-GCM or ECB under the secret's
   characters 8 to 24 (Tuya's SDKs). Tuya runs it in four data centers
   (China, Western America, Central Europe, India); elsewhere, or with
   Message Service off in the project, there are no events and the camera
   still plays. The service's certificate is checked (Tuya's SDKs don't;
   `mqe.tuyaus.com:8285` and `mqe.tuyaeu.com:8285` showed public DigiCert
   certificates for `*.tuyaus.com`/`*.tuyaeu.com` on 2026-10-22, a TLS
   handshake only).
7. **Rate and quota**: the device list is shared by a project's cameras
   for 20 s and read again every 5 minutes (sooner when the message
   service drops); a view is allocated only when someone watches, so a
   battery camera is never woken by the hub on its own; a failed start
   waits 10 s.
8. **Not built:** snapshots (Tuya's cloud gives a picture only from a view
   or encrypted alarm pictures in its storage), two-way talk (WebRTC only),
   PTZ, sirens, lights, recordings in Tuya's cloud storage.

## Consequences

- Setting it up is a chore on Tuya's platform: a project, three services, the
  app account linked, a trial to renew every few months or the cameras go
  offline ("renew it on Tuya's platform").
- Tuya sees every view and bills it to the owner's project (forwarded
  traffic); its trial quotas are unpublished.
- A device-sharing client of Camstead's own from Tuya (as Home Assistant has)
  would remove the project.
- Verified only against a fake Tuya cloud (`camstead_tuya::fake`) shaped from
  Tuya's documentation and SDKs; never a real project, account or device.
  Unverified: Tuya's real error codes for a project in another data center,
  the RTSPS server's login scheme, codecs and how long a view lasts, the
  `alarm_message` alerts' `cmd` names, the message service's `em` property on
  real messages.
