#!/usr/bin/env bash
# Serializes a shared resource between concurrent agents/terminals.
#   tool/lock.sh gradle fvm flutter build apk   # one Android build at a time
#   tool/lock.sh emulator flutter drive ...     # one e2e/screenshot run at a time
# -o: children left running (Gradle daemons) don't inherit the lock.
set -euo pipefail
name="$1"; shift
exec flock -o "/tmp/camstead-$name.lock" "$@"
