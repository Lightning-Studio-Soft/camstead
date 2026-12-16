# Copyright Lightning Studio LLC. Licensed under the Apache License, Version 2.0.
"""The sample driver against the protocol's fixtures (contracts/fixtures/driver).

Runs driver.py as the hub would and checks that its answers have the shapes
of the fixtures (the Rust side round-trips the same files). Standard library
only:

    python3 -m unittest discover -s hub/drivers/sample-python
"""

import base64
import json
import os
import subprocess
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
FIXTURES = os.path.join(HERE, "..", "..", "..", "contracts", "fixtures", "driver")
STREAM = "rtsp://127.0.0.1:8554/qa"


def fixture(name):
    with open(os.path.join(FIXTURES, name)) as f:
        return json.load(f)


def kind(v):
    return "bool" if isinstance(v, bool) else type(v).__name__


class DriverCase(unittest.TestCase):
    """The driver in a child process, and helpers to talk to it."""

    extra_env = {}

    def setUp(self):
        env = dict(os.environ, SAMPLE_EVENT_SECONDS="0.2", SAMPLE_PASSWORD="fixture-password", **self.extra_env)
        self.proc = subprocess.Popen(
            [sys.executable, os.path.join(HERE, "driver.py")],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            env=env,
        )
        self.notes = []

    def tearDown(self):
        if self.proc.poll() is None:
            self.proc.stdin.close()
            self.proc.wait(timeout=5)
        self.proc.stdout.close()

    def send(self, message):
        self.proc.stdin.write(json.dumps(message) + "\n")
        self.proc.stdin.flush()

    def read(self):
        line = self.proc.stdout.readline()
        self.assertTrue(line, "the driver closed stdout")
        message = json.loads(line)
        self.assertEqual(message.get("jsonrpc"), "2.0", line)
        return message

    def call(self, message):
        """Sends a request; returns its response (notifications are kept)."""
        self.send(message)
        while True:
            m = self.read()
            if "id" in m:
                self.assertEqual(m["id"], message["id"])
                return m
            self.notes.append(m)

    def assertFits(self, answer, example, where="result"):
        """Every key in the answer is in the fixture, with the same shape
        (`extra` is the driver's own)."""
        if where.endswith(".extra"):
            return
        if isinstance(example, dict):
            self.assertIsInstance(answer, dict, where)
            for k, v in answer.items():
                self.assertIn(k, example, f"{where}.{k} isn't in the fixture")
                self.assertFits(v, example[k], f"{where}.{k}")
        elif isinstance(example, list):
            self.assertIsInstance(answer, list, where)
            for i, v in enumerate(answer):
                if example:
                    self.assertFits(v, example[min(i, len(example) - 1)], f"{where}[{i}]")
        elif example is not None and answer is not None:
            self.assertEqual(kind(answer), kind(example), where)

    def request(self, name, **params):
        """A fixture request, with some params replaced."""
        r = fixture(name)
        r["params"].update(params)
        return r


class SampleDriverTest(DriverCase):
    def test_answers_have_the_fixtures_shapes(self):
        r = self.call(fixture("initialize_request.json"))
        self.assertFits(r["result"], fixture("initialize_response.json")["result"])
        self.assertEqual(r["result"]["protocol"], 1)

        r = self.call(fixture("discover_request.json"))
        self.assertFits(r["result"], fixture("discover_response.json")["result"])
        r = self.call(self.request("probe_request.json", host="127.0.0.1"))
        self.assertEqual(r["result"], {"match": True})

        # A wrong password, then the right one.
        wrong = self.call(self.request("connect_request.json", password="nope"))
        self.assertFits(wrong["error"], fixture("connect_auth_failed.json")["error"], "error")
        self.assertEqual(wrong["error"]["data"]["kind"], "auth_failed")
        r = self.call(self.request("connect_request.json", options={"mainUrl": STREAM}))
        info = r["result"]
        self.assertFits(info, fixture("connect_response.json")["result"])
        self.assertTrue(info["streams"])
        self.assertNotIn("fixture-password", json.dumps(info))

        r = self.call(fixture("stream_source_request.json"))
        self.assertEqual(r["result"], {"url": STREAM})
        r = self.call(fixture("snapshot_request.json"))
        self.assertFits(r["result"], fixture("snapshot_response.json")["result"])
        self.assertTrue(base64.b64decode(r["result"]["jpeg"]).startswith(b"\xff\xd8"))
        for name in ("ptz_request.json", "ptz_stop_request.json", "siren_request.json"):
            self.assertEqual(self.call(fixture(name))["result"], {}, name)
        r = self.call(fixture("privacy_request.json"))
        self.assertFits(r["result"], fixture("privacy_response.json")["result"])

        # No floodlight: method not found, which the hub reads as unsupported.
        r = self.call(fixture("set_light_request.json"))
        self.assertFits(r["error"], fixture("method_not_found.json")["error"], "error")
        self.assertEqual(r["error"]["code"], -32601)

        # Events after subscribe, and privacy changes, as notifications.
        self.assertEqual(self.call(fixture("subscribe_request.json"))["result"], {})
        while not any(n["method"] == "event" for n in self.notes):
            self.notes.append(self.read())
        event = next(n for n in self.notes if n["method"] == "event")
        self.assertFits(event, fixture("event_notification.json"), "event")
        self.call(fixture("set_privacy_request.json"))
        while not any(n["method"] == "privacy" for n in self.notes):
            self.notes.append(self.read())
        privacy = next(n for n in self.notes if n["method"] == "privacy")
        self.assertFits(privacy, fixture("privacy_notification.json"), "privacy")

        self.assertEqual(self.call(fixture("close_request.json"))["result"], {})
        r = self.call(fixture("snapshot_request.json"))
        self.assertFits(r["error"], fixture("unknown_camera_error.json")["error"], "error")
        self.assertEqual(r["error"]["data"]["kind"], "unknown_camera")

        r = self.call(self.request("restore_request.json", extra=info["extra"]))
        self.assertEqual(r.get("result"), {}, "restore takes the extra connect gave")
        r = self.call(fixture("stream_source_request.json"))
        self.assertEqual(r["result"], {"url": STREAM})
        self.assertEqual(self.call(fixture("shutdown_request.json"))["result"], {})
        self.assertEqual(self.proc.wait(timeout=5), 0)

    def test_bad_lines_and_params_get_errors(self):
        self.send({"jsonrpc": "2.0", "id": 1, "method": "teleport", "params": {}})
        self.assertEqual(self.read()["error"]["code"], -32601)
        self.proc.stdin.write("not json\n")
        self.proc.stdin.flush()
        r = self.read()
        self.assertEqual((r["id"], r["error"]["code"]), (None, -32700))
        r = self.call(self.request("probe_request.json", host=42))
        self.assertEqual(r["error"]["code"], -32602)

    def test_serial_and_no_factory_login_by_default(self):
        r = self.call(self.request("connect_request.json", host="127.0.0.1", options={"mainUrl": STREAM}))
        self.assertEqual(r["result"]["serial"], "SAMPLE-127.0.0.1")
        self.assertNotIn("factoryLogin", r["result"])
        r = self.call(self.request("connect_request.json", password="", options={"mainUrl": STREAM}))
        self.assertEqual(r["error"]["data"]["kind"], "auth_failed")


class FactoryResetTest(DriverCase):
    """A "reset" test pattern takes an empty password and says so."""

    extra_env = {"SAMPLE_FACTORY": "1"}

    def test_factory_login(self):
        r = self.call(self.request("connect_request.json", host="127.0.0.1", password="", options={"mainUrl": STREAM}))
        info = r["result"]
        self.assertFits(info, fixture("connect_response_factory.json")["result"])
        self.assertIs(info["factoryLogin"], True)
        r = self.call(self.request("connect_request.json", options={"mainUrl": STREAM}))
        self.assertNotIn("factoryLogin", r["result"], "the normal password isn't a factory login")


if __name__ == "__main__":
    unittest.main()
