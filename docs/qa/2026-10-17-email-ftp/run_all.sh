#!/usr/bin/env bash
# Both camera checks in one session, from the repo root in `nix develop .#rust`
# (README here), holding the shared camera lock:
#   app/tool/lock.sh camera docs/qa/2026-10-17-email-ftp/run_all.sh <camera host> <sink address> [wait s]
# 1. email_ftp_probe through the driver alone (saves before-*.json in
#    private/probe, sets, tests, puts back, compares);
# 2. hub_api_qa.sh through a fresh hub's API (out: hub_api/).
# The sinks must be running on the Mac (mac_sinks.sh start).
set -uo pipefail
HOST=${1:?camera host}
SINK=${2:?the sink address (the Mac running mac_sinks.sh)}
WAIT=${3:-0}
ROOT=$(git rev-parse --show-toplevel)
QA=$ROOT/docs/qa/2026-10-17-email-ftp
mkdir -p "$QA/private/probe"
"$ROOT/hub/target/debug/examples/email_ftp_probe" "$HOST" "$QA/private/probe" --sink "$SINK" | tee "$QA/probe.txt"
probe=${PIPESTATUS[0]}
"$QA/hub_api_qa.sh" "$QA/hub_api" "$HOST" "$SINK" "$WAIT"
api=$?
echo "probe exit $probe, hub API exit $api"
[ "$probe" = 0 ] && [ "$api" = 0 ]
