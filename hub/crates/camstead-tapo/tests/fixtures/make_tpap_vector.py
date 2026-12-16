#!/usr/bin/env python3
"""Makes tpap_vector.json: pytapo's own SPAKE2+ (MIT, transport/tpap/spake2p.py,
standard library only) run on fixed inputs, with the camera's side worked out
from the same functions, so the driver's Rust port is checked against pytapo.

    python3 -I make_tpap_vector.py <pytapo checkout> > tpap_vector.json

Made with pytapo 3a80438 (2026-10-18). Nothing here comes from a camera.
"""

import base64
import hashlib
import hmac
import importlib.util
import json
import sys

spec = importlib.util.spec_from_file_location(
    "spake2p", sys.argv[1] + "/pytapo/transport/tpap/spake2p.py"
)
sp = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sp)

b64 = lambda b: base64.b64encode(b).decode()

password = "tapo-qa-password"
passcode = sp.md5_hex(password)
extra_crypt = {
    "type": "password_shadow",
    "params": {"passwd_id": 5, "passwd_prefix": "$5$rounds=1000$camsteadsalt01"},
}
credential = sp.apply_extra_crypt(passcode, extra_crypt)

salt = bytes(range(16))
iterations = 1000
device_random = bytes([3] * 32)
user_random = bytes([9] * 32)
x_bytes = bytes([5] * 32)
y_bytes = bytes([7] * 32)

# The camera's side: its verifier and share.
dk = hashlib.pbkdf2_hmac("sha256", credential.encode(), salt, iterations, 80)
w0 = int.from_bytes(dk[:40], "big") % sp.N
w1 = int.from_bytes(dk[40:], "big") % sp.N
y = int.from_bytes(y_bytes, "big") % (sp.N - 1) + 1
Y = sp.pt_add(sp.pt_mul(y, sp.G_POINT), sp.pt_mul(w0, sp.N_POINT))

register = {
    "dev_salt": b64(salt),
    "dev_share": b64(sp.encode_point(Y)),
    "dev_random": b64(device_random),
    "iterations": iterations,
    "extra_crypt": extra_crypt,
}
client = sp.Spake2pClient(
    register, b64(user_random), credential, int.from_bytes(x_bytes, "big")
)

# The camera's confirmation, from its side of the transcript.
X = sp.decode_point(client.Xb)
L = sp.pt_mul(w1, sp.G_POINT)
Z = sp.pt_mul(y, sp.pt_add(X, sp.pt_neg(sp.pt_mul(w0, sp.M_POINT))))
V = sp.pt_mul(y, L)
context = hashlib.sha256(sp.CONTEXT_TAG + user_random + device_random).digest()
transcript = sp._len_prefixed(
    context,
    b"",
    b"",
    sp.encode_point(sp.M_POINT),
    sp.encode_point(sp.N_POINT),
    client.Xb,
    sp.encode_point(Y),
    sp.encode_point(Z),
    sp.encode_point(V),
    w0.to_bytes(32, "big"),
)
ke = hashlib.sha256(transcript).digest()
conf = sp.hkdf_sha256(ke, None, b"ConfirmationKeys", 64)
device_confirm = hmac.new(conf[32:], client.Xb, hashlib.sha256).digest()
assert client.device_confirm_ok(device_confirm)
assert hmac.new(conf[:32], sp.encode_point(Y), hashlib.sha256).digest() == client.user_confirm
key, nonce = client.session_key_and_nonce()

json.dump(
    {
        "source": "pytapo transport/tpap/spake2p.py (MIT), make_tpap_vector.py",
        "password": password,
        "passcode": passcode,
        "credential": credential,
        "register": register,
        "userRandom": b64(user_random),
        "clientRandom": x_bytes.hex(),
        "deviceRandomScalar": y_bytes.hex(),
        "userShare": b64(client.Xb),
        "userConfirm": b64(client.user_confirm),
        "deviceConfirm": b64(device_confirm),
        "key": key.hex(),
        "nonce": nonce.hex(),
    },
    sys.stdout,
    indent=2,
)
print()
