#!/usr/bin/env python3
# Copyright Lightning Studio LLC. Licensed under the Apache License, Version 2.0.
"""A Camstead camera driver in Python, standard library only.

A "test pattern camera": its video is any RTSP stream (ffmpeg's testsrc2
through mediamtx in QA), its snapshot a fixed small JPEG, and after
`subscribe` it reports motion every few seconds. PTZ, the siren and privacy
mode are pretend: they only log.

The hub runs it as a child process and talks the driver protocol
(contracts/driver-protocol.md): JSON-RPC 2.0, one message per line, on
stdin and stdout. Stdout is the protocol's; logs go to stderr.

Environment:
  SAMPLE_CAMERAS        hosts it finds and recognises (default 127.0.0.1)
  SAMPLE_PASSWORD       the password its cameras take (default test-pattern)
  SAMPLE_FACTORY        1: its cameras were "reset" and also take an empty
                        password, as their factory login (take-over QA)
  SAMPLE_RTSP_URL       the stream when the user gives no mainUrl
  SAMPLE_EVENT_SECONDS  how often motion starts (default 5)
"""

import base64
import json
import os
import sys
import threading

PROTOCOL = 1
BRAND = "sample-python"
VERSION = "0.1.0"

# A 32x18 frame of ffmpeg's test pattern (synthetic, no real home).
JPEG = base64.b64decode(
    "/9j/4AAQSkZJRgABAgAAAQABAAD//gAPTGF2YzYzLjEuMTAxAP/bAEMACBgYHBgcISEhISEhJyQn"
    "KCgoJycnJygoKCsrKzMzMysrKygoKyswMDMzNzk3NDQzNDk5PDw8SEhFRVRUV2dnfP/EAHkAAAMB"
    "AAAAAAAAAAAAAAAAAAQGBQcBAQEBAQAAAAAAAAAAAAAAAAYEBQIQAAECBQMDBAMBAAAAAAAAAAEC"
    "EQASA0ExEyEEYVFx8IEzMiMUwSIRAAECBQMCBwEAAAAAAAAAAAERAiEAMQMEcSJBEoGxURNhNDPB"
    "Mv/AABEIABIAIAMBIgACEQADEQD/2gAMAwEAAhEDEQA/AMuOqqoUosHswAG5JOwHmHCnyeahRSFM"
    "SArFNm7uzN1eJNMgmuhpirTITgqCd1AdW94YAU6OlL/r7ab7yzzSv3ltnpGLl5ByHbmghYB25A5C"
    "seBSgpWdy5ZHqxMWdaHunSIFCU4K+05p+WisPsWcYIIIyCHBHiGahyOS5CFWc7IwLkkMIHqGX9ZA"
    "ampJWqUl9OdTpmJ6ZffuINoF9dJZalFJYH7yqJVKR/PaEb8m65ikk9zTrRaoiRrMhtg232ydpiW8"
    "EoCieawpK5U+U+rQSi8DVPlPq0EovB4/yNBPOV8l2rvEyuJzFdF4kJzFdF4XOmB31O1/RP8A/9k="
)

# JSON-RPC error codes.
PARSE_ERROR = -32700
INVALID_REQUEST = -32600
METHOD_NOT_FOUND = -32601
INVALID_PARAMS = -32602
INTERNAL_ERROR = -32603
DRIVER_ERROR = -32000


def log(*args):
    print("sample-python:", *args, file=sys.stderr, flush=True)


def env(name, default):
    value = os.environ.get(name, "").strip()
    return value or default


def hosts():
    return [h.strip() for h in env("SAMPLE_CAMERAS", "127.0.0.1").split(",") if h.strip()]


class DriverError(Exception):
    """An error the hub understands: kind is auth_failed, offline,
    unsupported, invalid_setting, unknown_camera or other."""

    def __init__(self, kind, message):
        super().__init__(message)
        self.kind = kind


class InvalidParams(Exception):
    pass


def need(params, key, kind):
    """params[key], which must be of `kind` (InvalidParams otherwise)."""
    if not isinstance(params, dict) or not isinstance(params.get(key), kind):
        raise InvalidParams(f"{key} is missing or not a {kind.__name__}")
    return params[key]


class Camera:
    def __init__(self, extra):
        main = extra.get("mainUrl") if isinstance(extra, dict) else None
        if not isinstance(main, str) or not main.startswith(("rtsp://", "rtsps://")):
            raise DriverError("invalid_setting", "mainUrl must be an rtsp:// address")
        self.main = main
        self.sub = extra.get("subUrl") or None
        self.private = False
        self.stop = None  # set while subscribed: ends the motion timer
        self.out = None  # notification sender of the current subscription

    def end_subscription(self):
        if self.stop is not None:
            self.stop.set()
            self.stop = None
            self.out = None


class Driver:
    def __init__(self, out):
        self.out = out
        self.cameras = {}
        self.write_lock = threading.Lock()

    # -- output

    def send(self, message):
        message["jsonrpc"] = "2.0"
        line = json.dumps(message, separators=(",", ":"))
        with self.write_lock:
            self.out.write(line + "\n")
            self.out.flush()

    def notify(self, method, params):
        self.send({"method": method, "params": params})

    def camera(self, params):
        handle = need(params, "camera", str)
        cam = self.cameras.get(handle)
        if cam is None:
            raise DriverError("unknown_camera", f"no camera {handle}")
        return handle, cam

    # -- methods (hub -> driver)

    def initialize(self, params):
        need(params, "protocol", int)
        return {"protocol": PROTOCOL, "brand": BRAND, "name": "Sample cameras (Python)", "version": VERSION}

    def discover(self, params):
        return {"devices": [{"host": h, "name": "Test pattern", "model": "Sample 1"} for h in hosts()]}

    def probe(self, params):
        return {"match": need(params, "host", str) in hosts()}

    def connect(self, params):
        handle = need(params, "camera", str)
        host = need(params, "host", str)
        username = need(params, "username", str)
        password = need(params, "password", str)
        options = params.get("options") or {}
        # A "reset" test pattern (SAMPLE_FACTORY=1) also takes its factory
        # login: any user with an empty password.
        factory_login = password == "" and env("SAMPLE_FACTORY", "0") == "1"
        if not username.strip() or (password != env("SAMPLE_PASSWORD", "test-pattern") and not factory_login):
            raise DriverError("auth_failed", "the camera refused the username or password")
        main = options.get("mainUrl") or os.environ.get("SAMPLE_RTSP_URL")
        if not main:
            raise DriverError("invalid_setting", "give the test pattern's RTSP address (mainUrl)")
        extra = {"mainUrl": main, "subUrl": options.get("subUrl")}
        cam = Camera(extra)
        self.replace(handle, cam)
        log(f"connected to {host} as {username}")

        def stream(stream_id):
            return {"id": stream_id, "codec": "h264", "width": 896, "height": 512, "fps": 10, "bitrateKbps": 0}

        info = {
            "name": "Test pattern",
            "model": "Sample 1",
            "firmware": VERSION,
            # options.serial, else one per host: the same address on two hubs
            # is the same camera (camera claims).
            "serial": options.get("serial") or "SAMPLE-" + host.upper(),
            "capabilities": {
                "ptz": {"pan": True, "tilt": True, "zoom": False, "presets": False},
                "siren": True,
                "snapshot": True,
                "privacy": True,
                "detections": ["motion"],
            },
            "streams": [stream("main"), stream("sub")] if cam.sub else [stream("sub")],
            # Enough to restore it later; never a password (the hub passes those).
            "extra": extra,
        }
        if factory_login:
            info["factoryLogin"] = True
        return info

    def restore(self, params):
        handle = need(params, "camera", str)
        self.replace(handle, Camera(params.get("extra") or {}))
        return {}

    def streamSource(self, params):
        _, cam = self.camera(params)
        stream = need(params, "stream", str)
        url = cam.sub if stream == "sub" and cam.sub else cam.main
        # No username or password: the hub uses the camera's own.
        return {"url": url}

    def snapshot(self, params):
        _, cam = self.camera(params)
        if cam.private:
            raise DriverError("offline", "the camera is asleep (privacy mode)")
        return {"jpeg": base64.b64encode(JPEG).decode("ascii")}

    def ptz(self, params):
        self.camera(params)
        log("ptz", json.dumps(need(params, "request", dict)))
        return {}

    def siren(self, params):
        self.camera(params)
        on = need(params, "on", bool)
        log(f"siren {'on' if on else 'off'} (pretend: a test pattern has no speaker)")
        return {}

    def privacy(self, params):
        _, cam = self.camera(params)
        return {"on": cam.private}

    def setPrivacy(self, params):
        handle, cam = self.camera(params)
        cam.private = need(params, "on", bool)
        if cam.out is not None:
            cam.out("privacy", {"camera": handle, "on": cam.private})
        return {"on": cam.private}

    def subscribe(self, params):
        handle, cam = self.camera(params)
        cam.end_subscription()
        stop = threading.Event()
        cam.stop, cam.out = stop, self.notify
        try:
            every = float(env("SAMPLE_EVENT_SECONDS", "5"))
        except ValueError:
            every = 5.0
        every = max(every, 0.1)

        def motion():
            # Motion for a moment every few seconds, then all clear.
            while not stop.wait(every):
                if not cam.private:
                    self.notify("event", {"camera": handle, "detections": ["motion"]})
                if stop.wait(min(every / 2, 2.0)):
                    return
                self.notify("event", {"camera": handle, "detections": []})

        threading.Thread(target=motion, daemon=True).start()
        return {}

    def close(self, params):
        handle = need(params, "camera", str)
        cam = self.cameras.pop(handle, None)
        if cam is not None:
            cam.end_subscription()
        return {}

    # -- plumbing

    def replace(self, handle, cam):
        old = self.cameras.get(handle)
        if old is not None:
            old.end_subscription()
        self.cameras[handle] = cam

    def close_all(self):
        for cam in self.cameras.values():
            cam.end_subscription()
        self.cameras.clear()

    def handle(self, message):
        """Answers one request. False after shutdown."""
        msg_id = message.get("id")
        method = message.get("method")
        params = message.get("params")
        if params is None:
            params = {}
        if msg_id is None:
            return True  # a notification: the hub sends none in protocol 1
        if method == "shutdown":
            self.close_all()
            self.send({"id": msg_id, "result": {}})
            return False
        handler = getattr(self, method, None) if isinstance(method, str) and method in METHODS else None
        if handler is None:
            self.send({"id": msg_id, "error": {"code": METHOD_NOT_FOUND, "message": f"method not found: {method}"}})
            return True
        try:
            self.send({"id": msg_id, "result": handler(params)})
        except DriverError as e:
            self.send({"id": msg_id, "error": {"code": DRIVER_ERROR, "message": str(e), "data": {"kind": e.kind}}})
        except InvalidParams as e:
            self.send({"id": msg_id, "error": {"code": INVALID_PARAMS, "message": f"invalid params: {e}"}})
        except Exception as e:  # a bug here must not stop the driver
            log(f"{method} failed: {type(e).__name__}")
            self.send({"id": msg_id, "error": {"code": INTERNAL_ERROR, "message": "the driver failed"}})
        return True


METHODS = {
    "initialize", "discover", "probe", "connect", "restore", "streamSource", "snapshot",
    "ptz", "siren", "privacy", "setPrivacy", "subscribe", "close",
}


def serve(stdin, stdout):
    driver = Driver(stdout)
    while True:
        line = stdin.readline()
        if not line:
            break  # stdin closed: the hub is gone
        line = line.strip()
        if not line:
            continue
        try:
            message = json.loads(line)
        except ValueError:
            driver.send({"id": None, "error": {"code": PARSE_ERROR, "message": "not JSON"}})
            continue
        if not isinstance(message, dict) or "method" not in message:
            if not isinstance(message, dict):
                driver.send({"id": None, "error": {"code": INVALID_REQUEST, "message": "not a request"}})
            continue  # a stray response
        if not driver.handle(message):
            break
    driver.close_all()


def main():
    sys.stdin.reconfigure(encoding="utf-8")
    sys.stdout.reconfigure(encoding="utf-8")
    try:
        serve(sys.stdin, sys.stdout)
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
