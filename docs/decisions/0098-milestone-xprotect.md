# Milestone XProtect's cameras, a bridge

Date: 2026-10-23. Status: built.

## Context

Milestone XProtect is a video management system that owners and small
businesses run on a Windows server (a bridge, ADR 0074). Since 2022 R1 it
has a documented API Gateway (the MIP VMS API, on the management server's
IIS): OAuth tokens from its identity provider for a basic user (by
password) or a Windows user (IIS's Windows authentication, which the
gateway doesn't pass through), a configuration API (cameras, streams,
hardware, event types, the `JpegGetLive` task), WebRTC with REST
signalling (2023 R1; streams by id 2023 R3; the related microphone's
sound with `deviceId` from 2025 R2) and an Events and State WebSocket
(2023 R3). Its RTSP comes only from the Open Network Bridge add-on, with
its own users. Milestone's OpenAPI documents and protocol samples are MIT;
MS-NLMP is Microsoft's open specification.

## Decision

1. **`camstead-xprotect`, brand `xprotect`, the `xprotect` preset** under
   Milestone (the gateway's address, an XProtect user and its password):
   HTTPS on 443 first, plain HTTP on 80 at home only; the identity
   provider's OpenID configuration is the probe (no login), then the
   token's one try (a refusal held 30 minutes). A user with a backslash is
   a Windows user: NTLMv2 (with a MIC, and TLS channel bindings when the
   certificate is pinned) at `/IDP/connect/token`; any other is a basic
   user through `/API/IDP/connect/token`. The token stays in memory and is
   asked again before it runs out; the password is the camera's.
2. **Its cameras are channels** (kind `nvr`, by name; a disabled one is
   listed off and refused). Main is the default live stream, sub another
   one when there is one.
3. **Live video over the gateway's WebRTC**: the gateway offers, the hub
   answers with its str0m client, candidates both ways (the server's
   polled), the session's token renewed by `PATCH`. One session per
   stream, shared by its viewers (`camstead_cloudkeys::session`); a camera
   with one stream has one session for main and sub. `deviceId` first,
   `cameraId` (video only) on a server that refuses it. Not `on_demand`:
   the sub stream stays warm, as other bridges' do.
4. **Pictures** from `JpegGetLive`; **events** from the WebSocket, the
   camera's own subscription, its session resumed after a drop: Motion
   Started and Stopped, and event types named for a person, a vehicle, an
   animal or a doorbell.
5. **Not built**: the Open Network Bridge's RTSP, PTZ (its data channel
   or the configuration API's presets), playback, WebSocket signalling.

## Consequences

- Every camera an XProtect records (any brand it drives) plays in
  Camstead with one XProtect user, on every version with the API Gateway.
- H.264 only: an H.265 camera's live view fails (XProtect's WebRTC sends
  H.264 alone). Sound only from 2025 R2.
- Checked against the fake only (`docs/qa/2026-10-23-xprotect`).
  Unverified: a real gateway's answers (a session's response fields, the
  candidates' JSON, errors on older versions), NTLM against IIS (the same
  connection for both legs through `reqwest`, Extended Protection),
  analytics events' real names, how long a real gateway keeps a session
  whose UDP stopped.
