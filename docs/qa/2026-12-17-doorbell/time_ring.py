"""One timed ring on an Android emulator (README.md): ring the fake doorbell,
wait for the alert, tap the alert itself, wait for the live page's first frame.
  [HOLD=<s>] [FREEZE=<s>] DEV=emulator-5670 python3 -I time_ring.py warm|cold [away]
Prints: ring→alert, tap→ring opened (the app has the tap), tap→first frame,
then the app's own timing lines (the link, the helper's session, the video).
Needs adb on PATH and rig.sh's hub running. Never sounds anything."""
import os, re, subprocess, sys, time, xml.etree.ElementTree as ET

DEV = os.environ.get("DEV", "emulator-5670")
HERE = os.path.dirname(os.path.abspath(__file__))
PKG = "com.mycamstead.app"
# HOLD=<s>: the helper's rendezvous (AWS API Gateway) is unreachable from the ring
# until <s> after the tap, so the tap lands before the helper's session is up.
HOLD = float(os.environ.get("HOLD", "0"))
HOLD_RULE = "-p tcp --dport 443 -m string --string execute-api --algo bm -j DROP"

# FREEZE=<s> (warm only): the app is frozen for <s> seconds, as a phone asleep
# does to it, and let go just before the ring. Past 10 s the hub has ended the
# helper's session and the app doesn't know: the dead-link case.
FREEZE = float(os.environ.get("FREEZE", "0"))
STEPS = ("[remote] session open", "[hub] the helper answered", "[hub] home answered",
         "[hub] the session through the helper", "[live] answer for", "[hub] link ")

def adb(*a, **k):
    return subprocess.run(["adb", "-s", DEV, *a], capture_output=True, text=True, **k).stdout

def sh(cmd):
    return adb("shell", cmd)

def device_offset():
    """host time minus device time, seconds (the device clock reads logcat)."""
    best = None
    for _ in range(5):
        t0 = time.time(); d = float(sh("date +%s.%N").strip()); t1 = time.time()
        if best is None or t1 - t0 < best[0]:
            best = (t1 - t0, (t0 + t1) / 2 - d)
    return best[1]

def ring_alert_present():
    out = sh("dumpsys notification --noredact")
    return any(PKG in b and "android.title=" in b and "Front Door" in b
               for b in out.split("NotificationRecord(")[1:])

def notification_xy():
    sh("uiautomator dump /sdcard/u.xml")
    out = sh("cat /sdcard/u.xml")
    root = ET.fromstring(out[out.index("<?xml"):])
    for n in root.iter("node"):
        if n.get("resource-id") == "android:id/title" and "Front Door" in n.get("text", ""):
            x1, y1, x2, y2 = map(int, re.findall(r"\d+", n.get("bounds")))
            return (x1 + x2) // 2, (y1 + y2) // 2
    return None

def freeze_app(seconds):
    """Freezes the app's process (Android 14 and later) and always lets it go."""
    def am(what):
        out = adb("shell", f"am {what} {PKG} 2>&1; echo rc=$?")
        assert "rc=0" in out and "Error" not in out and "Unknown" not in out, f"am {what}: {out.strip()}"
    assert sh(f"pidof {PKG}").strip(), "the app isn't running: nothing to freeze"
    try:
        am("freeze"); time.sleep(seconds)
    finally:
        am("unfreeze")

def main():
    mode = sys.argv[1]; away = len(sys.argv) > 2 and sys.argv[2] == "away"
    if FREEZE and mode != "warm":
        print("FREEZE needs warm: a cold run has no process to freeze"); return 2
    off = device_offset()
    sh("input keyevent HOME"); time.sleep(2)
    if mode == "cold":
        sh(f"am kill {PKG}"); time.sleep(2)
        assert not sh(f"pidof {PKG}").strip(), "process still there"
    sh("cmd notification cancel_all 2>/dev/null; service call notification 1 >/dev/null")
    adb("logcat", "-c")
    if FREEZE: freeze_app(FREEZE)
    if HOLD: sh(f"iptables -I OUTPUT {HOLD_RULE}")
    t_ring = time.time()
    subprocess.run([os.path.join(HERE, "rig.sh"), "ring"], capture_output=True)
    t_alert = None
    while time.time() - t_ring < 60:
        if ring_alert_present():
            t_alert = time.time(); break
        time.sleep(0.1)
    if t_alert is None:
        if HOLD: sh(f"iptables -D OUTPUT {HOLD_RULE}")
        print("no alert in 60 s"); return 1
    sh("cmd statusbar expand-notifications"); time.sleep(1.5)
    xy = notification_xy()
    if xy is None:
        if HOLD: sh(f"iptables -D OUTPUT {HOLD_RULE}")
        print("alert not found in the shade"); return 1
    t_tap = time.time()
    sh(f"input tap {xy[0]} {xy[1]}")
    if HOLD:
        time.sleep(HOLD); sh(f"iptables -D OUTPUT {HOLD_RULE}")
    opened = frame = None; ms = None; helper = reopened = False; steps = []
    while time.time() - t_tap < 60 and frame is None:
        time.sleep(0.3); steps = []
        for line in adb("logcat", "-d", "-v", "epoch", "-s", "flutter:I").splitlines():
            m = re.match(r"\s*(\d+\.\d+)", line)
            if not m: continue
            t = float(m.group(1)) + off
            if t >= t_tap - 1 and frame is None and any(s in line for s in STEPS):
                steps.append(f"  {t - t_tap:+.2f} s {line[line.index('['):].strip()}")
            if "[push] ring opened" in line and opened is None: opened = t
            if "helper answered first" in line: helper = True
            if "the hub is back" in line: reopened = True
            fm = re.search(r"\[live\] first frame in (\d+) ms(.*)", line)
            if fm and frame is None: frame = t; ms = int(fm.group(1)); via = fm.group(2).strip()
    print(f"{mode}{' away' if away else ''}{f', frozen {FREEZE:g} s' if FREEZE else ''}: ring->alert {t_alert - t_ring:.2f} s"
          f" | tap->opened {(opened - t_tap) if opened else float('nan'):.2f} s"
          f" | tap->first frame {(frame - t_tap) if frame else float('nan'):.2f} s"
          f" (page {ms} ms{' ' + via if frame and via else ''}{', helper won the race' if helper else ''}{', reopened when the link came back' if reopened else ''})")
    print("\n".join(steps))
    sh("input keyevent BACK"); time.sleep(1); sh("input keyevent HOME")
    return 0

if __name__ == "__main__":
    sys.exit(main())
