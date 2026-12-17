#!/usr/bin/env bash
# Tests tools/ci/dco.sh in a throwaway repository: a pull request's range, the
# merge queue's form (the pull request's head, not the queue's base), merge
# commits, and a range that doesn't resolve.
set -euo pipefail
script="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/dco.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
git init -q -b main .
export GIT_AUTHOR_NAME=Tester GIT_AUTHOR_EMAIL=tester@example.com GIT_COMMITTER_NAME=Tester GIT_COMMITTER_EMAIL=tester@example.com
c() { git commit -q --allow-empty -m "$1" ${2:+-m "$2"}; git rev-parse HEAD; }
so="Signed-off-by: Tester <tester@example.com>"
base=$(c "base")
git switch -q -c pr
signed1=$(c "feat: one" "$so")
signed2=$(c "fix: two" "$so")
git switch -q main
main2=$(c "docs: on main, no sign-off")
# The queue's commit: a squash of the pull request on top of main, whose
# message is the pull request's description (no sign-off of its own).
queue=$(c "feat: one and two (#7)" "The description.")
git switch -q pr
git merge -q --no-edit main -m "Merge main" > /dev/null # a merge commit, no sign-off
pr_head=$(git rev-parse HEAD)
unsigned=$(c "chore: three")
fail=0
expect() { # name, want (pass|fail), args…
  local name=$1 want=$2 got
  shift 2
  if bash "$script" "$@" > out.txt 2>&1; then got=pass; else got=fail; fi
  if [ "$got" = "$want" ]; then echo "ok   $name"; else echo "FAIL $name: want $want, got $got"; cat out.txt; fail=1; fi
}
expect "signed pull request (base: main's tip), merge commit skipped" pass "$queue..$pr_head"
expect "merge queue form: the PR's head, not the queue's base" pass "$pr_head" --not "$queue"
expect "the queue's own squash commit would fail" fail "$main2..$queue"
expect "an unsigned commit" fail "$base..$unsigned"
expect "merge queue form, unsigned" fail "$unsigned" --not "$queue"
expect "a range that doesn't resolve" fail "$base..0000000000000000000000000000000000000001"
grep -q "chore: three" <(bash "$script" "$base..$unsigned" 2>&1 || true) && echo "ok   names the commit" || { echo "FAIL names the commit"; fail=1; }
[ "$fail" = 0 ] && echo "dco_test: all passed"
exit "$fail"
