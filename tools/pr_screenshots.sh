#!/usr/bin/env bash
# Screenshots in a pull request's description (AGENTS.md rule 12,
# CONTRIBUTING.md "Pull requests"). GitHub's CLI can't attach pictures, so
# this puts them on the `pr-assets` branch of your own repository (the
# `origin` remote: your fork, or this repository for a maintainer), under
# pr-<number>/, and writes them into the pull request's "Screenshots"
# section. Run it again after a change: it replaces that section.
#
#   tools/pr_screenshots.sh <pr number> [--goldens] [picture ...]
#
#   --goldens  every golden image the branch adds or changes against
#              origin/main, before and after side by side
#   picture    any other PNG, JPEG, GIF or WebP, e.g. a demo-mode capture
#
# Env: PR_ASSETS_REPO  owner/name to hold the pictures (default: origin's)
#
# Demo mode or illustrations only: never a frame from a real camera or a
# picture of a real home (AGENTS.md rule 11). Nothing under a private/
# folder is accepted.
set -euo pipefail

UPSTREAM=Lightning-Studio-Soft/camstead
BRANCH='pr-assets'
MAX_BYTES=$((10 * 1024 * 1024))

usage() { sed -n '9,14p' "$0" >&2; exit 2; }
for tool in gh jq git base64; do
  command -v "$tool" > /dev/null || { echo "error: $tool not found (nix develop)" >&2; exit 1; }
done

[ $# -ge 1 ] || usage
pr=$1; shift
[[ "$pr" =~ ^[0-9]+$ ]] || usage
goldens=false
pictures=()
for arg in "$@"; do
  case "$arg" in
    --goldens) goldens=true ;;
    -*) usage ;;
    *) pictures+=("$arg") ;;
  esac
done
$goldens || [ ${#pictures[@]} -gt 0 ] || usage

ROOT=$(git rev-parse --show-toplevel)
cd "$ROOT"
if [ -z "${PR_ASSETS_REPO:-}" ]; then
  url=$(git remote get-url origin)
  PR_ASSETS_REPO=$(printf '%s\n' "$url" | sed -E 's#^(git@github\.com:|ssh://git@github\.com/|https://github\.com/)##; s#\.git$##')
fi
[[ "$PR_ASSETS_REPO" =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ ]] \
  || { echo "error: can't tell the repository from origin; set PR_ASSETS_REPO=owner/name" >&2; exit 1; }
R=$PR_ASSETS_REPO

body=$(gh pr view "$pr" -R "$UPSTREAM" --json body --jq .body)
work=$(mktemp -d "${TMPDIR:-/tmp}/pr-shots.XXXXXX")
trap 'rm -rf -- "$work"' EXIT

# The branch, made once with no history of its own.
if ! gh api "repos/$R/git/ref/heads/$BRANCH" > /dev/null 2>&1; then
  readme='Pictures for pull requests (tools/pr_screenshots.sh). Demo mode only.'
  blob=$(gh api "repos/$R/git/blobs" -f content="$readme" -f encoding=utf-8 --jq .sha)
  tree=$(jq -n --arg b "$blob" '{tree: [{path: "README.md", mode: "100644", type: "blob", sha: $b}]}' \
    | gh api "repos/$R/git/trees" --input - --jq .sha)
  commit=$(jq -n --arg t "$tree" '{message: "Pictures for pull requests", tree: $t, parents: []}' \
    | gh api "repos/$R/git/commits" --input - --jq .sha)
  gh api "repos/$R/git/refs" -f ref="refs/heads/$BRANCH" -f sha="$commit" > /dev/null
  echo "made $R branch $BRANCH"
fi

# upload <file> <name>: prints the picture's address.
upload() {
  local file=$1 name=$2 dest="pr-$pr/$2" size sha
  case "$name" in *.png|*.jpg|*.jpeg|*.gif|*.webp) ;; *) echo "error: $file: not a picture" >&2; exit 1 ;; esac
  size=$(wc -c < "$file")
  [ "$size" -le "$MAX_BYTES" ] || { echo "error: $file: over 10 MB" >&2; exit 1; }
  base64 -w0 "$file" > "$work/content"
  sha=$(gh api "repos/$R/contents/$dest?ref=$BRANCH" --jq .sha 2> /dev/null || true)
  jq -n --rawfile c "$work/content" --arg m "pr-$pr: $name" --arg b "$BRANCH" --arg s "$sha" \
    '{message: $m, content: $c, branch: $b} + (if $s == "" then {} else {sha: $s} end)' > "$work/put.json"
  gh api -X PUT "repos/$R/contents/$dest" --input "$work/put.json" > /dev/null
  printf 'https://raw.githubusercontent.com/%s/%s/%s\n' "$R" "$BRANCH" "$dest"
}
flat() { printf '%s' "$1" | sed -E 's#^app/test/goldens/##; s#/#-#g'; }

section=""
if $goldens; then
  git fetch -q origin main
  base=$(git merge-base origin/main HEAD)
  mapfile -t changed < <(git diff --name-only --diff-filter=AM "$base" HEAD -- ':(glob)app/test/goldens/**/*.png')
  [ ${#changed[@]} -gt 0 ] || echo "no golden changed against origin/main (committed changes only)" >&2
  for f in "${changed[@]}"; do
    name=$(flat "$f")
    git show "HEAD:$f" > "$work/after.png"
    after=$(upload "$work/after.png" "after-$name")
    if git cat-file -e "$base:$f" 2> /dev/null; then
      git show "$base:$f" > "$work/before.png"
      before=$(upload "$work/before.png" "before-$name")
      section+=$'\n'"**\`$f\`**"$'\n\n'"| Before | After |"$'\n'"|---|---|"$'\n'"| ![before]($before) | ![after]($after) |"$'\n'
    else
      section+=$'\n'"**\`$f\`** (new)"$'\n\n'"![$name]($after)"$'\n'
    fi
    echo "golden: $f"
  done
fi
for p in "${pictures[@]}"; do
  [ -f "$p" ] || { echo "error: $p: no such file" >&2; exit 1; }
  case "/$p" in */private/*) echo "error: $p: pictures under private/ never leave the machine (rule 11)" >&2; exit 1 ;; esac
  name=$(basename "$p")
  address=$(upload "$p" "$name")
  section+=$'\n'"![$name]($address)"$'\n'
  echo "picture: $p"
done

start='<!-- screenshots:start -->'
end='<!-- screenshots:end -->'
if [[ "$body" == *"$start"*"$end"* ]]; then
  new="${body%%"$start"*}$start$section$end${body#*"$end"}"
else
  new="$body"$'\n\n'"## Screenshots"$'\n\n'"$start$section$end"$'\n'
fi
printf '%s\n' "$new" > "$work/body.md"
gh pr edit "$pr" -R "$UPSTREAM" --body-file "$work/body.md" > /dev/null
echo "pull request $pr: Screenshots section updated (pictures on $R, branch $BRANCH)"
