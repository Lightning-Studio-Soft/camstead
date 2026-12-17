#!/usr/bin/env bash
# The history that goes public (ADR 0026), built in a fresh clone and never
# in this checkout: every author and committer becomes PUBLIC_AUTHOR, and
# every commit passes the privacy check (tools/scan_history.sh). Nothing is
# pushed.
#   nix develop .#rust -c tools/publish_history.sh <empty out dir>
#
# Env:
#   REF                 branch to publish (default: main)
#   PUBLIC_AUTHOR       author and committer of every commit (required): the
#                       maintainer's own GitHub user, through its
#                       users.noreply.github.com address
#   STRIP_SESSION_LINKS 1 drops the `Claude-Session:` lines from commit
#                       messages (links to private agent sessions)
#   DENYLIST_SCRUB      1 replaces every literal entry in DENYLIST with
#                       `<redacted>` across historical blobs and messages
#   REPLACE_TEXT        optional git-filter-repo `--replace-text` rules file
#   DENYLIST, CAM_ENV   as tools/privacy_check.sh (defaults: .privacy-denylist
#                       here, ~/.config/camstead/cam.env); required unless
#                       ALLOW_NO_DENYLIST=1 / ALLOW_NO_CAM_ENV=1
set -euo pipefail

die() { echo "publish: $*" >&2; exit 2; }
for c in git git-filter-repo realpath; do command -v "$c" >/dev/null || die "missing $c: run it inside nix develop .#rust"; done

src=$(git -C "$(dirname "${BASH_SOURCE[0]}")" rev-parse --show-toplevel)
out=${1:?usage: tools/publish_history.sh <out dir>}
mkdir -p "$out"
out=$(cd "$out" && pwd)
case "$out" in /tmp | /tmp/*) die "use a folder on disk, not /tmp (a small shared tmpfs)" ;; esac
[[ -z "$(ls -A "$out")" ]] || die "$out is not empty"

ref=${REF:-main}
author="${PUBLIC_AUTHOR:?set PUBLIC_AUTHOR to the maintainer GitHub user, as Name <email>}"
denylist=${DENYLIST:-$src/.privacy-denylist}
cam_env=${CAM_ENV:-$HOME/.config/camstead/cam.env}
if [[ ! -f "$denylist" ]]; then
  [[ "${ALLOW_NO_DENYLIST:-}" == 1 ]] || die "no denylist at $denylist (DENYLIST=…, or ALLOW_NO_DENYLIST=1)"
  echo "publish: WARNING: no denylist; the history is checked without it" >&2
fi
if [[ ! -f "$cam_env" ]]; then
  [[ "${ALLOW_NO_CAM_ENV:-}" == 1 ]] || die "no $cam_env (CAM_ENV=…, or ALLOW_NO_CAM_ENV=1)"
  echo "publish: WARNING: no cam.env; the camera password is not checked" >&2
fi
export PRIVACY_DENYLIST=$denylist PRIVACY_CAM_ENV=$cam_env

repo=$out/repo
work=$out/.work
mkdir -p "$work"
git clone -q --no-local --no-tags --single-branch --branch "$ref" "$src" "$repo"

# Every address that ever authored or committed becomes the publisher.
git -C "$repo" log --format='%ae%n%ce' | sort -u |
  while read -r email; do echo "$author <$email>"; done >"$work/mailmap"
args=(--quiet --force --mailmap "$work/mailmap" --replace-refs delete-no-add)
if [[ "${DENYLIST_SCRUB:-}" == 1 && -f "$denylist" ]]; then
  while IFS= read -r line; do
    [[ -n "$line" && "$line" != \#* ]] && printf 'literal:%s==><redacted>\n' "$line"
  done <"$denylist" >"$work/replace-denylist.txt"
  [[ -s "$work/replace-denylist.txt" ]] && args+=(--replace-text "$work/replace-denylist.txt")
fi
if [[ -n "${REPLACE_TEXT:-}" ]]; then
  args+=(--replace-text "$(realpath "$REPLACE_TEXT")")
fi
if [[ "${STRIP_SESSION_LINKS:-}" == 1 ]]; then
  args+=(--message-callback 'return b"\n".join(l for l in message.split(b"\n") if not l.startswith(b"Claude-Session:"))')
fi
# filter-repo also drops the clone's `origin`: nothing here can push.
(cd "$repo" && git filter-repo "${args[@]}" && rm -rf .git/filter-repo)

echo "publish: $(git -C "$repo" rev-list --count HEAD) commits, $(git -C "$repo" ls-files | wc -l) files, authors:"
git -C "$repo" log --format='  %an <%ae>' | sort -u
"$src/tools/scan_history.sh" "$repo" "$src/tools/privacy_check.sh" "$work/scan"
echo "publish: ready in $repo (nothing was pushed)"
