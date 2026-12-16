# shellcheck shell=bash disable=SC2016
# (SC2016: the .command's lines are written with their $ for the Mac.)
# Sourced by release.sh (here) and app/release/desktop.sh: runs a step on
# the build Mac in one of two sessions (README.md here, "Signing on the
# Mac"). Needs MAC, MAC_DIR (from the Mac's home), the SSH array, quiet and
# log from the script that sources it.
#
#   mac_ssh <command>          over SSH. The login keychain is locked there
#                              ("User interaction is not allowed") unless the
#                              owner ran `security unlock-keychain` in it.
#   mac_gui <name> <command>   in the owner's logged-in session, where the
#                              keychain is unlocked: writes
#                              MAC_DIR/gui/<name>.command and opens it with
#                              `open -a Terminal` (a Terminal window on the
#                              owner's screen while it runs). The file runs
#                              <command> in bash, logs to <name>.log, writes
#                              its exit code to <name>.exit, then closes its
#                              own window once its shell has ended (Terminal
#                              closes its own windows without asking for
#                              Automation consent; a process started over
#                              SSH would have to ask) and writes how many
#                              are left to <name>.closed (what it saw:
#                              <name>.closer.log). Here: waits for
#                              <name>.exit, printing the log as it grows; on
#                              an exit code other than 0, prints the log's
#                              tail and returns that code.
#
# MAC_GUI_TIMEOUT  seconds mac_gui waits for <name>.exit (default 7200)
# MAC_GUI_POLL     seconds between its looks at the log (default 10)

mac_ssh() {
  "${SSH[@]}" "$MAC" "$1" 2>&1 | quiet
}

# The window closer the .command files start (written once per run).
_mac_gui_closer() {
  cat <<'EOF'
#!/bin/bash
# close_window.sh <name>: closes this session's Terminal windows whose title
# names <name>.command and prints how many are left (0), what it saw on
# stderr. Started by <name>.command after it wrote <name>.exit
# (hub/release/mac_session.sh).
sleep 2
osascript - "$1.command" <<'OSA'
on run argv
  set t to item 1 of argv
  tell application "Terminal"
    repeat with w in (every window whose name contains t)
      try
        log "before: busy " & (busy of selected tab of w) & ", processes " & (processes of selected tab of w as string)
      end try
    end repeat
    repeat 3 times
      if (count of (every window whose name contains t)) is 0 then exit repeat
      close (every window whose name contains t)
      delay 2
    end repeat
    return count of (every window whose name contains t)
  end tell
end run
OSA
EOF
}

mac_gui() {
  local name=$1 cmd=$2
  local dir=$MAC_DIR/gui timeout=${MAC_GUI_TIMEOUT:-7200} poll=${MAC_GUI_POLL:-10}
  local tmp
  tmp=$(mktemp -d)
  {
    printf '#!/bin/bash\n'
    printf '# Camstead release, %s: opened over SSH in the owner'"'"'s session, where\n' "$name"
    printf '# the login keychain is unlocked (hub/release/mac_session.sh). It closes\n'
    printf '# its own window when it is done.\n'
    printf 'd="$HOME"/%q\n' "$dir"
    printf 'n=%q\n' "$name"
    # A subshell: an `exit` in <command> still leaves the exit code and
    # the window's close to the lines after it.
    printf '(\n  echo "== $(date "+%%F %%T") $n, in the owner'"'"'s session"\n  %s\n) > "$d/$n.log" 2>&1 < /dev/null\n' "$cmd"
    # The closer in a session of its own (setsid, no terminal): a process
    # still on the window's tty would make Terminal keep it open and ask.
    cat <<'EOF'
echo $? > "$d/$n.exit.part" && mv "$d/$n.exit.part" "$d/$n.exit"
perl -MPOSIX -e 'POSIX::setsid(); exec @ARGV' bash "$d/close_window.sh" "$n" > "$d/$n.closed" 2> "$d/$n.closer.log" < /dev/null &
exit 0
EOF
  } > "$tmp/$name.command"
  _mac_gui_closer > "$tmp/close_window.sh"
  mac_ssh "mkdir -p $dir && rm -f $dir/$name.log $dir/$name.exit $dir/$name.closed $dir/$name.closer.log"
  scp -q -o BatchMode=yes "$tmp/$name.command" "$tmp/close_window.sh" "$MAC:$dir/" 2>&1 | quiet
  rm -rf "$tmp"
  log "$name: opening a Terminal window in the owner's session on $MAC (it closes itself)"
  mac_ssh "chmod 755 $dir/$name.command && open -a Terminal \"\$HOME/$dir/$name.command\""

  local off=0 size code state t0=$SECONDS misses=0
  while :; do
    sleep "$poll"
    # "<exit code, or running> <log size>"; anything else (SSH failed) is
    # a miss. (`echo -` prints an empty line in the Mac's zsh.)
    state=$("${SSH[@]}" "$MAC" "cat $dir/$name.exit 2> /dev/null || echo running; wc -c < $dir/$name.log 2> /dev/null || echo 0" 2> /dev/null | tr '\n' ' ') || true
    read -r code size _ <<< "$state" || true
    if ! [[ ${code:-} =~ ^([0-9]+|running)$ && ${size:-} =~ ^[0-9]+$ ]]; then
      misses=$((misses + 1))
      [ "$misses" -lt 30 ] || { log "$name: the Mac stopped answering SSH (log: $MAC:$dir/$name.log)"; return 1; }
      continue
    fi
    misses=0
    if [ "$size" -gt "$off" ]; then
      "${SSH[@]}" "$MAC" "tail -c +$((off + 1)) $dir/$name.log | head -c $((size - off))" 2> /dev/null || true
      off=$size
    fi
    [ "$code" = running ] || break
    if [ $((SECONDS - t0)) -gt "$timeout" ]; then
      log "$name: no exit code after ${timeout}s; its window may still be open on the Mac (log: $MAC:$dir/$name.log)"
      return 1
    fi
  done
  # The rest of the log, then the window: close_window.sh prints 0 once
  # it's gone (it takes about 5 s).
  "${SSH[@]}" "$MAC" "tail -c +$((off + 1)) $dir/$name.log" 2> /dev/null || true
  local left=
  for _ in $(seq 15); do
    left=$("${SSH[@]}" "$MAC" "cat $dir/$name.closed 2> /dev/null" 2> /dev/null | tr -d '[:space:]') || true
    [ -z "$left" ] || break
    sleep 2
  done
  if [ "$left" = 0 ]; then
    log "$name: its Terminal window is closed"
    mac_ssh "rm -f $dir/$name.command $dir/$name.closed $dir/$name.closer.log"
  else
    log "$name: its Terminal window may still be open on the Mac (close_window.sh said: ${left:-nothing}; $MAC:$dir/$name.closer.log)"
  fi
  if [ "$code" != 0 ]; then
    log "$name: failed with exit code $code; the log's last 40 lines ($MAC:$dir/$name.log):"
    "${SSH[@]}" "$MAC" "tail -n 40 $dir/$name.log" 2> /dev/null >&2 || true
    return "$code"
  fi
}
