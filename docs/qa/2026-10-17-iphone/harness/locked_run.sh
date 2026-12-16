#!/usr/bin/env bash
# Runs one job on the Mac under nohup while holding the camera lock here:
#   CAM_USER=… CAM_PASS=… locked_run.sh <name> <command on the Mac, run in private/> [args…]
# Once the lock is held, checks the iPhone is unlocked (exit 75 if not),
# then waits for the job to end (the lock is held that long), and prints
# its exit code and the end of its log. The camera's login (CAM_USER,
# default admin; CAM_PASS, default empty: the factory login) goes to the
# Mac on ssh's stdin and reaches the job in its environment, never on a
# command line; agents source ~/.config/camstead/cam.env first.
set -uo pipefail
name=$1; shift
MAC=${MAC:?set MAC=user@mac-host}
UDID=${UDID:?the iPhone UDID, from xcrun devicectl list devices}
P='~/dev/camstead/docs/qa/2026-10-17-iphone/private'
args=$(printf '%q ' "$@")
exec "$HOME"/dev/camstead/app/tool/lock.sh camera ssh -o BatchMode=yes -o ServerAliveInterval=30 "$MAC" "
  IFS= read -r CAM_USER; IFS= read -r CAM_PASS; export CAM_USER CAM_PASS
  cd $P || exit 1
  echo \"camera lock held at \$(date +%T)\"
  if xcrun devicectl device info lockState --device $UDID 2>&1 | grep -q 'passcodeRequired: true'; then
    echo \"PHONE LOCKED at \$(date +%T): $name not started\"; exit 75
  fi
  echo \"phone unlocked at \$(date +%T)\"
  rm -f $name.exit
  nohup $args > $name.log 2>&1 < /dev/null &
  echo \$! > $name.pid
  echo \"started $name (pid \$(cat $name.pid)) at \$(date +%T)\"
  while kill -0 \$(cat $name.pid) 2>/dev/null; do sleep 5; done
  echo \"ended at \$(date +%T), exit \$(cat $name.exit 2>/dev/null || echo none)\"
  grep -E 'CAMSTEAD_RESULT|All tests passed|Some tests failed|tests? failed|EXCEPTION|Expected:|Actual:|timed out|ALLOW_|ALERT_SEEN|Error|error:|camera |pairing link' $name.log | grep -v '^flutter: CAMSTEAD_RESULT' | tail -40
" < <(printf '%s\n%s\n' "${CAM_USER:-admin}" "${CAM_PASS-}")
