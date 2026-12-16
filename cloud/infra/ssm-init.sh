#!/usr/bin/env bash
# Creates the cloud's SSM parameters if they don't exist yet. Never
# overwrites. The owner, or an agent under the AGENTS.md rule 9 exception.
#   infra/ssm-init.sh <env> <aws-profile> <region>     (or: make ssm-init ENV=dev)
set -euo pipefail
env="$1"; profile="$2"; region="$3"
here="$(cd "$(dirname "$0")/.." && pwd)"
prefix="/camstead/$env"
aws_ssm() {
  if [ -n "$profile" ]; then
    AWS_PROFILE="$profile" aws ssm "$@" --region "$region"
  else
    aws ssm "$@" --region "$region"
  fi
}
exists() { aws_ssm get-parameter --name "$1" >/dev/null 2>&1; }
put() {
  if exists "$1"; then echo "keep   $1"; else
    aws_ssm put-parameter --name "$1" --type SecureString --value "$2" >/dev/null && echo "create $1"
  fi
}
code6() { printf '%06d' $(( $(od -An -N4 -tu4 /dev/urandom) % 1000000 )); }

if ! exists "$prefix/auth/signing_keys"; then
  keys=$(cd "$here" && cargo run -q -p camstead-local --bin camstead-admin -- gen-signing-key "$env-$(date +%Y%m)")
  put "$prefix/auth/signing_keys" "$keys"
else
  echo "keep   $prefix/auth/signing_keys"
fi
put "$prefix/auth/otp_pepper" "$(head -c 32 /dev/urandom | base64 | tr -d '/+=' | head -c 43)"
if [ "$env" != "prod" ]; then
  put "$prefix/e2e/email_code" "$(code6)"
fi
# App Review demo account: an address that signs in with this fixed code.
if [ -n "${REVIEW_EMAIL:-}" ]; then
  put "$prefix/review/account" "{\"email\":\"$REVIEW_EMAIL\",\"code\":\"$(code6)\"}"
else
  echo "skip   $prefix/review/account (REVIEW_EMAIL=review@your-domain make ssm-init ENV=$env)"
fi
# Firebase service account for the push relay (the key JSON from the
# Firebase console → Project settings → Service accounts).
if exists "$prefix/fcm/service_account"; then
  echo "keep   $prefix/fcm/service_account"
elif [ -n "${FCM_SERVICE_ACCOUNT_FILE:-}" ]; then
  put "$prefix/fcm/service_account" "$(cat "$FCM_SERVICE_ACCOUNT_FILE")"
else
  echo "skip   $prefix/fcm/service_account (FCM_SERVICE_ACCOUNT_FILE=key.json make ssm-init ENV=$env); pushes answer 'failed' until set"
fi
# Relay allowance (ADR 0015, contracts/relay.md). Cloudflare Realtime TURN:
# a JSON file {"accountId","keyId","keyToken","analyticsToken"} (TURN key id
# and its API token from Realtime → TURN; an API token with Account
# Analytics: Read). Without it POST /v1/relay/ice answers `unavailable`.
if exists "$prefix/cloudflare/turn"; then
  echo "keep   $prefix/cloudflare/turn"
elif [ -n "${CLOUDFLARE_TURN_FILE:-}" ]; then
  put "$prefix/cloudflare/turn" "$(cat "$CLOUDFLARE_TURN_FILE")"
else
  echo "skip   $prefix/cloudflare/turn (CLOUDFLARE_TURN_FILE=private/cloudflare-turn.json make ssm-init ENV=$env); relay answers 'unavailable' until set"
fi
# Monthly free-relay budget in dollars (the budget guard); not a secret.
if exists "$prefix/relay/budget_usd"; then
  echo "keep   $prefix/relay/budget_usd"
else
  aws_ssm put-parameter --name "$prefix/relay/budget_usd" --type String --value "${RELAY_BUDGET_USD:-50}" >/dev/null \
    && echo "create $prefix/relay/budget_usd (${RELAY_BUDGET_USD:-50})"
fi
echo "Optional (set by hand when available): $prefix/apple/signin (JSON teamId,keyId,privateKeyPem,clientId)"
