"""What the closed app takes when it starts again on an Android emulator
(README.md "One tap, one page"): nothing twice, and no link from before.
  DEV=emulator-5670 python3 -I cold_tap.py
The app is paired with rig.sh's hub, its alerts on. The pairing link here is
made up: the pair screen opens for it and nothing is paired. Each step prints
how often the app's log said it opened a ring and a link; a wrong count ends
with exit code 1. Needs adb on PATH and the rig running. Never sounds anything."""
import os, re, subprocess, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from time_ring import HERE, PKG, adb, notification_xy, ring_alert_present, sh

LINK = "camstead://pair?v=1&c=made-up"
VIEW = f"am start -a android.intent.action.VIEW -d '{LINK}' -p {PKG}"
# As a home screen's icon starts it.
ICON = (f"am start -a android.intent.action.MAIN -c android.intent.category.LAUNCHER"
        f" -f 0x10200000 -n {PKG}/.MainActivity")
failed = False
rang = 0.0  # a doorbell rings once every 30 s

def until(what, seconds=90, every=0.3):
    end = time.time() + seconds
    while time.time() < end:
        got = what()
        if got: return got
        time.sleep(every)
    return None

def log():
    return adb("logcat", "-d", "-v", "time", "-s", "flutter:I")

def end_process():
    sh("input keyevent HOME")
    # Only a process in the background is ended, which a busy phone takes a
    # while to call it.
    assert until(lambda: not sh(f"am kill {PKG}; pidof {PKG}").strip(), 60, 1), "process still there"

def drop_task():
    """Swiped away from Recents: the next start makes a task of its own."""
    ids = lambda: re.findall(r"taskId=(\d+): " + re.escape(PKG) + "/", sh("am stack list"))
    for i in ids(): sh(f"am stack remove {i}")
    assert until(lambda: not ids(), 10), "the task is still there"

def first_intent():
    """The action of the intent Android keeps for the app's task."""
    out = sh("dumpsys activity activities")
    m = re.search(r"Hist\s+#0:[^\n]*" + re.escape(PKG) + r".*?Intent \{ act=(\S+)", out, re.S)
    return m.group(1) if m else "none"

def step(name, do, rings, links, starts=True):
    """Runs do, waits for what it should open and, when the app starts, for
    push to be set up (a second report comes by then), and counts both."""
    global failed
    adb("logcat", "-c")
    do()
    lines = lambda s: [l for l in log().splitlines() if s in l]
    ring, link = "[push] ring opened", "[links] opening a camstead://pair"
    until(lambda: len(lines(ring)) >= rings and len(lines(link)) >= links
          and (not starts or lines("device registered for alerts")))
    time.sleep(3)
    got = len(lines(ring)), len(lines(link))
    ok = got == (rings, links); failed |= not ok
    print(f"{'ok  ' if ok else 'FAIL'} {name}: rings opened {got[0]} (want {rings}), links {got[1]} (want {links})")
    for l in lines(ring) + lines(link): print("     " + l.strip())

def tap_ring():
    global rang
    rang = time.time()
    sh("cmd notification cancel_all 2>/dev/null; service call notification 1 >/dev/null")
    subprocess.run([os.path.join(HERE, "rig.sh"), "ring"], capture_output=True)
    assert until(ring_alert_present, 60, 0.2), "no alert in 60 s"
    sh("cmd statusbar expand-notifications"); time.sleep(1.5)
    xy = until(notification_xy, 15)
    assert xy, "alert not found in the shade"
    sh(f"input tap {xy[0]} {xy[1]}")

def main():
    sh(f"am force-stop {PKG}")
    step("a link starts the closed app", lambda: sh(VIEW), 0, 1)
    end_process(); print(f"     the task's first intent: {first_intent()}")
    step("a ring's alert starts it again", tap_ring, 1, 0)
    end_process()
    step("its icon starts it again", lambda: sh(ICON), 0, 0)
    end_process()
    step("the same link again, the app closed", lambda: sh(VIEW), 0, 1)
    step("the same link again, the app open", lambda: sh(VIEW), 0, 1, starts=False)
    end_process(); drop_task(); time.sleep(max(0, 31 - (time.time() - rang)))
    step("a ring's alert starts it, no task left", tap_ring, 1, 0)
    end_process(); print(f"     the task's first intent: {first_intent()}")
    step("its icon starts it again", lambda: sh(ICON), 0, 0)
    sh("input keyevent HOME")
    return 1 if failed else 0

if __name__ == "__main__":
    sys.exit(main())
