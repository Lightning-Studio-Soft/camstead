#!/usr/bin/env python3
"""Google Play pictures: a headline above the real screen in our own thin frame.

  frames.py <raw folder> <out folder> [phone|tablet ...]

Reads <raw>/<device>/<name>.png (app/test/store/play_shots_test.dart), writes
<out>/android_phone/03_phone_NN_name.png and <out>/android_tablet10/04_tablet10_NN_name.png
(exact size, 24-bit, no alpha, sRGB) and a contact.jpg in each. The same look as the
App Store set (docs/qa/2026-12-13-store-media/frames/frames.py): Lagoon grounds, Plus
Jakarta Sans 800 headlines. Needs chrome and ffmpeg (CHROMIUM=, FFMPEG= to say which).
"""
import os, pathlib, subprocess, sys, tempfile

HERE = pathlib.Path(__file__).resolve().parent
FONTS = HERE.parents[2] / "app/assets/fonts"
SIZES = {  # canvas, the screen's width on it, its corner, the headline's size and top, the screen's top
    # A 16:9 phone screen: the whole phone fits, tab bar and all (the iPhone set lets its taller one run off the bottom).
    "phone": dict(w=1080, h=1920, screen=850, round=115, text=96, top=88, at=330, folder="android_phone", prefix="03_phone"),
    # A 10" tablet on its side (2560 x 1600).
    "tablet": dict(w=2560, h=1600, screen=2000, round=36, text=108, top=64, at=240, folder="android_tablet10", prefix="04_tablet10"),
}
PICTURES = [  # raw name, file name, headline, dark ground
    ("01_cameras", "01_cameras", "All your cameras together", True),
    ("02_live", "02_live", "See who's at the door", False),
    ("03_alerts", "03_alerts", "Only the alerts you want", False),
    ("04_history", "04_history", "Find the moment", False),
    ("05_homeaway", "05_home_away", "Home and Away, automatic", False),
    ("06_snooze", "06_snooze", "Quiet for an hour", True),
    ("07_storage", "07_storage", "Recordings stay on your hub", False),
    ("08_dark", "08_dark", "Light or dark", True),
]
CHROMIUM = os.environ.get("CHROMIUM") or os.environ.get("CHROME") or "chromium"
FFMPEG = os.environ.get("FFMPEG", "ffmpeg")

PAGE = """<!doctype html><meta charset=utf-8><style>
@font-face {{ font-family: Jakarta; src: url('{font}'); font-weight: 200 800 }}
* {{ margin: 0; box-sizing: border-box }}
body {{ width: {w}px; height: {h}px; overflow: hidden; position: relative; background: {ground} }}
h1 {{ position: absolute; left: 0; right: 0; top: {top}px; padding: 0 {pad}px; text-align: center; text-wrap: balance;
     font: 800 {text}px/1.12 Jakarta; letter-spacing: -0.025em; color: {ink} }}
.phone {{ position: absolute; left: {left}px; top: {at}px; width: {outer}px; padding: {edge}px; border-radius: {outer_round}px;
     background: {frame}; box-shadow: 0 {s1}px {s2}px rgba(3, 40, 37, {shade}), 0 0 0 2px {line} }}
.phone img {{ display: block; width: {screen}px; border-radius: {round}px }}
</style><h1>{words}</h1><div class=phone><img src="{shot}"></div>"""


def make(device, conf, raw, out):
    src = raw / device
    folder = out / conf["folder"]
    folder.mkdir(parents=True, exist_ok=True)
    done = []
    for rawname, name, words, dark in PICTURES:
        shot = src / f"{rawname}.png"
        if not shot.exists():
            continue
        edge = round(conf["w"] * 0.012)
        outer = conf["screen"] + 2 * edge
        html = PAGE.format(
            font=(next(FONTS.glob("*Jakarta*"))).as_uri(), words=words, shot=shot.resolve().as_uri(), **conf | {
                "left": (conf["w"] - outer) // 2, "outer": outer, "edge": edge, "outer_round": conf["round"] + edge, "pad": round(conf["w"] * 0.07),
                "ground": "linear-gradient(180deg, #0B7A72 0%, #053F3B 100%)" if dark else "linear-gradient(180deg, #CDEEEA 0%, #F1F8F7 100%)",
                "ink": "#FFFFFF" if dark else "#053F3B", "frame": "#042B28" if dark else "#0A3A36", "line": "rgba(255,255,255,.22)" if dark else "rgba(5,63,59,.25)",
                "s1": round(conf["w"] * 0.02), "s2": round(conf["w"] * 0.06), "shade": ".45" if dark else ".22"})
        with tempfile.TemporaryDirectory() as t:
            page, png = pathlib.Path(t) / "p.html", pathlib.Path(t) / "p.png"
            page.write_text(html)
            subprocess.run([CHROMIUM, "--headless=new", "--no-sandbox", "--disable-gpu", "--hide-scrollbars", "--force-device-scale-factor=1", "--force-color-profile=srgb",
                            "--allow-file-access-from-files", f"--user-data-dir={t}/u", f"--window-size={conf['w']},{conf['h']}", f"--screenshot={png}", page.as_uri()],
                           check=True, capture_output=True, timeout=120)
            final = folder / f"{conf['prefix']}_{name}.png"
            subprocess.run([FFMPEG, "-v", "error", "-y", "-i", png, "-vf", f"crop={conf['w']}:{conf['h']}:0:0", "-pix_fmt", "rgb24",
                            "-color_primaries", "bt709", "-color_trc", "iec61966-2-1", final], check=True)
            done.append(final)
    if done:
        width = 420 if conf["w"] < conf["h"] else 640
        inputs = [a for f in done for a in ("-i", f)]
        graph = "".join(f"[{i}]scale={width}:-1[s{i}];" for i in range(len(done))) + "".join(f"[s{i}]" for i in range(len(done)))
        graph += f"hstack={len(done)}" if len(done) > 1 else "null"
        subprocess.run([FFMPEG, "-v", "error", "-y", *inputs, "-filter_complex", graph, "-frames:v", "1", "-q:v", "2", folder / "contact.jpg"], check=True)
    print(device, len(done), "pictures")


raw, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
for device in sys.argv[3:] or SIZES:
    make(device, SIZES[device], raw, out)
