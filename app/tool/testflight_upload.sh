#!/usr/bin/env bash
# Uploads an .ipa to App Store Connect (TestFlight) through its API, so no Mac
# is needed: a build upload (reserve it, send the file's parts, commit), then
# wait for Apple to accept it. Store uploads are the owner's (AGENTS.md rule
# 9): run it only with their OK. Nothing here sends a build to review.
#
#   ASC_KEY_FILE=<AuthKey .p8> ASC_KEY_ID=<id> ASC_ISSUER_ID=<id> \
#     app/tool/testflight_upload.sh <app.ipa> <version> <build>
#
# VALIDATE_ONLY=1 sends nothing: it checks the key, the app and that the
# build number is free (release.yml's dry run). Apple checks the .ipa itself
# only once it is uploaded.
# Run again after a failure: an upload of this build that was never committed
# is replaced; the same file already at Apple is a success, another file with
# the same version and build is refused.
# WAIT_S: how long to wait for Apple (default 900); past it the upload is
# done and Apple still processing, which isn't a failure.
# Tests: app/tool/testflight_upload_test.sh. Run it in the dev shell (curl,
# jq, openssl).
set -euo pipefail
usage='usage: testflight_upload.sh <app.ipa> <version> <build>'
IPA=${1:?$usage}
VERSION=${2:?$usage}
BUILD=${3:?$usage}
BUNDLE=${BUNDLE_ID:-com.mycamstead.app}
WAIT_S=${WAIT_S:-900}
POLL_S=${POLL_S:-15}
: "${ASC_KEY_FILE:?set ASC_KEY_FILE to the App Store Connect API key (.p8)}"
: "${ASC_KEY_ID:?set ASC_KEY_ID}" "${ASC_ISSUER_ID:?set ASC_ISSUER_ID}"
for tool in curl jq openssl basenc; do command -v "$tool" > /dev/null || { echo "$tool not found (nix develop)" >&2; exit 2; }; done
[[ -s "$IPA" ]] || { echo "testflight: no file $IPA" >&2; exit 2; }

api=https://api.appstoreconnect.apple.com/v1
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
die() { echo "testflight: $*" >&2; exit 1; }
b64url() { basenc -w0 --base64url | tr -d '='; }

# A JWT signed with the key (ES256), good for 15 minutes: one per call, since
# the wait can outlast it. openssl signs in DER; a JWT wants r and s, 32 bytes
# each.
token() {
  local now input rs
  now=$(date +%s)
  input="$(jq -cnj --arg k "$ASC_KEY_ID" '{alg: "ES256", kid: $k, typ: "JWT"}' | b64url).$(
    jq -cnj --arg i "$ASC_ISSUER_ID" --argjson n "$now" '{iss: $i, iat: $n, exp: ($n + 900), aud: "appstoreconnect-v1"}' | b64url)"
  rs=$(printf '%s' "$input" | openssl dgst -sha256 -sign "$ASC_KEY_FILE" | openssl asn1parse -inform DER \
    | sed -n 's/.*INTEGER *://p' | while read -r n; do printf '%64s' "$n" | tr ' ' 0; done)
  [[ ${#rs} -eq 128 ]] || die "couldn't sign with the key"
  printf '%s.%s' "$input" "$(printf '%s' "$rs" | basenc -d --base16 | b64url)"
}

# call <method> <path> [body]: the answer in $work/answer, or Apple's reason
# and exit 1. Only reads are retried: a repeated POST would reserve twice.
call() {
  local code retry=() data=() auth
  [[ "$1" == GET ]] && retry=(--retry 4 --retry-all-errors)
  [[ -n "${3:-}" ]] && data=(-H 'Content-Type: application/json' -d "$3")
  auth=$(token)
  code=$(curl -sS -g --max-time 60 "${retry[@]}" -X "$1" -H "Authorization: Bearer $auth" "${data[@]}" \
    -o "$work/answer" -w '%{http_code}' "$api$2") || die "$1 ${2%%\?*}: no answer"
  [[ "$code" == 2* ]] || die "$1 ${2%%\?*}: $code $(jq -c '[.errors[]? | .detail // .title]' "$work/answer" 2> /dev/null || true)"
}
get() { jq -r "$1" "$work/answer"; }

size=$(stat -c %s "$IPA")
md5=$(openssl dgst -md5 -r "$IPA" | cut -d' ' -f1)

call GET "/apps?filter[bundleId]=$BUNDLE"
app=$(get '.data[0].id // empty')
[[ -n "$app" ]] || die "the key can't see an app $BUNDLE"

# What Apple already has under this version and build.
call GET "/apps/$app/buildUploads?filter[platform]=IOS&filter[cfBundleShortVersionString]=$VERSION&filter[cfBundleVersion]=$BUILD"
upload='' stale=()
while IFS=$'\t' read -r id state; do
  [[ -n "$id" ]] || continue
  case "$state" in
    AWAITING_UPLOAD | FAILED) stale+=("$id") ;;
    *) upload=$id ;;
  esac
done <<< "$(get '.data[] | [.id, .attributes.state.state] | @tsv')"

if [[ -n "$upload" ]]; then
  call GET "/buildUploads/$upload/buildUploadFiles"
  theirs=$(get '[.data[].attributes | select(.assetType == "ASSET") | .sourceFileChecksums.file.hash // empty][0] // empty')
  [[ "$theirs" == "$md5" ]] || die "Apple already has another $VERSION ($BUILD): raise the build number"
  echo "testflight: Apple already has this file as $VERSION ($BUILD)"
fi

if [[ -n "${VALIDATE_ONLY:-}" ]]; then
  echo "testflight: checked, nothing sent: the key works and $VERSION ($BUILD) is $([[ -n "$upload" ]] && echo 'this file' || echo free)"
  exit 0
fi

if [[ -z "$upload" ]]; then
  for id in "${stale[@]}"; do
    echo "testflight: removing an unfinished upload of $VERSION ($BUILD)"
    call DELETE "/buildUploads/$id"
  done
  call POST /buildUploads "$(jq -cn --arg a "$app" --arg v "$VERSION" --arg b "$BUILD" '{data: {type: "buildUploads",
    attributes: {cfBundleShortVersionString: $v, cfBundleVersion: $b, platform: "IOS"},
    relationships: {app: {data: {type: "apps", id: $a}}}}}')"
  upload=$(get .data.id)
  call POST /buildUploadFiles "$(jq -cn --arg u "$upload" --arg f "$(basename "$IPA")" --argjson s "$size" '{data: {type: "buildUploadFiles",
    attributes: {assetType: "ASSET", fileName: $f, fileSize: $s, uti: "com.apple.ipa"},
    relationships: {buildUpload: {data: {type: "buildUploads", id: $u}}}}}')"
  file=$(get .data.id)
  jq -c '.data.attributes.uploadOperations[]' "$work/answer" > "$work/parts"
  [[ "$(jq -s 'map(.length) | add' "$work/parts")" == "$size" ]] || die "Apple's parts don't cover the file"
  echo "testflight: sending $(basename "$IPA"), $((size / 1000000)) MB in $(wc -l < "$work/parts") parts…"
  n=0
  while IFS= read -r op <&3; do
    n=$((n + 1))
    dd if="$IPA" of="$work/part" bs=1M iflag=skip_bytes,count_bytes status=none \
      skip="$(jq -r .offset <<< "$op")" count="$(jq -r .length <<< "$op")"
    headers=()
    while IFS= read -r h; do [[ -z "$h" ]] || headers+=(-H "$h"); done <<< "$(jq -r '.requestHeaders[]? | "\(.name): \(.value)"' <<< "$op")"
    # The address is signed: it stays out of the log.
    code=$(curl -sS --max-time 300 --retry 4 --retry-all-errors -X "$(jq -r .method <<< "$op")" "${headers[@]}" \
      --data-binary @"$work/part" -o /dev/null -w '%{http_code}' "$(jq -r .url <<< "$op")") || die "part $n: no answer"
    [[ "$code" == 2* ]] || die "part $n: $code"
  done 3< "$work/parts"
  # MD5: Apple refuses the documented SHA_256 here (409, 2026-12-25).
  call PATCH "/buildUploadFiles/$file" "$(jq -cn --arg f "$file" --arg m "$md5" '{data: {type: "buildUploadFiles", id: $f,
    attributes: {uploaded: true, sourceFileChecksums: {file: {hash: $m, algorithm: "MD5"}}}}}')"
  echo "testflight: $VERSION ($BUILD) uploaded, Apple is processing it"
fi

end=$(($(date +%s) + WAIT_S))
while :; do
  call GET "/buildUploads/$upload"
  case "$(get .data.attributes.state.state)" in
    COMPLETE) echo "testflight: Apple accepted $VERSION ($BUILD)"; exit 0 ;;
    FAILED) die "Apple refused $VERSION ($BUILD): $(get '[.data.attributes.state.errors[]? | .description // .message // .code] | join("; ")')" ;;
  esac
  [[ $(date +%s) -lt $end ]] || break
  sleep "$POLL_S"
done
echo "testflight: Apple is still processing $VERSION ($BUILD): see App Store Connect → TestFlight"
