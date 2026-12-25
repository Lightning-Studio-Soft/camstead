#!/usr/bin/env bash
# Tests app/tool/testflight_upload.sh against a stand-in for App Store
# Connect: a `curl` on PATH that answers as Apple's API does and keeps what it
# was sent. No network, no real key. Run by `make check` in app/.
set -euo pipefail
script="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/testflight_upload.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/bin"
openssl ecparam -name prime256v1 -genkey -noout -out "$work/key.p8" 2> /dev/null
openssl ec -in "$work/key.p8" -pubout -out "$work/pub.pem" 2> /dev/null
head -c 2500 /dev/urandom > "$work/app.ipa"

cat > "$work/bin/curl" <<'FAKE'
#!/usr/bin/env bash
# $T: this case's folder. EXISTING, STATE, FILE_MD5, NO_APP, REFUSE: how Apple answers.
set -euo pipefail
method=GET out='' body='' auth='' url=''
while [ $# -gt 0 ]; do
  case "$1" in
    -X) method=$2; shift ;;
    -o) out=$2; shift ;;
    -d | --data-binary) body=$2; shift ;;
    -H) case "$2" in Authorization:*) auth=${2#Authorization: Bearer } ;; esac; shift ;;
    --max-time | --retry | -w) shift ;;
    https://*) url=$1 ;;
  esac
  shift
done
code=200 answer='{}'
case "$url" in
  https://api.appstoreconnect.apple.com/v1/*)
    # The token: signed by the key, for this key and issuer.
    IFS=. read -r h p s <<< "$auth"
    unb64() { local v=$1; while [ $((${#v} % 4)) -ne 0 ]; do v+='='; done; printf '%s' "$v" | basenc -d --base64url; }
    rs=$(unb64 "$s" | basenc -w0 --base16)
    printf 'asn1=SEQUENCE:s\n[s]\nr=INTEGER:0x%s\ns=INTEGER:0x%s\n' "${rs:0:64}" "${rs:64}" > "$T/sig.cnf"
    openssl asn1parse -genconf "$T/sig.cnf" -noout -out "$T/sig.der"
    printf '%s.%s' "$h" "$p" | openssl dgst -sha256 -verify "$PUB" -signature "$T/sig.der" > /dev/null || { echo "bad signature" >> "$T/bad"; }
    [ "$(unb64 "$h" | jq -r '.alg + .kid')" = ES256KEY1 ] && [ "$(unb64 "$p" | jq -r '.iss + " " + .aud')" = "ISS1 appstoreconnect-v1" ] || echo "bad claims" >> "$T/bad"
    path=${url#https://api.appstoreconnect.apple.com/v1}
    echo "$method ${path%%\?*}" >> "$T/calls"
    case "$method ${path%%\?*}" in
      "GET /apps") answer='{"data":[{"id":"APP"}]}'; [ -z "${NO_APP:-}" ] || answer='{"data":[]}' ;;
      "GET /apps/APP/buildUploads") answer='{"data":[]}'
        [ -z "${EXISTING:-}" ] || answer='{"data":[{"id":"OLD","attributes":{"state":{"state":"'$EXISTING'"}}}]}' ;;
      "GET /buildUploads/OLD/buildUploadFiles") answer='{"data":[{"attributes":{"assetType":"ASSET","sourceFileChecksums":{"file":{"hash":"'$FILE_MD5'"}}}}]}' ;;
      "DELETE /buildUploads/OLD") code=204 answer='' ;;
      "POST /buildUploads") printf '%s' "$body" > "$T/upload.json"; answer='{"data":{"id":"NEW"}}' ;;
      "POST /buildUploadFiles") printf '%s' "$body" > "$T/file.json"
        op() { printf '{"method":"PUT","url":"https://store.test/%s?signed=SECRET","offset":%s,"length":%s,"requestHeaders":[{"name":"Content-Type","value":"application/octet-stream"}]}' "$1" "$2" "$3"; }
        answer='{"data":{"id":"FILE","attributes":{"uploadOperations":['$(op 1 0 1000),$(op 2 1000 1000),$(op 3 2000 "${LAST_PART:-500}")']}}}' ;;
      "PATCH /buildUploadFiles/FILE") printf '%s' "$body" > "$T/commit.json"
        [ "${REFUSE:-}" != commit ] || { code=409 answer='{"errors":[{"detail":"not a valid value"}]}'; } ;;
      "GET /buildUploads/NEW" | "GET /buildUploads/OLD") answer='{"data":{"attributes":{"state":{"state":"'${STATE:-COMPLETE}'","errors":[{"code":"90189","description":"Redundant binary"}]}}}}' ;;
      *) code=404 ;;
    esac ;;
  https://store.test/*)
    [ -z "$auth" ] || echo "the token went to the file store" >> "$T/bad"
    echo "$method part" >> "$T/calls"
    if [ "${REFUSE:-}" = part ]; then code=403; else cat "${body#@}" >> "$T/received"; fi ;;
esac
[ -z "$out" ] || printf '%s' "$answer" > "$out"
printf '%s' "$code"
FAKE
chmod +x "$work/bin/curl"

fail=0
run() { # name, want (ok|refused), what it prints, VAR=value…
  local name=$1 want=$2 says=$3 got=ok
  shift 3
  T="$work/$name"; mkdir "$T"
  env PATH="$work/bin:$PATH" T="$T" PUB="$work/pub.pem" ASC_KEY_FILE="$work/key.p8" ASC_KEY_ID=KEY1 ASC_ISSUER_ID=ISS1 \
    WAIT_S=0 POLL_S=0 "$@" "$script" "$work/app.ipa" 1.2.3 45 > "$T/out" 2>&1 || got=refused
  [ "$got" = "$want" ] || { echo "FAIL $name: $got, want $want"; cat "$T/out"; fail=1; }
  grep -qF -- "$says" "$T/out" || { echo "FAIL $name: doesn't say \"$says\""; cat "$T/out"; fail=1; }
  [ ! -s "$T/bad" ] || { echo "FAIL $name: $(sort -u "$T/bad")"; fail=1; }
  ! grep -qE 'SECRET|eyJ' "$T/out" || { echo "FAIL $name: a signed address or token in the log"; fail=1; }
}
check() { # name, what, command…
  local name=$1 what=$2; shift 2
  "$@" > /dev/null 2>&1 || { echo "FAIL $name: $what"; fail=1; }
}
# shellcheck disable=SC2329 # called through check
sends_nothing() { ! grep -qvE '^GET ' "$work/$1/calls"; }
md5=$(openssl dgst -md5 -r "$work/app.ipa" | cut -d' ' -f1)

run new ok "Apple accepted 1.2.3 (45)"
check new "the parts are the file, in order" cmp "$work/app.ipa" "$work/new/received"
check new "the version, build and app" jq -e '.data | .attributes == {cfBundleShortVersionString: "1.2.3", cfBundleVersion: "45", platform: "IOS"} and .relationships.app.data.id == "APP"' "$work/new/upload.json"
check new "the file's record" jq -e '.data | .attributes == {assetType: "ASSET", fileName: "app.ipa", fileSize: 2500, uti: "com.apple.ipa"} and .relationships.buildUpload.data.id == "NEW"' "$work/new/file.json"
# shellcheck disable=SC2016 # $m is jq's
check new "committed with its MD5" jq -e --arg m "$md5" '.data.attributes == {uploaded: true, sourceFileChecksums: {file: {hash: $m, algorithm: "MD5"}}}' "$work/new/commit.json"

run dry ok "1.2.3 (45) is free" VALIDATE_ONLY=1
check dry "a dry run sends nothing" sends_nothing dry
run dry-unfinished ok "is free" VALIDATE_ONLY=1 EXISTING=AWAITING_UPLOAD
check dry-unfinished "a dry run removes nothing" sends_nothing dry-unfinished
run dry-taken refused "raise the build number" VALIDATE_ONLY=1 EXISTING=COMPLETE FILE_MD5=other

run again ok "already has this file" EXISTING=COMPLETE FILE_MD5="$md5"
check again "the same file isn't sent twice" sends_nothing again
run taken refused "raise the build number" EXISTING=PROCESSING FILE_MD5=other
check taken "nothing sent over another file" sends_nothing taken
run unfinished ok "Apple accepted" EXISTING=AWAITING_UPLOAD
check unfinished "the unfinished upload is replaced" grep -qx 'DELETE /buildUploads/OLD' "$work/unfinished/calls"

run refused refused "Redundant binary" STATE=FAILED
run slow ok "still processing" STATE=PROCESSING
run commit refused "409 [\"not a valid value\"]" REFUSE=commit
run part refused "part 1: 403" REFUSE=part
check part "not committed without every part" test ! -e "$work/part/commit.json"
run short refused "don't cover the file" LAST_PART=400
run no-app refused "can't see an app" NO_APP=1

[ "$fail" = 0 ] && echo "testflight_upload_test: all passed"
exit "$fail"
