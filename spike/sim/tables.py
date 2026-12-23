#!/usr/bin/env python3
"""Tables of docs/simulation-1.md, taken from results/*.csv (means over the seeds). Stdlib only."""
import csv
import math
from report import load


def pick(rows, **kw):
    out = [r for r in rows if all(float(r[k]) == v for k, v in kw.items())]
    assert len(out) == 1, (kw, len(out))
    return out[0]


def pct(x):
    return f"+{(x - 1) * 100:.1f}%"


def law():
    _, rows = load("law")
    print("### law: damage per cheater (1% of trusted gluons), against min(m·s, 1/(e·p))")
    print("| m | p | s | wrong accepted / cheater | bound | cheaters banned | overhead |")
    print("|---|---|---|---|---|---|---|")
    for r in rows:
        m = float(r["n"]) / 10_000
        p, s = float(r["p"]), float(r["lone_rate"])
        b = min(m * s, 1 / (math.e * p))
        print(f"| {m:.0f} | {p} | {s} | {r['wrong_final'] / r['cheaters']:.2f} | {b:.2f} | "
              f"{r['cheaters_banned']:.0f}% | {pct(r['overhead'])} |")


def overhead():
    _, rows = load("overhead")
    print("### overhead: overhead without an attacker (executions / nucleons)")
    print("| p | newcomers 0% | newcomers 10% | newcomers 30% | newcomers 30%, failures 1%/round |")
    print("|---|---|---|---|---|")
    for p in [0.0, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2]:
        c = [pick(rows, p=p, new_frac=nf, churn=ch)["overhead"] for nf, ch in
             [(0, 0), (0.1, 0), (0.3, 0), (0.3, 0.01)]]
        print(f"| {p} | " + " | ".join(pct(x) for x in c) + " |")


def collude():
    _, rows = load("collude")
    print("### collude: wrong results accepted per 10^6 (honest coordinators)")
    print("| p | f | s | wrong | bound f·G/(e·p·(1-f)) or f·G·m·s | cheaters banned | honest banned | overhead |")
    print("|---|---|---|---|---|---|---|---|")
    for r in rows:
        p, f, s = float(r["p"]), float(r["collude_frac"]), float(r["collude_rate"])
        b = min(100 * s, 1 / (math.e * p * (1 - f))) * f * 10_000
        print(f"| {p} | {f} | {s} | {r['wrong_final']:.0f} | {b:.0f} | {r['cheaters_banned']:.0f}/{r['cheaters']:.0f} | "
              f"{r['honest_banned']:.0f} | {pct(r['overhead'])} |")


def simple(name, cols):
    keys, rows = load(name)
    print(f"### {name}")
    print("| " + " | ".join(keys + cols) + " |")
    print("|" + "---|" * (len(keys) + len(cols)))
    for r in rows:
        vals = [r[k] for k in keys] + [pct(r[c]) if c == "overhead" else f"{r[c]:.0f}" for c in cols]
        print("| " + " | ".join(vals) + " |")


def attrition():
    rows = list(csv.DictReader(open("results/attrition.csv")))
    by = {}
    for r in rows:
        by.setdefault((int(r["R"]), float(r["p"])), []).append(r)
    print("### attrition: share of its capacity that an attacker gets accepted as wrong results, in the long run")
    print("| R | p | R·p | simulated max (optimal m) | bound 1/(1+R·p) |")
    print("|---|---|---|---|---|")
    for (R, p), rs in by.items():
        b = max(rs, key=lambda r: float(r["damage_frac"]))
        print(f"| {R} | {p} | {R * p:g} | {float(b['damage_frac']) * 100:.1f}% (m={b['m']}) | {float(b['bound']) * 100:.1f}% |")


if __name__ == "__main__":
    overhead(); print()
    law(); print()
    collude(); print()
    simple("sybil", ["overhead", "copy", "wrong_final", "cheaters_banned", "honest_banned"]); print()
    simple("branch", ["overhead", "audit", "wrong_final", "cheaters_banned", "honest_banned"]); print()
    simple("fanout", ["depth", "coords", "overhead", "audit", "wrong_final"]); print()
    simple("flaky", ["overhead", "wrong_final"]); print()
    simple("rep", ["overhead", "copy", "widened"]); print()
    simple("rules", ["overhead", "wrong_final", "cheaters_banned", "honest_banned"]); print()
    simple("scale", ["overhead", "wrong_final", "cheaters_banned", "depth"]); print()
    attrition()
