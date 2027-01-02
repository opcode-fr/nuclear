#!/usr/bin/env python3
"""The quick start of the README and of the website, as a visitor would type it:
build, one source, two gluons that find it by multicast, and the digits of π.

    python3 ci/quickstart.py

Run by platforms.yml on every system the website says Nuclear runs on.
"""
import os
import platform
import re
import subprocess

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TARGET = os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, "target"))
NUCLEAR = os.path.join(TARGET, "release", "nuclear")
PI_HEX = "243f6a8885a308d313198a2e03707344"


def main():
    subprocess.run(["cargo", "build", "--release", "--locked", "-p", "nuclear-node"], cwd=ROOT, check=True)
    source = subprocess.Popen([NUCLEAR, "source", "--module", "fixtures/pi-spike1.wasm", "--a", "0", "--b", "2000", "--slice", "100"],
                              cwd=ROOT, stdout=subprocess.PIPE, text=True)
    gluons = []
    try:
        identity = None
        while identity is None:
            line = source.stdout.readline()
            assert line, "the source stopped before giving its identity"
            identity = re.match(r"SOURCE (\w+)", line)
        gluons = [subprocess.Popen([NUCLEAR, "gluon", "--follow", identity[1], "--once"], cwd=ROOT) for _ in range(2)]
        out, _ = source.communicate(timeout=120)
        end = next(l for l in out.splitlines() if l.startswith("END"))
        assert f"result={PI_HEX}" in end and " banned=0 " in end, end[:400]
        for g in gluons:
            g.wait(timeout=30)
    finally:
        for p in [source, *gluons]:
            p.kill()
    print(f"quick start: OK on {platform.system()} {platform.machine()}\n{end[:240]}")


if __name__ == "__main__":
    main()
