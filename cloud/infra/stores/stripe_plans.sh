#!/usr/bin/env bash
# Stripe side of Camstead's plans (ADR 0110, contracts/purchases.md →
# Stripe). Live mode is a maintainer's (AGENTS.md rule 9); agents may run it
# against the sandbox (test mode).
#
#   cloud/infra/stores/stripe_plans.sh products                     # dry run: prints the writes
#   cloud/infra/stores/stripe_plans.sh --apply products             # creates or updates the products, creates the prices
#   cloud/infra/stores/stripe_plans.sh webhook <env> <url>          # dry run
#   cloud/infra/stores/stripe_plans.sh --apply webhook <env> <url>  # creates the webhook endpoint
#
# The key, never printed and never on a command line: STRIPE_KEY_SSM (an
# SSM parameter holding it, e.g. /camstead/dev/stripe/api_key, read with
# AWS_PROFILE when set), else STRIPE_KEY_FILE (default
# private/stripe/<STRIPE_MODE>/secret_key; `<(…)` works). STRIPE_MODE is
# test (default) or live, and must match the key. A secret key (sk_…) or a
# restricted key with Products, Prices and Webhook Endpoints write. curl
# reads it from its config on stdin. A dry run with the key sends the GETs,
# so it prints the writes a real run would send; without a key it sends
# nothing and assumes nothing exists yet.
#
# Everything here is named camstead_* or carries metadata app=camstead, and
# nothing of any other product in a shared Stripe account is read past a
# lookup or changed.
#
# products: Stripe Products with fixed ids, and one Price per product id
# of ours, found by its `lookup_key` (the cloud asks for prices that way):
#  - `camstead_plus` "Camstead Plus": `plus.monthly` ($2.49 a month) and
#    `plus.yearly` ($19.99 a year). The free month isn't a price: the cloud
#    asks Checkout for it (trial_period_days) for accounts that never had
#    Plus;
#  - `camstead_lifetime` "Lifetime Plus": `plus.lifetime` ($79.99) and
#    `plus.lifetime.founder` ($59.99), one-time; the cloud picks the one
#    `GET /v1/plans/offer` sells;
#  - `camstead_extra_relay` "Extra relay": `relay.extra.25`, `.50`, `.100`
#    ($2.49 / $4.99 / $9.99 a month);
#  - `camstead_relay_topup` "Relay top-up, 10 GB": `relay.topup.10` ($0.99),
#    one-time;
#  - the cloud bundles (ADR 0118), no free month: `camstead_cloud_unlimited_30`
#    (`cloud.unlimited.30.monthly` $4.99, `.yearly` $49.99),
#    `camstead_cloud_unlimited_180` ($9.99 / $99.99), `camstead_cloud_ai`
#    ($14.99 / $149.99) and `camstead_cloud_ai_max` ($24.99 / $249.99, ADR
#    0123). Switching between Plus and the bundles is the
#    Customer Portal's: in the Dashboard, Settings → Billing → Customer
#    portal → Subscriptions, allow switching among camstead_plus and the
#    four camstead_cloud_* products, prorate upgrades and invoice at once,
#    and schedule downgrades at the period's end.
# Cloud recording tiers come later (ADR 0110). It looks things up first: a
# second run changes nothing. A product whose name, description, tax code
# or statement descriptor differs is updated. A price with another amount
# is reported, never changed (Stripe prices can't change: make a new one
# with `transfer_lookup_key=true` by hand, cloud/agent-notes/purchases.md).
#
# Managed Payments (Stripe as the seller, ADR 0110) sells only products
# with an eligible tax code; TAX_CODE's default is one
# (docs.stripe.com/payments/managed-payments/eligibility, 2026-10-27).
#
# webhook: the endpoint Stripe posts events to, with the cloud's API
# version and the events it handles. Stripe shows the signing secret only
# when the endpoint is made: with WEBHOOK_SECRET_SSM (e.g.
# /camstead/dev/stripe/webhook_secret) it goes straight into that SSM
# SecureString through a pipe; else to private/stripe/<STRIPE_MODE>/
# webhook_secret_<env> (gitignored) for the SSM step. Never to the screen.
#
# Settings (environment): CURRENCY (usd), TAX_CODE (txcd_10103000, "Software
# as a service (SaaS) - personal use"), TAX_BEHAVIOR (exclusive: tax is
# added on top, as US prices are shown; `inclusive` for prices that include
# it), STATEMENT_DESCRIPTOR (CAMSTEAD: the products' statement descriptor,
# which subscription payments show after the account's prefix; empty
# leaves it unset).
#
# API version 2026-09-30.endive; run against the sandbox on 2026-10-27.
set -euo pipefail

MODE=dry-run
if [ "${1:-}" = --apply ]; then MODE=apply; shift; elif [ "${1:-}" = --dry-run ]; then shift; fi
CMD="${1:-}"

API=https://api.stripe.com
API_VERSION=2026-09-30.endive
STRIPE_MODE="${STRIPE_MODE:-test}"
KEY_FILE="${STRIPE_KEY_FILE:-private/stripe/$STRIPE_MODE/secret_key}"
KEY_SSM="${STRIPE_KEY_SSM:-}"
SECRET_SSM="${WEBHOOK_SECRET_SSM:-}"
AWS_REGION="${AWS_REGION:-us-east-1}"
export AWS_REGION
[ -n "${AWS_PROFILE:-}" ] && export AWS_PROFILE
CURRENCY="${CURRENCY:-usd}"
TAX_CODE="${TAX_CODE:-txcd_10103000}"
TAX_BEHAVIOR="${TAX_BEHAVIOR:-exclusive}"
STATEMENT_DESCRIPTOR="${STATEMENT_DESCRIPTOR-CAMSTEAD}"

# What the cloud's webhook handles (cloud/crates/commerce/src/stripe.rs:
# each event's object is re-read, so more events only cost requests).
EVENTS=(
  checkout.session.completed
  checkout.session.async_payment_succeeded
  checkout.session.async_payment_failed
  customer.subscription.created
  customer.subscription.updated
  customer.subscription.deleted
  customer.subscription.paused
  customer.subscription.resumed
  invoice.paid
  invoice.payment_failed
  charge.refunded
  charge.dispute.created
  charge.dispute.closed
)

RESP="$(mktemp)"
trap 'rm -f "$RESP"' EXIT
STATUS=0
KEY=""
READS=0

log() { echo "$@" >&2; }
die() { log "error: $*"; exit 1; }
usage() {
  log "usage: $0 [--dry-run|--apply] products"
  log "       $0 [--dry-run|--apply] webhook <dev|prod> <https://…/v1/store/stripe/notifications>"
  exit 2
}

case "$STRIPE_MODE" in test | live) ;; *) die "STRIPE_MODE is test or live" ;; esac

# The key, once: from SSM or the file. Loads nothing on a dry run without one.
key() {
  if [ -n "$KEY" ]; then return; fi
  if [ -n "$KEY_SSM" ]; then
    command -v aws >/dev/null || die "aws not found (run inside nix develop)"
    KEY="$(aws ssm get-parameter --name "$KEY_SSM" --with-decryption --query Parameter.Value --output text | tr -d '[:space:]')"
  else
    [ -r "$KEY_FILE" ] || die "no key in $KEY_FILE (STRIPE_KEY_FILE=… or STRIPE_KEY_SSM=…)"
    KEY="$(tr -d '[:space:]' <"$KEY_FILE")"
  fi
  case "$KEY" in
    sk_test_* | rk_test_*) [ "$STRIPE_MODE" = test ] || die "a test key, but STRIPE_MODE=$STRIPE_MODE" ;;
    sk_live_* | rk_live_*) [ "$STRIPE_MODE" = live ] || die "a LIVE key, but STRIPE_MODE=$STRIPE_MODE" ;;
    *) die "that isn't a Stripe secret or restricted key" ;;
  esac
  log "Stripe $STRIPE_MODE mode"
}

# A dry run reads for real when it has a key.
if [ -n "$KEY_SSM" ] || [ -r "$KEY_FILE" ]; then READS=1; fi

# api METHOD PATH [name=value …]: the answer goes to $RESP, its status to
# $STATUS (404 is allowed: callers check it). Values are form-encoded. A
# dry run prints a write and answers {} to it; it sends GETs when it has
# the key (READS=1), and else answers them 404.
api() {
  local method="$1" path="$2"
  shift 2
  if [ "$MODE" = dry-run ] && ! { [ "$method" = GET ] && [ "$READS" = 1 ]; }; then
    log "$method $API$path"
    local kv
    for kv in "$@"; do log "    $kv"; done
    echo '{}' >"$RESP"
    if [ "$method" = GET ]; then STATUS=404; else STATUS=200; fi
    return
  fi
  key
  local args=(-sS -X "$method" --config - -H "Stripe-Version: $API_VERSION" -o "$RESP" -w '%{http_code}')
  if [ "$method" = GET ]; then args+=(-G); fi
  local kv
  for kv in "$@"; do args+=(--data-urlencode "$kv"); done
  # The key reaches curl through its config on stdin (printf is a shell
  # builtin): never a command line, never a file.
  STATUS="$(printf 'user = "%s:"\n' "$KEY" | curl "${args[@]}" "$API$path")"
  log "$method $path → $STATUS"
  if [ "$STATUS" -ge 400 ] && [ "$STATUS" != 404 ]; then
    jq -c '.error // .' "$RESP" >&2 || cat "$RESP" >&2
    die "$method $path failed ($STATUS)"
  fi
}

# product ID NAME DESCRIPTION: made if missing; its name, description, tax
# code and statement descriptor brought to these if they differ.
product() {
  local id="$1" name="$2" desc="$3"
  log "== product $id ($name)"
  local fields=("name=$name" "description=$desc" "tax_code=$TAX_CODE" "metadata[app]=camstead")
  if [ -n "$STATEMENT_DESCRIPTOR" ]; then fields+=("statement_descriptor=$STATEMENT_DESCRIPTOR"); fi
  api GET "/v1/products/$id"
  if [ "$STATUS" = 404 ]; then
    api POST /v1/products "id=$id" "${fields[@]}"
    return
  fi
  if jq -e --arg n "$name" --arg d "$desc" --arg t "$TAX_CODE" --arg s "$STATEMENT_DESCRIPTOR" '
      .name == $n and .description == $d and ((.tax_code | if type == "object" then .id else . end) == $t)
      and (.statement_descriptor // "") == $s and .metadata.app == "camstead"' "$RESP" >/dev/null; then
    log "   up to date"
    return
  fi
  api POST "/v1/products/$id" "${fields[@]}"
}

# price PRODUCT LOOKUP_KEY CENTS [month|year]: a recurring price with an
# interval, else one-time.
price() {
  local product="$1" lookup="$2" cents="$3" interval="${4:-}"
  log "-- price $lookup ($cents ${CURRENCY}${interval:+ a $interval})"
  api GET /v1/prices "lookup_keys[]=$lookup" "active=true" "limit=1"
  if [ "$STATUS" = 200 ] && [ "$(jq '.data | length' "$RESP")" -gt 0 ]; then
    local have owner
    have="$(jq -r '.data[0].unit_amount' "$RESP")"
    owner="$(jq -r '.data[0].product | if type == "object" then .id else . end' "$RESP")"
    if [ "$owner" != "$product" ]; then
      die "lookup_key $lookup belongs to product $owner, not $product: someone else's price; left as is"
    fi
    if [ "$have" != "$cents" ]; then
      log "   exists with unit_amount $have, not $cents: left as is (see the header)"
    else
      log "   exists ($(jq -r '.data[0].id' "$RESP"))"
    fi
    return
  fi
  local args=("product=$product" "currency=$CURRENCY" "unit_amount=$cents" "lookup_key=$lookup"
    "tax_behavior=$TAX_BEHAVIOR" "nickname=$lookup" "metadata[productId]=$lookup" "metadata[app]=camstead")
  if [ -n "$interval" ]; then args+=("recurring[interval]=$interval"); fi
  api POST /v1/prices "${args[@]}"
  if [ "$MODE" = apply ]; then log "   made $(jq -r '.id' "$RESP")"; fi
}

products() {
  for tool in curl jq; do command -v "$tool" >/dev/null || die "$tool not found (run inside nix develop)"; done
  log "Stripe products ($MODE, $STRIPE_MODE)"
  product camstead_plus "Camstead Plus" "20 GB of relay a month, encrypted hub backup, settings sync and 30 days of alert history."
  price camstead_plus plus.monthly 249 month
  price camstead_plus plus.yearly 1999 year
  product camstead_lifetime "Lifetime Plus" "Pay once for Camstead Plus. 5 GB of relay a month."
  price camstead_lifetime plus.lifetime 7999
  price camstead_lifetime plus.lifetime.founder 5999
  product camstead_extra_relay "Extra relay" "25, 50 or 100 GB more relay every month."
  price camstead_extra_relay relay.extra.25 249 month
  price camstead_extra_relay relay.extra.50 499 month
  price camstead_extra_relay relay.extra.100 999 month
  product camstead_relay_topup "Relay top-up, 10 GB" "10 GB of relay that never expires."
  price camstead_relay_topup relay.topup.10 99
  # The cloud bundles (ADR 0118): no free month (2026-12-04).
  product camstead_cloud_unlimited_30 "Cloud Unlimited 30" "Every camera's events kept 30 days in the cloud, with Camstead Plus."
  price camstead_cloud_unlimited_30 cloud.unlimited.30.monthly 499 month
  price camstead_cloud_unlimited_30 cloud.unlimited.30.yearly 4999 year
  product camstead_cloud_unlimited_180 "Cloud Unlimited 180" "Every camera's events kept up to 180 days in the cloud, with Camstead Plus."
  price camstead_cloud_unlimited_180 cloud.unlimited.180.monthly 999 month
  price camstead_cloud_unlimited_180 cloud.unlimited.180.yearly 9999 year
  product camstead_cloud_ai "Cloud AI" "Cloud Unlimited 180 and the cloud AI features, with Camstead Plus."
  price camstead_cloud_ai cloud.ai.monthly 1499 month
  price camstead_cloud_ai cloud.ai.yearly 14999 year
  product camstead_cloud_ai_max "Cloud AI Max" "Cloud AI with 2,000 described events and 200 questions a day, with Camstead Plus."
  price camstead_cloud_ai_max cloud.ai.max.monthly 2499 month
  price camstead_cloud_ai_max cloud.ai.max.yearly 24999 year
  log "done"
}

webhook() {
  local env="${1:-}" url="${2:-}"
  case "$env" in dev|prod) ;; *) usage ;; esac
  case "$url" in https://*/v1/store/stripe/notifications) ;; *) usage ;; esac
  for tool in curl jq; do command -v "$tool" >/dev/null || die "$tool not found (run inside nix develop)"; done
  if [ -n "$SECRET_SSM" ]; then
    case "$SECRET_SSM" in /camstead/"$env"/stripe/*) ;; *) die "WEBHOOK_SECRET_SSM must be under /camstead/$env/stripe/" ;; esac
    command -v aws >/dev/null || die "aws not found (run inside nix develop)"
  fi
  local out="private/stripe/$STRIPE_MODE/webhook_secret_$env"
  log "Stripe webhook endpoint for $env ($MODE, $STRIPE_MODE): $url"
  api GET /v1/webhook_endpoints "limit=100"
  if [ "$STATUS" = 200 ] && jq -e --arg u "$url" 'any(.data[]; .url == $u)' "$RESP" >/dev/null; then
    log "   already there; its secret is in the Dashboard (Developers → Webhooks → the endpoint → Signing secret)"
    return
  fi
  local args=("url=$url" "api_version=$API_VERSION" "description=Camstead cloud ($env)" "metadata[app]=camstead")
  local e i=0
  for e in "${EVENTS[@]}"; do args+=("enabled_events[$i]=$e"); i=$((i + 1)); done
  api POST /v1/webhook_endpoints "${args[@]}"
  if [ "$MODE" = apply ]; then
    log "   made $(jq -r '.id' "$RESP")"
    if [ -n "$SECRET_SSM" ]; then
      # Through a pipe into a SecureString: never a file or a command line.
      jq -r '.secret' "$RESP" | tr -d '[:space:]' | aws ssm put-parameter --name "$SECRET_SSM" \
        --type SecureString --overwrite --description "Stripe webhook signing secret, Camstead cloud ($env)" \
        --value file:///dev/stdin --query Version --output text >/dev/null
      log "   the signing secret is in SSM $SECRET_SSM (redeploy so the Lambdas read it)"
    else
      mkdir -p "$(dirname "$out")"
      (umask 077; jq -r '.secret' "$RESP" >"$out")
      log "   the signing secret is in $out (gitignored); next: SSM stripe/webhook_secret"
    fi
    : >"$RESP"
  fi
}

case "$CMD" in
  products) products ;;
  webhook) shift; webhook "$@" ;;
  *) usage ;;
esac
