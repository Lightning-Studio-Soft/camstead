# Signed and notarized Mac builds (2026-10-27 and 2026-12-09)

The desktop app's DMG and the hub's two macOS archives, signed with
**Developer ID Application: Lightning Studio LLC (365XF65394)** and
notarized by Apple (`hub/release/README.md` → "Signing on the Mac"), then
checked on a Mac as a browser download ([`check.sh`](check.sh)).

## What signing over SSH needs (2026-10-27)

Nothing was signed on this day. It showed how the scripts must sign.

| On the Mac | Result |
|---|---|
| `xcrun notarytool store-credentials <profile>` without `--keychain`, screen locked | validated, then "An error occurred while accessing the keychain. User interaction is not allowed." Nothing stored |
| the same with `--keychain <the login keychain's file>`, screen locked | "Credentials saved to Keychain." `notarytool history --keychain-profile <profile>` answers with and without `--keychain` |
| a bare `codesign --sign "Developer ID Application: …"` when the identity is in another, locked keychain of the search list | macOS asks for that keychain's password; cancelled, or with the screen locked, `errSecInternalComponent` |

So the scripts sign from `SIGN_KEYCHAIN` only (the login keychain by
default) and leave every other keychain alone.

Without `SIGN_IDENTITY`, the hub's two binaries ran (`--version`) and an
ad hoc DMG was "rejected" by Gatekeeper, as expected for ad hoc.

## 1.0.2, signed as Lightning Studio LLC (2026-12-09)

The first signed release: `RELEASE_REF=v1.0.2`, from a signing keychain
over SSH, Xcode 27.2. Apple accepted all four notarizations. `check.sh` on
macOS 26.6:

- the DMG, quarantined: `accepted`, `source=Notarized Developer ID`,
  stapled;
- the app copied out of it, quarantined: the same. The app, and each of
  its eight frameworks, is signed by team 365XF65394 with the hardened
  runtime, and it ran for 12 s with all of them loaded;
- both hub binaries: signed by the LLC and timestamped, without a
  staple (a bare binary can't hold one). `spctl -t exec` says "rejected
  (the code is valid but does not seem to be an app)", which it says of
  any bare binary, so `check.sh` now runs a Developer ID-signed binary
  anyway. The quarantined arm64 hub answered `camstead-hub 1.0.2`. The
  unsigned 1.0.1 binary, quarantined, waited on Gatekeeper's dialog
  instead, so `check.sh` never runs an unsigned one.
