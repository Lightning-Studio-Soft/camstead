#!/usr/bin/env bash
# Installs camstead-ftps (an x86_64 build: Lightsail has no arm64) and the
# server's token on the environment's Lightsail FTPS host over SSH. The
# first time it waits for the first boot's setup (certbot and all), then
# starts the service; later, it restarts the service when either changed.
# The token goes through SSH's stdin, never a command line or a file there
# other than /etc/camstead-ftps/token (root, 0600).
#   infra/ftps-lightsail/deploy.sh <env> <binary> <token json> <ssh key> <known_hosts> [--restart]
#   (or: make ftps-deploy ENV=prod CONFIRM_PROD=yes)
set -euo pipefail
export AWS_PAGER=""
env="$1"; bin="$2"; secret="$3"; key="$4"; known="$5"; restart="${6:-}"
here="$(cd "$(dirname "$0")" && pwd)"

# x86-64 (ELF e_machine 0x3e), not the EC2 host's arm64 build.
if [ "$(od -An -tx1 -j18 -N2 "$bin" | tr -d ' \n')" != 3e00 ]; then
  echo "$bin isn't an x86-64 binary" >&2
  exit 1
fi
# The token must be the one the cloud checks (SSM); neither is printed.
mine=$(jq -j .serverToken "$secret" | sha256sum | cut -d' ' -f1)
theirs=$(aws ssm get-parameter --name "/camstead/$env/ftps" --with-decryption \
  --query Parameter.Value --output text | jq -j .serverToken | sha256sum | cut -d' ' -f1)
if [ "$mine" != "$theirs" ]; then
  echo "the token in $secret isn't SSM /camstead/$env/ftps's: make them the same first (docs/SECRETS.md)" >&2
  exit 1
fi

# shellcheck source=ssh.sh
source "$here/ssh.sh"
remote=(ssh "${SSH_OPTS[@]}" "ubuntu@$host")

# The first boot: cloud-init runs setup.sh.tftpl (a few minutes: packages,
# then certbot).
echo "waiting for $name's first-boot setup…"
"${remote[@]}" 'cloud-init status --wait > /dev/null 2>&1 || true; test -f /etc/camstead-ftps/setup-done' || {
  echo "the setup didn't finish; its log:" >&2
  "${remote[@]}" 'sudo tail -n 30 /var/log/cloud-init-output.log' >&2 || true
  exit 1
}

sum=$(sha256sum "$bin" | cut -d' ' -f1)
scp -q "${SSH_OPTS[@]}" "$bin" "ubuntu@$host:camstead-ftps.upload"
echo "uploaded camstead-ftps ${sum:0:12}"
jq -j .serverToken "$secret" |
  "${remote[@]}" sudo /usr/local/sbin/camstead-ftps-install /home/ubuntu/camstead-ftps.upload "$sum" ${restart:+"$restart"}
