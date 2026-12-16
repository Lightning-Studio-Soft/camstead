#!/usr/bin/env bash
# Blocks private data from entering git. Runs as the pre-commit hook
# (tools/hooks/pre-commit) and by hand: `tools/privacy_check.sh --all`
# checks every file git would commit, not just the staged ones.
#
# What it refuses:
#   - paths that are private by nature (hub data, databases, keys, recordings,
#     docs/qa/**/private/, env files, Firebase configs)
#   - the camera password (read from ~/.config/camstead/cam.env, never printed)
#   - any string listed in .privacy-denylist (gitignored; one per line:
#     serial numbers, public IPs, MACs, emails…)
#   - private keys, AWS keys, service-account JSON (test fixtures allowlisted)
#   - images outside the places that hold generated/demo art
#
# `--files <dir>` checks the paths listed on stdin (one per line, relative
# to <dir>) without git: tools/scan_history.sh runs it on every commit
# of the public history. PRIVACY_DENYLIST and PRIVACY_CAM_ENV point at the
# denylist and cam.env elsewhere (defaults: .privacy-denylist here and
# ~/.config/camstead/cam.env).
set -euo pipefail
mode=${1:-}
abs() { [[ -n "$1" && -e "$1" ]] && realpath "$1" || echo "$1"; }
denylist=$(abs "${PRIVACY_DENYLIST:-}")
cam_env=$(abs "${PRIVACY_CAM_ENV:-$HOME/.config/camstead/cam.env}")

if [[ "$mode" == "--files" ]]; then
  cd "${2:?--files needs a directory}"
  mapfile -t files
else
  cd "$(git rev-parse --show-toplevel)"
  if [[ "$mode" == "--all" ]]; then
    mapfile -t files < <(git ls-files --cached --others --exclude-standard)
  else
    mapfile -t files < <(git diff --cached --name-only --diff-filter=ACMR)
  fi
fi
denylist=${denylist:-.privacy-denylist}
# A worktree has none of the gitignored files: use the main checkout's denylist.
if [[ ! -f "$denylist" && "$mode" != "--files" ]]; then
  main=$(dirname "$(git rev-parse --path-format=absolute --git-common-dir)")
  [[ -f "$main/.privacy-denylist" ]] && denylist=$main/.privacy-denylist
fi
[[ ${#files[@]} -eq 0 ]] && exit 0

fail=0
complain() { echo "privacy check: $*" >&2; fail=1; }

for f in "${files[@]}"; do
  case "$f" in
    # Synthetic, not a recording: ffmpeg's testsrc2, the picture the fake
    # Ring cloud sends (ADR 0061). Only this exact file.
    hub/crates/camstead-ring/src/fake/testsrc.h264) ;;
    # The same, for the keyframe decoder's tests (ADR 0106): testsrc2 in
    # H.264 and H.265, a few KB each. Only these exact files.
    hub/crates/camstead-picture/tests/fixtures/testsrc2-160x90-high.h264) ;;
    hub/crates/camstead-picture/tests/fixtures/testsrc2-160x90-full-bt709.h264) ;;
    hub/crates/camstead-picture/tests/fixtures/testsrc2-64x64.h265) ;;
    */.data/*|.data/*|*/data/hub.db|*.db|*.db-wal|*.db-shm|private/*|*/private/*|*.pk8|*.p8|*cam.env|.env|*.env|*google-services.json|*GoogleService-Info.plist|*.h264|*.h265|*.hevc)
      complain "$f is private by nature (data, keys, recordings, env, private/)";;
  esac
  case "$f" in
    # docs/media: the README's demo-mode video (docs/media/make_media.sh).
    *.mp4) [[ "$f" == app/assets/demo/* || "$f" == docs/media/* ]] || complain "$f: recordings only belong in app/assets/demo (synthetic) or docs/media (demo mode)";;
  esac
  case "${f,,}" in
    *.png|*.jpg|*.jpeg|*.webp|*.gif|*.heic)
      case "$f" in
        app/assets/*|app/test/goldens/*|app/android/app/src/main/res/*|app/ios/Runner/Assets.xcassets/*|app/web/*|docs/qa/*) ;;
        hub/crates/camstead-hub/examples/demo/*) ;;  # copies of app/assets/demo (make web-assets)
        # The README's pictures and GIF, from demo mode (docs/media/make_media.sh).
        docs/media/*) ;;
        # Public-domain (CC0) street and beach photos for the local AI tests (ADR 0113).
        hub/crates/camstead-ai/tests/fixtures/*.jpg) ;;
        # The computers' app icon (ADR 0109, app/tool/desktop_icon.sh).
        app/macos/Runner/Assets.xcassets/AppIcon.appiconset/*|app/linux/runner/resources/app_icon.png) ;;
        *) complain "$f: images go in app/assets, goldens, docs/qa or docs/media (demo imagery only)";;
      esac;;
  esac
done

# Content checks on text files.
patterns=()
if [[ -f "$cam_env" ]]; then
  pw=$(sed -n 's/^CAM_PASS=//p' "$cam_env" | head -1)
  [[ -n "$pw" ]] && patterns+=("$pw")
fi
if [[ -f "$denylist" ]]; then
  while IFS= read -r line; do
    [[ -n "$line" && "$line" != \#* ]] && patterns+=("$line")
  done < "$denylist"
fi

for f in "${files[@]}"; do
  [[ -f "$f" ]] || continue
  if [[ "$mode" == "" && "$(git ls-files --cached -- "$f")" == "" ]]; then continue; fi
  grep -Iq . "$f" 2>/dev/null || continue   # skip binary files
  for p in "${patterns[@]}"; do
    if grep -qF -- "$p" "$f"; then
      complain "$f contains a private value (from cam.env or .privacy-denylist; not shown)"
      break
    fi
  done
  case "$f" in
    app/test/fixtures/tls/*) ;;  # generated test certificate for pinning tests
    *)
      # -z: the whole file as one record, so a PEM key (a line break after
      # its header) matches too, not only a one-line escaped one.
      if grep -qzE -- '-----BEGIN ((EC|RSA|OPENSSH|DSA|ENCRYPTED) )?PRIVATE KEY-----[A-Za-z0-9+/=[:space:]\\n]{40,}' "$f" \
         || grep -qE 'AKIA[0-9A-Z]{16}' "$f" \
         || grep -qE '(sk|rk)_(live|test)_[0-9A-Za-z]{24,}|whsec_[0-9A-Za-z]{24,}' "$f" \
         || grep -qE '"private_key"[[:space:]]*:[[:space:]]*"-----BEGIN' "$f"; then
        complain "$f looks like it contains a key or credential"
      fi;;
  esac
done

if [[ $fail -ne 0 ]]; then
  echo "privacy check failed: fix the files above (or move real-camera material to docs/qa/**/private/)." >&2
  exit 1
fi
echo "privacy check: ${#files[@]} file(s) OK"
