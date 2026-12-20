"""One timed ring on an Android emulator (README.md): ring the fake doorbell,
wait for the alert, tap the alert itself, wait for the live page's first frame.
  [HOLD=<s>] [FREEZE=<s>] [ASLEEP=<s>] [WHAT=event] DEV=emulator-5670 python3 -I time_ring.py warm|cold [away]
Prints: ring→alert, tap→ring opened (the app has the tap), tap→first frame
(WHAT=event: a person seen instead, tap→the event's first picture), then the
app's own timing lines (the link, the helper's session, the video).
Needs adb on PATH and rig.sh's hub running. Never sounds anything."""
import calendar, os, re, subprocess, sys, time, xml.etree.ElementTree as ET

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

# ASLEEP=<s> (warm only): the app is frozen for <s> seconds once its alert shows
# and let go at the tap, as on an iPhone, where another process shows the alert
# and the app sleeps until the tap. FREEZE gives the app the seconds between the
# ring and the tap to find its link dead by itself; this doesn't.
ASLEEP = float(os.environ.get("ASLEEP", "0"))

# WHAT=event: an ordinary alert (a person), timed to the event page's first
# picture. An app without the "[event] first picture" line is timed by the hub
# answering for the event's snapshot through the helper (rig.sh's hub.log, with
# HUB_LOG=info,camstead_hub::remote=debug; away only).
WHAT = os.environ.get("WHAT", "ring")
RUN = os.environ.get("RUN", os.path.join(HERE, "private", "run"))
STEPS = ("[remote] session open", "[hub] the helper answered", "[hub] home answered",
         "[hub] the session through the helper", "[live] answer for", "[live] alert picture", "[hub] link ")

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

def hub_sent_snapshot(since):
    """When the hub first answered with an event's snapshot through the helper."""
    try:
        log = open(os.path.join(RUN, "hub.log"), errors="replace").read()[-400_000:]
    except OSError:
        return None
    for line in re.sub(r"\x1b\[[0-9;]*m", "", log).splitlines():
        if "tunnel request" not in line or "/v1/events/" not in line or "/snapshot" not in line or "status=200" not in line:
            continue
        m = re.match(r"(\d{4}-\d\d-\d\dT[\d:]+)\.(\d+)Z", line)
        if not m: continue
        t = calendar.timegm(time.strptime(m.group(1), "%Y-%m-%dT%H:%M:%S")) + float("0." + m.group(2))
        if t >= since: return t
    return None

def asleep(seconds, wake=None):
    """Stops the app's process (SIGSTOP, needs root), then lets it go: after
    the shell command [wake] if given, as a tap wakes a phone's app. Not
    `am freeze`: Android lets the app run again within seconds, with --sticky
    too. A run where it ran meanwhile doesn't count. Returns when it woke."""
    pid = sh(f"pidof {PKG}").strip()
    assert pid.isdigit(), "the app isn't running: nothing to stop"
    state = lambda: sh(f"grep State: /proc/{pid}/status").split()[1:2]
    lines = lambda: len(adb("logcat", "-d", "-s", "flutter:I").splitlines())
    try:
        sh(f"kill -STOP {pid}"); time.sleep(1); before = lines(); time.sleep(seconds - 1)
        assert state() == ["T"] and lines() == before, "the app ran while it was meant to be asleep"
        t = time.time()
        if wake: sh(f"{wake}; kill -CONT {pid}")
        return t
    finally:
        sh(f"kill -CONT {pid}")

def main():
    mode = sys.argv[1]; away = len(sys.argv) > 2 and sys.argv[2] == "away"
    if (FREEZE or ASLEEP) and mode != "warm":
        print("FREEZE and ASLEEP need warm: a cold run has no process to freeze"); return 2
    if WHAT not in ("ring", "event"):
        print("WHAT is ring or event"); return 2
    off = device_offset()
    sh("input keyevent HOME"); time.sleep(2)
    if mode == "cold":
        sh(f"am kill {PKG}"); time.sleep(2)
        assert not sh(f"pidof {PKG}").strip(), "process still there"
    sh("cmd notification cancel_all 2>/dev/null; service call notification 1 >/dev/null")
    adb("logcat", "-c")
    if FREEZE: asleep(FREEZE)
    if HOLD: sh(f"iptables -I OUTPUT {HOLD_RULE}")
    t_ring = time.time()
    subprocess.run([os.path.join(HERE, "rig.sh"), WHAT], capture_output=True)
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
    tap = f"input tap {xy[0]} {xy[1]}"
    t_tap = asleep(ASLEEP, wake=tap) if ASLEEP else time.time()
    if not ASLEEP: sh(tap)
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
            fm = re.search(r"\[live\] first frame in (\d+) ms(.*)" if WHAT == "ring"
                           else r"\[event\] first picture in (\d+) ms,?(.*)", line)
            if fm and frame is None: frame = t; ms = int(fm.group(1)); via = fm.group(2).strip()
        if WHAT == "event" and frame is None and (sent := hub_sent_snapshot(t_tap)):
            # The app may still say it in this very moment, from its alert.
            if time.time() - sent > 2: frame = sent; ms = "?"; via = "the hub answered"
    print(f"{mode}{' away' if away else ''}{f', frozen {FREEZE:g} s' if FREEZE else ''}{f', asleep {ASLEEP:g} s until the tap' if ASLEEP else ''}: {WHAT}->alert {t_alert - t_ring:.2f} s"
          f" | tap->opened {(opened - t_tap) if opened else float('nan'):.2f} s"
          f" | tap->first {'frame' if WHAT == 'ring' else 'picture'} {(frame - t_tap) if frame else float('nan'):.2f} s"
          f" (page {ms} ms{' ' + via if frame and via else ''}{', helper won the race' if helper else ''}{', reopened when the link came back' if reopened else ''})")
    print("\n".join(steps))
    sh("input keyevent BACK"); time.sleep(1); sh("input keyevent HOME")
    return 0

if __name__ == "__main__":
    sys.exit(main())
