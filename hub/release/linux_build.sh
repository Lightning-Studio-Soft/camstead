#!/usr/bin/env bash
# Inside the builder (release.sh linux): the hub for x86_64 and arm64 Linux
# from /src, into /staging/linux-<arch>/camstead-hub. Prints what
# `file` says and the newest glibc symbol each needs (the oldest glibc it
# runs on).
set -euo pipefail
cd /src/hub
export CARGO_INCREMENTAL=0
for t in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu; do
  echo "== cargo build --release --locked -p camstead-hub --target $t"
  cargo build --release --locked -p camstead-hub --target "$t"
done
glibc_floor() {
  "$1" -T "$2" | grep -o 'GLIBC_[0-9.]*' | sort -u -V | tail -1
}
for pair in "x86_64-unknown-linux-gnu linux-x86_64 objdump" "aarch64-unknown-linux-gnu linux-arm64 aarch64-linux-gnu-objdump"; do
  read -r t plat od <<< "$pair"
  mkdir -p "/staging/$plat"
  install -m 755 "$CARGO_TARGET_DIR/$t/release/camstead-hub" "/staging/$plat/camstead-hub"
  echo "$plat: $(file -b "/staging/$plat/camstead-hub")"
  echo "$plat: needs $(glibc_floor "$od" "/staging/$plat/camstead-hub") or newer"
done
echo "linux-x86_64 --help:"
/staging/linux-x86_64/camstead-hub --help | head -5
