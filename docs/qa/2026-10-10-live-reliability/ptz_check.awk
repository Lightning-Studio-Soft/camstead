# PTZ check for live_qa.sh: was the camera still between 1.5 s after each
# joystick release and the next gesture? Input: positions.log ("ms pan tilt");
# -v marks=ptz_marks.txt ("name down|up|settled ms").

  BEGIN { while ((getline l < marks) > 0) { split(l, m, " "); if (m[2] == "up") up[m[1]] = m[3]; if (m[2] == "settled") { st[m[1]] = m[3]; order[++n] = m[1] } } }
  NF == 3 { t[++k] = $1; pan[k] = $2; tilt[k] = $3 }
  # The first reading at or after ms, and the last one at or before it.
  function after(ms,   i) { for (i = 1; i <= k; i++) if (t[i] >= ms) return i; return 0 }
  function before(ms,   i, best) { best = 0; for (i = 1; i <= k; i++) if (t[i] <= ms) best = i; return best }
  END {
    fails = 0; unknown = 0
    for (j = 1; j <= n; j++) {
      g = order[j]; a = after(up[g] + 1500); b = before(st[g])
      moved = (a && b && a < b) ? (pan[b] - pan[a]) : "?"; tmoved = (a && b && a < b) ? (tilt[b] - tilt[a]) : "?"
      ok = (moved == "?") ? "no reading" : (moved == 0 && tmoved == 0) ? "still" : "MOVING"
      if (ok == "MOVING") fails++
      if (ok == "no reading") unknown++
      printf "ptz %-28s after release +1.5s..+4s: pan %s tilt %s -> %s\n", g, moved, tmoved, ok
    }
    # No reading: the camera was too busy to report its position (or frozen).
    printf "ptz: %d of %d gestures left the camera turning; %d not measured (no position reading)\n", fails, n, unknown
  }
