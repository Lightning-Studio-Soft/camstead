#!/usr/bin/env bash
# Whole-app journeys (docs/qa/USER_FLOWS.md): the real app, as a phone,
# against a real camstead-hub process each and the local cloud, headless on
# this Linux machine. From app/:
#   make journeys                     every journey
#   make journeys ONLY='money-*'      those whose id matches (a shell glob)
#   make journeys JOBS=2              how many at once (default 6)
#   make journeys BUILD=no            with what was built last time
# JOURNEYS_TARGET=<dir> keeps the Rust builds outside the repository.
#
# Faked: the App Store at the plugin's edge, Apple, Google, Stripe, Claude
# and push (the local cloud's own fakes), the camera (a test pattern behind
# the fake ONVIF camera). Nothing leaves this machine.
# Results: build/journeys/<id>/{result.txt,app.log,hub.log,failure.png}.
set -uo pipefail
APP=$(cd "$(dirname "$0")/.." && pwd)
ROOT=$(cd "$APP/.." && pwd)
OUT=$APP/build/journeys
JOBS=${JOBS:-6}
ONLY=${ONLY:-*}
BUILD=${BUILD:-yes}
HUB_T=${JOURNEYS_TARGET:+$JOURNEYS_TARGET/hub-target}
CLOUD_T=${JOURNEYS_TARGET:+$JOURNEYS_TARGET/cloud-target}
HUB_T=${HUB_T:-$ROOT/hub/target}
CLOUD_T=${CLOUD_T:-$ROOT/cloud/target}
BUNDLE=$APP/build/linux/x64/debug/bundle
NATIVE=$APP/packages/camstead_hub_native/native/linux-x64/libcamstead_embed.so
export CARGO_INCREMENTAL=0

# In the flake's shells on the dev machine; CI brings the tools on PATH.
in_shell() { # <shell> <command…>
  local shell=$1
  shift
  if [ "${RUNNER_ENVIRONMENT:-}" = self-hosted ]; then
    "$ROOT/tools/ci/devshell.sh" "$shell" "$@" # the release workflow
  elif command -v nix > /dev/null; then
    nix develop "$ROOT#$shell" -c "$@"
  else
    "$@"
  fi
}
say() { printf '%s\n' "$*"; }
die() { say "journeys: $*" >&2; exit 2; }

# ---- one journey (called by this script, inside the desktop shell) ------
if [ "${1:-}" = --one ]; then
  # `<number>:<id>`: a display of its own, so runs never race for one.
  id=${2#*:}
  export DISPLAY_FROM=$((1000 + ${2%%:*} * 4))
  dir=$OUT/$id
  rm -rf "$dir"
  mkdir -p "$dir/shots"
  start=$SECONDS
  JOURNEY=$id JOURNEY_DIR=$dir SHOT_SIZE=402x874 \
    timeout --kill-after=10 1200 \
    "$ROOT/docs/qa/2026-10-26-desktop-clients/linux/headless.sh" "$dir/home" \
    "$BUNDLE/camstead" > "$dir/app.log" 2>&1 < /dev/null
  code=$?
  # Its own children, if the app died before it could stop them.
  if [ -f "$dir/pids" ]; then
    while read -r pid; do kill "$pid" 2> /dev/null; done < "$dir/pids"
  fi
  [ -f "$dir/result.txt" ] || printf 'FAIL\nthe app ended with code %s before a result: %s\n' \
    "$code" "$(grep -E 'EXCEPTION|UNCAUGHT|rror' "$dir/app.log" | tail -1)" > "$dir/result.txt"
  rm -rf "$dir/home"
  printf '%-6s %-38s %4ss  %s\n' "$(head -1 "$dir/result.txt")" "$id" $((SECONDS - start)) \
    "$(sed -n 2p "$dir/result.txt" | cut -c1-150)"
  exit 0
fi

# ---- builds -------------------------------------------------------------
if [ "$BUILD" != no ]; then
  say "building the hub, the local cloud and the fake camera"
  in_shell rust env CARGO_TARGET_DIR="$HUB_T" bash -c "cd '$ROOT/hub' &&
    cargo build -q -p camstead-hub -p camstead-embed &&
    cargo build -q -p camstead-onvif --example fake_onvif_camera" || die "the hub did not build"
  in_shell rust env CARGO_TARGET_DIR="$CLOUD_T" bash -c "cd '$ROOT/cloud' &&
    cargo build -q -p camstead-local --bin camstead-cloud" || die "the cloud did not build"
  # Phone only runs the hub inside the app: this machine's own build of it.
  mkdir -p "$(dirname "$NATIVE")"
  cp -f "$HUB_T/debug/libcamstead_embed.so" "$NATIVE"
  say "building the app (integration_test/journeys/main.dart)"
  mkdir -p "$APP/build"
  (cd "$APP" && make -s env && in_shell desktop "${FLUTTER:-flutter}" build linux --debug \
    -t integration_test/journeys/main.dart) > "$APP/build/journeys-build.log" 2>&1 ||
    { tail -40 "$APP/build/journeys-build.log"; die "the app did not build"; }
fi
[ -x "$BUNDLE/camstead" ] || die "no app build: run without BUILD=no"
rm -rf "$OUT"
mkdir -p "$OUT/shared"

# ---- what every journey shares ------------------------------------------
pids=()
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
trap 'exit 130' INT TERM
port() { # a free TCP port
  local p
  while :; do
    p=$((20000 + RANDOM % 12000))
    (exec 3<> "/dev/tcp/127.0.0.1/$p") 2> /dev/null || { echo "$p"; return; }
  done
}
answers() { # <url> <seconds>
  local end=$((SECONDS + $2))
  while [ $SECONDS -lt "$end" ]; do curl -s -o /dev/null --max-time 2 "$1" && return 0; sleep 0.3; done
  return 1
}
tool() { # <nixpkgs name> <program>: its path
  command -v "$2" || { nix build --no-link --print-out-paths "nixpkgs#$1^bin" 2> /dev/null ||
    nix build --no-link --print-out-paths "nixpkgs#$1"; } | while read -r p; do
    [ -x "$p/bin/$2" ] && echo "$p/bin/$2" && break
  done
}
MEDIAMTX=$(tool mediamtx mediamtx) RCLONE=$(tool rclone rclone) FFMPEG=$(tool ffmpeg ffmpeg)
for t in "$MEDIAMTX" "$RCLONE" "$FFMPEG"; do [ -n "$t" ] || die "mediamtx, rclone or ffmpeg is missing"; done

# DynamoDB Local, in memory, its own.
# shellcheck source=/dev/null
source "$ROOT/cloud/tools/env.sh"
JAVA=$(command -v java || in_shell rust bash -c "command -v java" 2>/dev/null | tail -1)
[ -x "$JAVA" ] || die "no java: run inside nix develop"
DDB=$(port)
[ -f "$DYNAMODB_LOCAL_DIR/DynamoDBLocal.jar" ] || die "no DynamoDB Local: run cloud/tools/setup.sh"
(cd "$DYNAMODB_LOCAL_DIR" && exec "$JAVA" -Djava.library.path="$DYNAMODB_LOCAL_DIR/DynamoDBLocal_lib" \
  -jar DynamoDBLocal.jar -inMemory -sharedDb -port "$DDB") > "$OUT/shared/ddb.log" 2>&1 &
pids+=($!)
# The bucket for cloud recording.
S3=$(port)
mkdir -p "$OUT/shared/s3/camstead-journeys"
"$RCLONE" serve s3 --addr "127.0.0.1:$S3" --auth-key journeys,journeys-secret-0123456789 \
  "$OUT/shared/s3" > "$OUT/shared/s3.log" 2>&1 &
pids+=($!)
# The camera's picture: a test pattern, main and sub.
RTSP=$(port) RTP=$((($(port) / 2) * 2))
printf 'logLevel: warn\nrtspAddress: 127.0.0.1:%s\nrtpAddress: :%s\nrtcpAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\npaths:\n  all_others:\n' \
  "$RTSP" "$RTP" $((RTP + 1)) > "$OUT/shared/mediamtx.yml"
(cd "$OUT/shared" && exec "$MEDIAMTX" mediamtx.yml) > "$OUT/shared/mediamtx.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 50); do (exec 3<> "/dev/tcp/127.0.0.1/$RTSP") 2> /dev/null && break; sleep 0.2; done
for s in main:1280x720 sub:640x360; do
  "$FFMPEG" -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=${s#*:}:rate=10" -c:v libx264 \
    -preset ultrafast -tune zerolatency -g 10 -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/${s%%:*}" \
    > "$OUT/shared/ffmpeg-${s%%:*}.log" 2>&1 &
  pids+=($!)
done
# The cloud: every route, the fake stores, the fake Claude, Cloud AI on.
CLOUD=$(port)
answers "http://127.0.0.1:$DDB" 30 || die "DynamoDB Local did not start (build/journeys/shared/ddb.log)"
DYNAMODB_ENDPOINT=http://127.0.0.1:$DDB PORT=$CLOUD BIND=127.0.0.1 CAMSTEAD_DEV=1 TABLE_SUFFIX=journeys \
  AI_ENABLED=true RECORDING_S3_ENDPOINT=http://127.0.0.1:$S3 RECORDING_S3_BUCKET=camstead-journeys \
  RECORDING_S3_KEY=journeys RECORDING_S3_SECRET=journeys-secret-0123456789 RUST_LOG=info \
  "$CLOUD_T/debug/camstead-cloud" > "$OUT/shared/cloud.log" 2>&1 &
pids+=($!)
answers "http://127.0.0.1:$CLOUD/health" 60 || die "the cloud did not start (build/journeys/shared/cloud.log)"

export JOURNEY_CLOUD=http://127.0.0.1:$CLOUD JOURNEY_RTSP=rtsp://127.0.0.1:$RTSP
export JOURNEY_HUB=$HUB_T/debug/camstead-hub JOURNEY_CAMERA=$HUB_T/debug/examples/fake_onvif_camera

# ---- the journeys -------------------------------------------------------
# The build says what it holds; `hubInside` ones (fixed ports) run alone.
all=$(in_shell desktop "$APP/tool/journeys_list.sh")
any=() alone=()
wanted() { # <id>: matches one of ONLY's patterns
  local p
  set -f
  for p in $ONLY; do
    # shellcheck disable=SC2254
    case "$1" in $p) set +f; return 0 ;; esac
  done
  set +f
  return 1
}
while read -r id how; do
  [ -n "$id" ] && wanted "$id" || continue
  if [ "$how" = alone ]; then alone+=("$id"); else any+=("$id"); fi
done <<< "$all"
total=$((${#any[@]} + ${#alone[@]}))
if [ -z "$all" ]; then
  tail -20 "$APP/build/journeys-list.log" >&2
  die "the app did not list its journeys (above: build/journeys-list.log)"
fi
[ $total -gt 0 ] || die "no journey matches ONLY='$ONLY'"
say "$total journeys, $JOBS at once"
began=$SECONDS
run() { # <jobs> <ids…>
  local jobs=$1
  shift
  [ $# -eq 0 ] || printf '%s\n' "$@" | grep -n . | in_shell desktop xargs -P "$jobs" -I{} "$APP/tool/journeys.sh" --one {}
}
run "$JOBS" "${any[@]}"
run 1 "${alone[@]}"

# ---- the summary --------------------------------------------------------
count() { grep -lx "$1" "$OUT"/*/result.txt 2> /dev/null | wc -l; }
ok=$(count ok) known=$(count known) failed=$(count FAIL) fixed=$(count FIXED)
for f in $(grep -lxE 'FAIL|FIXED' "$OUT"/*/result.txt 2> /dev/null); do
  say ""
  say "== $(basename "$(dirname "$f")") (${f%/result.txt})"
  sed -n '1,12p' "$f"
done
say ""
say "journeys: $ok passed, $known known bugs, $failed failed, $fixed fixed but still marked, of $total in $((SECONDS - began)) s"
[ $((ok + known)) -eq "$total" ]
