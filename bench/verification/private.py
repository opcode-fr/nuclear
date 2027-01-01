#!/usr/bin/env python3
"""Cost of the verification, public against private mode (design § 5.5).

    cargo build --release --locked -p nuclear-node
    python3 bench/verification/private.py target/release/nuclear

The same reaction (9,600 digits of π in 2,400 nucleons), three gluons, in the star
then with a coordinator. Prints the executions counted by the source.
"""
import os
import subprocess
import sys
import tempfile
import time

NUCLEAR = os.path.abspath(sys.argv[1])
MODULE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../fixtures/pi-spike1.wasm")
FIELDS = "nucleons fresh copies measurements arbitrations audits overhead_ppm hash".split()


def nuclear(*a):
    return subprocess.check_output([NUCLEAR, *a], text=True)


def run(label, port, private, source=(), coordinator=None):
    def start(role, name, *a):
        who = ["--key", f"{d}/{name}.key"] + (["--cert", f"{d}/{name}.cert"] if private else [])
        return subprocess.Popen([NUCLEAR, role, *who, "--photon-port", port, *a],
                                stdout=subprocess.PIPE if role == "source" else subprocess.DEVNULL,
                                stderr=subprocess.DEVNULL, text=True)

    t = time.time()
    s = start("source", "source", "--module", MODULE, "--b", "9600", "--slice", "4", "--slice-max", "4",
              "--announce", "127.0.0.1", *source)
    others = []
    if coordinator is not None:
        others.append(start("coordinator", "coordinator", "--follow", ids["source"], "--announce", "127.0.0.1",
                            *coordinator))
        time.sleep(1.5)
    others += [start("gluon", g, "--follow", ids["source"], "--channels", "1") for g in GLUONS]
    for line in s.stdout:
        if line.startswith("END "):
            f = dict(x.split("=", 1) for x in line.split()[1:])
            print(f"{label}: " + " ".join(f"{k}={f[k][:16]}" for k in FIELDS) + f" time={time.time() - t:.0f}s",
                  flush=True)
    for p in others:
        p.kill()
        p.wait()


GLUONS = ["gluon0", "gluon1", "gluon2"]
with tempfile.TemporaryDirectory() as d:
    ids = {}
    nuclear("network", "create", "--dir", f"{d}/admin")
    for m in ["source", "coordinator", *GLUONS]:
        ids[m] = nuclear("id", "--key", f"{d}/{m}.key").split()[1]
        nuclear("network", "admit", "--dir", f"{d}/admin", "--node", ids[m], "--name", m, "--out", f"{d}/{m}.cert")
    one = ["--coordinators", "1"]
    run("star, public", "7411", False)
    run("star, private", "7412", True)
    # A new coordinator is refused in public mode (`R_coord`): threshold lifted to compare.
    run("cascade, public", "7413", False, [*one, "--coord-threshold", "0"], [])
    run("cascade, private", "7414", True, one, [])
    run("cascade, private, no audit", "7415", True,
        [*one, "--audit-ppm", "0", "--audit-min", "0", "--truth-ppm", "0"], [])
