#!/usr/bin/env bash
# Installs or updates ondemand.py on the environment's running EC2 FTPS host
# through SSM, as /usr/local/sbin/camstead-ftps-ondemand, and runs its
# `install` (ondemand.conf and the systemd units, started; the service
# restarted with this boot's address). A host made from setup.sh.tftpl has
# it from its first boot; this is for a host made before 2026-10-24 and for
# a later change to ondemand.py, since setup.sh.tftpl runs only once.
#   infra/ftps/ondemand.sh <env> <zone id> <hostname> <idle minutes>
#   (or: make ftps-ondemand ENV=dev, which reads them from Terraform)
set -euo pipefail
env="$1"; zone="$2"; host="$3"; idle="$4"
here="$(cd "$(dirname "$0")" && pwd)"
dest=/usr/local/sbin/camstead-ftps-ondemand
script=$(gzip -9n < "$here/ondemand.py" | base64 -w0)
"$here/on_host.sh" "$env" "set -e
echo $script | base64 -d | gunzip > $dest.new
chmod 0755 $dest.new
mv -f $dest.new $dest
$dest install --zone-id $zone --name $host --idle-minutes $idle
systemctl is-active camstead-ftps-address camstead-ftps camstead-ftps-idle.timer"
