#!/usr/bin/env python3
"""Aggregates results/*.csv (mean over the seeds) into Markdown tables. Stdlib only.

usage: python3 report.py <sweep> [columns...]
"""
import csv
import sys
from collections import OrderedDict

COLS = ("rounds,overhead,fresh,recompute,copy,measure,audit,truth,dispute,wasted,wrong_final,"
        "cheaters,cheaters_banned,honest_banned,coords,coords_colluding,demoted,depth,widened,unresolved,cheat_work").split(",")


def load(name):
    with open(f"results/{name}.csv") as f:
        rows = list(csv.DictReader(f))
    keys = [k for k in rows[0] if k not in COLS and k != "seed"]
    groups = OrderedDict()
    for r in rows:
        groups.setdefault(tuple(r[k] for k in keys), []).append(r)
    out = []
    for kv, rs in groups.items():
        d = dict(zip(keys, kv))
        for c in COLS:
            vals = [float(r[c]) for r in rs]
            d[c] = sum(vals) / len(vals)
            d[c + "_max"] = max(vals)
        d["seeds"] = len(rs)
        out.append(d)
    return keys, out


def fmt(v):
    if isinstance(v, str):
        return v
    if v == int(v) and abs(v) < 1e7:
        return str(int(v))
    if abs(v) >= 100:
        return f"{v:.0f}"
    return f"{v:.3g}"


def main():
    name = sys.argv[1]
    cols = sys.argv[2:] or ["overhead", "wrong_final", "cheaters_banned", "honest_banned", "rounds"]
    keys, rows = load(name)
    head = keys + cols
    print("| " + " | ".join(head) + " |")
    print("|" + "---|" * len(head))
    for r in rows:
        print("| " + " | ".join(fmt(r[k]) for k in head) + " |")


if __name__ == "__main__":
    main()
