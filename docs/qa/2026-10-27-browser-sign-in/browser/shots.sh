#!/usr/bin/env bash
# The browser sign-in's pages (ADR 0111) as Chromium shows them, from a
# local cloud (`camstead-cloud` with CAMSTEAD_DEV=1 on $CLOUD), light and
# dark, and Chromium's console for Content Security Policy refusals. Inside
# `nix develop .#site` (Chromium), from the repository root:
#   CLOUD=http://127.0.0.1:8813 docs/qa/2026-10-27-browser-sign-in/browser/shots.sh
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
cloud=${CLOUD:?the local cloud, e.g. http://127.0.0.1:8813}
chrome=${CHROME:-$(command -v chromium-browser || command -v chromium)}
profile=$(mktemp -d)
trap 'rm -rf "$profile"' EXIT
state=_vitbxkGwio7i-TDfkXCciEQ-R_kgHhDnQt0V-ddWHk
challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM
: > "$here/console.txt"
shoot() { # name url [dark]
  local name=$1 url=$2 dark=${3:-}
  "$chrome" --headless=new --disable-gpu --no-first-run --hide-scrollbars \
    --user-data-dir="$profile" --window-size=900,640 --virtual-time-budget=8000 \
    ${dark:+--force-dark-mode} --enable-logging=stderr --v=0 \
    --screenshot="$here/$name.png" "$url" 2>&1 |
    grep -E 'Content Security Policy|Refused to|CONSOLE' |
    sed "s/^/$name: /" >> "$here/console.txt" || true
}
page="$cloud/v1/auth/browser?provider=google&port=53127&state=$state&challenge=$challenge"
shoot 01_google_page "$page"
shoot 02_google_page_dark "$page" dark
shoot 03_done "$cloud/v1/auth/browser/done?result=done"
shoot 04_done_dark "$cloud/v1/auth/browser/done?result=done" dark
shoot 05_failed "$cloud/v1/auth/browser/done?result=failed"
shoot 06_cancelled "$cloud/v1/auth/browser/done?result=cancelled"
shoot 07_expired "$cloud/v1/auth/browser/done?result=expired"
shoot 08_invalid "$cloud/v1/auth/browser?provider=google&port=80"
echo "console lines: $(wc -l < "$here/console.txt")"
