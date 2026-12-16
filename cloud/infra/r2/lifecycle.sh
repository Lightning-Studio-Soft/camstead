#!/usr/bin/env bash
# The cloud recording bucket's lifecycle rules on Cloudflare R2
# (contracts/recording.md → Where clips go; ADR 0118). The OWNER runs it
# with --apply (AGENTS.md rule 9); agents may run the dry run.
#
#   cloud/infra/r2/lifecycle.sh dev            # dry run: prints the rules it would set
#   cloud/infra/r2/lifecycle.sh --apply dev    # sets them (reads the bucket's rules first)
#   cloud/infra/r2/lifecycle.sh show dev       # prints the bucket's rules now
#
# One rule per retention: objects under `<root>r<d>/` expire after d days,
# for d in 1 3 7 14 30 60 90 180 (camstead_core::recording::RETENTION_DAYS),
# and `<root>r180/` moves to Infrequent Access after 30 days (the bundles'
# sub stream, ADR 0118). A rule aborts multipart uploads left unfinished
# after a day. `<root>` is `dev/` for dev and empty for prod (the cloud's
# recording root, crates/recording/src/minter.rs).
#
# PutBucketLifecycleConfiguration replaces every rule of a bucket, so the
# script reads the bucket's rules first and keeps every rule that isn't
# its env's (ids `camstead-<env>-…`): dev and prod can share a bucket.
#
# The key, never printed: private/cloudflare/r2-<env>.json
# (`{accountId, bucket, accessKeyId, secretAccessKey}`, docs/SECRETS.md),
# or R2_FILE. Without it the dry run prints the env's rules alone.
# Needs aws (the S3 API at https://<accountId>.r2.cloudflarestorage.com)
# and jq: run it inside `nix develop .#rust`. Not run yet (2026-12-04).
set -euo pipefail

MODE=dry-run
case "${1:-}" in
  --apply) MODE=apply; shift ;;
  --dry-run) shift ;;
  show) MODE=show; shift ;;
esac
ENV_NAME="${1:-}"
case "$ENV_NAME" in
  dev) ROOT=dev/ ;;
  prod) ROOT= ;;
  *) echo "usage: $0 [--dry-run|--apply|show] <dev|prod>" >&2; exit 2 ;;
esac
FILE="${R2_FILE:-private/cloudflare/r2-$ENV_NAME.json}"
DAYS=(1 3 7 14 30 60 90 180)
# Retentions whose objects go to Infrequent Access, and after how many days.
IA_AFTER_180=30
for tool in jq; do command -v "$tool" >/dev/null || { echo "$tool not found (nix develop .#rust)" >&2; exit 1; }; done

log() { printf '%s\n' "$*" >&2; }

# The env's rules, as the S3 API's JSON.
rules() {
  local d rules='[]' rule
  for d in "${DAYS[@]}"; do
    rule="$(jq -cn --arg id "camstead-$ENV_NAME-r$d" --arg p "${ROOT}r$d/" --argjson d "$d" '
      {ID: $id, Status: "Enabled", Filter: {Prefix: $p}, Expiration: {Days: $d}}')"
    if [ "$d" = 180 ]; then
      rule="$(jq -c --argjson ia "$IA_AFTER_180" '. + {Transitions: [{Days: $ia, StorageClass: "STANDARD_IA"}]}' <<<"$rule")"
    fi
    rules="$(jq -c --argjson r "$rule" '. + [$r]' <<<"$rules")"
  done
  jq -c --arg id "camstead-$ENV_NAME-multipart" --arg p "$ROOT" '. + [{ID: $id, Status: "Enabled",
    Filter: {Prefix: $p}, AbortIncompleteMultipartUpload: {DaysAfterInitiation: 1}}]' <<<"$rules"
}

if [ ! -f "$FILE" ]; then
  [ "$MODE" = dry-run ] || { log "no $FILE: nothing sent"; exit 1; }
  log "dry run without $FILE: the $ENV_NAME rules alone, nothing read or sent"
  jq -n --argjson r "$(rules)" '{Rules: $r}'
  exit 0
fi
command -v aws >/dev/null || { log "aws not found (nix develop .#rust)"; exit 1; }
ACCOUNT="$(jq -r .accountId "$FILE")"
BUCKET="$(jq -r .bucket "$FILE")"
# The key goes to aws through its environment, never a command line.
AWS_ACCESS_KEY_ID="$(jq -r .accessKeyId "$FILE")"
AWS_SECRET_ACCESS_KEY="$(jq -r .secretAccessKey "$FILE")"
export AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY
unset AWS_PROFILE AWS_SESSION_TOKEN
export AWS_DEFAULT_REGION=auto
S3=(aws s3api --endpoint-url "https://$ACCOUNT.r2.cloudflarestorage.com")

current="$("${S3[@]}" get-bucket-lifecycle-configuration --bucket "$BUCKET" 2>/dev/null || echo '{"Rules": []}')"
if [ "$MODE" = show ]; then
  jq . <<<"$current"
  exit 0
fi
# Keep every rule that isn't this env's.
config="$(jq -c --arg env "camstead-$ENV_NAME-" --argjson mine "$(rules)" '
  {Rules: ([.Rules[]? | select((.ID // "") | startswith($env) | not)] + $mine)}' <<<"$current")"
log "bucket $BUCKET: $(jq '.Rules | length' <<<"$current") rules now, $(jq '.Rules | length' <<<"$config") after ($MODE)"
jq . <<<"$config"
if [ "$MODE" = apply ]; then
  "${S3[@]}" put-bucket-lifecycle-configuration --bucket "$BUCKET" --lifecycle-configuration "$config"
  log "set; check with: $0 show $ENV_NAME"
fi
