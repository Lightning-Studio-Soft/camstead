#!/usr/bin/env python3
"""A stand-in for the push relay, for the iOS Simulator (README.md).

The hub posts `POST /v1/relay/push` here (its `--cloud-url`). Each message goes,
as FCM would hand it to the phone, straight to Apple's sandbox with the APNs
key (`apns_send`, compiled from docs/qa/2026-10-11-ios-push/apns_send.swift)
to the Simulator's APNs token, which the QA app leaves in its container
(`push_qa_apns_token`). One line per message goes to stdout; tokens, keys and
ciphertext never do.

  relay.py <simulator udid> <port> <apns_send binary> <AuthKey_*.p8 folder>

A file `relay.drop` beside this script makes it answer 500 (a relay that is down).
"""
import json
import os
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

UDID, PORT, SEND, KEYS = sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4]
TEAM = "365XF65394"
here = os.path.dirname(os.path.abspath(__file__))
key = next(f for f in os.listdir(KEYS) if f.startswith("AuthKey_") and f.endswith(".p8"))
key_path, key_id = os.path.join(KEYS, key), key[len("AuthKey_"):-len(".p8")]
lock = threading.Lock()


def say(text):
    with lock:
        print(time.strftime("%H:%M:%S"), text, flush=True)


def token_file():
    out = subprocess.run(["xcrun", "simctl", "get_app_container", UDID, "com.mycamstead.app", "data"],
                         capture_output=True, text=True)
    return os.path.join(out.stdout.strip(), "Documents", "push_qa_apns_token")


def to_apns(message):
    payload = {"aps": {"alert": {"title": "Camstead"}, "mutable-content": 1},
               "v": "1", "ciphertext": message["ciphertext"], "gcm.message_id": uuid.uuid4().hex}
    with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as f:
        json.dump(payload, f)
    try:
        run = subprocess.run([SEND, key_path, key_id, TEAM, token_file(), f.name],
                             capture_output=True, text=True, timeout=30)
        return ("sent" if run.returncode == 0 else "failed"), run.stdout.strip().split("\n")[0][:40]
    finally:
        os.unlink(f.name)


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("content-length", 0)))
        if not self.path.endswith("/v1/relay/push"):
            self.send_response(404)
            self.end_headers()
            return
        if os.path.exists(os.path.join(here, "relay.drop")):
            say("push refused (relay.drop)")
            self.send_response(500)
            self.end_headers()
            return
        results = []
        for m in json.loads(body).get("messages", []):
            status, apple = to_apns(m)
            say(f"push {m.get('priority')} {m.get('collapseKey')} -> {status} ({apple})")
            results.append({"status": status})
        out = json.dumps({"results": results}).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(out)))
        self.end_headers()
        self.wfile.write(out)


say(f"relay on :{PORT} for the Simulator")
ThreadingHTTPServer(("0.0.0.0", PORT), Handler).serve_forever()
