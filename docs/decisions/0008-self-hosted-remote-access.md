# Self-hosted remote access

## Context

Remote use goes through hosted helpers: a rendezvous to set up WebRTC, a push
relay, and later TURN. They carry no video and are cheap, but they are run by
Camstead. The plan already says every server piece is open and
self-hostable; this makes that a supported way to
reach cameras from outside without the paid cloud.

## Decision

Add phase **2b. Self-hosted remote access** to the plan (research §8), with
two supported routes:

1. **Own VPN.** The hub can advertise extra addresses (a Tailscale or
   WireGuard IP) in pairing links and `GET /v1/hub`; the app probes them like
   LAN addresses. Nothing else runs.
2. **Self-hosted helpers.** `cloud/` ships a self-host build: rendezvous, push
   relay and TURN in one Docker image or binary, without AWS, accounts or
   billing. Push uses the self-hoster's own FCM/APNs credentials, or
   UnifiedPush/ntfy on Android. The hub's `--cloud-url` and a per-hub helper
   URL in the app replace today's build-time flag.

Rule 2 stands: the app and docs never ask users to forward router ports. A
self-hosted helper on a home machine is reached through the owner's own
tunnel or VPS, documented as an advanced option.

## Consequences

The hub, app and cloud keep one protocol whoever runs the helpers; signed
envelopes keep a self-hosted (or compromised) helper from intercepting video.
iOS push from self-hosted helpers needs the self-hoster's own build of the app
(APNs keys can't be shared), which the docs must say plainly. The paid cloud
keeps selling convenience (relay at scale, sync, history), not access.
