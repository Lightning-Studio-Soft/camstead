# Sourced by deploy.sh and on_host.sh: finds an environment's Lightsail FTPS
# host and pins its SSH host keys. In: env, key, known (the known_hosts
# file). Out: host (the static IP) and SSH_OPTS. Exits 3 when there's no
# instance yet.
name="camstead-ftps-$env"
if [ ! -f "$key" ]; then
  echo "no SSH key $key (make ftps-ssh-key ENV=$env)" >&2
  exit 1
fi
arn=$(aws lightsail get-instance --instance-name "$name" --query 'instance.arn' --output text 2>/dev/null || true)
# Each instance has its own id (the end of its ARN): a replaced one has a new id.
instance="${arn##*/}"
if [ -z "$arn" ] || [ "$arn" = None ]; then
  echo "no $name instance" >&2
  exit 3
fi
host=$(aws lightsail get-static-ip --static-ip-name "$name-ip" --query staticIp.ipAddress --output text)

# Host keys come from Lightsail's own record of them (an AWS API call over
# TLS), not from a first connection, once per instance: a replaced instance
# (a new instance id) is pinned again; a changed key on the same instance
# makes ssh refuse.
if [ "$(sed -n 's/^# instance //p' "$known" 2>/dev/null)" != "$instance" ]; then
  # Lightsail records a new instance's host keys about 7 minutes after it
  # starts (6.5 on prod's first one). The answer also holds a temporary
  # login for Lightsail's browser SSH; only the host keys are kept.
  keys=
  for _ in $(seq 1 40); do
    keys=$(aws lightsail get-instance-access-details --instance-name "$name" --protocol ssh \
      --query 'accessDetails.hostKeys[].[algorithm,publicKey]' --output text)
    [ -n "$keys" ] && [ "$keys" != None ] && break
    keys=
    echo "waiting for Lightsail to record $name's SSH host keys…" >&2
    sleep 20
  done
  if [ -z "$keys" ]; then
    echo "Lightsail has no SSH host keys for $name after 13 minutes" >&2
    exit 1
  fi
  mkdir -p "$(dirname "$known")"
  {
    echo "# instance $instance"
    awk -v n="$name" 'NF >= 2 { print n, $1, $2 }' <<<"$keys"
  } > "$known.tmp"
  chmod 600 "$known.tmp"
  mv -f "$known.tmp" "$known"
  echo "pinned $name's SSH host keys ($(grep -c "^$name " "$known") from Lightsail)" >&2
fi

SSH_OPTS=(
  -i "$key" -o IdentitiesOnly=yes -o BatchMode=yes
  -o UserKnownHostsFile="$known" -o GlobalKnownHostsFile=/dev/null
  -o StrictHostKeyChecking=yes -o HostKeyAlias="$name"
  -o ConnectTimeout=15 -o ServerAliveInterval=15 -o LogLevel=ERROR
)
