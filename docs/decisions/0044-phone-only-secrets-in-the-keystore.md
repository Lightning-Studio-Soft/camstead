# Phone only: secrets sealed with a Keychain / Keystore key

Date: 2026-10-17. Status: accepted. Refines ADR 0012 and ADR 0018 (rule 3's Phone only
exception).

## Context

Rule 3 says that in Phone only, camera passwords stay in the phone's
Keychain or Keystore. The hub inside the app (ADR 0018) kept them, like a
home hub, in plain text in its SQLite file in the app's private folder.
That includes the 24-character passwords "Secure this camera" makes
(ADR 0041), the camera's webhook channels, the hub's SMTP login, clip copy
logins and its backup, history and recording keys. An emulator run before
this change found the test camera's password in plain text in `hub.db-wal`.

## Decision

**Envelope encryption, key in the platform's secure storage.**

- **The phone's key:** 256 random bits made once by the app
  (`PhoneHubKey`, Dart, `Random.secure()`), reused every start, never
  replaced while storage is only out of reach (a read error is an error).
  - iOS: one Keychain item, `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`,
    not synchronizable, its own account (`camstead.phone_hub`), through
    flutter_secure_storage.
  - Android: wrapped (AES-256-GCM) by a non-exportable key in the Android
    Keystore, in `no_backup/phone-hub.key` (`HubKey.kt`). Not through
    flutter_secure_storage: the hub's foreground service starts the hub at
    boot with no Dart running, and the plugin's storage format is its own.
- **The FFI:** `camstead_hub_start`'s JSON config gains `secretKey`
  (base64url). The app passes it on every start; the config the service
  keeps for reboots never holds it (the service reads the Keystore itself).
  A start with a different key restarts the hub (the service may have
  started it before the app made one). `Config`'s `Debug` is redacted.
- **The store** (`camstead-store`, `sealed.rs`) keeps a random data key
  in `meta`, wrapped by the phone's key; each secret is `cs1:` +
  AES-256-GCM-SIV (aws-lc-rs, already in every build), its place (camera,
  `meta` key, automation, clip target) bound in as associated data.
  Sealed: `cameras.password` and `pending_password`, `automations.rule`,
  `clip_targets.config`, and the `meta` values in `SECRET_META`
  (`hub_email`, `storage_target`, `cloud_alerts`, `backup_key`,
  `history_key`, `recording_key`). Clip keys (ADR 0035) are in memory
  only; camera email and FTP passwords are never kept.
- **Migration:** the first open with a key seals every plain secret in one
  transaction (a crash before the commit leaves them all plain and the
  next start does it again), then checkpoints the WAL and `VACUUM`s, so
  freed pages lose the old values too (`secure_delete` from then on). A
  crash between the commit and the rewrite rewrites at the next open.
- **Backups and "Move to a hub":** export opens the secrets; the backup is
  sealed with the owner's key as before (ADR 0028). Imports seal again
  with the importing store's key and keep its own rows.
  `camstead_hub_export_cameras` gives plain passwords to the move.
- **Key loss** (a restore to a new phone without the Keychain item, a
  Keystore that lost its key): the app makes a new key; the store can't
  unwrap its data key, so it drops what that key sealed in one
  transaction: camera passwords (cameras kept, `password_lost`),
  automations, the secret settings. The camera lists with `needsPassword`
  (status `auth_failed`), the hub tries no login, and the app's grid shows
  "Passwords needed": one line a camera, `PUT /v1/cameras/{id}/password`.
- **Home hubs** open with no key: plain, as before. A sealed file opened
  without its key is refused (`NeedsKey`), never read wrong.

## Consequences

- Copying `hub.db` off a phone gives no camera password without the
  phone's Keystore or Keychain.
- After a key loss, automations and settings with secrets must be made
  again; the owner is asked only for the camera passwords.
- The hub's identity (Ed25519, TLS key files) stays in the app's private
  folder, not sealed: it isn't a camera secret.
- The same endpoint fixes "Password changed" on any hub.
