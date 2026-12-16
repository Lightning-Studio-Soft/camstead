#!/usr/bin/env bash
# On the Linux machine: holds the camera lock while one journey runs on the
# Mac's Simulator (sim_journey.sh, started with nohup there, so a dropped
# SSH connection can't leave it running unlocked), and waits for its exit.
#   CAM_USER=… CAM_PASS=… locked_sim.sh <name> <integration_test/…dart> [flutter test args…]
# The camera's login (CAM_USER, default admin; CAM_PASS, default empty: the
# factory login) goes to the Mac on ssh's stdin, never on a command line;
# agents source ~/.config/camstead/cam.env first (root AGENTS.md, "Owner's
# camera").
# Don't kill this while it waits: the lock is in its flock process (root
# AGENTS.md, Traps); stop the journey on the Mac first.
set -uo pipefail
export CAM_USER=${CAM_USER:-admin} CAM_PASS=${CAM_PASS-}
name=$1 target=${2:-}
# One journey file, never a folder (sim_journey.sh checks again on the Mac).
here=$(cd "$(dirname "$0")" && pwd)
if [[ $name == *[^A-Za-z0-9_.-]* || $target != integration_test/*_test.dart || ! -f $here/../../../../app/$target ]]; then
  echo "refused: name '$name', target '$target' (one integration_test/*_test.dart file)" >&2
  exit 64
fi
mac=${MAC:?set MAC=user@mac-host}
P='~/dev/camstead/docs/qa/2026-10-17-ios-sim/private'
args=$(printf ' %q' "$@")
exec "$HOME"/dev/camstead/app/tool/lock.sh camera bash -c "
  printf '%s\n%s\n' \"\$CAM_USER\" \"\$CAM_PASS\" | ssh -o BatchMode=yes $mac 'IFS= read -r u; IFS= read -r p; rm -f $P/$name.exit; CAM_USER=\$u CAM_PASS=\$p nohup zsh ~/dev/camstead/docs/qa/2026-10-17-ios-sim/harness/sim_journey.sh$args > /dev/null 2>&1 < /dev/null &'
  until ssh -o BatchMode=yes -o ConnectTimeout=10 $mac 'test -f $P/$name.exit'; do sleep 15; done
  rc=\$(ssh -o BatchMode=yes $mac 'cat $P/$name.exit')
  echo \"$name exit \$rc\"
  exit \$rc"
