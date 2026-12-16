"""A HomeKit camera made with HAP-python (Apache-2.0), an implementation of
HAP independent of the hub's: its pair-setup and pair-verify, its encrypted
sessions, its mDNS advertisement (python-zeroconf), its Camera RTP Stream
Management (SRTP keys echoed, as HAP-python does), with ffmpeg sending a
test pattern and a 1 kHz tone (Opus) over SRTP. A Motion Sensor service
and, with --doorbell, a Doorbell service; a small control server sets them.

Only for docs/qa/2026-10-22-homekit/homekit_qa.sh, inside its network
namespace. Made-up setup code and id.

    python3 fake_camera.py --address 10.77.0.2 --port 51826 --control 18931 \
        --state private/run/hap-python.state
"""

import argparse
import asyncio
import json
import logging
import subprocess
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import parse_qs, urlparse

from pyhap import camera
from pyhap.accessory_driver import AccessoryDriver

ap = argparse.ArgumentParser()
ap.add_argument("--address", required=True)
ap.add_argument("--port", type=int, default=51826)
ap.add_argument("--control", type=int, default=18931)
ap.add_argument("--state", required=True)
ap.add_argument("--code", default="031-45-154")
ap.add_argument("--mac", default="0E:12:A7:C3:55:F2")
ap.add_argument("--name", default="HAP-python Cam")
ap.add_argument("--doorbell", action="store_true")
args = ap.parse_args()

logging.basicConfig(level=logging.DEBUG, format="%(asctime)s [%(name)s] %(message)s")
for noisy in ("zeroconf", "asyncio"):
    logging.getLogger(noisy).setLevel(logging.INFO)

OPTIONS = {
    "video": {
        "codec": {
            "profiles": [
                camera.VIDEO_CODEC_PARAM_PROFILE_ID_TYPES["BASELINE"],
                camera.VIDEO_CODEC_PARAM_PROFILE_ID_TYPES["MAIN"],
                camera.VIDEO_CODEC_PARAM_PROFILE_ID_TYPES["HIGH"],
            ],
            "levels": [
                camera.VIDEO_CODEC_PARAM_LEVEL_TYPES["TYPE3_1"],
                camera.VIDEO_CODEC_PARAM_LEVEL_TYPES["TYPE3_2"],
                camera.VIDEO_CODEC_PARAM_LEVEL_TYPES["TYPE4_0"],
            ],
        },
        "resolutions": [
            [320, 240, 15],
            [1920, 1080, 30],
            [1280, 720, 30],
            [640, 360, 30],
            [480, 270, 30],
        ],
    },
    "audio": {
        "codecs": [
            {"type": "OPUS", "samplerate": 16},
            {"type": "AAC-eld", "samplerate": 16},
        ],
    },
    "srtp": True,
    "address": args.address,
    "stream_count": 2,
}

# What the controller asked for, for the QA script.
SEEN = {"streams_started": 0, "streams_stopped": 0, "last": None, "snapshots": 0}


class QaCamera(camera.Camera):
    """HAP-python's Camera, streaming ffmpeg's testsrc2 and a tone."""

    async def start_stream(self, session_info, stream_config):
        c = stream_config
        vpt = c["v_payload_type"][0] if isinstance(c["v_payload_type"], bytes) else c["v_payload_type"]
        size = f'{c["width"]}x{c["height"]}'
        fps = max(int(c["fps"]), 1)
        kbps = int(c.get("v_max_bitrate", 1000))
        cmd = [
            "ffmpeg", "-nostdin", "-loglevel", "warning", "-re",
            "-f", "lavfi", "-i", f"testsrc2=size={size}:rate={fps}",
            "-f", "lavfi", "-i", "sine=frequency=1000:sample_rate=48000",
            "-map", "0:v", "-c:v", "libx264", "-preset", "ultrafast", "-tune", "zerolatency",
            "-pix_fmt", "yuv420p", "-g", str(fps * 2), "-b:v", f"{kbps}k", "-bufsize", f"{kbps}k",
            "-payload_type", str(vpt), "-ssrc", str(c["v_ssrc"]), "-f", "rtp",
            "-srtp_out_suite", "AES_CM_128_HMAC_SHA1_80", "-srtp_out_params", c["v_srtp_key"],
            f'srtp://{c["address"]}:{c["v_port"]}?rtcpport={c["v_port"]}&pkt_size=1378',
        ]
        audio = None
        if "a_codec" in c and c["a_codec"] == camera.AUDIO_CODEC_TYPES["OPUS"]:
            apt = c["a_payload_type"][0] if isinstance(c["a_payload_type"], bytes) else c["a_payload_type"]
            rate = c["a_sample_rate"] * 1000
            cmd += [
                "-map", "1:a", "-c:a", "libopus", "-application", "lowdelay", "-ar", str(rate), "-ac", "1",
                "-b:a", "24k", "-frame_duration", "20",
                "-payload_type", str(apt), "-ssrc", str(c["a_ssrc"]), "-f", "rtp",
                "-srtp_out_suite", "AES_CM_128_HMAC_SHA1_80", "-srtp_out_params", c["a_srtp_key"],
                f'srtp://{c["address"]}:{c["a_port"]}?rtcpport={c["a_port"]}&pkt_size=188',
            ]
            audio = f"opus {rate} Hz"
        logging.info("stream %s: %s at %s fps, %s kb/s, sound %s", session_info["id"], size, fps, kbps, audio)
        SEEN["streams_started"] += 1
        SEEN["last"] = {"size": size, "fps": fps, "kbps": kbps, "audio": audio}
        session_info["process"] = await asyncio.create_subprocess_exec(*cmd)
        return True

    async def stop_stream(self, session_info):
        SEEN["streams_stopped"] += 1
        await super().stop_stream(session_info)

    def get_snapshot(self, image_size):
        SEEN["snapshots"] += 1
        w = int(image_size.get("image-width", 640))
        h = int(image_size.get("image-height", 360))
        return subprocess.run(
            ["ffmpeg", "-nostdin", "-loglevel", "error", "-f", "lavfi", "-i", f"testsrc2=size={w}x{h}:rate=1",
             "-frames:v", "1", "-f", "image2", "-c:v", "mjpeg", "-"],
            check=True, capture_output=True,
        ).stdout


driver = AccessoryDriver(
    address=args.address,
    port=args.port,
    persist_file=args.state,
    pincode=args.code.encode(),
    mac=args.mac,
)
acc = QaCamera(OPTIONS, driver, args.name)
if args.doorbell:
    acc.category = 18
motion = acc.add_preload_service("MotionSensor").configure_char("MotionDetected")
ring = acc.add_preload_service("Doorbell").configure_char("ProgrammableSwitchEvent") if args.doorbell else None
driver.add_accessory(accessory=acc)
print("setup payload", acc.xhm_uri(), flush=True)


class Control(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def _ok(self, body=b"ok", ctype="text/plain"):
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        u = urlparse(self.path)
        q = parse_qs(u.query)
        if u.path == "/qa/motion":
            on = q.get("on", ["1"])[0] == "1"
            driver.loop.call_soon_threadsafe(motion.set_value, on)
        elif u.path == "/qa/ring" and ring is not None:
            driver.loop.call_soon_threadsafe(ring.set_value, 0)
        self._ok()

    def do_GET(self):
        state = dict(SEEN)
        state["paired"] = driver.state.paired
        state["clients"] = len(driver.state.paired_clients)
        self._ok(json.dumps(state).encode(), "application/json")


threading.Thread(target=HTTPServer((args.address, args.control), Control).serve_forever, daemon=True).start()
# driver.start() sets a child watcher Python 3.14 no longer has: the same
# without it (asyncio needs none since 3.12).
driver.add_job(driver.async_start())
driver.loop.run_forever()
