#!/usr/bin/env bash
# Google Play side of Camstead's plans (contracts/purchases.md → Products in
# the stores). The OWNER runs it (AGENTS.md rule 9); agents only read it.
#
#   cloud/infra/stores/play_plans.sh products              # dry run: prints the writes
#   cloud/infra/stores/play_plans.sh --apply products      # creates and activates the products
#   cloud/infra/stores/play_plans.sh [--apply] price plus.monthly …   # only these base plans' prices
#   cloud/infra/stores/play_plans.sh show plus.monthly …              # reads them back
#   cloud/infra/stores/play_plans.sh pubsub <env> <url>    # dry run: prints the gcloud commands
#   cloud/infra/stores/play_plans.sh --apply pubsub <env> <url>
#
# A dry run with a key (PLAY_KEY_FILE or ACCESS_TOKEN) sends the GETs and
# Play's price conversion, so it prints the writes a real run would send;
# without one it sends nothing and assumes nothing exists yet.
#
# price (and products, for what exists): a base plan whose US price differs
# from the table gets Play's converted price in every region (one PATCH of
# its subscription's basePlans). New subscribers pay it; existing ones
# stay on their old price (a legacy price cohort) until
# basePlans:migratePrices moves them, which Play tells them about. Ids:
# plus.monthly, plus.yearly, relay.extra.<25|50|100>, recording.tier.<cents>,
# cloud.unlimited.30.<monthly|yearly>, cloud.unlimited.180.*, cloud.ai.*,
# cloud.ai.max.*.
#
# show: each base plan's state, its US price, how many regions it sells
# in, a few of them, and the price for other regions.
#
# products: the Android Publisher API (monetization), with a service account
# that has "Manage store presence" in Play Console: PLAY_KEY_FILE (its JSON
# key), or ACCESS_TOKEN (any token with the androidpublisher scope). Creates,
# if missing (GET first), with prices converted by Play from the US price
# (pricing:convertRegionPrices) for every region:
#  - subscription `plus`: base plans `monthly` (P1M, $2.49) and `yearly`
#    (P1Y, $19.99), grace period 7 days (account hold: Play's default, 53
#    days), and on `monthly` the offer `free-month` (one free month, users
#    who never had this subscription);
#  - subscription `relay.extra`: base plans `25gb`, `50gb`, `100gb` (P1M,
#    $2.49 / $4.99 / $9.99);
#  - subscription `recording`: base plans `tier-129` … `tier-9999` (P1M,
#    $1.29 … $99.99; contracts/recording.md);
#  - the cloud bundles (ADR 0118), each its own subscription with base
#    plans `monthly` and `yearly`, no offer (no free month, owner
#    2026-12-04): `cloud.unlimited.30` ($4.99 / $49.99),
#    `cloud.unlimited.180` ($9.99 / $99.99), `cloud.ai` ($14.99 / $149.99),
#    `cloud.ai.max` ($24.99 / $249.99, ADR 0123).
#    The app moves between Plus and them by replacing the purchase (up
#    WITH_TIME_PRORATION, down DEFERRED);
#  - one-time products `plus.lifetime` ($79.99), `plus.lifetime.founder`
#    ($59.99), `relay.topup.10` ($0.99). Play has no "consumable" setting:
#    the cloud consumes each top-up after crediting it.
# Then it activates the base plans, the offer and the purchase options.
#
# pubsub: Real-time developer notifications, with the owner's gcloud login
# (`nix shell nixpkgs#google-cloud-sdk`, `gcloud auth login`): the topic
# Play publishes to, the push service account whose OIDC token the cloud
# checks, and one push subscription per cloud (`<env>` = dev or prod,
# `<url>` = that cloud's https://…/v1/store/google/notifications).
#
# Settings (environment): PACKAGE (com.mycamstead.app), GCP_PROJECT,
# GCP_PROJECT_NUMBER, TOPIC (play-rtdn), PUSH_SA_NAME (play-rtdn-push).
#
# Methods and fields were checked against the androidpublisher v3
# discovery document (revision 20261012). Not confirmed by a real run.
set -euo pipefail

MODE=dry-run
if [ "${1:-}" = --apply ]; then MODE=apply; shift; elif [ "${1:-}" = --dry-run ]; then shift; fi
CMD="${1:-}"
# The base plans `price` and `show` handle, as our product ids.
ONLY=()
if [ "$CMD" = price ] || [ "$CMD" = show ]; then
  ONLY=("${@:2}")
  [ "${#ONLY[@]}" -gt 0 ] || { echo "usage: $0 [--apply] $CMD <product id>…" >&2; exit 2; }
fi
# A dry run with a key reads for real.
READS=0
if [ -n "${ACCESS_TOKEN:-}" ] || [ -r "${PLAY_KEY_FILE:-}" ]; then READS=1; fi

PACKAGE="${PACKAGE:-com.mycamstead.app}"
GCP_PROJECT="${GCP_PROJECT:-camstead}"
GCP_PROJECT_NUMBER="${GCP_PROJECT_NUMBER:-000000000000}"
TOPIC="${TOPIC:-play-rtdn}"
PUSH_SA_NAME="${PUSH_SA_NAME:-play-rtdn-push}"
PUSH_SA="$PUSH_SA_NAME@$GCP_PROJECT.iam.gserviceaccount.com"
API="https://androidpublisher.googleapis.com/androidpublisher/v3/applications/$PACKAGE"
LANG_CODE=en-US

RESP="$(mktemp)"
KEY_PEM="$(mktemp)"
chmod 600 "$KEY_PEM"
trap 'rm -f "$RESP" "$RESP.body" "$RESP.plans" "$KEY_PEM"' EXIT
STATUS=0
TOKEN="${ACCESS_TOKEN:-}"

log() { echo "$@" >&2; }
die() { log "error: $*"; exit 1; }
usage() {
  log "usage: $0 [--dry-run|--apply] products"
  log "       $0 [--dry-run|--apply] price <product id>…"
  log "       $0 show <product id>…"
  log "       $0 [--dry-run|--apply] pubsub <dev|prod> <https://…/v1/store/google/notifications>"
  exit 2
}

# our_id SUBSCRIPTION BASE_PLAN: the product id contracts/purchases.md
# uses for a base plan.
our_id() {
  case "$1/$2" in
    plus/monthly) echo plus.monthly ;;
    plus/yearly) echo plus.yearly ;;
    relay.extra/*gb) echo "relay.extra.${2%gb}" ;;
    recording/tier-*) echo "recording.tier.${2#tier-}" ;;
    cloud.*/monthly | cloud.*/yearly) echo "$1.$2" ;;
    *) echo "$1/$2" ;;
  esac
}

# Whether `price`/`show` leave this base plan out.
skipped() {
  local p want
  [ "${#ONLY[@]}" -gt 0 ] || return 1
  want="$(our_id "$1" "$2")"
  for p in "${ONLY[@]}"; do [ "$p" = "$want" ] && return 1; done
  return 0
}

b64url() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }

# ---- products: the Android Publisher API --------------------------------

# An access token from the service account key (RS256 JWT bearer grant).
token() {
  if [ -n "$TOKEN" ]; then return; fi
  [ -r "${PLAY_KEY_FILE:-}" ] || die "set PLAY_KEY_FILE (service account JSON) or ACCESS_TOKEN"
  local email aud now header claims input sig
  email="$(jq -r .client_email "$PLAY_KEY_FILE")"
  aud="$(jq -r '.token_uri // "https://oauth2.googleapis.com/token"' "$PLAY_KEY_FILE")"
  jq -r .private_key "$PLAY_KEY_FILE" >"$KEY_PEM"
  now="$(date +%s)"
  header="$(printf '{"alg":"RS256","typ":"JWT"}' | b64url)"
  claims="$(jq -cn --arg iss "$email" --arg aud "$aud" --argjson now "$now" '
    {iss: $iss, scope: "https://www.googleapis.com/auth/androidpublisher", aud: $aud, iat: $now, exp: ($now + 3600)}' | b64url)"
  input="$header.$claims"
  sig="$(printf '%s' "$input" | openssl dgst -sha256 -sign "$KEY_PEM" | b64url)"
  TOKEN="$(curl -sS -X POST "$aud" --data-urlencode 'grant_type=urn:ietf:params:oauth:grant-type:jwt-bearer' \
    --data-urlencode "assertion=$input.$sig" | jq -r '.access_token // empty')"
  [ -n "$TOKEN" ] || die "no access token for $email"
}

# api METHOD PATH [BODY]: the answer goes to $RESP, its status to $STATUS
# (404 is allowed: callers check it). A dry run prints a write and answers
# {} to it; it sends GETs (and, with READ=1, a POST that only computes)
# when it has a key, and else answers GETs 404.
api() {
  local method="$1" path="$2" body="${3:-}" url="$API$2"
  if [ "$MODE" = dry-run ] && ! { [ "$READS" = 1 ] && { [ "$method" = GET ] || [ "${READ:-0}" = 1 ]; }; }; then
    log "$method $url"
    if [ -n "$body" ]; then jq -c . <<<"$body" >&2; fi
    if [ "$method" = GET ]; then echo '{}' >"$RESP"; STATUS=404; else echo '{}' >"$RESP"; STATUS=200; fi
    return
  fi
  token
  local args=(-sS -X "$method" -H "Authorization: Bearer $TOKEN" -o "$RESP" -w '%{http_code}')
  # The body goes through a file: one argument can't pass 128 KB, and the
  # recording subscription's 28 base plans in every region are ~0.5 MB.
  if [ -n "$body" ]; then
    printf '%s' "$body" >"$RESP.body"
    args+=(-H 'Content-Type: application/json' --data-binary @"$RESP.body")
  fi
  STATUS="$(curl "${args[@]}" "$url")"
  log "$method $url → $STATUS"
  if [ "$STATUS" -ge 400 ] && [ "$STATUS" != 404 ]; then
    jq -c '.error // .' "$RESP" >&2 || cat "$RESP" >&2
    die "$method $path failed ($STATUS)"
  fi
}

# "1.99" as Money in USD.
usd() {
  local units="${1%.*}" frac="${1#*.}"
  if [ "$frac" = "$1" ]; then frac=0; fi
  frac="${frac}00"
  jq -cn --arg u "$units" --argjson n "$((10#${frac:0:2} * 10000000))" \
    '{currencyCode: "USD", units: $u, nanos: $n}'
}

# convert PRICE → $CONV: Play's price in every region for a US price.
CONV=""
convert() {
  local money
  money="$(usd "$1")"
  if [ "$MODE" = dry-run ] && [ "$READS" = 0 ]; then
    log "POST $API/pricing:convertRegionPrices"
    jq -cn --argjson p "$money" '{price: $p}' >&2
    log "   (dry run: the US only; --apply uses Play's price for every region)"
    CONV="$(jq -cn --argjson p "$money" '{
      convertedRegionPrices: {US: {regionCode: "US", price: $p}},
      convertedOtherRegionsPrice: {usdPrice: $p, eurPrice: ($p | .currencyCode = "EUR")},
      regionVersion: {version: "2022/02"}}')"
    return
  fi
  READ=1 api POST /pricing:convertRegionPrices "$(jq -cn --argjson p "$money" '{price: $p}')"
  CONV="$(cat "$RESP")"
}

# A Money's cents ("2.49" → 249).
CENTS_JQ='def cents: (((.units // "0") | tonumber) * 100) + (((.nanos // 0) / 10000000) | round);'
cents_of() { local c=$((10#${1%.*} * 100)); local f="${1#*.}"; [ "$f" = "$1" ] && f=0; f="${f}00"; echo $((c + 10#${f:0:2})); }
usd_of() { printf '%d.%02d' $(($1 / 100)) $(($1 % 100)); }

# sync_prices SUBSCRIPTION "basePlan period price proration"…: the base
# plans whose US price differs from the table get Play's converted prices
# in every region (one PATCH; $RESP holds the subscription).
sync_prices() {
  local id="$1" spec bp period price pro have version="" changed=0 sub
  shift
  sub="$(cat "$RESP")"
  printf '%s' "$sub" >"$RESP.sub"
  for spec in "$@"; do
    read -r bp period price pro <<<"$spec"
    if skipped "$id" "$bp"; then continue; fi
    have="$(jq -r --arg bp "$bp" "$CENTS_JQ"' [.basePlans[]? | select(.basePlanId == $bp)
      | .regionalConfigs[]? | select(.regionCode == "US") | .price | cents][0] // empty' "$RESP.sub")"
    if [ "$have" = "$(cents_of "$price")" ]; then
      log "   $bp: \$$price already"
      continue
    fi
    log "   $bp: US \$$( [ -n "$have" ] && usd_of "$have" || echo none), the table says \$$price: Play's price in every region"
    convert "$price"
    version="$(jq -r '.regionVersion.version' <<<"$CONV")"
    printf '%s' "$CONV" >"$RESP.conv"
    jq -c --arg bp "$bp" --slurpfile c "$RESP.conv" '.basePlans |= map(if .basePlanId == $bp then
        .regionalConfigs = [$c[0].convertedRegionPrices[] | {regionCode, price, newSubscriberAvailability: true}]
        | .otherRegionsConfig = {usdPrice: $c[0].convertedOtherRegionsPrice.usdPrice,
            eurPrice: $c[0].convertedOtherRegionsPrice.eurPrice, newSubscriberAvailability: true}
      else . end)' "$RESP.sub" >"$RESP.new"
    mv "$RESP.new" "$RESP.sub"
    changed=1
  done
  if [ "$changed" = 1 ]; then
    api PATCH "/subscriptions/$id?updateMask=basePlans&regionsVersion.version=$version&latencyTolerance=PRODUCT_UPDATE_LATENCY_TOLERANCE_LATENCY_TOLERANT" \
      "$(cat "$RESP.sub")"
  fi
  rm -f "$RESP.sub" "$RESP.conv"
}

# show_plans SUBSCRIPTION "basePlan …"…: read back ($RESP holds it).
show_plans() {
  local id="$1" spec bp
  shift
  for spec in "$@"; do
    read -r bp _ <<<"$spec"
    if skipped "$id" "$bp"; then continue; fi
    jq -r --arg bp "$bp" "$CENTS_JQ"' def money: "\((cents / 100) | floor).\((cents % 100) | tostring
        | if length < 2 then "0" + . else . end) \(.currencyCode)";
      .basePlans[]? | select(.basePlanId == $bp) |
      "   \(.basePlanId): \(.state), \(.autoRenewingBasePlanType.billingPeriodDuration), \(.regionalConfigs | length) regions; US \(
        [.regionalConfigs[] | select(.regionCode == "US") | .price | money][0]); other regions \(.otherRegionsConfig.usdPrice | money)",
      (.regionalConfigs[] | select(.regionCode | IN("CA","GB","DE","FR","JP","BR","IN","AU"))
        | "     \(.regionCode) \(.price | money)")' "$RESP" >&2
  done
  # The offers on those base plans (plus/monthly's free month).
  local sub
  sub="$(cat "$RESP")"
  for spec in "$@"; do
    read -r bp _ <<<"$spec"
    if skipped "$id" "$bp"; then continue; fi
    api GET "/subscriptions/$id/basePlans/$bp/offers"
    jq -r --arg bp "$bp" '.subscriptionOffers[]? | "   \($bp) offer \(.offerId): \(.state), \(.phases | map("\(.duration) \(if .regionalConfigs[0].free then "free" else "paid" end)") | join(", "))"' "$RESP" >&2
  done
  printf '%s' "$sub" >"$RESP"
}

# base_plan ID PERIOD PRORATION (uses $CONV) → JSON on stdout
base_plan() {
  jq -cn --arg id "$1" --arg period "$2" --arg pro "$3" --argjson c "$CONV" '{
    basePlanId: $id,
    autoRenewingBasePlanType: {
      billingPeriodDuration: $period, gracePeriodDuration: "P7D",
      resubscribeState: "RESUBSCRIBE_STATE_ACTIVE", prorationMode: $pro},
    regionalConfigs: [$c.convertedRegionPrices[] | {regionCode, price, newSubscriberAvailability: true}],
    otherRegionsConfig: {
      usdPrice: $c.convertedOtherRegionsPrice.usdPrice, eurPrice: $c.convertedOtherRegionsPrice.eurPrice,
      newSubscriberAvailability: true}}'
}

# subscription ID TITLE DESCRIPTION BENEFITS_JSON "basePlan period price proration"...
subscription() {
  local id="$1" title="$2" desc="$3" benefits="$4" plans='[]' version="" spec bp period price pro
  shift 4
  if [ "${#ONLY[@]}" -gt 0 ]; then
    local any=0
    for spec in "$@"; do read -r bp _ <<<"$spec"; skipped "$id" "$bp" || any=1; done
    [ "$any" = 1 ] || return 0
  fi
  log "== subscription $id"
  api GET "/subscriptions/$id"
  if [ "$CMD" = show ] || [ "$CMD" = price ]; then
    [ "$STATUS" != 404 ] || [ "$READS" = 0 ] || die "no subscription $id"
    if [ "$CMD" = show ]; then show_plans "$id" "$@"; else sync_prices "$id" "$@"; fi
    return
  fi
  if [ "$STATUS" != 404 ]; then
    sync_prices "$id" "$@"
    api GET "/subscriptions/$id"
  fi
  if [ "$STATUS" = 404 ]; then
    for spec in "$@"; do
      read -r bp period price pro <<<"$spec"
      convert "$price"
      version="$(jq -r '.regionVersion.version' <<<"$CONV")"
      plans="$(jq -c --argjson p "$(base_plan "$bp" "$period" "$pro")" '. + [$p]' <<<"$plans")"
    done
    # The plans go to jq through a file (too big for one argument).
    printf '%s' "$plans" >"$RESP.plans"
    api POST "/subscriptions?productId=$id&regionsVersion.version=$version" "$(jq -cn \
      --arg pkg "$PACKAGE" --arg id "$id" --arg l "$LANG_CODE" --arg t "$title" --arg d "$desc" \
      --argjson b "$benefits" --slurpfile plans "$RESP.plans" '{
        packageName: $pkg, productId: $id,
        listings: [{languageCode: $l, title: $t, description: $d, benefits: $b}],
        basePlans: $plans[0]}')"
  fi
  # Base plans start as drafts.
  local sub
  sub="$(cat "$RESP")"
  for spec in "$@"; do
    read -r bp _ <<<"$spec"
    if { [ "$MODE" = dry-run ] && [ "$READS" = 0 ]; } || jq -e --arg bp "$bp" 'any(.basePlans[]?; .basePlanId == $bp and .state == "DRAFT")' <<<"$sub" >/dev/null; then
      api POST "/subscriptions/$id/basePlans/$bp:activate" "$(jq -cn --arg pkg "$PACKAGE" --arg id "$id" --arg bp "$bp" \
        '{packageName: $pkg, productId: $id, basePlanId: $bp}')"
    fi
  done
}

# free_month: plus/monthly's first month free, for users who never had Plus.
free_month() {
  log "== offer plus/monthly/free-month"
  api GET "/subscriptions/plus/basePlans/monthly/offers/free-month"
  if [ "$STATUS" = 404 ]; then
    convert 2.49
    local version
    version="$(jq -r '.regionVersion.version' <<<"$CONV")"
    api POST "/subscriptions/plus/basePlans/monthly/offers?offerId=free-month&regionsVersion.version=$version" "$(jq -cn \
      --arg pkg "$PACKAGE" --argjson c "$CONV" '{
        packageName: $pkg, productId: "plus", basePlanId: "monthly", offerId: "free-month",
        phases: [{recurrenceCount: 1, duration: "P1M",
          regionalConfigs: [$c.convertedRegionPrices[] | {regionCode, free: {}}],
          otherRegionsConfig: {free: {}}}],
        targeting: {acquisitionRule: {scope: {thisSubscription: {}}}},
        regionalConfigs: [$c.convertedRegionPrices[] | {regionCode, newSubscriberAvailability: true}],
        otherRegionsConfig: {otherRegionsNewSubscriberAvailability: true}}')"
  fi
  if { [ "$MODE" = dry-run ] && [ "$READS" = 0 ]; } || jq -e '.state == "DRAFT"' "$RESP" >/dev/null; then
    api POST "/subscriptions/plus/basePlans/monthly/offers/free-month:activate" "$(jq -cn --arg pkg "$PACKAGE" \
      '{packageName: $pkg, productId: "plus", basePlanId: "monthly", offerId: "free-month"}')"
  fi
}

# one_time ID PRICE TITLE DESCRIPTION
one_time() {
  local id="$1" price="$2" title="$3" desc="$4" version
  log "== one-time product $id (\$$price)"
  api GET "/oneTimeProducts/$id"
  if [ "$STATUS" = 404 ]; then
    convert "$price"
    version="$(jq -r '.regionVersion.version' <<<"$CONV")"
    api PATCH "/onetimeproducts/$id?allowMissing=true&regionsVersion.version=$version&updateMask=listings,purchaseOptions" "$(jq -cn \
      --arg pkg "$PACKAGE" --arg id "$id" --arg l "$LANG_CODE" --arg t "$title" --arg d "$desc" --argjson c "$CONV" '{
        packageName: $pkg, productId: $id,
        listings: [{languageCode: $l, title: $t, description: $d}],
        purchaseOptions: [{purchaseOptionId: "buy",
          buyOption: {legacyCompatible: true, multiQuantityEnabled: false},
          regionalPricingAndAvailabilityConfigs: [$c.convertedRegionPrices[] | {regionCode, price, availability: "AVAILABLE"}],
          newRegionsConfig: {availability: "AVAILABLE",
            usdPrice: $c.convertedOtherRegionsPrice.usdPrice, eurPrice: $c.convertedOtherRegionsPrice.eurPrice}}]}')"
  fi
  # Purchase options start as drafts.
  if { [ "$MODE" = dry-run ] && [ "$READS" = 0 ]; } || jq -e 'any(.purchaseOptions[]?; .purchaseOptionId == "buy" and .state == "DRAFT")' "$RESP" >/dev/null; then
    api POST "/oneTimeProducts/$id/purchaseOptions:batchUpdateStates" "$(jq -cn --arg pkg "$PACKAGE" --arg id "$id" '
      {requests: [{activatePurchaseOptionRequest: {packageName: $pkg, productId: $id, purchaseOptionId: "buy"}}]}')"
  fi
}

products() {
  for tool in curl jq openssl; do command -v "$tool" >/dev/null || die "$tool not found (run inside nix develop)"; done
  log "Google Play products for $PACKAGE ($MODE${ONLY[*]:+, $CMD ${ONLY[*]}})"
  # Monthly and yearly: a switch in the Play Store takes effect at the next
  # renewal, as on the App Store. Extra relay: a bigger amount starts now.
  # (In the app, the replacement mode the app passes decides.)
  subscription plus "Camstead Plus" "More relay, hub backup and alert history." \
    '["20 GB of relay a month","Encrypted hub backup","Settings sync","Alert history for 30 days"]' \
    "monthly P1M 2.49 SUBSCRIPTION_PRORATION_MODE_CHARGE_ON_NEXT_BILLING_DATE" \
    "yearly P1Y 19.99 SUBSCRIPTION_PRORATION_MODE_CHARGE_ON_NEXT_BILLING_DATE"
  if [ "$CMD" = products ]; then free_month; fi
  subscription relay.extra "Extra relay" "25, 50 or 100 GB more relay every month." \
    '["More remote video over the relay"]' \
    "25gb P1M 2.49 SUBSCRIPTION_PRORATION_MODE_CHARGE_ON_NEXT_BILLING_DATE" \
    "50gb P1M 4.99 SUBSCRIPTION_PRORATION_MODE_CHARGE_ON_NEXT_BILLING_DATE" \
    "100gb P1M 9.99 SUBSCRIPTION_PRORATION_MODE_CHARGE_FULL_PRICE_IMMEDIATELY"
  # Cloud recording (contracts/recording.md): base plans `tier-<cents>`, a
  # price point each; a new tier replaces the old at once (prorated by the
  # replacement mode the app passes).
  local tiers=() c
  for c in 129 149 199 249 299 349 399 449 499 599 699 799 899 999 1199 1499 1999 2499 2999 3499 3999 4499 4999 5999 6999 7999 8999 9999; do
    tiers+=("tier-$c P1M $(printf '%d.%02d' $((c / 100)) $((c % 100))) SUBSCRIPTION_PRORATION_MODE_CHARGE_FULL_PRICE_IMMEDIATELY")
  done
  subscription recording "Cloud recording" "Your cameras' clips kept in the cloud." \
    '["Clips stored off site","Priced per camera from what it records"]' "${tiers[@]}"
  # The cloud bundles (ADR 0118): no free-month offer.
  subscription cloud.unlimited.30 "Cloud Unlimited 30" "Every camera's events kept 30 days, with Plus." \
    '["Every camera recorded","Events kept 30 days","Everything in Plus"]' \
    "monthly P1M 4.99 SUBSCRIPTION_PRORATION_MODE_CHARGE_ON_NEXT_BILLING_DATE" \
    "yearly P1Y 49.99 SUBSCRIPTION_PRORATION_MODE_CHARGE_ON_NEXT_BILLING_DATE"
  subscription cloud.unlimited.180 "Cloud Unlimited 180" "Every camera's events kept 180 days, with Plus." \
    '["Every camera recorded","Events kept up to 180 days","Everything in Plus"]' \
    "monthly P1M 9.99 SUBSCRIPTION_PRORATION_MODE_CHARGE_ON_NEXT_BILLING_DATE" \
    "yearly P1Y 99.99 SUBSCRIPTION_PRORATION_MODE_CHARGE_ON_NEXT_BILLING_DATE"
  subscription cloud.ai "Cloud AI" "Unlimited 180 and the cloud AI features, with Plus." \
    '["Everything in Unlimited 180","Cloud AI on your events","Everything in Plus"]' \
    "monthly P1M 14.99 SUBSCRIPTION_PRORATION_MODE_CHARGE_ON_NEXT_BILLING_DATE" \
    "yearly P1Y 149.99 SUBSCRIPTION_PRORATION_MODE_CHARGE_ON_NEXT_BILLING_DATE"
  subscription cloud.ai.max "Cloud AI Max" "Cloud AI with higher daily limits, with Plus." \
    '["Everything in Cloud AI","2,000 described events a day","200 questions a day"]' \
    "monthly P1M 24.99 SUBSCRIPTION_PRORATION_MODE_CHARGE_ON_NEXT_BILLING_DATE" \
    "yearly P1Y 249.99 SUBSCRIPTION_PRORATION_MODE_CHARGE_ON_NEXT_BILLING_DATE"
  if [ "$CMD" != products ]; then log "done ($MODE, $CMD)."; return; fi
  one_time plus.lifetime 79.99 "Lifetime Plus" "Pay once for Plus. 5 GB of relay a month."
  one_time plus.lifetime.founder 59.99 "Lifetime Plus (Founder)" \
    "Lifetime Plus at the Founder price: the first 1,000 buyers or 90 days."
  one_time relay.topup.10 0.99 "Relay top-up, 10 GB" "10 GB of relay that never expires."
  log "done ($MODE)."
}

# ---- pubsub: Real-time developer notifications --------------------------

gc() {
  if [ "$MODE" = dry-run ]; then log "gcloud $*"; else log "+ gcloud $*"; gcloud "$@"; fi
}
# exists DESCRIBE_ARGS…: true when the resource is there (a dry run assumes not).
exists() { [ "$MODE" = apply ] && gcloud "$@" >/dev/null 2>&1; }

pubsub() {
  local env="${1:-}" url="${2:-}" sub
  [ -n "$env" ] && [ -n "$url" ] || usage
  case "$url" in https://*/v1/store/google/notifications) ;; *) die "url must be https://…/v1/store/google/notifications" ;; esac
  if [ "$MODE" = apply ]; then command -v gcloud >/dev/null || die "gcloud not found (nix shell nixpkgs#google-cloud-sdk)"; fi
  sub="$TOPIC-$env"
  log "Play RTDN for $PACKAGE → $url ($MODE)"
  gc services enable pubsub.googleapis.com androidpublisher.googleapis.com --project="$GCP_PROJECT"
  if ! exists pubsub topics describe "$TOPIC" --project="$GCP_PROJECT"; then
    gc pubsub topics create "$TOPIC" --project="$GCP_PROJECT"
  fi
  # Google Play publishes to the topic.
  gc pubsub topics add-iam-policy-binding "$TOPIC" --project="$GCP_PROJECT" \
    --member=serviceAccount:google-play-developer-notifications@system.gserviceaccount.com \
    --role=roles/pubsub.publisher
  # The push subscription signs its OIDC token as this account.
  if ! exists iam service-accounts describe "$PUSH_SA" --project="$GCP_PROJECT"; then
    gc iam service-accounts create "$PUSH_SA_NAME" --project="$GCP_PROJECT" \
      --display-name="Play notifications push"
  fi
  # Pub/Sub's service agent mints those tokens (needed on projects made
  # before 2021-04-08; harmless on newer ones).
  gc iam service-accounts add-iam-policy-binding "$PUSH_SA" --project="$GCP_PROJECT" \
    --member="serviceAccount:service-$GCP_PROJECT_NUMBER@gcp-sa-pubsub.iam.gserviceaccount.com" \
    --role=roles/iam.serviceAccountTokenCreator
  local push=(--push-endpoint="$url" --push-auth-service-account="$PUSH_SA" --push-auth-token-audience="$url")
  if exists pubsub subscriptions describe "$sub" --project="$GCP_PROJECT"; then
    gc pubsub subscriptions modify-push-config "$sub" --project="$GCP_PROJECT" "${push[@]}"
  else
    gc pubsub subscriptions create "$sub" --project="$GCP_PROJECT" --topic="$TOPIC" "${push[@]}" \
      --ack-deadline=30 --message-retention-duration=7d --min-retry-delay=10s --max-retry-delay=600s
  fi
  log "done ($MODE). Then:"
  log " - Play Console → Monetize with Play → Monetization setup → Real-time developer notifications:"
  log "   topic projects/$GCP_PROJECT/topics/$TOPIC, notifications for subscriptions, voided purchases and all one-time products; Send test notification."
  log " - SSM /camstead/$env/google/rtdn = $(jq -cn --arg a "$url" --arg e "$PUSH_SA" '{audience: $a, serviceAccountEmail: $e}')"
}

case "$CMD" in
  products | price | show) products ;;
  pubsub) shift; pubsub "$@" ;;
  *) usage ;;
esac
