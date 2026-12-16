# shellcheck shell=bash
# Sourced on the Mac by mac_build.sh (here) and app/release/mac_build.sh,
# which release.sh and desktop.sh copy beside it (README.md here, "Signing
# on the Mac"). Every signing call names its keychain, so codesign and
# notarytool never search the rest of the user's search list (another
# project's locked keychain there makes them ask for its password):
#   SIGN_KEYCHAIN    the keychain holding SIGN_IDENTITY (default: the login keychain)
#   NOTARY_KEYCHAIN  the keychain holding NOTARY_PROFILE (default: the login keychain)
#   SIGN_KEYCHAIN_PASSWORD_FILE
#                    a file on the Mac with SIGN_KEYCHAIN's password: the
#                    preflight unlocks it in this session (Camstead's own
#                    signing keychain, so signing works over SSH; never the
#                    login keychain, whose password is the owner's)
#   sign_with_identity <codesign args…>
#                            codesign --force --sign SIGN_IDENTITY --keychain
#                            SIGN_KEYCHAIN <args>
#   signing_preflight        SIGN_IDENTITY is a valid identity in
#                            SIGN_KEYCHAIN, that keychain is unlocked in this
#                            session, its key signs (a copy of /usr/bin/true),
#                            and NOTARY_PROFILE, when set, answers. Once per run.
#   notarize <file> <what>   notarytool submit --wait with NOTARY_PROFILE;
#                            stops unless the status is Accepted (printing
#                            notarytool's log of the submission), and prints
#                            "notarized: <what>, submission <id>, Accepted".

SIGN_KEYCHAIN=${SIGN_KEYCHAIN:-$HOME/Library/Keychains/login.keychain-db}
NOTARY_KEYCHAIN=${NOTARY_KEYCHAIN:-$HOME/Library/Keychains/login.keychain-db}

sign_with_identity() {
  codesign --force --sign "$SIGN_IDENTITY" --keychain "$SIGN_KEYCHAIN" "$@"
}

notary() {
  xcrun notarytool "$@" --keychain-profile "$NOTARY_PROFILE" --keychain "$NOTARY_KEYCHAIN"
}

signing_preflight() {
  [ -z "${_SIGNING_CHECKED:-}" ] || return 0
  echo "== signing as $SIGN_IDENTITY from $SIGN_KEYCHAIN${NOTARY_PROFILE:+, notarizing with $NOTARY_PROFILE}"
  if [ -n "${SIGN_KEYCHAIN_PASSWORD_FILE:-}" ] && ! security show-keychain-info "$SIGN_KEYCHAIN" > /dev/null 2>&1; then
    security unlock-keychain -p "$(cat "$SIGN_KEYCHAIN_PASSWORD_FILE")" "$SIGN_KEYCHAIN" ||
      { echo "couldn't unlock $SIGN_KEYCHAIN with SIGN_KEYCHAIN_PASSWORD_FILE" >&2; exit 1; }
  fi
  if ! security show-keychain-info "$SIGN_KEYCHAIN" > /dev/null 2>&1; then
    echo "$SIGN_KEYCHAIN is locked in this session (the login keychain is, over SSH): MAC_SESSION=gui, or \`security unlock-keychain\` first" >&2
    exit 1
  fi
  if ! security find-identity -v -p codesigning "$SIGN_KEYCHAIN" | grep -qF "\"$SIGN_IDENTITY\""; then
    echo "no valid identity \"$SIGN_IDENTITY\" in $SIGN_KEYCHAIN (SIGN_KEYCHAIN; other keychains aren't searched)" >&2
    exit 1
  fi
  local t
  t=$(mktemp -d)
  cp /usr/bin/true "$t/sign-test"
  # The first use may ask for the keychain's password on the screen (Always
  # Allow lets codesign use the key from then on).
  if ! sign_with_identity "$t/sign-test" > "$t/out" 2>&1; then
    cat "$t/out" >&2
    rm -rf "$t"
    echo "codesign can't use the key in $SIGN_KEYCHAIN (errSecInternalComponent: the Mac's screen is locked, or macOS's question about the key wasn't answered with Always Allow)" >&2
    exit 1
  fi
  rm -rf "$t"
  if [ -n "${NOTARY_PROFILE:-}" ]; then
    notary history > /dev/null 2>&1 ||
      { echo "notarytool can't use the profile \"$NOTARY_PROFILE\" in $NOTARY_KEYCHAIN (stored once: hub/release/README.md, Signing on the Mac)" >&2; exit 1; }
  fi
  _SIGNING_CHECKED=1
}

notarize() {
  local file=$1 what=$2 out id
  out=$(mktemp)
  echo "== notarizing $what"
  notary submit "$file" --wait 2>&1 | tee "$out" || true
  id=$(sed -n 's/^ *id: *//p' "$out" | tail -1)
  if ! grep -q '^ *status: Accepted' "$out"; then
    rm -f "$out"
    [ -z "$id" ] || notary log "$id" 2>&1 || true
    echo "notarization of $what failed${id:+ (submission $id)}" >&2
    exit 1
  fi
  rm -f "$out"
  echo "notarized: $what, submission $id, Accepted"
}
