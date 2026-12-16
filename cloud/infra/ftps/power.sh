#!/usr/bin/env bash
# Dev's FTPS host on demand (ondemand.py): starts it and waits until its
# name points at it and the service runs, stops it, or says how it is. Each
# boot gets a new public IPv4 (no Elastic IP) and sets the A record itself;
# a stopped host's record is parked at 192.0.2.1 (nowhere). AWS_PROFILE and
# AWS_REGION come from the caller.
#   infra/ftps/power.sh <env> start|stop|status <hostname>
#   (or: make ftps-start ENV=dev, make ftps-stop ENV=dev, make ftps-status ENV=dev)
set -euo pipefail
export AWS_PAGER=""
env="$1"; action="$2"; host="$3"
here="$(cd "$(dirname "$0")" && pwd)"
parked=192.0.2.1 # ondemand.py's PARKED

read -r id state < <(aws ec2 describe-instances \
  --filters "Name=tag:Name,Values=camstead-ftps-$env" Name=instance-state-name,Values=pending,running,stopping,stopped \
  --query 'Reservations[0].Instances[0].[InstanceId,State.Name]' --output text)
if [ -z "$id" ] || [ "$id" = None ]; then
  echo "no camstead-ftps-$env instance (make ftps-apply ENV=$env)" >&2
  exit 3
fi
zone=$(aws route53 list-hosted-zones-by-name --dns-name "${host#*.}" --max-items 1 \
  --query 'HostedZones[0].Id' --output text)
zone="${zone#/hostedzone/}"

record() {
  aws route53 list-resource-record-sets --hosted-zone-id "$zone" --start-record-name "$host" \
    --start-record-type A --max-items 1 \
    --query "ResourceRecordSets[?Name=='$host.' && Type=='A'] | [0].ResourceRecords[0].Value" --output text
}
public_ip() {
  aws ec2 describe-instances --instance-ids "$id" \
    --query 'Reservations[0].Instances[0].PublicIpAddress' --output text
}

case "$action" in
status)
  ip=$(public_ip)
  echo "camstead-ftps-$env ($id): $state$([ "$ip" != None ] && echo ", $ip"); $host -> $(record)"
  ;;

start)
  if [ "$state" = running ]; then
    # Already on: this counts as use, so it stays on another idle period.
    "$here/on_host.sh" "$env" /usr/local/sbin/camstead-ftps-ondemand touch > /dev/null 2>&1 || true
  else
    [ "$state" = stopping ] && aws ec2 wait instance-stopped --instance-ids "$id"
    [ "$state" != pending ] && aws ec2 start-instances --instance-ids "$id" > /dev/null
    echo "starting $id"
  fi
  aws ec2 wait instance-running --instance-ids "$id"
  ip=$(public_ip)
  echo "running at $ip; waiting for $host to point at it"
  for _ in $(seq 1 72); do
    [ "$(record)" = "$ip" ] && break
    sleep 5
  done
  if [ "$(record)" != "$ip" ]; then
    echo "$host still points at $(record): the host's log is" \
      "make ftps-run ENV=$env CMD='journalctl -u camstead-ftps-address -b --no-pager'" >&2
    exit 1
  fi
  # The service starts once Route 53 has the record; SSM answers a minute
  # or so after a boot. (The host's shell expands this.)
  # shellcheck disable=SC2016
  check='for i in $(seq 1 60); do systemctl is-active --quiet camstead-ftps && break; sleep 2; done
echo "camstead-ftps: $(systemctl is-active camstead-ftps)"
grep -h -e ^FTPS_PASSIVE_IP= -e ^IDLE_MINUTES= /etc/camstead-ftps/env /etc/camstead-ftps/ondemand.conf'
  out=""
  for _ in $(seq 1 18); do
    out=$("$here/on_host.sh" "$env" "$check" 2> /dev/null) && break
    out=""
    sleep 10
  done
  if [ -z "$out" ]; then
    echo "$host points at $ip, but SSM didn't answer: make ftps-run ENV=$env CMD='systemctl status camstead-ftps'" >&2
    exit 1
  fi
  echo "$out"
  minutes=$(sed -n 's/^IDLE_MINUTES=//p' <<< "$out")
  echo "$host is up at $ip. It stops itself after ${minutes:-?} minutes without an upload" \
    "(make ftps-stop ENV=$env stops it now)."
  ;;

stop)
  if [ "$state" != stopped ]; then
    aws ec2 stop-instances --instance-ids "$id" > /dev/null
    echo "stopping $id"
    aws ec2 wait instance-stopped --instance-ids "$id"
  fi
  now=$(record)
  if [ "$now" != "$parked" ]; then
    # The host parks it as it shuts down; this covers one that couldn't.
    batch=$(printf '{"Changes":[{"Action":"UPSERT","ResourceRecordSet":{"Name":"%s","Type":"A","TTL":60,"ResourceRecords":[{"Value":"%s"}]}}]}' \
      "$host" "$parked")
    aws route53 change-resource-record-sets --hosted-zone-id "$zone" --change-batch "$batch" > /dev/null
    echo "parked $host at $parked (it pointed at $now)"
  fi
  echo "camstead-ftps-$env ($id) is stopped; $host -> $(record)"
  ;;

*)
  echo "usage: $0 <env> start|stop|status <hostname>" >&2
  exit 2
  ;;
esac
