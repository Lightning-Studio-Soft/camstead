#!/usr/bin/env bash
# Every commit in a range carries a Developer Certificate of Origin sign-off
# (`git commit -s` -> `Signed-off-by: Name <email>`; CONTRIBUTING.md, ADR 0105).
#
#   tools/ci/dco.sh <git rev-list arguments…>
#     tools/ci/dco.sh "$BASE_SHA..$HEAD_SHA"            a pull request's commits
#     tools/ci/dco.sh "$PR_HEAD" --not "$QUEUE_BASE"     the merge queue: the queued pull request's
#
# Merge commits are skipped (a branch that merged main in). Tested by
# tools/ci/dco_test.sh.
set -euo pipefail
[ $# -gt 0 ] || { echo "usage: tools/ci/dco.sh <git rev-list arguments…>" >&2; exit 2; }

# A bad range fails here, not as "0 commits OK".
shas=$(git rev-list --no-merges "$@")
missing=0
count=0
while IFS= read -r sha; do
  [ -n "$sha" ] || continue
  count=$((count + 1))
  if ! git show -s --format='%B' "$sha" | grep -Eq '^Signed-off-by: [^<]+ <[^>@]+@[^>]+>$'; then
    echo "::error::Commit $sha ($(git show -s --format='%s' "$sha")) is missing a valid 'Signed-off-by: Name <email>' trailer."
    missing=1
  fi
done <<< "$shas"

if [ "$missing" -ne 0 ]; then
  echo ""
  echo "Every commit must be signed off under the Developer Certificate of Origin (CONTRIBUTING.md)."
  echo "Fix a single commit with:  git commit --amend -s && git push --force-with-lease"
  echo "Or rebase a branch with:   git rebase --signoff origin/main && git push --force-with-lease"
  exit 1
fi
echo "DCO sign-off OK ($count commits)"
