"""Tap or list what's on an emulator's screen through uiautomator (README.md).
  DEV=emulator-5660 python3 -I android_tap.py list | <label>
`<label>` is matched (case-insensitive, substring) against text, content-desc and
resource id; the first match is tapped at its centre. Needs `adb` on PATH."""
import os, re, subprocess, sys, xml.etree.ElementTree as ET

ADB = ["adb", "-s", os.environ.get("DEV", "emulator-5660")]
def sh(cmd):
    return subprocess.run(ADB + ["shell", cmd], capture_output=True, text=True).stdout
def dump():
    sh("uiautomator dump /sdcard/u.xml")
    out = sh("cat /sdcard/u.xml")
    return ET.fromstring(out[out.index("<?xml"):])
def centre(node):
    x1, y1, x2, y2 = map(int, re.findall(r"\d+", node.get("bounds")))
    return (x1 + x2) // 2, (y1 + y2) // 2

root = dump()
if sys.argv[1] == "list":
    for n in root.iter("node"):
        if n.get("text") or n.get("content-desc"):
            print(repr(n.get("text") or n.get("content-desc")), n.get("bounds"))
    sys.exit()
want = sys.argv[1].lower()
for n in root.iter("node"):
    if any(want in n.get(k, "").lower() for k in ("text", "content-desc", "resource-id")):
        x, y = centre(n)
        sh(f"input tap {x} {y}")
        print("tapped", sys.argv[1], x, y)
        sys.exit()
print("NOT FOUND", sys.argv[1])
sys.exit(1)
