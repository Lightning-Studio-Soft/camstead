#!/usr/bin/env bash
# Build a clean single-commit snapshot repository of REF (default: main) with
# zero prior commit history, authored by PUBLIC_AUTHOR, and verify it
# with tools/privacy_check.sh and tools/scan_history.sh.
#
#   nix develop .#rust -c tools/publish_fresh.sh <empty out dir>
#
# Env:
#   REF            git ref to export (default: main)
#   PUBLIC_AUTHOR  author/committer "Name <email>" (required): the maintainer's
#                  own GitHub user, through its users.noreply.github.com address
#   COMMIT_MESSAGE commit subject (default: "Initial open-source release")
#   DENYLIST, CAM_ENV, ALLOW_NO_DENYLIST, ALLOW_NO_CAM_ENV:
#                  forwarded to tools/privacy_check.sh
set -euo pipefail

die() { echo "publish-fresh: $*" >&2; exit 2; }
for c in git tar; do command -v "$c" >/dev/null || die "missing $c"; done

src=$(git -C "$(dirname "${BASH_SOURCE[0]}")" rev-parse --show-toplevel)
out=${1:?usage: tools/publish_fresh.sh <empty out dir>}
mkdir -p "$out"
out=$(cd "$out" && pwd)
case "$out" in /tmp | /tmp/*) die "use a folder on disk, not /tmp (small shared tmpfs)" ;; esac
[[ -z "$(ls -A "$out")" ]] || die "$out is not empty"

ref=${REF:-main}
author="${PUBLIC_AUTHOR:?set PUBLIC_AUTHOR to the maintainer GitHub user, as Name <email>}"
author_name=${author% <*}
author_email=${author#*<}
author_email=${author_email%>}
msg=${COMMIT_MESSAGE:-Initial open-source release}

denylist=${DENYLIST:-$src/.privacy-denylist}
cam_env=${CAM_ENV:-$HOME/.config/camstead/cam.env}
if [[ ! -f "$denylist" ]]; then
  [[ "${ALLOW_NO_DENYLIST:-}" == 1 ]] || die "no denylist at $denylist (DENYLIST=…, or ALLOW_NO_DENYLIST=1)"
  echo "publish-fresh: WARNING: no denylist; checking without it" >&2
fi
if [[ ! -f "$cam_env" ]]; then
  [[ "${ALLOW_NO_CAM_ENV:-}" == 1 ]] || die "no $cam_env (CAM_ENV=…, or ALLOW_NO_CAM_ENV=1)"
  echo "publish-fresh: WARNING: no cam.env; camera password not checked" >&2
fi
export PRIVACY_DENYLIST=$denylist PRIVACY_CAM_ENV=$cam_env

repo=$out/repo
work=$out/.work
mkdir -p "$repo" "$work"

git -C "$src" archive "$ref" | tar -x -C "$repo"
git -C "$repo" init -q -b main
git -C "$repo" config user.name "$author_name"
git -C "$repo" config user.email "$author_email"
git -C "$repo" add -A
GIT_AUTHOR_NAME="$author_name" \
GIT_AUTHOR_EMAIL="$author_email" \
GIT_COMMITTER_NAME="$author_name" \
GIT_COMMITTER_EMAIL="$author_email" \
  git -C "$repo" commit -q -m "$msg" -m "Signed-off-by: $author"

echo "publish-fresh: $(git -C "$repo" rev-list --count HEAD) commit, $(git -C "$repo" ls-files | wc -l) files, author:"
git -C "$repo" log --format='  %an <%ae>'
"$src/tools/scan_history.sh" "$repo" "$src/tools/privacy_check.sh" "$work/scan"
rm -rf "$work"
echo "publish-fresh: ready in $repo (nothing was pushed)"
