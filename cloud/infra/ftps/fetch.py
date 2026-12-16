#!/usr/bin/python3
"""camstead-ftps on its host (cloud/infra/ftps): fetches the server's token
(SSM /camstead/<env>/ftps) and its binary (the artifact bucket, where
`make ftps-deploy` puts it), and restarts the service when either changed.

    camstead-ftps-fetch [--restart]

Settings in /etc/camstead-ftps/fetch.conf (setup.sh.tftpl writes it). Never
prints the token.
"""

import hashlib
import json
import os
import subprocess
import sys
import tempfile

import boto3
from botocore.exceptions import ClientError

CONF = "/etc/camstead-ftps/fetch.conf"
TOKEN = "/etc/camstead-ftps/token"
BINARY = "/usr/local/bin/camstead-ftps"
SERVICE = "camstead-ftps.service"


def settings():
    out = {}
    with open(CONF) as f:
        for line in f:
            line = line.strip()
            if line and not line.startswith("#") and "=" in line:
                key, value = line.split("=", 1)
                out[key] = value
    return out


def write_atomic(path, data, mode):
    fd, tmp = tempfile.mkstemp(dir=os.path.dirname(path), prefix=".fetch-")
    try:
        os.fchmod(fd, mode)
        with os.fdopen(fd, "wb") as f:
            f.write(data)
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp, path)
    except BaseException:
        if os.path.exists(tmp):
            os.unlink(tmp)
        raise


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def fetch_token(conf):
    """True when the token file changed."""
    ssm = boto3.client("ssm", region_name=conf["REGION"])
    raw = ssm.get_parameter(Name=conf["PARAM"], WithDecryption=True)["Parameter"]["Value"]
    token = json.loads(raw)["serverToken"].strip()
    if len(token) < 32:
        sys.exit("token: the one in %s is too short" % conf["PARAM"])
    data = token.encode()
    try:
        with open(TOKEN, "rb") as f:
            if f.read() == data:
                print("token: up to date")
                return False
    except FileNotFoundError:
        pass
    write_atomic(TOKEN, data, 0o600)
    print("token: written from", conf["PARAM"])
    return True


def fetch_binary(conf):
    """True when a new binary was installed."""
    s3 = boto3.client("s3", region_name=conf["REGION"])
    key = conf["KEY"]
    try:
        want = s3.get_object(Bucket=conf["BUCKET"], Key=key + ".sha256")["Body"].read().decode().split()[0]
    except ClientError as e:
        # Without s3:ListBucket a missing object reads as AccessDenied.
        print("binary: none uploaded yet (make ftps-deploy):", e.response["Error"]["Code"])
        return False
    if os.path.exists(BINARY) and sha256_file(BINARY) == want:
        print("binary: up to date", want[:12])
        return False
    body = s3.get_object(Bucket=conf["BUCKET"], Key=key)["Body"].read()
    got = hashlib.sha256(body).hexdigest()
    if got != want:
        sys.exit("binary: checksum %s, expected %s (an upload in progress? run again)" % (got[:12], want[:12]))
    write_atomic(BINARY, body, 0o755)
    print("binary: installed", want[:12])
    return True


def main():
    conf = settings()
    changed = fetch_token(conf)
    changed = fetch_binary(conf) or changed
    if not os.path.exists(BINARY):
        return
    if changed or "--restart" in sys.argv[1:]:
        subprocess.run(["systemctl", "restart", SERVICE], check=True)
        print("service: restarted")
    state = subprocess.run(["systemctl", "is-active", SERVICE], capture_output=True, text=True).stdout.strip()
    print("service:", state)


if __name__ == "__main__":
    main()
