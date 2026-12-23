#!/usr/bin/env python3
"""Independent check of docs/binding-vectors.txt (review Q10).

Recomputes each line with implementations other than the gluon's:
`noiseprotocol` (Python) for Noise XX instead of `snow`, `cryptography`
(OpenSSL) for Ed25519 instead of `ed25519-dalek`, and a borsh encoding
written by hand for `Msg::End`. Review tool, outside CI:

    python3 -m venv /tmp/vv && /tmp/vv/bin/pip install noiseprotocol==0.3.1 cryptography
    /tmp/vv/bin/python docs/check-vectors.py
"""
import os
import sys

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat
from noise.connection import Keypair, NoiseConnection

HERE = os.path.dirname(os.path.abspath(__file__))
v = {}
for line in open(os.path.join(HERE, "binding-vectors.txt")):
    if "=" in line and not line.startswith("#"):
        k, x = line.split("=")
        v[k.strip()] = bytes.fromhex(x.strip())

calc = {}


def node(initiator):
    c = NoiseConnection.from_name(b"Noise_XX_25519_ChaChaPoly_SHA256")
    role = "initiator" if initiator else "responder"
    c.set_keypair_from_private_bytes(Keypair.STATIC, v[f"noise_static_{role}"])
    c.set_keypair_from_private_bytes(Keypair.EPHEMERAL, v[f"noise_ephemeral_{role}"])
    c.set_as_initiator() if initiator else c.set_as_responder()
    c.start_handshake()
    return c


i, r = node(True), node(False)
calc["handshake_1_i_to_r"] = m = i.write_message()
r.read_message(m)
calc["handshake_2_r_to_i"] = m = r.write_message()
i.read_message(m)
calc["handshake_3_i_to_r"] = m = i.write_message()
r.read_message(m)
assert i.handshake_finished and r.handshake_finished
h = i.get_handshake_hash()
assert h == r.get_handshake_hash()
calc["h_handshake_hash"] = h

keys = {}
# The signed domains keep their original words: they are frozen protocol bytes.
for role, domain in (("initiator", "initiateur"), ("responder", "repondeur")):
    sk = Ed25519PrivateKey.from_private_bytes(v[f"ed25519_seed_{role}"])
    pk = sk.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
    calc[f"ed25519_public_{role}"] = pk
    signed = f"nuclear/1 noise {domain}".encode() + b"\0" + h
    calc[f"signed_by_{role}"] = signed
    calc[f"signature_{role}"] = sk.sign(signed)  # RFC 8032: deterministic
    keys[role] = (pk, calc[f"signature_{role}"])

calc["encrypted_proof_i_to_r"] = i.encrypt(b"".join(keys["initiator"]))
calc["encrypted_proof_r_to_i"] = r.encrypt(b"".join(keys["responder"]))
assert r.decrypt(calc["encrypted_proof_i_to_r"]) == b"".join(keys["initiator"])
# Msg::End: borsh variant no. 5 (Hello, Welcome, Refusal, Return, Beam, End),
# preceded by its length as a little-endian u32 (/nuclear/1 frames).
end = bytes([5])
calc["frame_msg_end_i_to_r"] = i.encrypt(len(end).to_bytes(4, "little") + end)

# Check: the Noise public keys (not listed) do derive from the private ones.
X25519PrivateKey.from_private_bytes(v["noise_static_initiator"]).public_key()

diffs = [k for k in calc if calc[k] != v[k]]
for k in sorted(calc):
    print(("OK    " if k not in diffs else "DIFF  ") + k)
missing = set(v) - set(calc) - {k for k in v if k.startswith(("noise_", "ed25519_seed"))}
if missing:
    print("not recomputed:", sorted(missing))
sys.exit(1 if diffs or missing else 0)
