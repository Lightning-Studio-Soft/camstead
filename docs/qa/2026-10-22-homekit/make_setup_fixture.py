"""Writes contracts/fixtures/setup/homekit_setup_codes.json from HAP-python's
own setup payload code (Accessory.xhm_uri), so the hub's and the app's
readers are checked against another implementation. Made-up codes only.

    nix develop .#homekit-qa -c python3 docs/qa/2026-10-22-homekit/make_setup_fixture.py
"""

import json
import pathlib
from types import SimpleNamespace

from pyhap.accessory import Accessory


def payload(code, category, setup_id):
    acc = SimpleNamespace(
        category=category,
        driver=SimpleNamespace(state=SimpleNamespace(pincode=code.encode(), setup_id=setup_id)),
    )
    return Accessory.xhm_uri(acc)


codes = []
for code, category, setup_id in [
    ("031-45-154", 17, "7OSX"),
    ("482-91-037", 18, "AB12"),
    ("004-00-271", 17, "ZZ9Q"),
    ("990-12-345", 2, "HK01"),
]:
    uri = payload(code, category, setup_id)
    codes.append({"input": uri, "code": code, "category": category, "flags": 2, "setupId": setup_id})
codes += [
    {"input": "031-45-154", "code": "031-45-154"},
    {"input": "03145154", "code": "031-45-154"},
    {"input": " 482 91 037 ", "code": "482-91-037"},
    {"input": codes[0]["input"].lower(), "code": "031-45-154"},
]
refusals = [
    {"input": "", "error": "homekitSetup:badCode"},
    {"input": "1234-5678", "error": "homekitSetup:trivialCode"},
    {"input": "123-45-67", "error": "homekitSetup:badCode"},
    {"input": "abc-de-fgh", "error": "homekitSetup:badCode"},
    {"input": "111-11-111", "error": "homekitSetup:trivialCode"},
    {"input": "876-54-321", "error": "homekitSetup:trivialCode"},
    {"input": "X-HM://ZZ", "error": "homekitSetup:badCode"},
    {"input": "https://example.com/X-HM://0", "error": "homekitSetup:badCode"},
]
out = {
    "source": "HAP-python's Accessory.xhm_uri (docs/qa/2026-10-22-homekit/make_setup_fixture.py); made-up codes",
    "codes": codes,
    "refusals": refusals,
}
path = pathlib.Path(__file__).resolve().parents[3] / "contracts/fixtures/setup/homekit_setup_codes.json"
path.write_text(json.dumps(out, indent=2) + "\n")
print(path)
