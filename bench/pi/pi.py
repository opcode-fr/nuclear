#!/usr/bin/env python3
"""π end to end (design § 4.4, § 4.6): a native source, a cascade of
coordinators and native gluons on one machine, as real processes; the
result is compared with a reference computed here by another method.

    python3 bench/pi/pi.py [digits] [coordinators] [gluons] [grain]   # default: 100000, 2, 4, 100

- Adaptive slices: grain of 100 digits (calibration), up to 10,000; `fresh`
  (nucleons computed) below the number of grains = nucleons of several grains.
- Threshold 0 (all trusted from the start, measured at p = 2%): otherwise the source would copy
  the first 300 nucleons of each gluon, most of a calculation of this size.
- Reference: Machin's formula in Python integers (π = 16 atan(1/5) − 4 atan(1/239)),
  independent of the module's floating-point BBP.

Binary: `cargo build --release -p nuclear-node`. Stdlib only.
Writes the raw END line and the summary to bench/pi/results/.
"""
import os
import re
import secrets
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
TARGET = os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, "target"))
NUCLEAR = os.path.join(TARGET, "release", "nuclear")
MODULE = os.path.join(ROOT, "fixtures", "pi-spike1.wasm")


def reference(n):
    """The first n hexadecimal digits of π after the point."""
    guard = 64
    one = 1 << (4 * n + guard)

    def arctan_inv(x):
        s = t = one // x
        x2, k, sign = x * x, 1, -1
        while t:
            t //= x2
            k += 2
            s += sign * (t // k)
            sign = -sign
        return s

    pi = 16 * arctan_inv(5) - 4 * arctan_inv(239)
    return format((pi - (3 << (4 * n + guard))) >> guard, f"0{n}x")


def field(l, k):
    return re.search(rf"\b{k}=(\S+)", l).group(1)


def main():
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 100_000
    coordinators = int(sys.argv[2]) if len(sys.argv) > 2 else 2
    gluons = int(sys.argv[3]) if len(sys.argv) > 3 else 4
    grain = int(sys.argv[4]) if len(sys.argv) > 4 else 100
    assert grain % 2 == 0 and n % grain == 0, "an even grain that divides the number of digits"
    port = str(20_000 + secrets.randbelow(20_000))
    t0 = time.monotonic()
    src = subprocess.Popen(
        [NUCLEAR, "source", "--module", MODULE, "--a", "0", "--b", str(n), "--slice", str(grain),
         "--slice-max", "10000", "--threshold", "0", "--coordinators", str(coordinators), "--coord-threshold", "0",
         "--fanout", "10", "--announce", "127.0.0.1", "--photon-port", port],
        stdout=subprocess.PIPE, text=True)
    sid = src.stdout.readline().split()[1]
    common = ["--announce", "127.0.0.1", "--photon-port", port]
    procs = [subprocess.Popen([NUCLEAR, "coordinator", "--follow", sid, "--fanout", "20", "--threshold", "0", *common],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) for _ in range(coordinators)]
    time.sleep(2)
    procs += [subprocess.Popen([NUCLEAR, "gluon", "--follow", sid, "--channels", "1", "--photon-port", port],
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) for _ in range(gluons)]
    lines = []
    for l in src.stdout:
        lines.append(l.rstrip("\n"))
        if l.startswith("END "):
            break
    src.wait(timeout=60)
    duration = time.monotonic() - t0
    for p in procs:
        p.kill()
        p.wait()
    end = next(l for l in lines if l.startswith("END "))
    res = field(end, "result")
    t1 = time.monotonic()
    ref = reference(n)
    t_ref = time.monotonic() - t1
    digits = res[:n]
    ok = digits == ref and len(res) == n + 32
    delegations = sum(l.startswith("DELEGATION ") for l in lines)
    audits = sum(l.startswith("AUDIT-OK ") for l in lines)
    summary = (f"digits={n} grain={grain} exact={ok} duration_s={duration:.0f} reference_s={t_ref:.0f} coordinators={coordinators} "
              f"gluons={gluons} delegations={delegations} audits_ok={audits} "
              f"grains={field(end, 'nucleons')} fresh={field(end, 'fresh')} expired={field(end, 'expired')} "
              f"decoherences={field(end, 'decoherences')}")
    print(summary)
    if not ok:
        k = next((i for i, (a, b) in enumerate(zip(digits, ref)) if a != b), min(len(digits), n))
        print(f"first difference at digit {k}")
    dir = os.path.join(os.path.dirname(os.path.abspath(__file__)), "results")
    os.makedirs(dir, exist_ok=True)
    with open(os.path.join(dir, f"pi-{n}.txt"), "w") as f:
        f.write(summary + "\n")
        for l in lines:
            f.write((l[:l.find(" result=")] if l.startswith("END ") else l) + "\n")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
