# Restore, camera claims and Plus features

Date: 2026-10-12. Status: accepted. Builds ADR 0014 §4–§5 and ADR 0016's
Plus features; the wire is `contracts/homes.md`.

## Context

Phase 4a needs a new phone to get its homes back from a login, and a
camera to belong to one home. The hub is the authority on its own
people and cameras; the cloud may help, never decide alone, and must
never read what a hub keeps private.

## Decision

1. **Linking.** The owner's app gets a 10-minute ticket from the account
   and hands it to the hub, which presents it to the cloud with its own
   signature. The hub pins the cloud's issuer and token keys then (and
   refreshes them on its daily, hub-signed update). The cloud keeps the
   hub's name, certificate fingerprint and LAN addresses: what a new
   phone needs to find and pin it at home.
2. **Rejoin only at home.** A rejoin token is a 5-minute JWT for one hub,
   bound to the new phone's key, used once. The hub takes it only over
   HTTPS from its own home-network /24s (not through the rendezvous, not
   from a VPN), checks it with the pinned keys, makes the phone owner
   (the old owner becomes admin), logs `rejoined` and notifies the other
   owners and admins. A stolen account alone isn't enough: it also takes
   the home network.
   *Amended 2026-12-29:* its own home network, not only the /24s. An eero
   or a Deco hands out a /22, so a phone three /24s away is on the same
   Wi-Fi and was refused. The hub takes the network its adapter's mask says,
   only around a private address and at most a /16; a public address (a hub
   on a rented server) keeps its /24. Trusting every private address was
   turned down: a VPN's or a neighbour's network behind another router isn't
   the home.
3. **Camera claims** are a salted SHA-256 of brand and serial, made on the
   hub. Another account's hub gets "elsewhere" and a ticket to ask the
   owner; the owner's app approves on its hub, which seals an invite
   scoped to that camera to the asker's key. The cloud never sees the
   invite. Claims are a guard honest software keeps; the camera's
   password stays the hard one.
4. **The reset proof** is the camera accepting its factory login: the
   brand's default user with an empty password (Reolink after a reset:
   `admin` and nothing). The driver reports it from the login it was
   doing anyway (`DriverInfo::factory_login`), no extra attempts. Only
   then does the hub send `reset: true`; the claim moves and the previous
   owner is emailed.
5. **Backup key.** One recovery code per account (160 random bits, 32
   Crockford base32 characters) is made on the owner's phone, kept in its
   keychain (iCloud Keychain on iOS) and shown to be saved. Each hub gets
   `K = HKDF-SHA256(code, "camstead-backup-v1", hubId)`; the hub holds `K`
   like a camera password and seals its configuration (identity, cameras
   with passwords, people, settings, history key) with ChaCha20-Poly1305.
   The cloud stores the sealed bytes and `keyId` (a hash of `K`), so a
   lost code means a lost backup, by design. Restoring hands the old
   identity to the new hub, which restarts with it: every paired phone
   keeps working.
6. **Alert history** stays end-to-end encrypted: the hub seals each alert
   with a history key only owners and admins get, under a stream id
   derived from it. **Settings sync** stores the app's own settings
   unencrypted (nothing private in them).
7. **Plans decide limits in the cloud** (`EntitlementSource` of the hub's
   `HubOwners` account): backups, history, sync, and push limits of 60 a
   minute and 5,000 a day instead of 20 and 500. Backups stay restorable
   90 days after the plan was last seen paid; history entries 30 days.

## Consequences

- Accounts remain optional: an unlinked hub, a home-only hub and a
  self-hosted helper behave as before, and self-hosters don't get these
  features until their helper can hold backups and history itself.
- The cloud learns which account owns which hub, and salted hashes of
  serials, which are guessable for a known model; it never learns
  passwords, pictures, alerts or configuration.
- A hub-generated camera password at setup (ADR 0014 §5, "with a hub") and
  setting it after a take-over aren't built: no driver can change a
  camera's password yet, and that has to be checked on a real camera first.
