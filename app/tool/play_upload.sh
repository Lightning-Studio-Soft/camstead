#!/usr/bin/env bash
# Uploads an app bundle to one Google Play track through the Android
# Publisher API (an edit: insert, upload, set the track, commit). Store
# uploads are the owner's (AGENTS.md rule 9): run it only with their OK.
#
#   PLAY_KEY_FILE=<service account JSON> app/tool/play_upload.sh <app.aab> [track]
#
# track: internal (default), alpha, beta or production. The release is
# "completed" on that track (internal: only the internal testers see it).
# VALIDATE_ONLY=1 uploads into an edit, has Play validate it, then deletes
# the edit: nothing is released (release.yml's dry run).
# The service account needs "Release to testing tracks" (or production) on
# the app in Play Console. Run it in the dev shell (curl, jq, openssl).
set -euo pipefail
AAB=${1:?usage: play_upload.sh <app.aab> [track]}
TRACK=${2:-internal}
PKG=${PACKAGE:-com.mycamstead.app}
: "${PLAY_KEY_FILE:?set PLAY_KEY_FILE to the service account JSON key}"
for tool in curl jq openssl; do command -v "$tool" >/dev/null || { echo "$tool not found (nix develop)" >&2; exit 2; }; done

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
echo "play: edit $edit, uploading $(du -h "$AAB" | cut -f1)…"
answer=$(curl -sS -X POST "${auth[@]}" -H 'Content-Type: application/octet-stream' \
  --data-binary @"$AAB" "$upload/edits/$edit/bundles?uploadType=media")
code=$(jq -r '.versionCode // empty' <<<"$answer")
if [[ -z "$code" ]]; then
  echo "play: upload refused: $(jq -c '.error // .' <<<"$answer")" >&2
  curl -sS -o /dev/null -X DELETE "${auth[@]}" "$api/edits/$edit"
  exit 1
fi
echo "play: version code $code uploaded"
release=$(jq -n --arg c "$code" '{releases: [{versionCodes: [$c], status: "completed"}]}')
curl -sS -X PUT "${auth[@]}" -H 'Content-Type: application/json' -d "$release" \
  "$api/edits/$edit/tracks/$TRACK" | jq -c '{track, releases: [.releases[]? | {status, versionCodes}]}'
if [[ -n "${VALIDATE_ONLY:-}" ]]; then
  # A dry run (release.yml): Play checks the edit, then it is thrown away;
  # nothing reaches a track and the version code stays free.
  result=$(curl -sS -X POST "${auth[@]}" "$api/edits/$edit:validate")
  curl -sS -o /dev/null -X DELETE "${auth[@]}" "$api/edits/$edit"
  if [[ "$(jq -r '.id // empty' <<<"$result")" == "$edit" ]]; then
    echo "play: validated (and discarded): version code $code on $TRACK"
    exit 0
  fi
  echo "play: validation refused: $(jq -c '.error // .' <<<"$result")" >&2
  exit 1
fi
result=$(curl -sS -X POST "${auth[@]}" "$api/edits/$edit:commit")
if [[ "$(jq -r '.id // empty' <<<"$result")" == "$edit" ]]; then
  echo "play: committed: version code $code on $TRACK"
else
  echo "play: commit refused: $(jq -c '.error // .' <<<"$result")" >&2
  exit 1
fi
