"""One timed ring on the iOS Simulator, on the Mac (README.md, "Rerun (iOS)").
  python3 ring_ios.py warm|cold [label]       (from the folder holding sim.udid and ui/)
warm: the app was opened, then sent behind with Home 2 s (IDLE=<s>) before the ring.
cold: the app's process was ended first (simctl terminate); the tap starts it.
DoorbellUI.testRing rings the fake doorbell, waits for the alert and taps it;
this reads the app's log (the Simulator's, same clock as the Mac) for
"[push] ring opened" and "[live] first frame in N ms".
Prints: ring->alert, tap->ring opened (the app has the tap), tap->first frame.
Never presses Answer or Talk; never sounds anything."""
import datetime, glob, os, re, subprocess, sys, threading, time

os.environ.setdefault("DEVELOPER_DIR", "/Applications/Xcode-27.1.app/Contents/Developer")
HERE = os.getcwd()
SIM = open(os.path.join(HERE, "sim.udid")).read().strip()
APP = "com.mycamstead.app"
LOG = os.environ.get("OUT", os.path.join(HERE, "runs"))
IDLE = float(os.environ.get("IDLE", "2"))  # warm: seconds behind Home before the ring
os.makedirs(LOG, exist_ok=True)


def simctl(*a):
    return subprocess.run(["xcrun", "simctl", *a], capture_output=True, text=True)


def ui(test, cls="DoorbellUI", **kv):
    env = dict(os.environ, **{f"TEST_RUNNER_{k}": str(v) for k, v in kv.items()})
    run = glob.glob(os.path.join(HERE, "ui/dd/Build/Products/*.xctestrun"))[0]
    p = subprocess.run(["xcodebuild", "test-without-building", "-xctestrun", run,
                        "-destination", f"id={SIM}", f"-only-testing:DoorbellUITests/{cls}/{test}"],
                       capture_output=True, text=True, env=env)
    return p.returncode, p.stdout + p.stderr


def marker(out, name):
    m = re.search(rf"^{name} (.*)$", out, re.M)
    return m.group(1).strip() if m else None


def main():
    mode = sys.argv[1]
    label = sys.argv[2] if len(sys.argv) > 2 else ""
    stamp = time.strftime("%H%M%S")
    lines = []  # (epoch, text) from the app's log

    log = subprocess.Popen(["xcrun", "simctl", "spawn", SIM, "log", "stream", "--style", "compact",
                            "--predicate", 'process == "Runner"'],
                           stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)

    def read():
        for line in log.stdout:
            m = re.match(r"(\d{4}-\d\d-\d\d \d\d:\d\d:\d\d\.\d+)", line)
            if m:
                t = datetime.datetime.strptime(m.group(1)[:26], "%Y-%m-%d %H:%M:%S.%f").timestamp()
                lines.append((t, line.rstrip()))

    threading.Thread(target=read, daemon=True).start()
    if mode == "cold":
        simctl("terminate", SIM, APP); time.sleep(2)
    else:
        simctl("launch", SIM, APP); time.sleep(10)  # the app's link is up again
        ui("testHome"); time.sleep(IDLE)
    code, out = ui("testRing")
    open(os.path.join(LOG, f"{stamp}-{mode}{'-' + label if label else ''}.ui.txt"), "w").write(out)
    ring, alert, tap, seen = (float(marker(out, k)) if marker(out, k) else None
                              for k in ("RING_EPOCH", "ALERT_EPOCH", "TAP_EPOCH", "FRAME_EPOCH"))
    # XCTest's tap waits for SpringBoard to settle (about 1.9 s) before the
    # touch: time the tap from its "Synthesize event", not from TAP_EPOCH.
    tm = re.search(r"t =\s+([\d.]+)s Tap .*?t =\s+([\d.]+)s\s+Synthesize event", out, re.S)
    if tap is not None and tm:
        tap += float(tm.group(2)) - float(tm.group(1))
    if alert is None:
        log.terminate()
        sent = marker(out, "RING_SENT") or "-"
        why = "" if sent.startswith("200") else f", the ring wasn't sent ({sent[:40]}): is tunnels.sh's ring port up?"
        print(f"{mode} {label}: no alert (xcodebuild exit {code}{why}); see {LOG}"); return 1
    opened = frame = None; ms = via = ""; helper = reopened = False
    # The app's own "[live] first frame" line (once per page: a page left open
    # by an earlier ring doesn't log it again), else "Live · …" as the UI test saw it.
    deadline = time.time() + 5 if seen else tap + 60
    while frame is None and time.time() < deadline:
        time.sleep(0.3)
        for t, line in list(lines):
            if t < ring: continue
            if "[push] ring opened" in line and opened is None: opened = t
            if "helper answered first" in line: helper = True
            if "the hub is back" in line: reopened = True
            fm = re.search(r"\[live\] first frame in (\d+) ms(.*)", line)
            if fm and frame is None: frame = t; ms = fm.group(1); via = fm.group(2).strip()
    time.sleep(1)
    log.terminate()
    open(os.path.join(LOG, f"{stamp}-{mode}{'-' + label if label else ''}.app.txt"), "w").write(
        "\n".join(l for t, l in lines if t >= ring - 1))
    nan = float("nan")
    if frame is None and seen: frame = seen; via = "seen by the UI test"
    print(f"{mode}{' ' + label if label else ''}: ring->alert {alert - ring:.2f} s"
          f" | tap->opened {(opened - tap) if opened else nan:.2f} s"
          f" | tap->first frame {(frame - tap) if frame else nan:.2f} s"
          f" (page {ms or '-'} ms{' ' + via if via else ''}{', helper won the race' if helper else ''}"
          f"{', reopened when the link came back' if reopened else ''}; before: {marker(out, 'APP_STATE_BEFORE')})")
    # Back to Home (the page's back arrow), like BACK on Android, then the home screen.
    ui("testTapAt", cls="AlertsUI", X="0.07", Y="0.103"); time.sleep(1)
    ui("testHome")
    return 0


sys.exit(main())
