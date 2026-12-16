"""A phone on the home network, played from another computer (README here):
reads Pair a phone's link, checks the hub's certificate against the link's
fingerprint, asks to join (POST /v1/pair, ADR 0107), waits to be approved,
then lists the cameras and fetches a snapshot with its own token.
  python3 -I phone.py <link file> <out dir> [wait seconds]
Prints one line per step; writes snapshot.jpg into <out dir>."""
import base64, hashlib, http.client, json, os, secrets, ssl, sys, time
from urllib.parse import urlparse, parse_qs

link = open(sys.argv[1]).read().strip()
out = sys.argv[2]
wait = int(sys.argv[3]) if len(sys.argv) > 3 else 300
q = {k: v[0] for k, v in parse_qs(urlparse(link).query).items()}
address = q["a"].split(",")[0]
host, port = address.rsplit(":", 1)
b64 = lambda b: base64.urlsafe_b64encode(b).decode().rstrip("=")
ctx = ssl.create_default_context()
ctx.check_hostname = False
ctx.verify_mode = ssl.CERT_NONE

def call(method, path, body=None, token=None):
    c = http.client.HTTPSConnection(host, int(port), context=ctx, timeout=15)
    c.connect()
    fp = b64(hashlib.sha256(c.sock.getpeercert(binary_form=True)).digest())
    if fp != q["fp"].rstrip("="):
        sys.exit("FAIL: the certificate isn't the link's")
    headers = {"content-type": "application/json"} if body is not None else {}
    if token:
        headers["authorization"] = "Bearer " + token
    c.request(method, path, json.dumps(body) if body is not None else None, headers)
    r = c.getresponse()
    data = r.read()
    c.close()
    return r.status, data

token = b64(secrets.token_bytes(32))
code, data = call("POST", "/v1/pair", {
    "code": q["c"].rstrip("="), "deviceName": "QA phone", "platform": "android",
    "publicKey": b64(secrets.token_bytes(32)), "requests": 1,
    "tokenHash": hashlib.sha256(token.encode()).hexdigest()})
print(f"phone: asks to join at {address} (certificate pinned): HTTP {code}", flush=True)
if code != 202:
    sys.exit(f"FAIL: {data[:200]!r}")
end = time.time() + wait
while time.time() < end:
    code, data = call("GET", "/v1/cameras", token=token)
    if code == 200:
        break
    time.sleep(2)
print(f"phone: its token after approval: HTTP {code}", flush=True)
if code != 200:
    sys.exit("FAIL: never approved")
cams = json.loads(data)
cams = cams.get("cameras", cams) if isinstance(cams, dict) else cams
print("phone: cameras " + ", ".join(f"{c.get('name')} {c.get('status')}" for c in cams), flush=True)
if cams:
    code, data = call("GET", f"/v1/cameras/{cams[0]['id']}/snapshot", token=token)
    with open(os.path.join(out, "snapshot.jpg"), "wb") as f:
        f.write(data)
    jpeg = data[:2] == b"\xff\xd8"
    print(f"phone: snapshot HTTP {code}, {len(data)} bytes, jpeg {jpeg}", flush=True)
