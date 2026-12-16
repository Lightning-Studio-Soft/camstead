# 0003 — Hub security: pinned TLS, device tokens, signed remote sessions

Date: 2026-10-04

## Context

The hub controls cameras inside people's homes. It must be reachable by
paired phones on the LAN and, optionally, from outside, without port
forwarding, without trusting our cloud, and without user-managed
certificates.

## Decision

- **LAN API over HTTPS with a self-signed certificate**, generated on first
  run. The pairing QR carries `fp = base64url(SHA-256(cert DER))`; the app
  accepts only that certificate (hostname checks are skipped because LAN IPs
  change). The QR also carries a single-use pairing code (32 random bytes,
  10 minutes) stored only as a SHA-256 hash.
- **Device tokens**: 32 random bytes per paired phone, stored as SHA-256.
  First device is `owner`; owners invite others with new pairing codes and
  can remove devices. `camstead-hub unpair --all` on the hub console resets
  ownership (physical access = recovery).
- **Keys exchanged at pairing**: the hub's Ed25519 identity key goes to the
  phone; the phone's Ed25519 key goes to the hub.
- **Remote access**: the rendezvous only relays envelopes. The hub accepts a
  remote session only if the offer is signed by a paired device's key and is
  < 60 s old; the app accepts the answer only if signed by the pinned hub
  key. The DTLS fingerprints are inside the signed SDP, so a malicious
  rendezvous can't insert itself. API calls then run over the WebRTC data
  channel and are authenticated as the device that signed the offer.
- **Push**: payloads are encrypted to each phone's X25519 key; the relay
  sees ciphertext, a collapse key and a priority. Relay requests are signed
  (timestamp included) with the hub key.
- **Camera passwords** stay on the hub (SQLite file 0600), never logged
  (custom `Debug` impls redact them), never sent to the app or cloud.

## Consequences

- No CA, no Let's Encrypt, no port forwarding; pairing is one QR scan.
- Losing the hub's data directory means re-pairing every phone (new keys,
  new certificate); losing the owner phone is fixed from the hub console.
- Revoking a device is immediate (token lookup on every request; remote
  sessions check the device list at connect time).
