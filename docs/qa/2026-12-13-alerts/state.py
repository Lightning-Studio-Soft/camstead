#!/usr/bin/env python3
"""What the QA hub stored for the app's alerts (README.md): per camera, the
snooze and each mode's kinds that are on; `--json` prints the stored JSON.
  state.py <hub data dir> <owner token file> [device name] [--json | --end]
--end drops every snooze in the stored settings (between runs).
"""
import json, sqlite3, ssl, sys, urllib.request
from datetime import datetime, timezone

data, tokenfile = sys.argv[1], sys.argv[2]
if "--end" in sys.argv:
    # Ends every snooze by editing the stored settings (the app's token isn't ours to use).
    rw = sqlite3.connect(f"{data}/hub.db", timeout=10)
    for dev, text in rw.execute("select id, notifications_json from devices where notifications_json is not null").fetchall():
        stored = json.loads(text)
        for cam in (stored.get("cameras") or {}).values():
            cam.pop("snoozedUntil", None)
        rw.execute("update devices set notifications_json = ? where id = ?", (json.dumps(stored), dev))
    rw.commit()
    print("snoozes ended")
    sys.exit()
name = next((a for a in sys.argv[3:] if not a.startswith("--")), "Camstead Alerts QA")
db = sqlite3.connect(f"file:{data}/hub.db?mode=ro", uri=True)
row = db.execute("select notifications_json from devices where name = ?", (name,)).fetchone()
ctx = ssl.create_default_context(); ctx.check_hostname = False; ctx.verify_mode = ssl.CERT_NONE
req = urllib.request.Request("https://127.0.0.1:18451/v1/cameras",
                             headers={"Authorization": "Bearer " + open(tokenfile).read().strip()})
listed = json.load(urllib.request.urlopen(req, context=ctx))
names = {c["id"]: c["name"] for c in (listed["cameras"] if isinstance(listed, dict) else listed)}
stored = json.loads(row[0]) if row and row[0] else {}
if "--json" in sys.argv:
    print(json.dumps(stored, indent=1)); sys.exit()
print("now", datetime.now(timezone.utc).strftime("%H:%M:%SZ"))
for cid, cam in (stored.get("cameras") or {}).items():
    modes = {m: ",".join(k for k, on in (cam.get(m) or {}).items() if on) or "-" for m in ("home", "away") if m in cam}
    print(f"{names.get(cid, cid[:8])}: snoozedUntil={cam.get('snoozedUntil')} {modes}")
if not stored.get("cameras"):
    print("nothing stored for", name, "(defaults)")
