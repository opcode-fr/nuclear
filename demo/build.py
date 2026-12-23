#!/usr/bin/env python3
"""π demonstrator (design § 4.8): builds the page.

    python3 demo/build.py module                # demo/module.wasm (π module, passed through the forge)
    python3 demo/build.py site <dir> <tier>     # complete page, signed work order included

The seed of the source is read from NUCLEAR_SOURCE (64 hexadecimal digits). The instrumented
module is committed: rebuilding it changes its hash, hence the reaction and its logbook.
"""
import json
import os
import re
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
TARGET = os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, "target"))
sys.path.insert(0, os.path.join(ROOT, "ci"))
import web  # noqa: E402  (wasm-opt options and wasm-bindgen version: those of the gluon)

MODULE = os.path.join(HERE, "module.wasm")
QUEUE = 24  # pi_position::QUEUE
# d = digits skipped; expected = published value; grain = terms per block.
TIERS = {
    "trial": dict(d=99_999_999, grain=500_000, expected="ecb840e21926ec", far="at the hundred-millionth place"),
    "10^10": dict(d=9_999_999_999, grain=4_000_000, expected="921c73c6838fb2", far="at the ten-billionth place"),
}
FUEL = 30_000  # per term; measured: 22,666 at 1.25·10^12


def sh(cmd, **kw):
    return subprocess.run(cmd, check=True, stdout=subprocess.PIPE, text=True, cwd=kw.pop("cwd", ROOT), **kw).stdout


def module():
    env = {**os.environ, "RUSTFLAGS": f"--remap-path-prefix={ROOT}=/n --remap-path-prefix="
           f"{os.environ.get('CARGO_HOME', os.path.expanduser('~/.cargo'))}=/cargo"}
    d = os.path.join(HERE, "module")
    sh(["cargo", "build", "--release", "--target", "wasm32-unknown-unknown"], cwd=d, env=env)
    raw = os.path.join(d, "target", "wasm32-unknown-unknown", "release", "pi_position.wasm")
    print(sh(["cargo", "run", "--locked", "-q", "--release", "-p", "spike-forge", "--", raw, MODULE, "--nan-sink"],
             cwd=os.path.join(ROOT, "spike")))


def site(dist, tier):
    p = TIERS[tier]
    wanted, tool = web.version_lock("wasm-bindgen"), sh(["wasm-bindgen", "--version"]).split()[-1]
    if tool != wanted:
        raise SystemExit(f"wasm-bindgen {tool} installed, {wanted} expected (Cargo.lock)")
    sh(["cargo", "build", "--locked", "-q", "--profile", "small", "--target", "wasm32-unknown-unknown", "-p", "nuclear-tab"])
    tmp = os.path.join(TARGET, "tab-bindgen")
    for d in (tmp, dist):
        shutil.rmtree(d, ignore_errors=True)
    os.makedirs(dist)
    sh(["wasm-bindgen", "--target", "web", "--no-typescript", "--out-dir", tmp,
        os.path.join(TARGET, "wasm32-unknown-unknown", "small", "nuclear_tab.wasm")])
    sh(["wasm-opt", *web.WASM_OPT, os.path.join(tmp, "nuclear_tab_bg.wasm"), "-o",
        os.path.join(dist, "nuclear_tab_bg.wasm")])
    shutil.copy(os.path.join(tmp, "nuclear_tab.js"), dist)
    for f in os.listdir(os.path.join(HERE, "web")):
        shutil.copy(os.path.join(HERE, "web", f), dist)
    shutil.copy(os.path.join(web.WEB, "channel.js"), dist)  # same channel as the browser gluon
    for f in os.listdir(dist):  # the comment lines stay in the repository
        if f.endswith(".js"):
            f = os.path.join(dist, f)
            js = open(f).read()
            open(f, "w").write(re.sub(r"^\s*//.*\n", "", js, flags=re.M))
    shutil.copy(MODULE, dist)
    r = source("work-order", MODULE, p["d"].to_bytes(8, "little").hex(), 0, p["d"] + QUEUE, p["grain"], FUEL,
               os.path.join(dist, "work-order.bin"))
    config = dict(source=source("public").strip(), reaction=re.search(r"reaction=(\w+)", r).group(1),
                  grains=int(re.search(r"grains=(\d+)", r).group(1)),
                  expected=p["expected"], far=p["far"], stun=os.environ.get("NUCLEAR_STUN", "stun:stun.cloudflare.com:3478"))
    json.dump(config, open(os.path.join(dist, "config.json"), "w"), ensure_ascii=False)
    print(r.strip(), tier)
    return config


def source(*args):
    return sh(["cargo", "run", "--locked", "-q", "--release", "-p", "nuclear-tab", "--example", "source", "--",
               *map(str, args)])


if __name__ == "__main__":
    if sys.argv[1:] == ["module"]:
        module()
    elif len(sys.argv) == 4 and sys.argv[1] == "site":
        site(os.path.abspath(sys.argv[2]), sys.argv[3])
    else:
        raise SystemExit(__doc__)
