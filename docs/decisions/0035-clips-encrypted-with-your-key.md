# Camera uploads encrypted with your key

## Context

Without a hub the camera uploads plain video (ADR 0034): no one at home can
seal it. Decided 2026-10-14: clips can be locked with a key only your phones
hold, as an option you turn on, with a way to rotate the key and to download
it, and a plain answer to what happens when a phone is lost.

## Decision

1. **Opt-in, per account.** Settings → Cloud recording → "Encrypt with your
   key", off by default. It matters for cameras that upload themselves;
   a hub already seals its own uploads (ADR 0029).
2. **Keys on the phone.** X25519 key pairs made on the phone, kept as a
   keyring (every key made, the newest current) in the keychain. On iOS
   it's synchronizable, like the recovery code (ADR 0028). The cloud gets
   only the current public key (`PUT /v1/recording/clip-key`).
3. **Sealed on arrival.** The ingest seals each clip with the current
   public key before storing it (`CSA1`: an ephemeral X25519 key per clip,
   HKDF-SHA256, ChaCha20-Poly1305 chunks like `CSR1`, the object key as
   AAD). The plain video exists only in the ingest's memory while it
   arrives, so this is "encrypted with your key", not end-to-end, and the
   app says so.
4. **A new phone.** The keyring is also kept by the cloud, sealed with
   `K = HKDF-SHA256(recovery code, "camstead-clip-keys-v1", accountId)`
   (`PUT /v1/recording/clip-keys`, opaque to the cloud). A phone with the
   code, from iCloud Keychain or typed, opens it. Turning encryption on
   makes a recovery code if the account has none, and shows it.
5. **Rotate.** "New key": a new pair becomes current and new clips use
   it. The old keys stay in the keyring, so older clips still open; the
   cloud's copy is updated.
6. **Download.** "Save key file" shares the keyring as a text file;
   "Import key file" adds keys from one. The app says anyone with the file
   can open the clips.
7. **Playing.** The hub inside the app opens `CSA1` clips with the keyring
   the app gives it (`PUT /v1/cloud-recording/keys`, kept in memory only).
   A clip whose key isn't on the phone says what it needs: the recovery
   code or a key file.
8. **Off.** New clips are stored plain again. The keyring stays, so sealed
   clips keep opening.

## Consequences

Lose every phone, the recovery code and every key file: sealed clips can't
be opened by anyone, until they expire (1 to 90 days, the plan's
retention). Recording goes on; with a new key, new clips open. Camstead
never holds a private key. The ingest still sees each clip while it
arrives: for end to end, a hub (or an old Android phone with Use as hub)
seals at home.
