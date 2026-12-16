#!/usr/bin/env bash
# Serializes a shared resource between concurrent agents/terminals.
#   tools/lock.sh ddb <command…>     # one DynamoDB Local start at a time
# -o: children the command leaves running (DynamoDB Local) must not inherit
# the lock, or it is held until they exit.
set -euo pipefail
name="$1"; shift
exec flock -o "/tmp/camstead-$name.lock" "$@"
