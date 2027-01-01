#!/usr/bin/env python3
"""Demonstrator 2 (design § 4.9): browsers train a small text model together. Builds the page.

    python3 demo/learn/build.py site <dir> <tier>

The seed of the source is read from NUCLEAR_SOURCE (64 hexadecimal digits). The text is the
one of spike 4 (Jules Verne, public domain), downloaded and checked by spike/learn/corpus.py.
The compute program is the tab's own wasm (feature `learn`): its hash is the module of the
work order, so rebuilding it starts a new training.
"""
import json
import os
import re
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
DEMO = os.path.dirname(HERE)
ROOT = os.path.dirname(DEMO)
TARGET = os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, "target"))
CORPUS = os.path.join(ROOT, "spike", "learn")
sys.path.insert(0, os.path.join(ROOT, "ci"))
sys.path.insert(0, DEMO)
import web  # noqa: E402  (wasm-opt options and wasm-bindgen version: those of the gluon)
from build import source  # noqa: E402  (the source's tool, shared with π)

# variants per generation, variants per grain, positions scored per variant, generations.
TIERS = {
    "trial": dict(variants=512, slice=32, batch=256, generations=60),
    "1500": dict(variants=2560, slice=64, batch=1024, generations=1500),
}
SIGMA, STEP, SEED = 3, 39_322, 1  # those of spike 4
HELD_OUT = 20_000  # symbols of the held-out text served to the page, for display only


def sh(cmd, **kw):
    return subprocess.run(cmd, check=True, stdout=subprocess.PIPE, text=True, cwd=kw.pop("cwd", ROOT), **kw).stdout


def site(dist, tier):
    p = TIERS[tier]
    wanted, tool = web.version_lock("wasm-bindgen"), sh(["wasm-bindgen", "--version"]).split()[-1]
    if tool != wanted:
        raise SystemExit(f"wasm-bindgen {tool} installed, {wanted} expected (Cargo.lock)")
    if not os.path.exists(os.path.join(CORPUS, "data", "train.bin")):
        sh([sys.executable, "corpus.py"], cwd=CORPUS)
    sh(["cargo", "build", "--locked", "-q", "--profile", "small", "--target", "wasm32-unknown-unknown", "-p", "nuclear-tab",
        "--features", "learn"])
    tmp = os.path.join(TARGET, "learn-bindgen")
    for d in (tmp, dist):
        shutil.rmtree(d, ignore_errors=True)
    os.makedirs(dist)
    sh(["wasm-bindgen", "--target", "web", "--no-typescript", "--out-dir", tmp,
        os.path.join(TARGET, "wasm32-unknown-unknown", "small", "nuclear_tab.wasm")])
    wasm = os.path.join(dist, "nuclear_tab_bg.wasm")
    sh(["wasm-opt", *web.WASM_OPT, os.path.join(tmp, "nuclear_tab_bg.wasm"), "-o", wasm])
    shutil.copy(os.path.join(tmp, "nuclear_tab.js"), dist)
    for f in ("network.js", "key.js", "tick.js"):  # the same network as the π page
        shutil.copy(os.path.join(DEMO, "web", f), dist)
    for f in os.listdir(os.path.join(HERE, "web")):
        shutil.copy(os.path.join(HERE, "web", f), dist)
    for f in os.listdir(dist):  # the comment lines stay in the repository
        if f.endswith(".js"):
            f = os.path.join(dist, f)
            js = open(f).read()
            open(f, "w").write(re.sub(r"^\s*//.*\n", "", js, flags=re.M))
    text = os.path.join(dist, "text.bin")
    shutil.copy(os.path.join(CORPUS, "data", "train.bin"), text)
    with open(os.path.join(CORPUS, "data", "test.bin"), "rb") as f:
        open(os.path.join(dist, "held-out.bin"), "wb").write(f.read(HELD_OUT))
    r = source("learn-order", wasm, text, p["variants"], p["slice"], p["batch"], SIGMA, STEP, SEED, p["generations"],
               os.path.join(dist, "work-order.bin"))
    config = dict(source=source("public").strip(), reaction=re.search(r"reaction=(\w+)", r).group(1),
                  grains=int(re.search(r"grains=(\d+)", r).group(1)), generations=p["generations"],
                  stun=os.environ.get("NUCLEAR_STUN", "stun:stun.cloudflare.com:3478"))
    json.dump(config, open(os.path.join(dist, "config.json"), "w"), ensure_ascii=False)
    print(r.strip(), tier)
    return config


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "site":
        site(os.path.abspath(sys.argv[2]), sys.argv[3])
    else:
        raise SystemExit(__doc__)
