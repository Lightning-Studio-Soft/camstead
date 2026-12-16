#!/usr/bin/env bash
# Runs a shell command on an environment's FTPS host through SSM Run Command
# (the host has no SSH) and prints its output. AWS_PROFILE and AWS_REGION
# come from the caller.
#   infra/ftps/on_host.sh <env> <command…>
#   e.g. infra/ftps/on_host.sh dev journalctl -u camstead-ftps -n 50 --no-pager
#   (or: make ftps-run ENV=dev CMD='…')
set -euo pipefail
export AWS_PAGER=""
env="$1"; shift
cmd="$*"
id=$(aws ec2 describe-instances \
  --filters "Name=tag:Name,Values=camstead-ftps-$env" Name=instance-state-name,Values=running \
  --query 'Reservations[0].Instances[0].InstanceId' --output text)
if [ -z "$id" ] || [ "$id" = None ]; then
  echo "no running camstead-ftps-$env instance (stopped? make ftps-start ENV=$env)" >&2
  exit 3
fi
params=$(jq -cn --arg c "$cmd" '{commands: [$c], executionTimeout: ["600"]}')
cid=$(aws ssm send-command --instance-ids "$id" --document-name AWS-RunShellScript \
  --comment "camstead-ftps-$env" --parameters "$params" --query Command.CommandId --output text)
status=Pending
for _ in $(seq 1 220); do
  status=$(aws ssm get-command-invocation --command-id "$cid" --instance-id "$id" \
    --query Status --output text 2>/dev/null || echo Pending)
  case "$status" in Pending | InProgress | Delayed) sleep 3 ;; *) break ;; esac
done
out=$(aws ssm get-command-invocation --command-id "$cid" --instance-id "$id" \
  --query '[StandardOutputContent, StandardErrorContent]' --output json)
jq -r '.[0]' <<<"$out"
err=$(jq -r '.[1]' <<<"$out")
[ -n "$err" ] && printf '%s\n' "$err" >&2
echo "($status on $id)" >&2
[ "$status" = Success ]
