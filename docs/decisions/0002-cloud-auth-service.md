# 0002 — Custom cloud auth; rendezvous and relay beside it

Date: 2026-10-04

## Context

The optional cloud needs accounts (later: config backup, sharing, TURN for
the paid tier), a rendezvous for remote WebRTC setup
(`contracts/signaling.md`) and a push relay (`contracts/push.md`). Rather
than managed Cognito (≈ \$3.6k/mo at 250k MAU vs ≈ \$20 on DynamoDB +
Lambda), we reuse Lightning Studio LLC's first-party custom auth architecture
and Rust serverless layout. Everything must run both as arm64 Lambdas and as
one self-hostable binary.

## Decision

- `cloud/` uses a modular workspace layout: `platform`, `domain`, service
  crates, `wiring`, thin `functions/*`, `local` (one axum server on `:8787`
  with DynamoDB Local and fakes) and `e2e`.
- Auth supports: guest (`installId` + `deviceSecret`), 6-digit email codes
  (SES), Apple, Google; EdDSA access JWTs (15 min, `kid` rotation, keys in
  SSM `/camstead/{env}/auth/signing_keys`); rotating refresh tokens
  (`<sid>.<secret>`, 60-day sliding, 30 s grace, reuse → `session_revoked`);
  linking, merge, sessions, export, deletion; App Review account.
- Issuer/audience come from config; the e2e email domain is configurable
  (`e2e.camstead.test`); `AccountHooks` wires per-user export and deletion
  across feature crates.
- The rendezvous is a transport-agnostic engine behind `Registry`, `Outbox`
  and `HubKeys` traits: in-memory + axum WebSockets locally, DynamoDB + API
  Gateway WebSocket (`PostToConnection`) on AWS. Hub keys are trust on first
  use in `camstead-hubs-{env}`; the push relay verifies hub signatures
  against the same table. Envelopes are never inspected.

## Consequences

- Full integration test coverage against DynamoDB Local, plus end-to-end
  tests covering refresh reuse, logout, deletion, rendezvous and relay.
- First-party Lightning Studio LLC code, licensed under AGPL-3.0-only as part
  of `cloud/` (ADR 0105).
- The hosted WebSocket API can't route by path, so hosted clients add
  `?role=hub|device`.
- A hub that loses its key needs a new hub id (keys are pinned forever).
