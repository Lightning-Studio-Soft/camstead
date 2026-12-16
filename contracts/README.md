# Contracts

The wire formats between the hub, the app, the cloud, Home Assistant, and
external camera drivers, together with shared JSON/XML fixtures in
[`fixtures/`](fixtures/) asserted by both Rust and Dart tests.

## Specifications

- **Hub & local integrations**
  - [`hub-api.md`](hub-api.md) — Hub HTTPS + WebSocket API (`/v1/*`), pairing, roles, events, Home/Away, and clip playback
  - [`driver-protocol.md`](driver-protocol.md) — JSON-RPC 2.0 over stdio for external camera drivers
  - [`mqtt.md`](mqtt.md) — MQTT topics, payloads, and Home Assistant auto-discovery entities
  - [`alerts.md`](alerts.md) — Inbound camera webhooks, SMTP/email alerts, and sealed alert pictures
  - [`updates.md`](updates.md) — Desktop `release.json` update manifest format
- **Remote access & cloud**
  - [`signaling.md`](signaling.md) — Zero-knowledge WebRTC rendezvous handshake and Ed25519-signed envelopes
  - [`push.md`](push.md) — End-to-end encrypted push alert payloads (APNs, FCM, UnifiedPush)
  - [`accounts.md`](accounts.md) — Email OTP, Apple, Google, desktop browser PKCE sign-in, and session tokens
  - [`homes.md`](homes.md) — Hub linking, sealed configuration backups, household invites, and ownership claims
  - [`relay.md`](relay.md) — Metered TURN credential issuance and bandwidth accounting
  - [`plans.md`](plans.md) & [`purchases.md`](purchases.md) — Optional hosted entitlements, App Store, Google Play, and Stripe Checkout
  - [`recording.md`](recording.md) — Optional off-site encrypted clip storage and hubless FTPS ingest

## Licence

Apache-2.0 ([`LICENSE`](LICENSE)), unlike the hub and the app (MPL-2.0) and
the cloud (AGPL-3.0-only), so anyone can implement these protocols and
external drivers can use any licence.
