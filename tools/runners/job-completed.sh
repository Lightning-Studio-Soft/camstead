#!/usr/bin/env bash
# The self-hosted Linux and macOS runners' job-completed hook
# (ACTIONS_RUNNER_HOOK_JOB_COMPLETED in the runner's .env; a copy lives beside
# the runner): empties the job's checkout and temp folder so nothing of one job
# is left for the next. (agent-notes/cloud-and-release.md "Self-hosted runners")
set -u
work=$(dirname "${RUNNER_WORKSPACE:-/nonexistent/x}")
ws=${GITHUB_WORKSPACE:-}
case "$ws" in
  "$work"/?*)
    chmod -R u+w "$ws" 2>/dev/null
    find "$ws" -mindepth 1 -maxdepth 1 -exec rm -rf {} +
    echo "cleaned $ws" ;;
  *) echo "not cleaning unexpected workspace '$ws'" ;;
esac
[ -n "${RUNNER_TEMP:-}" ] && find "$RUNNER_TEMP" -mindepth 1 -maxdepth 1 -exec rm -rf {} + 2>/dev/null
exit 0
