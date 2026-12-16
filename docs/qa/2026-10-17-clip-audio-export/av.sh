# Sound checks shared by pattern_qa.sh and real_camera_qa.sh (README here).
# Source it after docs/qa/2026-10-17-hub-recording/lib.sh (say, fail, PRIV).

# Per stream of an MP4, from its packets: "<type> <codec> <first pts s>
# <end s> <packets>" (end = the last packet's pts + its duration). Our clips
# are fragmented, where ffprobe's stream durations aren't always filled in.
streams_of() { # file
  local f=$1 s
  for s in v a; do
    ffprobe -v error -select_streams "$s:0" -show_entries stream=codec_name -of csv=p=0 "$f" | head -1 |
      while read -r codec; do
        [ -n "$codec" ] || continue
        ffprobe -v error -select_streams "$s:0" -show_entries packet=pts_time,duration_time -of csv=p=0 "$f" |
          awk -F, -v t="$s" -v c="$codec" 'NR == 1 { first = $1 } { last = $1 + $2; n++ }
            END { if (n) printf "%s %s %.3f %.3f %d\n", (t == "v" ? "video" : "audio"), c, first, last, n }'
      done
  done
}

# The test pattern's flashes (a white frame every 2 s) against its beeps
# (1 kHz, 100 ms, every 2 s, from the same ffmpeg): "<flashes> <matched>
# <mean ms> <max |ms|>", the beep's start minus the flash's, each beep
# matched to the nearest flash within 400 ms. Video at 10 fps puts a
# flash's start on a 100 ms grid, so ±50 ms is the picture's own precision.
sync_of() { # file
  local f=$1
  ffmpeg -nostdin -nostats -v error -i "$f" -map 0:v:0 \
    -vf "signalstats,metadata=print:key=lavfi.signalstats.YAVG:file=$PRIV/yavg.txt" -f null - 2>/dev/null
  ffmpeg -nostdin -nostats -v info -i "$f" -map 0:a:0 -af "highpass=f=800,highpass=f=800,silencedetect=n=-30dB:d=0.05" \
    -f null - 2>&1 | sed -n 's/.*silence_end: \([0-9.]*\).*/\1/p' > "$PRIV/beeps.txt"
  awk '/pts_time:/ { sub(/.*pts_time:/, ""); t = $1 } /YAVG=/ { sub(/.*YAVG=/, ""); y = $1 + 0;
         if (y > 200 && prev <= 200) print t; prev = y }' "$PRIV/yavg.txt" > "$PRIV/flashes.txt"
  awk 'NR == FNR { f[n++] = $1; next }
       { best = 0; bd = 1e9
         for (i = 0; i < n; i++) { d = $1 - f[i]; ad = d < 0 ? -d : d; if (ad < bd) { bd = ad; best = d } }
         if (bd < 0.4) { m++; s += best; if (bd > mx) mx = bd } }
       END { printf "%d %d %.0f %.0f\n", n, m, (m ? s / m * 1000 : 0), mx * 1000 }' "$PRIV/flashes.txt" "$PRIV/beeps.txt"
  rm -f "$PRIV/yavg.txt" "$PRIV/beeps.txt" "$PRIV/flashes.txt"
}

# Seconds of the test pattern's 440 Hz bed that are missing (the hub's
# silent frames, or sound the camera never sent): silences of 100 ms or
# more under the 600 Hz low-pass.
dropouts_of() { # file
  ffmpeg -nostdin -nostats -v info -i "$1" -map 0:a:0 -af "lowpass=f=600,lowpass=f=600,silencedetect=n=-45dB:d=0.1" -f null - 2>&1 |
    awk '/silence_duration:/ { sub(/.*silence_duration: /, ""); s += $1; n++ } END { printf "%d %.3f\n", n, s }'
}

# The MD5 of a file's first and last AAC packets, for "the frame at a join
# isn't in both minutes" (the hub's silent frame is told apart: SILENT_MD5).
SILENT_MD5=$(printf '\000\310\000\200\043\200' | md5sum | cut -d' ' -f1)
audio_edges() { # file
  ffprobe -v error -select_streams a:0 -show_entries packet=data_hash -show_data_hash MD5 -of csv=p=0 "$1" |
    sed 's/^MD5://' | sed -n '1p;$p' | tr '\n' ' '
}

# Decodes the whole file: the number of errors ffmpeg reports, and the
# first of them (ffmpeg's words, nothing of the picture). Frames keep their
# own times (hub/AGENTS.md: ffmpeg's null output otherwise invents
# "non monotonically increasing dts" by rounding the camera's jitter).
decode_errors() { # file
  ffmpeg -nostdin -nostats -v error -i "$1" -c:v wrapped_avframe -enc_time_base demux -fps_mode passthrough \
    -f null - > "$PRIV/decode.txt" 2>&1
  local n
  n=$(grep -c . "$PRIV/decode.txt")
  if [ "$n" -gt 0 ]; then printf '%s (first: %s)' "$n" "$(head -1 "$PRIV/decode.txt" | sed 's/^\[[^]]*\] //' | cut -c1-90)"; else printf 0; fi
  rm -f "$PRIV/decode.txt"
}
