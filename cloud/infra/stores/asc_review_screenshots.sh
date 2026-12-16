#!/usr/bin/env bash
# App Review screenshots and notes for Camstead's in-app products, through
# the App Store Connect API with the team key (docs/SECRETS.md). Products
# that already have a screenshot are skipped, so it's safe to run again.
#
#   cloud/infra/stores/asc_review_screenshots.sh            # dry run: lists what it would do
#   cloud/infra/stores/asc_review_screenshots.sh --apply    # uploads and sets the notes
#   cloud/infra/stores/asc_review_screenshots.sh [--apply] cloud.ai.monthly …   # only these products
#
# Images (docs/qa/2026-10-13-store-review): plus.* and plus.lifetime* get
# the Plus screen, relay.* the "Get more" sheet, recording.* the plan
# builder, cloud.unlimited.30.*, cloud.unlimited.180.*, cloud.ai.* and cloud.ai.max.* the
# plans screen on that bundle's tab (ADR 0118). Run it from the dev shell (curl, jq, openssl).
set -euo pipefail
MODE=dry-run
case "${1:-}" in
  --apply) MODE=apply; shift ;;
  --dry-run) shift ;;
  -*) echo "usage: $0 [--dry-run|--apply] [product id…]" >&2; exit 2 ;;
esac
# The products to handle (empty: all of them).
ONLY=("$@")
skipped() {
  local p
  [ "${#ONLY[@]}" -gt 0 ] || return 1
  for p in "${ONLY[@]}"; do [ "$p" = "$1" ] && return 1; done
  return 0
}
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
APP_ID="${APP_ID:-6821680528}"
ASC_KEY_ID="${ASC_KEY_ID:?set ASC_KEY_ID}"
ASC_ISSUER="${ASC_ISSUER:?set ASC_ISSUER}"
ASC_KEY_FILE="${ASC_KEY_FILE:-$ROOT/private/apple/app-store-connect/AuthKey_$ASC_KEY_ID.p8}"
SHOTS="$ROOT/docs/qa/2026-10-13-store-review"
API=https://api.appstoreconnect.apple.com
RESP="$(mktemp)"
trap 'rm -f "$RESP" "$RESP.part"' EXIT
NOTE_PLANS="Plans are on Settings > Camstead Plus (sign in first: Settings > Account; App Review Information has the review account). Every purchase is checked by our server."
NOTE_RELAY="Relay products are on Settings > Camstead Plus > More relay, and in the Get more sheet when remote video reaches the free monthly relay limit."
NOTE_RECORDING="Cloud recording plans are per camera: open a camera > Cloud recording. The plan builder shows the price for the chosen streams and retention; Subscribe buys the matching price point."
NOTE_BUNDLES="Cloud plans are on Settings > Camstead Plus > Choose a plan (sign in first: Settings > Account; App Review Information has the review account). Pick the plan's tab, Monthly or Yearly, then Subscribe. The Cloud AI and Cloud AI Max tabs show while our cloud offers Cloud AI. Every purchase is checked by our server."

die() { echo "error: $*" >&2; exit 1; }
b64url() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }
der_to_raw() {
  local h rlen r rest slen s
  h="$(cat)"; [ "${h:0:2}" = 30 ] || die "unexpected signature encoding"
  rlen=$((16#${h:6:2})); r="${h:8:rlen*2}"; rest="${h:8+rlen*2}"
  slen=$((16#${rest:2:2})); s="${rest:4:slen*2}"
  while [ "${#r}" -gt 64 ] && [ "${r:0:2}" = 00 ]; do r="${r:2}"; done
  while [ "${#s}" -gt 64 ] && [ "${s:0:2}" = 00 ]; do s="${s:2}"; done
  while [ "${#r}" -lt 64 ]; do r="0$r"; done
  while [ "${#s}" -lt 64 ]; do s="0$s"; done
  printf '%s%s' "$r" "$s"
}
hex_to_bin() { printf '%b' "$(sed 's/../\\x&/g')"; }
JWT="" JWT_AT=0
jwt() {
  local now header payload sig
  now="$(date +%s)"
  if [ -n "$JWT" ] && [ $((now - JWT_AT)) -lt 900 ]; then return; fi
  header="$(printf '{"alg":"ES256","kid":"%s","typ":"JWT"}' "$ASC_KEY_ID" | b64url)"
  payload="$(printf '{"iss":"%s","iat":%d,"exp":%d,"aud":"appstoreconnect-v1"}' "$ASC_ISSUER" "$now" $((now + 1200)) | b64url)"
  sig="$(printf '%s' "$header.$payload" | openssl dgst -sha256 -sign "$ASC_KEY_FILE" \
    | od -An -v -tx1 | tr -d ' \n' | der_to_raw | hex_to_bin | b64url)"
  JWT="$header.$payload.$sig" JWT_AT="$now"
}
# api METHOD PATH [BODY] → $RESP, $STATUS
api() {
  local method="$1" url="$API$2" body="${3:-}"
  jwt
  local args=(-sS -X "$method" -H "Authorization: Bearer $JWT" -o "$RESP" -w '%{http_code}')
  if [ -n "$body" ]; then args+=(-H 'Content-Type: application/json' --data "$body"); fi
  STATUS="$(curl "${args[@]}" "$url")"
  if [ "$STATUS" -ge 400 ] && [ "$STATUS" != 404 ]; then
    jq -c '.errors // .' "$RESP" >&2 || cat "$RESP" >&2
    die "$method $2 failed ($STATUS)"
  fi
}

shot_for() {
  case "$1" in
    plus.*) echo "$SHOTS/01_review_plus.png" ;;
    relay.*) echo "$SHOTS/02_review_relay.png" ;;
    recording.*) echo "$SHOTS/03_review_recording.png" ;;
    cloud.unlimited.30.*) echo "$SHOTS/04_review_cloud_unlimited_30.png" ;;
    cloud.unlimited.180.*) echo "$SHOTS/05_review_cloud_unlimited_180.png" ;;
    cloud.ai.max.*) echo "$SHOTS/07_review_cloud_ai_max.png" ;;
    cloud.ai.*) echo "$SHOTS/06_review_cloud_ai.png" ;;
    *) die "no screenshot for $1" ;;
  esac
}
note_for() {
  case "$1" in
    plus.*) echo "$NOTE_PLANS" ;;
    relay.*) echo "$NOTE_RELAY" ;;
    recording.*) echo "$NOTE_RECORDING" ;;
    cloud.*) echo "$NOTE_BUNDLES" ;;
  esac
}

# upload KIND ID PRODUCT: KIND is subscription or inAppPurchase.
upload() {
  local kind="$1" id="$2" product="$3" file size name type rel reltype existing
  if skipped "$product"; then return; fi
  file="$(shot_for "$product")"; size="$(stat -c %s "$file")"; name="$(basename "$file")"
  if [ "$kind" = subscription ]; then
    type=subscriptionAppStoreReviewScreenshots rel=subscription reltype=subscriptions
    api GET "/v1/subscriptions/$id/appStoreReviewScreenshot"
  else
    type=inAppPurchaseAppStoreReviewScreenshots rel=inAppPurchaseV2 reltype=inAppPurchases
    api GET "/v2/inAppPurchases/$id/appStoreReviewScreenshot"
  fi
  existing="$(jq -r '.data.attributes.assetDeliveryState.state // empty' "$RESP" 2>/dev/null || true)"
  if [ -n "$existing" ] && [ "$existing" != FAILED ]; then
    echo "$product: screenshot already there ($existing)"
  elif [ "$MODE" = dry-run ]; then
    echo "$product: would upload $name ($size bytes)"
  else
    api POST "/v1/$type" "$(jq -cn --arg t "$type" --arg n "$name" --argjson s "$size" --arg r "$rel" --arg rt "$reltype" --arg id "$id" \
      '{data: {type: $t, attributes: {fileName: $n, fileSize: $s}, relationships: {($r): {data: {type: $rt, id: $id}}}}}')"
    local shot ops i n method url offset length hdrs
    shot="$(jq -r '.data.id' "$RESP")"
    ops="$(jq -c '.data.attributes.uploadOperations' "$RESP")"
    n="$(jq 'length' <<<"$ops")"
    for ((i = 0; i < n; i++)); do
      method="$(jq -r ".[$i].method" <<<"$ops")"; url="$(jq -r ".[$i].url" <<<"$ops")"
      offset="$(jq -r ".[$i].offset" <<<"$ops")"; length="$(jq -r ".[$i].length" <<<"$ops")"
      mapfile -t hdrs < <(jq -r ".[$i].requestHeaders[] | \"-H\n\(.name): \(.value)\"" <<<"$ops")
      tail -c +"$((offset + 1))" "$file" | head -c "$length" >"$RESP.part"
      curl -sS -f -X "$method" "${hdrs[@]}" --data-binary @"$RESP.part" "$url" >/dev/null
    done
    api PATCH "/v1/$type/$shot" "$(jq -cn --arg t "$type" --arg id "$shot" --arg md5 "$(md5sum "$file" | cut -d' ' -f1)" \
      '{data: {type: $t, id: $id, attributes: {uploaded: true, sourceFileChecksum: $md5}}}')"
    echo "$product: uploaded $name"
  fi
  # The review note.
  if [ "$MODE" = dry-run ]; then
    echo "$product: would set the review note"
  else
    if [ "$kind" = subscription ]; then
      api PATCH "/v1/subscriptions/$id" "$(jq -cn --arg id "$id" --arg note "$(note_for "$product")" \
        '{data: {type: "subscriptions", id: $id, attributes: {reviewNote: $note}}}')"
    else
      api PATCH "/v2/inAppPurchases/$id" "$(jq -cn --arg id "$id" --arg note "$(note_for "$product")" \
        '{data: {type: "inAppPurchases", id: $id, attributes: {reviewNote: $note}}}')"
    fi
  fi
}

[ -f "$ASC_KEY_FILE" ] || die "no key at $ASC_KEY_FILE"
for f in 01_review_plus 02_review_relay 03_review_recording 04_review_cloud_unlimited_30 \
  05_review_cloud_unlimited_180 06_review_cloud_ai; do [ -f "$SHOTS/$f.png" ] || die "missing $SHOTS/$f.png"; done
api GET "/v1/apps/$APP_ID/subscriptionGroups?limit=50"
for group in $(jq -r '.data[].id' "$RESP"); do
  api GET "/v1/subscriptionGroups/$group/subscriptions?limit=200"
  jq -r '.data[] | "\(.id) \(.attributes.productId)"' "$RESP" >"$RESP.list"
  while read -r id product; do upload subscription "$id" "$product"; done <"$RESP.list"
done
api GET "/v1/apps/$APP_ID/inAppPurchasesV2?limit=50"
jq -r '.data[] | "\(.id) \(.attributes.productId)"' "$RESP" >"$RESP.list"
while read -r id product; do upload inAppPurchase "$id" "$product"; done <"$RESP.list"
rm -f "$RESP.list"
echo "done ($MODE)"
