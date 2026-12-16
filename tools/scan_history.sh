#!/usr/bin/env bash
# Runs the privacy check over every commit of a repository's history: the
# files each commit adds or changes (so every version of every file is
# checked once), plus each commit's author, committer and message against
# the camera password and the denylist. For the repository before it goes
# public (ADR 0026; tools/publish_history.sh). Prints no private value.
#   tools/scan_history.sh <repo> <privacy_check.sh> <work dir>
# Env: PRIVACY_DENYLIST, PRIVACY_CAM_ENV (as tools/privacy_check.sh).
set -euo pipefail
repo=$(cd "$1" && pwd)
check=$(realpath "$2")
work=$3
mkdir -p "$work"
work=$(cd "$work" && pwd)

patterns=()
if [[ -f "${PRIVACY_CAM_ENV:-}" ]]; then
  pw=$(sed -n 's/^CAM_PASS=//p' "$PRIVACY_CAM_ENV" | head -1)
  [[ -n "$pw" ]] && patterns+=("$pw")
fi
if [[ -f "${PRIVACY_DENYLIST:-}" ]]; then
  while IFS= read -r line; do
    [[ -n "$line" && "$line" != \#* ]] && patterns+=("$line")
  done <"$PRIVACY_DENYLIST"
fi

fail=0
commits=0
files=0
while read -r c; do
  commits=$((commits + 1))
  short=$(git -C "$repo" rev-parse --short "$c")
  # Who and what the commit says.
  meta=$(git -C "$repo" log -1 --format='%an <%ae>%n%cn <%ce>%n%B' "$c")
  for p in "${patterns[@]}"; do
    if [[ "$meta" == *"$p"* ]]; then
      echo "scan: commit $short: author, committer or message holds a private value (not shown)" >&2
      fail=1
      break
    fi
  done
  if grep -qE 'AKIA[0-9A-Z]{16}|-----BEGIN [A-Z ]*PRIVATE KEY-----' <<<"$meta"; then
    echo "scan: commit $short: message looks like it holds a key" >&2
    fail=1
  fi
  # The files it adds or changes, as they are in that commit.
  list="$work/$short.list"
  git -C "$repo" -c core.quotePath=false diff-tree --root --no-commit-id -r --name-only --diff-filter=d "$c" >"$list"
  [[ -s "$list" ]] || continue
  files=$((files + $(wc -l <"$list")))
  tree="$work/$short"
  mkdir -p "$tree"
  tr '\n' '\0' <"$list" |
    xargs -0 bash -c 'git -C "$1" archive "$2" -- "${@:4}" | tar -x -C "$3"' _ "$repo" "$c" "$tree"
  if ! out=$("$check" --files "$tree" <"$list" 2>&1); then
    echo "scan: commit $short:" >&2
    echo "$out" | grep -v '^privacy check failed' | sed 's/^/  /' >&2
    fail=1
  fi
  rm -rf "$tree" "$list"
done < <(git -C "$repo" rev-list --reverse HEAD)

if [[ $fail -ne 0 ]]; then
  echo "scan: FAILED: the history above can't go public" >&2
  exit 1
fi
echo "scan: $commits commit(s), $files file version(s), metadata and messages: OK"
