#!/usr/bin/env bash
# The hub and the self-hosted helper build without AWS (ADR 0026): a crate
# under tools/aws-free-paths may depend only on crates under those paths
# too, and never on the AWS SDK or the Lambda runtime. Checked in both Rust
# workspaces with `cargo metadata` (all features, every dependency kind,
# transitively). Run by `make check` in cloud/.
#   tools/check_aws_free.sh [repo root]
set -euo pipefail
root=$(cd "${1:-$(dirname "${BASH_SOURCE[0]}")/..}" && pwd)
paths="$root/tools/aws-free-paths"
[[ -f "$paths" ]] || { echo "aws-free: no $paths" >&2; exit 2; }

# AWS-free source prefixes (absolute).
free_json=$(sed -e 's/#.*//' "$paths" | awk -v r="$root/" 'NF {print r $1}' | jq -R . | jq -s .)
aws='^(aws-sdk-.*|aws-config|aws-smithy-.*|aws-runtime.*|aws-types|aws-sigv4|aws-credential-types|lambda_http|lambda_runtime.*|aws_lambda_events)$'

fail=0
for ws in hub cloud; do
  manifest="$root/$ws/Cargo.toml"
  [[ -f "$manifest" ]] || continue
  meta=$(cargo metadata --format-version 1 --all-features --manifest-path "$manifest" --offline 2>/dev/null ||
    cargo metadata --format-version 1 --all-features --manifest-path "$manifest")
  report=$(jq -r --argjson free "$free_json" --arg aws "$aws" '
    def is_free: . as $m | any($free[]; . as $p | $m | startswith($p));
    (.packages | map({key: .id, value: .}) | from_entries) as $pkg
    | (.resolve.nodes | map({key: .id, value: [.deps[].pkg]}) | from_entries) as $deps
    | .packages[]
    | select(.source == null and (.manifest_path | is_free))
    | . as $r
    | {seen: {}, todo: [$r.id]}
    | until(.todo | length == 0;
        .todo[0] as $x | .todo |= .[1:]
        | if .seen[$x] then . else .seen[$x] = true | .todo += ($deps[$x] // []) end)
    | .seen | keys[] | $pkg[.]
    | if .source == null and (.manifest_path | is_free | not) then
        "BAD \($r.name) -> \(.name) (the AWS side)"
      elif (.name | test($aws)) then
        "BAD \($r.name) -> \(.name) (AWS SDK or Lambda)"
      elif .id == $r.id then "ROOT \($r.name)"
      else empty end' <<<"$meta" | sort -u)
  roots=$(grep -c '^ROOT ' <<<"$report" || true)
  if grep -q '^BAD ' <<<"$report"; then
    grep '^BAD ' <<<"$report" | sed "s/^BAD /aws-free ($ws): /" >&2
    fail=1
  fi
  echo "aws-free ($ws): $roots crate(s) checked"
done

if [[ $fail -ne 0 ]]; then
  echo "aws-free check failed: the hub or the helper reaches the AWS side (tools/aws-free-paths, ADR 0026)" >&2
  exit 1
fi
