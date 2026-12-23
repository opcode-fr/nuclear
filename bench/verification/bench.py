#!/usr/bin/env python3
"""Bench of the checking (design § 5.1) with real processes on one machine:
a native source and native gluons, design settings (R = 300, p = 2%, q = 3).

    python3 bench/verification/bench.py [gluons] [nucleons] [rounds]   # default: 5, 3500, 8

1. Bootstrap: 350 nucleons per gluon, all newcomers; the source, then the trusted gluons, copy
   up to R = 300 verified nucleons per gluon (reputation kept in a file).
Then, at each round, twice the same reaction (same nucleons):
2. all trusted, no cheater: measured overhead = executions / N − 1;
3. one of the trusted gluons cheats (feature `cheater`, s = 1/(p·m), the cheater's optimal
   strategy): accepted wrong results counted against the result of 2.

Module: π of spike 1, slice of 1 digit (one nucleon = one hexadecimal digit).
Binary: `cargo build --release -p nuclear-node --features cheater`. Stdlib only.
Writes the raw END lines to bench/verification/results/.
"""
import math
import os
import re
import secrets
import subprocess
import sys
import tempfile
import time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
TARGET = os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, "target"))
NUCLEAR = os.path.join(TARGET, "release", "nuclear")
MODULE = os.path.join(ROOT, "fixtures", "pi-spike1.wasm")
P = 0.02
# One-digit nucleons: each returns one byte, the final fusion holds up to 65,520
# (64 KB output, § 4.6); 3500 keeps the settings and the figures of the previous benches.
LIMIT = 3500


def field(l, k):
    return re.search(rf"\b{k}=(\S+)", l).group(1)


def reaction(dir, b, gluons, nonce):
    """gluons: list of (key, cheat ppm). Returns (END line, BANNED lines, duration in s)."""
    port = str(20_000 + secrets.randbelow(20_000))
    t0 = time.monotonic()
    src = subprocess.Popen([NUCLEAR, "source", "--module", MODULE, "--a", "0", "--b", str(b), "--slice", "1",
                            # Fixed slice: an odd digit cannot be split (§ 4.4), and the
                            # bench compares two reactions nucleon by nucleon.
                            "--slice-max", "1",
                            "--reputation", os.path.join(dir, "reputation"), "--nonce", str(nonce),
                            "--announce", "127.0.0.1", "--photon-port", port], stdout=subprocess.PIPE, text=True)
    sid = src.stdout.readline().split()[1]
    procs = [subprocess.Popen([NUCLEAR, "gluon", "--follow", sid, "--channels", "2", "--once",
                               "--key", os.path.join(dir, key), "--cheat", str(s), "--photon-port", port],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) for key, s in gluons]
    out, _ = src.communicate(timeout=3600)
    duration = time.monotonic() - t0
    for p in procs:
        p.kill()
        p.wait()
    end = next(l for l in out.splitlines() if l.startswith("END "))
    banned = [l for l in out.splitlines() if l.startswith("BANNED ")]
    return end, banned, duration


def digits(end):
    # The last 16 bytes are the digests xored at fusion: only the digits count.
    return field(end, "result")[:-32]


def summary(end):
    return end[:end.find(" gluons=")]


def main():
    g = int(sys.argv[1]) if len(sys.argv) > 1 else 5
    n = int(sys.argv[2]) if len(sys.argv) > 2 else LIMIT
    rounds = int(sys.argv[3]) if len(sys.argv) > 3 else 8
    os.makedirs(os.path.join(ROOT, "bench", "verification", "results"), exist_ok=True)
    log = []
    m = n / g
    s = min(1.0, 1 / (P * m))
    bound = min(m * s, 1 / (math.e * P))
    with tempfile.TemporaryDirectory() as d:
        # g honest gluons and one cheater per round, all made trusted by the bootstrap.
        honest = [f"h{k}" for k in range(g - 1)]
        cheaters = [f"t{k}" for k in range(rounds)]
        # 350 nucleons per gluon: each one exceeds R = 300 verified; in several
        # reactions, each below the fusion limit.
        everyone = honest + cheaters
        for k in range(math.ceil(350 * len(everyone) / LIMIT)):
            end, _, t = reaction(d, LIMIT, [(c, 0) for c in everyone], 1 + k)
            print(f"1. bootstrap {k + 1} ({t:.0f} s): {summary(end)}", flush=True)
            log.append(end)
        execs, total, wrong_total, banned_total = 0, 0, 0, 0
        for k in range(rounds):
            # Same nonce for both reactions of the round: same nucleons, same expected digits.
            nonce = 10 + k
            end2, _, t2 = reaction(d, n, [(c, 0) for c in honest + [cheaters[k]]], nonce)
            sc = int(field(end2, "overhead_ppm"))
            execs += n + sc * n // 1_000_000
            total += n
            end3, banned, t3 = reaction(d, n, [(c, 0) for c in honest] + [(cheaters[k], int(s * 1e6))], nonce)
            wrong = sum(1 for x, y in zip(digits(end2), digits(end3)) if x != y)
            wrong_total += wrong
            banned_total += len(banned)
            print(f"round {k + 1}: without cheater ({t2:.0f} s) overhead +{sc / 1e4:.2f}%; with a trusted cheater "
                  f"s = {s:.3f} ({t3:.0f} s): {wrong} wrong, banned {len(banned)}, {summary(end3)}", flush=True)
            log += [end2, end3]
        print(f"\nTOTAL {g} gluons, {n} nucleons, {rounds} rounds: overhead without cheater +{(execs / total - 1) * 100:.2f}% "
              f"(p = {P * 100:.0f}%); wrong per cheater {wrong_total / rounds:.1f} (bound {bound:.1f}, m = {m:.0f}), "
              f"cheaters banned {banned_total}/{rounds}", flush=True)
    timestamp = time.strftime("%Y%m%d-%H%M%S")
    with open(os.path.join(ROOT, "bench", "verification", "results", f"end-{timestamp}.txt"), "w") as f:
        f.write("\n".join(log) + "\n")


if __name__ == "__main__":
    main()
