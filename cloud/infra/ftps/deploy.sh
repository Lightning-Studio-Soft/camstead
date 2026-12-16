#!/usr/bin/env bash
# Uploads camstead-ftps (an arm64 build) to the artifact bucket and installs
# it on the environment's FTPS host, whose camstead-ftps-fetch also re-reads
# the token from SSM and restarts the service when either changed. A host
# that is stopped fetches it when it starts, and a new one at its first boot.
#   infra/ftps/deploy.sh <env> <binary> <artifact bucket>   (or: make ftps-deploy ENV=dev)
set -euo pipefail
export AWS_PAGER=""
env="$1"; bin="$2"; bucket="$3"
here="$(cd "$(dirname "$0")" && pwd)"
key="ftps/$env/camstead-ftps"
sum=$(sha256sum "$bin" | cut -d' ' -f1)
# The binary first: the host reads the checksum, then the binary.
aws s3 cp --only-show-errors "$bin" "s3://$bucket/$key"
printf '%s\n' "$sum" | aws s3 cp --only-show-errors - "s3://$bucket/$key.sha256"
echo "uploaded camstead-ftps ${sum:0:12} to $key"
rc=0
"$here/on_host.sh" "$env" /usr/local/sbin/camstead-ftps-fetch || rc=$?
if [ "$rc" = 3 ]; then
  echo "no running host: it fetches this build when it starts (make ftps-start ENV=$env), or at its first boot (make ftps-apply ENV=$env)"
  exit 0
fi
exit "$rc"
