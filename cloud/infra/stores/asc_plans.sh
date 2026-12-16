#!/usr/bin/env bash
# Creates Camstead's in-app products in App Store Connect
# (contracts/purchases.md → Products in the stores), through the App Store
# Connect API with the team key in docs/SECRETS.md. The OWNER runs it
# (AGENTS.md rule 9); agents only read it.
#
#   cloud/infra/stores/asc_plans.sh            # dry run: prints every write, sends none
#   cloud/infra/stores/asc_plans.sh --apply    # sends them (GETs first: safe to run again)
#   cloud/infra/stores/asc_plans.sh [--apply] price plus.monthly …   # only these subscriptions' prices
#   cloud/infra/stores/asc_plans.sh show plus.monthly …              # reads them back
#   cloud/infra/stores/asc_plans.sh [--apply] create cloud.ai.monthly …  # only these products, nothing else
#   cloud/infra/stores/asc_plans.sh [--apply] levels [plus.monthly …]    # only the subscriptions' group levels
#
# create: what the full run does, for the listed products only (new ones
# made, their localization, availability and price, and a free month where
# the table has one), without the app's settings and without re-pricing
# any other product. The full run re-syncs every product's prices to
# Apple's equalized points of today, which drift: use create to add
# products to a store that already sells others.
#
# levels: each subscription whose groupLevel differs from the table gets
# it (PATCH /v1/subscriptions/{id}, groupLevel is updatable: OpenAPI spec
# 4.6.1). Run it after create, so the levels above exist. Without ids it
# goes through every subscription, so name them.
#
# A dry run sends the GETs when the key is there, so it prints the writes a
# real run would send; without the key it sends nothing and assumes
# nothing exists yet.
#
# price: a subscription whose US price differs from the table below gets
# new prices: the table's US price point and Apple's equalized points in
# every other territory, from today. Existing subscribers keep their price
# (EXISTING_SUBSCRIBERS=keep, the default; `move` puts them on the new one,
# and Apple asks each to agree to an increase). Nothing else is touched.
#
# show: each subscription's state, its US price now (and any scheduled
# one), and how many territories have a price, with a few of them.
#
# Run it from the dev shell (`nix develop`: curl, jq, openssl). Settings
# (environment): APP_ID (6821680528), ASC_KEY_ID, ASC_ISSUER, ASC_KEY_FILE,
# NOTIFY_URL and NOTIFY_SANDBOX_URL (App Store Server Notifications V2; both
# default to prod's https://api.mycamstead.com/v1/store/apple/notifications,
# because TestFlight and App Review buy in the sandbox against prod).
#
# What it does, in order:
#  1. the app's notification URLs (V2, production and sandbox) and the
#     billing grace period (16 days, all renewals, sandbox too);
#  2. subscription groups "Plus", "Extra relay" and "Cloud recording" (28
#     price points, contracts/recording.md) with en-US names;
#  3. their subscriptions (Family Sharing off), en-US names, availability in
#     every territory, prices (the US price point and Apple's equalized
#     points elsewhere), and plus.monthly's free month for new subscribers
#     (the only free month: the cloud bundles in "Plus" have none);
#  4. the one-time products (non-consumable Lifetime Plus and its Founder
#     price, the consumable relay top-up), en-US names, availability and
#     price schedules (US base, Apple equalizes the rest).
# Not done here (the web UI): review screenshots, submitting the products
# with an app version (`levels` sets the group levels).
#
# Endpoints and fields were checked against Apple's App Store Connect API
# OpenAPI spec 4.5.1 (2026-10). Not confirmed by a real run: whether
# groupLevel accepts two subscriptions on one level at creation, and what
# /v2/inAppPurchases/{id}/iapPriceSchedule answers before a schedule exists.
set -euo pipefail

usage() {
  echo "usage: $0 [--dry-run|--apply] [price <product id>…]" >&2
  echo "       $0 show <product id>…" >&2
  echo "       $0 [--dry-run|--apply] create <product id>…" >&2
  echo "       $0 [--dry-run|--apply] levels [<product id>…]" >&2
  exit 2
}
MODE=dry-run
case "${1:-}" in
  --apply) MODE=apply; shift ;;
  --dry-run) shift ;;
esac
CMD=all
case "${1:-}" in
  "") ;;
  price | show | create) CMD="$1"; shift; [ "$#" -gt 0 ] || usage ;;
  levels) CMD=levels; shift ;;
  *) usage ;;
esac
# The subscriptions `price` and `show` handle (empty: all of them).
ONLY=("$@")
EXISTING_SUBSCRIBERS="${EXISTING_SUBSCRIBERS:-keep}"
case "$EXISTING_SUBSCRIBERS" in
  keep) PRESERVE=true ;;
  move) PRESERVE=false ;;
  *) echo "EXISTING_SUBSCRIBERS is keep or move" >&2; exit 2 ;;
esac

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
APP_ID="${APP_ID:-6821680528}"
ASC_KEY_ID="${ASC_KEY_ID:-}"
ASC_ISSUER="${ASC_ISSUER:-}"
ASC_KEY_FILE="${ASC_KEY_FILE:-$ROOT/private/apple/app-store-connect/AuthKey_${ASC_KEY_ID:-key}.p8}"
NOTIFY_URL="${NOTIFY_URL:-https://api.mycamstead.com/v1/store/apple/notifications}"
NOTIFY_SANDBOX_URL="${NOTIFY_SANDBOX_URL:-$NOTIFY_URL}"
API=https://api.appstoreconnect.apple.com
LOCALE=en-US

RESP="$(mktemp)"
trap 'rm -f "$RESP"' EXIT
STATUS=0
ID=""
DRY_N=0
JWT=""
JWT_AT=0

log() { echo "$@" >&2; }
die() { log "error: $*"; exit 1; }

for tool in curl jq openssl od; do
  command -v "$tool" >/dev/null || die "$tool not found (run inside nix develop)"
done
if { [ "$MODE" = apply ] || [ "$CMD" = show ] || [ "$CMD" = levels ]; } && [ ! -r "$ASC_KEY_FILE" ]; then
  die "no key at $ASC_KEY_FILE (docs/SECRETS.md)"
fi
# A dry run with the key reads for real (GETs only).
READS=0
if [ -r "$ASC_KEY_FILE" ]; then READS=1; fi

# Whether `price`/`show` leave this product out.
skipped() {
  local p
  [ "${#ONLY[@]}" -gt 0 ] || return 1
  for p in "${ONLY[@]}"; do [ "$p" = "$1" ] && return 1; done
  return 0
}

b64url() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }

# An ECDSA DER signature (hex on stdin) as JOSE's raw r||s (hex).
der_to_raw() {
  local h rlen r rest slen s
  h="$(cat)"
  [ "${h:0:2}" = 30 ] || die "unexpected signature encoding"
  rlen=$((16#${h:6:2}))
  r="${h:8:rlen*2}"
  rest="${h:8+rlen*2}"
  slen=$((16#${rest:2:2}))
  s="${rest:4:slen*2}"
  while [ "${#r}" -gt 64 ] && [ "${r:0:2}" = 00 ]; do r="${r:2}"; done
  while [ "${#s}" -gt 64 ] && [ "${s:0:2}" = 00 ]; do s="${s:2}"; done
  while [ "${#r}" -lt 64 ]; do r="0$r"; done
  while [ "${#s}" -lt 64 ]; do s="0$s"; done
  printf '%s%s' "$r" "$s"
}

hex_to_bin() { printf '%b' "$(sed 's/../\\x&/g')"; }

# An ES256 token for the App Store Connect API (20 minutes at most).
jwt() {
  local now header payload input sig
  now="$(date +%s)"
  if [ -n "$JWT" ] && [ $((now - JWT_AT)) -lt 900 ]; then return; fi
  header="$(printf '{"alg":"ES256","kid":"%s","typ":"JWT"}' "$ASC_KEY_ID" | b64url)"
  payload="$(printf '{"iss":"%s","iat":%d,"exp":%d,"aud":"appstoreconnect-v1"}' \
    "$ASC_ISSUER" "$now" $((now + 1200)) | b64url)"
  input="$header.$payload"
  sig="$(printf '%s' "$input" | openssl dgst -sha256 -sign "$ASC_KEY_FILE" \
    | od -An -v -tx1 | tr -d ' \n' | der_to_raw | hex_to_bin | b64url)"
  JWT="$input.$sig"
  JWT_AT="$now"
}

# api METHOD PATH [BODY]: the answer goes to $RESP, its status to $STATUS.
# A dry run prints the request and answers a placeholder id to writes; it
# sends GETs when it has the key (READS=1), except about a placeholder,
# and else answers "nothing there".
api() {
  local method="$1" path="$2" body="${3:-}" url out
  case "$path" in https://*) url="$path" ;; *) url="$API$path" ;; esac
  if [ "$MODE" = dry-run ] && ! { [ "$method" = GET ] && [ "$READS" = 1 ] && [[ "$path" != *DRY-* ]]; }; then
    log "$method $url"
    if [ -n "$body" ]; then jq -c . <<<"$body" >&2; fi
    case "$method" in
      GET) echo '{"data":[]}' >"$RESP"; STATUS=200 ;;
      *) DRY_N=$((DRY_N + 1)); printf '{"data":{"id":"DRY-%d"}}' "$DRY_N" >"$RESP"; STATUS=201 ;;
    esac
    return
  fi
  local try
  # Apple answers a 500 now and then (2026-10-27, one in ~80 price
  # writes): up to three more tries.
  for try in 1 2 3 4; do
    jwt
    local args=(-sS -g --max-time 60 -X "$method" -H "Authorization: Bearer $JWT" -o "$RESP" -w '%{http_code}')
    if [ -n "$body" ]; then args+=(-H 'Content-Type: application/json' --data "$body"); fi
    # A request that hangs counts as a 5xx (curl's 000).
    out="$(curl "${args[@]}" "$url")" || out="${out:-000}"
    [ "$out" != 000 ] || out=599
    STATUS="$out"
    log "$method $url → $STATUS"
    if [ "$STATUS" -lt 500 ] || [ "$try" = 4 ]; then break; fi
    sleep $((try * 3))
  done
  if [ "$STATUS" -ge 400 ] && ! { [ "${ALLOW_404:-0}" = 1 ] && [ "$STATUS" = 404 ]; }; then
    jq -c '.errors // .' "$RESP" >&2 || cat "$RESP" >&2
    die "$method $url failed ($STATUS)"
  fi
}

uri() { jq -rn --arg v "$1" '$v|@uri'; }

# ---- 1. the app: notification URLs and grace period ---------------------

app_settings() {
  log "== app $APP_ID: App Store Server Notifications V2 and billing grace period"
  api PATCH "/v1/apps/$APP_ID" "$(jq -n --arg id "$APP_ID" --arg u "$NOTIFY_URL" --arg s "$NOTIFY_SANDBOX_URL" '
    {data: {type: "apps", id: $id, attributes: {
      subscriptionStatusUrl: $u, subscriptionStatusUrlVersion: "V2",
      subscriptionStatusUrlForSandbox: $s, subscriptionStatusUrlVersionForSandbox: "V2"}}}')"
  api GET "/v1/apps/$APP_ID/subscriptionGracePeriod"
  local gp
  gp="$(jq -r '(.data | objects | .id) // empty' "$RESP")"
  [ -n "$gp" ] || gp="DRY-grace-period"
  api PATCH "/v1/subscriptionGracePeriods/$gp" "$(jq -n --arg id "$gp" '
    {data: {type: "subscriptionGracePeriods", id: $id, attributes: {
      optIn: true, sandboxOptIn: true, duration: "SIXTEEN_DAYS", renewalType: "ALL_RENEWALS"}}}')"
}

# ---- territories --------------------------------------------------------

TERRITORIES_JSON='[]'
load_territories() {
  local path="/v1/territories?limit=200" ids='[]'
  while [ -n "$path" ]; do
    api GET "$path"
    ids="$(jq -c --argjson acc "$ids" '$acc + [.data[].id]' "$RESP")"
    path="$(jq -r '.links.next // empty' "$RESP")"
  done
  if [ "$ids" = '[]' ]; then ids='["USA"]'; fi # dry run
  TERRITORIES_JSON="$(jq -c '[.[] | {type: "territories", id: .}]' <<<"$ids")"
  log "   $(jq length <<<"$TERRITORIES_JSON") territories"
}

# ---- 2. subscription groups --------------------------------------------

# group REFERENCE_NAME DISPLAY_NAME → $ID
group() {
  local ref="$1" name="$2"
  log "== subscription group $ref"
  api GET "/v1/apps/$APP_ID/subscriptionGroups?filter[referenceName]=$(uri "$ref")"
  ID="$(jq -r --arg r "$ref" '[.data[] | select(.attributes.referenceName == $r)][0].id // empty' "$RESP")"
  if [ "$CMD" != all ] && [ "$CMD" != create ]; then
    # price, show and levels only read the group.
    [ -n "$ID" ] || [ "$READS" = 0 ] || die "no subscription group $ref"
    [ -n "$ID" ] || ID="DRY-group"
    return
  fi
  if [ -z "$ID" ]; then
    api POST /v1/subscriptionGroups "$(jq -n --arg app "$APP_ID" --arg r "$ref" '
      {data: {type: "subscriptionGroups", attributes: {referenceName: $r},
        relationships: {app: {data: {type: "apps", id: $app}}}}}')"
    ID="$(jq -r .data.id "$RESP")"
  fi
  local gid="$ID"
  api GET "/v1/subscriptionGroups/$gid/subscriptionGroupLocalizations"
  if ! jq -e --arg l "$LOCALE" 'any(.data[]; .attributes.locale == $l)' "$RESP" >/dev/null; then
    api POST /v1/subscriptionGroupLocalizations "$(jq -n --arg g "$gid" --arg n "$name" --arg l "$LOCALE" '
      {data: {type: "subscriptionGroupLocalizations", attributes: {name: $n, locale: $l},
        relationships: {subscriptionGroup: {data: {type: "subscriptionGroups", id: $g}}}}}')"
  fi
  ID="$gid"
}

# ---- 3. subscriptions ----------------------------------------------------

# sub_price_point SUBSCRIPTION_ID PRICE → $ID (the US price point)
sub_price_point() {
  local sid="$1" price="$2" path
  path="/v1/subscriptions/$sid/pricePoints?filter[territory]=USA&limit=200"
  ID=""
  while [ -n "$path" ]; do
    api GET "$path"
    ID="$(jq -r --arg p "$price" '[.data[] | select((.attributes.customerPrice // "0" | tonumber) == ($p | tonumber))][0].id // empty' "$RESP")"
    if [ -n "$ID" ]; then return; fi
    path="$(jq -r '.links.next // empty' "$RESP")"
  done
  if [ "$MODE" = dry-run ]; then ID="DRY-price-point-USA-$price"; return; fi
  die "no US price point at \$$price for subscription $sid"
}

# Every territory's price point equalized to a US one: "territory pricePoint" lines.
EQUALIZED=""
equalized() {
  local kind="$1" pp="$2" path
  if [ "$kind" = sub ]; then
    path="/v1/subscriptionPricePoints/$pp/equalizations?limit=200&include=territory"
  else
    path="/v1/inAppPurchasePricePoints/$pp/equalizations?limit=200&include=territory"
  fi
  EQUALIZED=""
  while [ -n "$path" ]; do
    api GET "$path"
    EQUALIZED+="$(jq -r '.data[] | select(.relationships.territory.data.id != "USA")
      | "\(.relationships.territory.data.id) \(.id)"' "$RESP")"$'\n'
    path="$(jq -r '.links.next // empty' "$RESP")"
  done
  if [ "$MODE" = dry-run ] && [ "$READS" = 0 ]; then log "   (and one request per territory Apple equalizes to it)"; fi
}

# The subscription's US price now and any scheduled one, from its prices:
# US_NOW (the customer price in force, empty when none) and US_NEXT
# ("<start date> <price>" of a later one, empty when none).
US_NOW=""
US_NEXT=""
us_price() {
  local sid="$1" today
  today="$(date -u +%F)"
  api GET "/v1/subscriptions/$sid/prices?filter[territory]=USA&include=subscriptionPricePoint&limit=50"
  local rows
  rows="$(jq -c '(.included // []) as $inc | [.data[] | {
      start: (.attributes.startDate // ""),
      price: (.relationships.subscriptionPricePoint.data.id as $pp
        | [$inc[] | select(.type == "subscriptionPricePoints" and .id == $pp) | .attributes.customerPrice][0])}]
    | sort_by(.start)' "$RESP")"
  US_NOW="$(jq -r --arg d "$today" '[.[] | select(.start <= $d)] | last | .price // empty' <<<"$rows")"
  US_NEXT="$(jq -r --arg d "$today" '[.[] | select(.start > $d)] | last | if . then "\(.start) \(.price)" else empty end' <<<"$rows")"
}

same_price() { [ "$(printf '%.2f' "$1")" = "$(printf '%.2f' "$2")" ]; }

# current_points SUBSCRIPTION_ID → $CURRENT: "territory pricePoint" lines,
# each territory's latest price (a scheduled one included).
CURRENT=""
current_points() {
  local sid="$1" path all='[]'
  path="/v1/subscriptions/$sid/prices?include=subscriptionPricePoint,territory&limit=200"
  while [ -n "$path" ]; do
    api GET "$path"
    all="$(jq -c --argjson acc "$all" '$acc + [.data[] | {
        t: .relationships.territory.data.id, start: (.attributes.startDate // ""),
        pp: .relationships.subscriptionPricePoint.data.id}]' "$RESP")"
    path="$(jq -r '.links.next // empty' "$RESP")"
  done
  CURRENT="$(jq -r 'group_by(.t) | map(sort_by(.start) | last) | .[] | "\(.t) \(.pp)"' <<<"$all")"
}

# sync_price SUBSCRIPTION_ID PRICE: the table's US price point and Apple's
# equalized one in every other territory, from today, where a territory's
# latest price is another point (so a run that stopped half way picks up
# where it was). A first price leaves no one to keep; a change keeps or
# moves existing subscribers per EXISTING_SUBSCRIBERS.
sync_price() {
  local sid="$1" price="$2" pp territory point preserve todo=() total=0 t
  sub_price_point "$sid" "$price"
  pp="$ID"
  equalized sub "$pp"
  current_points "$sid"
  local -A have=()
  while read -r territory point; do
    [ -n "$territory" ] && have["$territory"]="$point"
  done <<<"$CURRENT"
  while read -r territory point; do
    [ -n "$territory" ] || continue
    total=$((total + 1))
    if [ "${have[$territory]:-}" != "$point" ]; then todo+=("$territory $point"); fi
  done <<<"USA $pp"$'\n'"$EQUALIZED"
  EQUALIZED=""
  if [ "${#todo[@]}" = 0 ]; then
    log "   prices already set (\$$price in all $total territories)"
    return
  fi
  if [ "${#have[@]}" = 0 ]; then preserve=false; else preserve="$PRESERVE"; fi
  us_price "$sid"
  log "   US price now \$${US_NOW:-none}; \$$price's points in ${#todo[@]} of $total territories, from today${US_NOW:+, existing subscribers: $EXISTING_SUBSCRIBERS}"
  for t in "${todo[@]}"; do
    read -r territory point <<<"$t"
    api POST /v1/subscriptionPrices "$(jq -n --arg s "$sid" --arg pp "$point" --arg t "$territory" --argjson keep "$preserve" '
      {data: {type: "subscriptionPrices", attributes: {preserveCurrentPrice: $keep},
        relationships: {subscription: {data: {type: "subscriptions", id: $s}},
          subscriptionPricePoint: {data: {type: "subscriptionPricePoints", id: $pp}},
          territory: {data: {type: "territories", id: $t}}}}}')"
  done
}

# show_subscription SUBSCRIPTION_ID: its state and prices, read back.
show_subscription() {
  local sid="$1" path n=0 all='[]'
  api GET "/v1/subscriptions/$sid"
  log "   state $(jq -r '.data.attributes.state' "$RESP"), period $(jq -r '.data.attributes.subscriptionPeriod' "$RESP")"
  us_price "$sid"
  log "   US price now: \$${US_NOW:-none}${US_NEXT:+, scheduled: $US_NEXT}"
  path="/v1/subscriptions/$sid/prices?include=subscriptionPricePoint,territory&limit=200"
  while [ -n "$path" ]; do
    api GET "$path"
    all="$(jq -c --argjson acc "$all" '(.included // []) as $inc | $acc + [.data[] | {
        t: .relationships.territory.data.id, start: (.attributes.startDate // ""),
        preserved: .attributes.preserved,
        pp: (.relationships.subscriptionPricePoint.data.id as $pp
          | [$inc[] | select(.type == "subscriptionPricePoints" and .id == $pp) | .attributes.customerPrice][0])}]' "$RESP")"
    path="$(jq -r '.links.next // empty' "$RESP")"
  done
  n="$(jq '[.[].t] | unique | length' <<<"$all")"
  log "   territories with a price: $n; latest price per territory, a few:"
  jq -r 'group_by(.t) | map(sort_by(.start) | last) | map(select(.t | IN("USA","CAN","GBR","DEU","FRA","JPN","BRA","IND","AUS")))
    | .[] | "     \(.t) \(.pp) from \(if .start == "" then "the start" else .start end)\(if .preserved then " (existing subscribers kept)" else "" end)"' <<<"$all" >&2
}

# set_level SUBSCRIPTION_ID LEVEL: the table's group level, if it differs.
set_level() {
  local sid="$1" level="$2" have
  api GET "/v1/subscriptions/$sid"
  have="$(jq -r '.data.attributes.groupLevel // empty' "$RESP")"
  if [ "$have" = "$level" ]; then
    log "   level $level already"
    return
  fi
  log "   level ${have:-?} → $level"
  api PATCH "/v1/subscriptions/$sid" "$(jq -n --arg s "$sid" --argjson lvl "$level" '
    {data: {type: "subscriptions", id: $s, attributes: {groupLevel: $lvl}}}')"
}

# subscription GROUP_ID PRODUCT_ID REF_NAME PERIOD LEVEL PRICE DISPLAY DESCRIPTION [free-month]
subscription() {
  local gid="$1" pid="$2" ref="$3" period="$4" level="$5" price="$6" name="$7" desc="$8" intro="${9:-}"
  local sid pp territory point
  if skipped "$pid"; then return; fi
  log "== subscription $pid (\$$price, $period, level $level)"
  api GET "/v1/subscriptionGroups/$gid/subscriptions?filter[productId]=$(uri "$pid")"
  sid="$(jq -r --arg p "$pid" '[.data[] | select(.attributes.productId == $p)][0].id // empty' "$RESP")"
  if [ "$CMD" != all ] && [ "$CMD" != create ]; then
    [ -n "$sid" ] || [ "$READS" = 0 ] || die "no subscription $pid"
    [ -n "$sid" ] || sid="DRY-subscription"
    if [ "$CMD" = show ]; then show_subscription "$sid"; return; fi
    if [ "$CMD" = levels ]; then set_level "$sid" "$level"; return; fi
    sync_price "$sid" "$price"
    return
  fi
  if [ -z "$sid" ]; then
    api POST /v1/subscriptions "$(jq -n --arg g "$gid" --arg p "$pid" --arg n "$ref" --arg per "$period" --argjson lvl "$level" '
      {data: {type: "subscriptions",
        attributes: {name: $n, productId: $p, subscriptionPeriod: $per, groupLevel: $lvl, familySharable: false},
        relationships: {group: {data: {type: "subscriptionGroups", id: $g}}}}}')"
    sid="$(jq -r .data.id "$RESP")"
  fi

  api GET "/v1/subscriptions/$sid/subscriptionLocalizations"
  if ! jq -e --arg l "$LOCALE" 'any(.data[]; .attributes.locale == $l)' "$RESP" >/dev/null; then
    api POST /v1/subscriptionLocalizations "$(jq -n --arg s "$sid" --arg n "$name" --arg d "$desc" --arg l "$LOCALE" '
      {data: {type: "subscriptionLocalizations", attributes: {name: $n, description: $d, locale: $l},
        relationships: {subscription: {data: {type: "subscriptions", id: $s}}}}}')"
  fi

  ALLOW_404=1 api GET "/v1/subscriptions/$sid/subscriptionAvailability"
  if [ "$STATUS" = 404 ] || ! jq -e '.data | objects | .id' "$RESP" >/dev/null 2>&1; then
    api POST /v1/subscriptionAvailabilities "$(jq -n --arg s "$sid" --argjson t "$TERRITORIES_JSON" '
      {data: {type: "subscriptionAvailabilities", attributes: {availableInNewTerritories: true},
        relationships: {subscription: {data: {type: "subscriptions", id: $s}},
          availableTerritories: {data: $t}}}}')"
  fi

  sync_price "$sid" "$price"

  if [ "$intro" = free-month ]; then
    api GET "/v1/subscriptions/$sid/introductoryOffers?limit=1"
    if jq -e '(.data | length) > 0' "$RESP" >/dev/null; then
      log "   free month already set"
    else
      # One offer per territory (the subscription is sold in all of them).
      while read -r territory; do
        [ -n "$territory" ] || continue
        api POST /v1/subscriptionIntroductoryOffers "$(jq -n --arg s "$sid" --arg t "$territory" '
          {data: {type: "subscriptionIntroductoryOffers",
            attributes: {duration: "ONE_MONTH", offerMode: "FREE_TRIAL", numberOfPeriods: 1},
            relationships: {subscription: {data: {type: "subscriptions", id: $s}},
              territory: {data: {type: "territories", id: $t}}}}}')"
      done < <(jq -r '.[].id' <<<"$TERRITORIES_JSON")
    fi
  fi
  EQUALIZED=""
}

# ---- 4. one-time products ------------------------------------------------

# iap PRODUCT_ID REF_NAME TYPE PRICE DISPLAY DESCRIPTION
iap() {
  local pid="$1" ref="$2" type="$3" price="$4" name="$5" desc="$6" iid path pp
  if [ "$CMD" = create ]; then
    if skipped "$pid"; then return; fi
  elif [ "$CMD" != all ]; then
    skipped "$pid" || log "== $pid: a one-time product; price, show and levels handle subscriptions only"
    return
  fi
  log "== in-app purchase $pid ($type, \$$price)"
  api GET "/v1/apps/$APP_ID/inAppPurchasesV2?filter[productId]=$(uri "$pid")"
  iid="$(jq -r --arg p "$pid" '[.data[] | select(.attributes.productId == $p)][0].id // empty' "$RESP")"
  if [ -z "$iid" ]; then
    api POST /v2/inAppPurchases "$(jq -n --arg app "$APP_ID" --arg p "$pid" --arg n "$ref" --arg t "$type" '
      {data: {type: "inAppPurchases",
        attributes: {name: $n, productId: $p, inAppPurchaseType: $t, familySharable: false},
        relationships: {app: {data: {type: "apps", id: $app}}}}}')"
    iid="$(jq -r .data.id "$RESP")"
  fi

  api GET "/v2/inAppPurchases/$iid/inAppPurchaseLocalizations"
  if ! jq -e --arg l "$LOCALE" 'any(.data[]; .attributes.locale == $l)' "$RESP" >/dev/null; then
    api POST /v1/inAppPurchaseLocalizations "$(jq -n --arg i "$iid" --arg n "$name" --arg d "$desc" --arg l "$LOCALE" '
      {data: {type: "inAppPurchaseLocalizations", attributes: {name: $n, description: $d, locale: $l},
        relationships: {inAppPurchaseV2: {data: {type: "inAppPurchases", id: $i}}}}}')"
  fi

  ALLOW_404=1 api GET "/v2/inAppPurchases/$iid/inAppPurchaseAvailability"
  if [ "$STATUS" = 404 ] || ! jq -e '.data | objects | .id' "$RESP" >/dev/null 2>&1; then
    api POST /v1/inAppPurchaseAvailabilities "$(jq -n --arg i "$iid" --argjson t "$TERRITORIES_JSON" '
      {data: {type: "inAppPurchaseAvailabilities", attributes: {availableInNewTerritories: true},
        relationships: {inAppPurchase: {data: {type: "inAppPurchases", id: $i}},
          availableTerritories: {data: $t}}}}')"
  fi

  ALLOW_404=1 api GET "/v2/inAppPurchases/$iid/iapPriceSchedule?include=manualPrices"
  if [ "$STATUS" != 404 ] && jq -e '(.included // []) | length > 0' "$RESP" >/dev/null; then
    log "   price schedule already set"
    return
  fi
  path="/v2/inAppPurchases/$iid/pricePoints?filter[territory]=USA&limit=200"
  pp=""
  while [ -n "$path" ]; do
    api GET "$path"
    pp="$(jq -r --arg p "$price" '[.data[] | select((.attributes.customerPrice // "0" | tonumber) == ($p | tonumber))][0].id // empty' "$RESP")"
    if [ -n "$pp" ]; then break; fi
    path="$(jq -r '.links.next // empty' "$RESP")"
  done
  if [ -z "$pp" ]; then
    [ "$MODE" = dry-run ] || die "no US price point at \$$price for $pid"
    pp="DRY-iap-price-point-USA-$price"
  fi
  # The US price is the base; Apple equalizes every other territory.
  api POST /v1/inAppPurchasePriceSchedules "$(jq -n --arg i "$iid" --arg pp "$pp" '
    {data: {type: "inAppPurchasePriceSchedules",
      relationships: {
        inAppPurchase: {data: {type: "inAppPurchases", id: $i}},
        baseTerritory: {data: {type: "territories", id: "USA"}},
        manualPrices: {data: [{type: "inAppPurchasePrices", id: "${price-usa}"}]}}},
     included: [{type: "inAppPurchasePrices", id: "${price-usa}",
       attributes: {startDate: null},
       relationships: {
         inAppPurchaseV2: {data: {type: "inAppPurchases", id: $i}},
         inAppPurchasePricePoint: {data: {type: "inAppPurchasePricePoints", id: $pp}}}}]}')"
}

# ---- the catalogue (contracts/purchases.md) -----------------------------

log "App Store Connect, app $APP_ID ($MODE${ONLY[*]:+, $CMD ${ONLY[*]}})"
if [ "$CMD" = all ]; then app_settings; fi
if [ "$CMD" = all ] || [ "$CMD" = create ]; then load_territories; fi

group "Plus" "Camstead Plus"
PLUS="$ID"
# The cloud bundles (ADR 0118) share Plus's group and rank above it, so
# Plus or a bundle to a higher one is an upgrade (now, prorated) and down is
# at the renewal: Cloud AI Max 1 (ADR 0123), Cloud AI 2, Unlimited 180 3,
# Unlimited 30 4, Plus 5. Each level's monthly and yearly share it. No free
# month on a bundle (2026-12-04). Only `levels` moves a product that
# exists. Before Max the others were one higher in App Store Connect (Cloud
# AI 1 … Plus 4), and went to App Review like that on 2026-12-15: `create`
# for Max leaves them there, `levels` moves all 8, a maintainer's decision
# (cloud/agent-notes/purchases.md "Cloud AI Max").
subscription "$PLUS" cloud.ai.max.monthly "Cloud AI Max monthly" ONE_MONTH 1 24.99 \
  "Cloud AI Max, monthly" "Cloud AI with higher daily limits, with Plus"
subscription "$PLUS" cloud.ai.max.yearly "Cloud AI Max yearly" ONE_YEAR 1 249.99 \
  "Cloud AI Max, yearly" "Cloud AI with higher daily limits, with Plus"
subscription "$PLUS" cloud.ai.monthly "Cloud AI monthly" ONE_MONTH 2 14.99 \
  "Cloud AI, monthly" "Unlimited 180 and cloud AI, with Plus"
subscription "$PLUS" cloud.ai.yearly "Cloud AI yearly" ONE_YEAR 2 149.99 \
  "Cloud AI, yearly" "Unlimited 180 and cloud AI, with Plus"
subscription "$PLUS" cloud.unlimited.180.monthly "Cloud Unlimited 180 monthly" ONE_MONTH 3 9.99 \
  "Cloud Unlimited 180, monthly" "Every camera, 180 days, with Plus"
subscription "$PLUS" cloud.unlimited.180.yearly "Cloud Unlimited 180 yearly" ONE_YEAR 3 99.99 \
  "Cloud Unlimited 180, yearly" "Every camera, 180 days, with Plus"
subscription "$PLUS" cloud.unlimited.30.monthly "Cloud Unlimited 30 monthly" ONE_MONTH 4 4.99 \
  "Cloud Unlimited 30, monthly" "Every camera, 30 days, with Plus"
subscription "$PLUS" cloud.unlimited.30.yearly "Cloud Unlimited 30 yearly" ONE_YEAR 4 49.99 \
  "Cloud Unlimited 30, yearly" "Every camera, 30 days, with Plus"
# Monthly and yearly on one level: a switch starts at the next renewal.
subscription "$PLUS" plus.monthly "Plus monthly" ONE_MONTH 5 2.49 \
  "Plus, monthly" "20 GB relay, backups, alert history" free-month
subscription "$PLUS" plus.yearly "Plus yearly" ONE_YEAR 5 19.99 \
  "Plus, yearly" "20 GB relay, backups, alert history"

group "Extra relay" "Extra relay"
EXTRA="$ID"
# Level 1 ranks highest: a bigger amount starts now, a smaller one at renewal.
subscription "$EXTRA" relay.extra.100 "Extra relay 100 GB" ONE_MONTH 1 9.99 \
  "Extra relay, 100 GB" "100 GB more relay every month"
subscription "$EXTRA" relay.extra.50 "Extra relay 50 GB" ONE_MONTH 2 4.99 \
  "Extra relay, 50 GB" "50 GB more relay every month"
subscription "$EXTRA" relay.extra.25 "Extra relay 25 GB" ONE_MONTH 3 2.49 \
  "Extra relay, 25 GB" "25 GB more relay every month"

group "Cloud recording" "Cloud recording"
REC="$ID"
# Cloud recording (contracts/recording.md): one product per price point,
# priced by the plan builder. Level 1 is the dearest: an upgrade starts now
# (prorated), a downgrade at the renewal.
TIERS=(9999 8999 7999 6999 5999 4999 4499 3999 3499 2999 2499 1999 1499 1199 999 899 799 699 599 499 449 399 349 299 249 199 149 129)
for i in "${!TIERS[@]}"; do
  c=${TIERS[$i]}
  usd=$(printf '%d.%02d' $((c / 100)) $((c % 100)))
  subscription "$REC" "recording.tier.$c" "Cloud recording $usd" ONE_MONTH $((i + 1)) "$usd" \
    "Cloud recording, \$$usd" "Your cameras' clips in the cloud"
done

iap plus.lifetime "Lifetime Plus" NON_CONSUMABLE 79.99 \
  "Lifetime Plus" "Pay once for Plus. 5 GB of relay a month."
iap plus.lifetime.founder "Lifetime Plus Founder" NON_CONSUMABLE 59.99 \
  "Lifetime Plus, Founder" "Pay once for Plus, at the Founder price"
iap relay.topup.10 "Relay top-up 10 GB" CONSUMABLE 0.99 \
  "Relay top-up, 10 GB" "10 GB of relay that never expires"

if [ "$CMD" = all ]; then
  log "done ($MODE). Next, in the web UI: review screenshots, and add the"
  log "products to the next app version. Then '"$0"' levels checks the group levels."
else
  log "done ($MODE, $CMD)."
fi
