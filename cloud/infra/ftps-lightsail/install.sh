#!/bin/bash
# camstead-ftps on its Lightsail host (cloud/infra/ftps-lightsail): installs
# the token and the binary that deploy.sh brought over SSH, and restarts the
# service when either changed. The token comes on stdin, so it's never in a
# command line; this never prints it.
#
#   sudo camstead-ftps-install <staged binary> <its sha256> [--restart] < token
set -euo pipefail
staged="$1"; want="$2"; shift 2
restart=0
[ "${1:-}" = --restart ] && restart=1

DIR=/etc/camstead-ftps
TOKEN=$DIR/token
BINARY=/usr/local/bin/camstead-ftps
SERVICE=camstead-ftps.service

if [ ! -f "$DIR/setup-done" ]; then
  echo "the first boot's setup hasn't finished (see /var/log/cloud-init-output.log)" >&2
  exit 4
fi
changed=0

umask 077
tmp=$(mktemp "$DIR/.token-XXXXXX")
trap 'rm -f "$tmp"' EXIT
head -c 4096 > "$tmp"
if ! grep -Eqx '[0-9a-f]{32,}' "$tmp"; then
  echo "token: not 32 or more hex characters; nothing changed" >&2
  exit 1
fi
if cmp -s "$tmp" "$TOKEN"; then
  echo "token: up to date"
else
  chmod 0600 "$tmp"
  mv -f "$tmp" "$TOKEN"
  echo "token: written"
  changed=1
fi

got=$(sha256sum "$staged" | cut -d' ' -f1)
if [ "$got" != "$want" ]; then
  echo "binary: checksum ${got:0:12}, expected ${want:0:12}; nothing installed" >&2
  exit 1
fi
if [ -f "$BINARY" ] && [ "$(sha256sum "$BINARY" | cut -d' ' -f1)" = "$want" ]; then
  echo "binary: up to date ${want:0:12}"
else
  install -m 0755 -o root -g root "$staged" "$BINARY.new"
  mv -f "$BINARY.new" "$BINARY"
  echo "binary: installed ${want:0:12}"
  changed=1
fi
rm -f "$staged"

if [ "$changed" = 1 ] || [ "$restart" = 1 ]; then
  # A unit edited on the host since the last boot is read first.
  systemctl daemon-reload
  systemctl restart "$SERVICE"
  echo "service: restarted"
  sleep 2
fi
echo "service: $(systemctl is-active "$SERVICE" || true)"
