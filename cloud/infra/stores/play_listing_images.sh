#!/usr/bin/env bash
# Puts the store listing's graphics on Google Play (en-US) through the
# Android Publisher API: the 512 px icon, the 1024 × 500 feature graphic and
# the phone screenshots, replacing what's there. Store changes are the
# owner's (AGENTS.md rule 9): run --apply only with their OK.
#
#   PLAY_KEY_FILE=<publisher service account JSON> cloud/infra/stores/play_listing_images.sh [--apply] [folder]
#
# folder: docs/qa/2026-10-13-store-listing by default (01_icon_512.png,
# 02_feature_graphic.png, 03_phone_*.png in name order). Dry run by default.
# Run it in the dev shell (curl, jq, openssl).
set -euo pipefail
MODE=dry-run
if [ "${1:-}" = --apply ]; then MODE=apply; shift; fi
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
DIR=${1:-$ROOT/docs/qa/2026-10-13-store-listing}
PKG=${PACKAGE:-com.mycamstead.app}
LANG_CODE=${LISTING_LANGUAGE:-en-US}
: "${PLAY_KEY_FILE:?set PLAY_KEY_FILE to the publisher service account JSON key}"
for tool in curl jq openssl; do command -v "$tool" >/dev/null || { echo "$tool not found (nix develop)" >&2; exit 2; }; done

icon="$DIR/01_icon_512.png"
feature="$DIR/02_feature_graphic.png"
mapfile -t phones < <(find "$DIR" -maxdepth 1 -name '03_phone_*.png' | sort)
[ -f "$icon" ] && [ -f "$feature" ] && [ "${#phones[@]}" -ge 2 ] ||
  { echo "need 01_icon_512.png, 02_feature_graphic.png and 2+ 03_phone_*.png in $DIR" >&2; exit 1; }
echo "icon: $(basename "$icon"); feature graphic: $(basename "$feature")"
echo "phone screenshots (${#phones[@]}): $(for p in "${phones[@]}"; do basename "$p"; done | tr '\n' ' ')"
if [ "$MODE" = dry-run ]; then echo "dry run: nothing sent (--apply to upload)"; exit 0; fi

b64url() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }
pem=$(mktemp)
trap 'rm -f "$pem"' EXIT
jq -r .private_key "$PLAY_KEY_FILE" >"$pem"
now=$(date +%s)
claims=$(printf '{"iss":"%s","scope":"https://www.googleapis.com/auth/androidpublisher","aud":"https://oauth2.googleapis.com/token","iat":%s,"exp":%s}' \
  "$(jq -r .client_email "$PLAY_KEY_FILE")" "$now" $((now + 1200)))
input="$(printf '{"alg":"RS256","typ":"JWT"}' | b64url).$(printf '%s' "$claims" | b64url)"
sig=$(printf '%s' "$input" | openssl dgst -sha256 -sign "$pem" | b64url)
token=$(curl -sS -X POST https://oauth2.googleapis.com/token \
  --data-urlencode 'grant_type=urn:ietf:params:oauth:grant-type:jwt-bearer' \
  --data-urlencode "assertion=$input.$sig" | jq -r '.access_token // empty')
[[ -n "$token" ]] || { echo "play: no access token" >&2; exit 1; }
auth=(-H "Authorization: Bearer $token")
api=https://androidpublisher.googleapis.com/androidpublisher/v3/applications/$PKG
upload=https://androidpublisher.googleapis.com/upload/androidpublisher/v3/applications/$PKG

edit=$(curl -sS -X POST "${auth[@]}" "$api/edits" | jq -r '.id // empty')
[[ -n "$edit" ]] || { echo "play: no edit" >&2; exit 1; }
images="$api/edits/$edit/listings/$LANG_CODE"
put() { # put <imageType> <file>
  local answer
  answer=$(curl -sS -X POST "${auth[@]}" -H 'Content-Type: image/png' \
    --data-binary @"$2" "$upload/edits/$edit/listings/$LANG_CODE/$1?uploadType=media")
  jq -e '.image.id' >/dev/null <<<"$answer" || { echo "play: $1 $(basename "$2") failed: $answer" >&2; exit 1; }
  echo "play: $1 $(basename "$2") uploaded"
}
for type in icon featureGraphic phoneScreenshots; do
  curl -sS -X DELETE "${auth[@]}" "$images/$type" >/dev/null
done
put icon "$icon"
put featureGraphic "$feature"
for p in "${phones[@]}"; do put phoneScreenshots "$p"; done
answer=$(curl -sS -X POST "${auth[@]}" "$api/edits/$edit:commit")
jq -e '.id' >/dev/null <<<"$answer" || { echo "play: commit failed: $answer" >&2; exit 1; }
echo "play: committed: listing graphics ($LANG_CODE)"
