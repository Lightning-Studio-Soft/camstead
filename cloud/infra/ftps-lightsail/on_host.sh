#!/usr/bin/env bash
# Runs a shell command as root on an environment's Lightsail FTPS host over
# SSH and prints its output. AWS_PROFILE and AWS_REGION come from the caller.
#   infra/ftps-lightsail/on_host.sh <env> <ssh key> <known_hosts> <command…>
#   e.g. (make ftps-run ENV=prod CMD='journalctl -u camstead-ftps -n 50 --no-pager')
set -euo pipefail
export AWS_PAGER=""
env="$1"; key="$2"; known="$3"; shift 3
cmd="$*"
here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=ssh.sh
source "$here/ssh.sh"
ssh "${SSH_OPTS[@]}" "ubuntu@$host" "sudo sh -c $(printf '%q' "$cmd")"
