#!/usr/bin/python3
"""The FTPS ingest's host on demand (cloud/infra/ftps): dev's host stays
stopped until someone starts it (make ftps-start) and powers itself off when
no camera has used it for IDLE_MINUTES. It has no fixed address: each boot
puts its own public IPv4 in the passive replies and the host's A record, and
a shutdown parks the record at PARKED (nowhere), so a stopped host's name
never points at an address AWS has given someone else.

    camstead-ftps-ondemand up       at boot, before the service (waits until Route 53 has the record)
    camstead-ftps-ondemand down     at shutdown: the record to PARKED, if it still names this boot's address
    camstead-ftps-ondemand idle [--minutes N]   every 5 minutes: powers off after N minutes (0: never)
                                    without use since the last use or `up`
    camstead-ftps-ondemand touch    counts as use now (make ftps-start on a running host)
    camstead-ftps-ondemand install --zone-id Z... --name ftps-dev.example.com --idle-minutes 60
                                    ondemand.conf and the systemd units; starts them

Use is a new or open connection to the passive ports (a camera's upload or a
listing: PASV needs a login, so the scanners knocking on port 21 don't
count), or a Session Manager shell. Settings: /etc/camstead-ftps/ondemand.conf.
"""

import argparse
import json
import os
import subprocess
import sys
import tempfile
import time
import urllib.request

import boto3
from botocore.exceptions import ClientError

CONF = "/etc/camstead-ftps/ondemand.conf"
ENV = "/etc/camstead-ftps/env"
RUN = "/run/camstead-ftps-ondemand"
SELF = "/usr/local/sbin/camstead-ftps-ondemand"
UNITS = "/etc/systemd/system"
TABLE = "camstead_ftps_ondemand"
# TEST-NET-1 (RFC 5737) routes nowhere; power.sh and main.tf use the same.
PARKED = "192.0.2.1"
TTL = 60

ADDRESS_UNIT = """[Unit]
Description=Camstead FTPS on demand: this boot's address in the passive replies and the A record
After=network-online.target
Wants=network-online.target
Before=camstead-ftps.service

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=%(self)s up
ExecStop=%(self)s down
TimeoutStartSec=8min
TimeoutStopSec=60s

[Install]
WantedBy=multi-user.target
"""

# After the service: the certificate's deploy hook restarts it.
REFRESH_UNIT = """[Unit]
Description=Camstead FTPS on demand: a newer build, and the certificate if due (the host may be off for weeks)
After=camstead-ftps-address.service camstead-ftps.service

[Service]
Type=oneshot
ExecStart=-/usr/local/sbin/camstead-ftps-fetch
ExecStart=-/usr/bin/certbot renew --quiet --no-random-sleep-on-renew

[Install]
WantedBy=multi-user.target
"""

IDLE_UNIT = """[Unit]
Description=Camstead FTPS on demand: power off when idle

[Service]
Type=oneshot
ExecStart=%(self)s idle
"""

IDLE_TIMER = """[Unit]
Description=Camstead FTPS on demand: power off when idle

[Timer]
OnBootSec=5min
OnUnitActiveSec=5min
AccuracySec=30s

[Install]
WantedBy=timers.target
"""


def settings(path):
    out = {}
    with open(path) as f:
        for line in f:
            line = line.strip()
            if line and not line.startswith("#") and "=" in line:
                key, value = line.split("=", 1)
                out[key] = value
    return out


def write_atomic(path, text, mode):
    fd, tmp = tempfile.mkstemp(dir=os.path.dirname(path), prefix=".ondemand-")
    try:
        os.fchmod(fd, mode)
        with os.fdopen(fd, "w") as f:
            f.write(text)
        os.replace(tmp, path)
    except BaseException:
        if os.path.exists(tmp):
            os.unlink(tmp)
        raise


def run_file(name):
    os.makedirs(RUN, exist_ok=True)
    return os.path.join(RUN, name)


def uptime():
    with open("/proc/uptime") as f:
        return float(f.read().split()[0])


def imds(path):
    token = urllib.request.Request(
        "http://169.254.169.254/latest/api/token",
        method="PUT",
        headers={"X-aws-ec2-metadata-token-ttl-seconds": "60"},
    )
    with urllib.request.urlopen(token, timeout=5) as r:
        token = r.read().decode()
    req = urllib.request.Request(
        "http://169.254.169.254/latest/" + path, headers={"X-aws-ec2-metadata-token": token}
    )
    with urllib.request.urlopen(req, timeout=5) as r:
        return r.read().decode().strip()


def public_ip():
    for _ in range(60):
        try:
            return imds("meta-data/public-ipv4")
        except OSError:
            time.sleep(2)
    sys.exit("no public IPv4 in the instance metadata (launched without one?)")


def passive_ports():
    lo, hi = settings(ENV)["FTPS_PASSIVE_PORTS"].split("-")
    return int(lo), int(hi)


def set_passive_ip(ip):
    """True when /etc/camstead-ftps/env changed."""
    with open(ENV) as f:
        lines = f.read().splitlines()
    want = "FTPS_PASSIVE_IP=" + ip
    out = [want if line.startswith("FTPS_PASSIVE_IP=") else line for line in lines]
    if want not in out:
        out.append(want)
    if out == lines:
        return False
    write_atomic(ENV, "\n".join(out) + "\n", 0o644)
    return True


def change(conf, changes):
    r53 = boto3.client("route53", region_name=conf.get("REGION", "us-east-1"))
    batch = {"Comment": "camstead-ftps-ondemand", "Changes": changes}
    info = r53.change_resource_record_sets(HostedZoneId=conf["ZONE_ID"], ChangeBatch=batch)
    return r53, info["ChangeInfo"]["Id"]


def record(conf, action, ip):
    return {
        "Action": action,
        "ResourceRecordSet": {"Name": conf["NAME"], "Type": "A", "TTL": TTL, "ResourceRecords": [{"Value": ip}]},
    }


def count_transfers(lo, hi):
    """A counter of new connections to the passive ports (reset at boot)."""
    rules = f"""table inet {TABLE} {{}}
delete table inet {TABLE}
table inet {TABLE} {{
  counter transfers {{}}
  chain input {{
    type filter hook input priority 0; policy accept;
    tcp dport {lo}-{hi} tcp flags & (syn | ack) == syn counter name "transfers"
  }}
}}
"""
    subprocess.run(["nft", "-f", "-"], input=rules, text=True, check=True)


def transfers():
    out = subprocess.run(
        ["nft", "-j", "list", "counter", "inet", TABLE, "transfers"], capture_output=True, text=True
    )
    if out.returncode != 0:
        return None
    for item in json.loads(out.stdout).get("nftables", []):
        if "counter" in item:
            return item["counter"]["packets"]
    return None


def transfer_open(lo, hi):
    for path in ("/proc/net/tcp", "/proc/net/tcp6"):
        try:
            with open(path) as f:
                rows = f.read().splitlines()[1:]
        except FileNotFoundError:
            continue
        for row in rows:
            cols = row.split()
            port = int(cols[1].rsplit(":", 1)[1], 16)
            if cols[3] == "01" and lo <= port <= hi:  # 01: ESTABLISHED
                return True
    return False


def shell_open():
    for pid in os.listdir("/proc"):
        if pid.isdigit():
            try:
                with open(f"/proc/{pid}/comm") as f:
                    if f.read().startswith("ssm-session-wor"):
                        return True
            except OSError:
                pass
    return False


def touch():
    with open(run_file("last-use"), "w") as f:
        f.write(str(uptime()))


def up(_args):
    # A start (or an install on a running host) gets the whole idle window.
    touch()
    conf = settings(CONF)
    ip = public_ip()
    with open(run_file("address"), "w") as f:
        f.write(ip)
    print("passive IP:", ip, "(written)" if set_passive_ip(ip) else "(as it was)")
    count_transfers(*passive_ports())
    r53, change_id = change(conf, [record(conf, "UPSERT", ip)])
    r53.get_waiter("resource_record_sets_changed").wait(Id=change_id, WaiterConfig={"Delay": 10, "MaxAttempts": 40})
    print(f"{conf['NAME']} -> {ip}")


def down(_args):
    conf = settings(CONF)
    try:
        with open(run_file("address")) as f:
            ip = f.read().strip()
    except FileNotFoundError:
        ip = public_ip()
    # Deleting the exact record fails unless it still names this boot's
    # address, so a newer host's record is never parked.
    try:
        change(conf, [record(conf, "DELETE", ip), record(conf, "CREATE", PARKED)])
        print(f"{conf['NAME']} parked at {PARKED}")
    except ClientError as e:
        if e.response["Error"]["Code"] != "InvalidChangeBatch":
            raise
        print(f"{conf['NAME']} doesn't name {ip}: left as it is")


def idle(args):
    conf = settings(CONF)
    minutes = args.minutes if args.minutes is not None else float(conf.get("IDLE_MINUTES", "60"))
    if minutes <= 0:
        print("idle: never powers off (IDLE_MINUTES=0)")
        return
    if not os.path.exists("/var/lib/cloud/instance/boot-finished"):
        print("idle: the first boot's setup is still running")
        return
    lo, hi = passive_ports()
    seen_path = run_file("transfers")
    count = transfers()
    try:
        with open(seen_path) as f:
            seen = int(f.read())
    except (FileNotFoundError, ValueError):
        seen = 0
    if count is not None:
        with open(seen_path, "w") as f:
            f.write(str(count))
    if (count is not None and count > seen) or transfer_open(lo, hi) or shell_open():
        touch()
        print("idle: in use")
        return
    try:
        with open(run_file("last-use")) as f:
            since = float(f.read())
    except (FileNotFoundError, ValueError):
        # No mark (`up` sets one): the window starts now, never at the boot,
        # which on a host on for days would power it off at once.
        touch()
        print(f"idle: 0 of {minutes:g} minutes")
        return
    idle_minutes = (uptime() - since) / 60
    if idle_minutes < minutes:
        print(f"idle: {idle_minutes:.0f} of {minutes:g} minutes")
        return
    print(f"idle: {idle_minutes:.0f} minutes without a transfer; powering off (the instance stops)")
    subprocess.run(["systemctl", "poweroff"], check=True)


def install(args):
    conf = f"ZONE_ID={args.zone_id}\nNAME={args.name}\nIDLE_MINUTES={args.idle_minutes:g}\nREGION={args.region}\n"
    write_atomic(CONF, conf, 0o644)
    units = {
        "camstead-ftps-address.service": ADDRESS_UNIT % {"self": SELF},
        "camstead-ftps-refresh.service": REFRESH_UNIT,
        "camstead-ftps-idle.service": IDLE_UNIT % {"self": SELF},
        "camstead-ftps-idle.timer": IDLE_TIMER,
    }
    for name, text in units.items():
        write_atomic(os.path.join(UNITS, name), text, 0o644)
    systemctl = ["systemctl", "--quiet"]
    subprocess.run(systemctl + ["daemon-reload"], check=True)
    enable = ["camstead-ftps-address.service", "camstead-ftps-refresh.service", "camstead-ftps-idle.timer"]
    subprocess.run(systemctl + ["enable"] + enable, check=True)
    was_up = subprocess.run(systemctl + ["is-active", "camstead-ftps-address.service"]).returncode == 0
    # Started as a unit, so that its ExecStop parks the record at shutdown.
    subprocess.run(systemctl + ["start", "camstead-ftps-address.service"], check=True)
    if was_up:
        up(args)
    subprocess.run(systemctl + ["start", "camstead-ftps-idle.timer"], check=True)
    # A running service learns this boot's passive IP.
    subprocess.run(systemctl + ["try-restart", "camstead-ftps.service"], check=True)
    print(f"on demand: {args.name} in zone {args.zone_id}, off after {args.idle_minutes:g} idle minutes")


def main():
    parser = argparse.ArgumentParser(prog="camstead-ftps-ondemand")
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("up").set_defaults(run=up)
    sub.add_parser("down").set_defaults(run=down)
    sub.add_parser("touch").set_defaults(run=lambda _args: (touch(), print("idle: counted as use now")))
    p = sub.add_parser("idle")
    p.add_argument("--minutes", type=float)
    p.set_defaults(run=idle)
    p = sub.add_parser("install")
    p.add_argument("--zone-id", required=True)
    p.add_argument("--name", required=True)
    p.add_argument("--idle-minutes", type=float, default=60)
    p.add_argument("--region", default="us-east-1")
    p.set_defaults(run=install)
    args = parser.parse_args()
    args.run(args)


if __name__ == "__main__":
    main()
