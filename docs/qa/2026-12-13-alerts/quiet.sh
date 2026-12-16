#!/bin/zsh -l
# quiet.sh door|yard ...: sleeps until the hub would alert on that camera again.
case $1 in door) port=18690 ;; yard) port=18680 ;; esac
last=$(cat ~/camstead-qa/qa/run/last_ev_$port 2>/dev/null || echo 0)
wait=$((last + 125 - $(date +%s)))
[ $wait -gt 0 ] && { echo "waiting ${wait}s of quiet"; sleep $wait; }
