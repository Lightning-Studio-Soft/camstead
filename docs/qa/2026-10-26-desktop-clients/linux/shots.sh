#!/usr/bin/env bash
# Runs an integration journey on the Linux desktop app headless
# (headless.sh: Xvfb, a D-Bus session, GNOME Keyring, a home of its own)
# and saves the X screen each time the journey prints "CAMSTEAD_SHOT
# <name>" (integration_test/support.dart). CAMSTEAD_RESULT lines go to
# <out>/results.txt. From app/, inside `nix develop ..#desktop`:
#   ../docs/qa/2026-10-26-desktop-clients/linux/shots.sh <out dir> [journey] [flutter test args…]
# The journey defaults to integration_test/desktop_shots_test.dart; demo
# mode or test patterns only (root AGENTS.md rule 11).
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
out=${1:?an out dir}
target=${2:-integration_test/desktop_shots_test.dart}
shift $(( $# >= 2 ? 2 : 1 ))
case $target in
  integration_test/*_test.dart) ;;
  *) echo "one integration_test/*_test.dart file, not $target" >&2; exit 2 ;;
esac
mkdir -p "$out"
out=$(cd "$out" && pwd)
: > "$out/results.txt"
inner=$(mktemp)
trap 'rm -f "$inner"' EXIT
cat > "$inner" <<'EOF'
out=$1; target=$2; shift 2
fvm flutter test "$target" -d linux --dart-define-from-file=env/local.json "$@" 2>&1 |
  while IFS= read -r line; do
    printf '%s\n' "$line"
    case "$line" in
      *CAMSTEAD_SHOT*)
        name="${line##*CAMSTEAD_SHOT }"
        name="${name//[^A-Za-z0-9_.-]/}"
        import -window root "$out/$name.png" < /dev/null
        ;;
      *CAMSTEAD_RESULT*) printf '%s\n' "${line##*CAMSTEAD_RESULT }" >> "$out/results.txt" ;;
    esac
  done
exit "${PIPESTATUS[0]}"
EOF
"$here/headless.sh" "${SHOT_HOME:-build/qa-home}" bash "$inner" "$out" "$target" "$@"
