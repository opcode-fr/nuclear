#!/usr/bin/env python3
"""The quick start of the README and of the website, as a visitor would type it:
build, a run alone, then a run joined through its link, and the digits of π.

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
MODULE = "fixtures/pi-spike1.wasm"
PI_HEX = "243f6a8885a308d313198a2e03707344"


def main():
    subprocess.run(["cargo", "build", "--release", "--locked", "-p", "nuclear-node"], cwd=ROOT, check=True)
    alone = subprocess.run([NUCLEAR, "run", MODULE, "0..2000"], cwd=ROOT, stdout=subprocess.PIPE, text=True,
                           timeout=120, check=True)
    assert alone.stdout.startswith(PI_HEX), alone.stdout[:400]
    # One core for the run, so that the other machine has time to join.
    run = subprocess.Popen([NUCLEAR, "run", MODULE, "0..12000", "--channels", "1"], cwd=ROOT,
                           stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    try:
        link = None
        while link is None:
            line = run.stderr.readline()
            assert line, "the run stopped before giving its link"
            link = re.search(r" join (nuclear:\w+)", line)
        subprocess.run([NUCLEAR, "join", link[1]], cwd=ROOT, timeout=300, check=True)
        out, err = run.communicate(timeout=60)
        assert run.returncode == 0 and out.startswith(PI_HEX), err
        assert "with 1 other machine." in err, err
    finally:
        run.kill()
    print(f"quick start: OK on {platform.system()} {platform.machine()}\n{err}")


if __name__ == "__main__":
    main()
