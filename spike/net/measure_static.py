#!/usr/bin/env python3
"""Spike 2: static weight (crates, clean build time, binary, wasm bundle).

Usage: python3 measure_static.py OUT.json   (from spike/net, rustup/cargo in the PATH,
wasm-bindgen 0.2.108 and wasm-opt in the PATH). Each build starts from an empty target directory,
dependencies already downloaded (cargo fetch): we measure compilation, not the network.
"""
import json, os, shutil, subprocess, sys, time, gzip

T = "/opt/t/m"
WASM = "wasm32-unknown-unknown"
VARIANTS = [  # name, package, features, target
    ("lp2p-strict", "lp2p", None, None),
    ("lp2p-full", "lp2p", "full", None),
    ("mini", "mini", None, None),
    ("lp2p-web", "lp2p-web", None, WASM),
    ("mini-web", "mini-web", None, WASM),
]


def sh(cmd, **kw):
    return subprocess.run(cmd, check=True, capture_output=True, text=True, **kw).stdout


def crates(pkg, feat, target):
    """Distinct crates (name, version) compiled for the target, the package itself excluded."""
    cmd = ["cargo", "tree", "-q", "-p", pkg, "-e", "normal", "--prefix", "none"]
    cmd += ["--target", target or sh(["rustc", "-vV"]).split("host: ")[1].split()[0]]
    if feat:
        cmd += ["-F", feat]
    seen = set()
    for line in sh(cmd).splitlines():
        parts = line.replace("(*)", "").split()
        if len(parts) >= 2 and not parts[0] == pkg:
            seen.add((parts[0], parts[1]))
    return len(seen)


def build(pkg, feat, target, profile):
    d = f"{T}/{pkg}-{feat or 'x'}-{profile}"
    shutil.rmtree(d, ignore_errors=True)
    cmd = ["cargo", "build", "-q", "--profile", profile, "-p", pkg, "--target-dir", d]
    if feat:
        cmd += ["-F", feat]
    if target:
        cmd += ["--target", target]
    t0 = time.monotonic()
    sh(cmd)
    dt = time.monotonic() - t0
    sub = f"{target}/{profile}" if target else profile
    return dt, f"{d}/{sub}"


def comp(path):
    b = open(path, "rb").read()
    br = sh(["node", "-e",
             "const z=require('zlib'),f=require('fs');"
             "const b=f.readFileSync(process.argv[1]);"
             "process.stdout.write(String(z.brotliCompressSync(b,{params:{[z.constants.BROTLI_PARAM_QUALITY]:11}}).length))",
             path])
    return {"raw": len(b), "gzip9": len(gzip.compress(b, 9)), "brotli11": int(br)}


def web_bundle(outdir, pkg):
    name = pkg.replace("-", "_")
    art = f"{outdir}/{name}.wasm"
    bg = f"{outdir}/bg"
    shutil.rmtree(bg, ignore_errors=True)
    sh(["wasm-bindgen", "--target", "web", "--out-dir", bg, art])
    raw = f"{bg}/{name}_bg.wasm"
    opt = f"{bg}/{name}_opt.wasm"
    sh(["wasm-opt", "-Oz", "--enable-bulk-memory", "--enable-nontrapping-float-to-int",
        "--enable-sign-ext", "--enable-mutable-globals", "--enable-reference-types",
        "--enable-multivalue", "--strip-debug", "--strip-producers", raw, "-o", opt])
    return {"wasm_bindgen": comp(raw), "wasm_opt_Oz": comp(opt), "js_glue": comp(f"{bg}/{name}.js")}


def main():
    res = {"rustc": sh(["rustc", "--version"]).strip(), "nproc": os.cpu_count(), "variants": {}}
    for name, pkg, feat, target in VARIANTS:
        r = {"crates": crates(pkg, feat, target)}
        for profile in ("release", "small"):
            dt, out = build(pkg, feat, target, profile)
            r[f"build_s_{profile}"] = round(dt, 1)
            if target:
                r[f"web_{profile}"] = web_bundle(out, pkg)
            else:
                b = f"{out}/{pkg}"
                s = f"{out}/{pkg}.stripped"
                sh(["strip", "-o", s, b])
                r[f"bin_{profile}"] = {"unstripped": os.path.getsize(b), "stripped": os.path.getsize(s)}
                shutil.copy(s, f"/opt/t/bin-{name}-{profile}")
        res["variants"][name] = r
        print(name, json.dumps(r), flush=True)
    json.dump(res, open(sys.argv[1], "w"), indent=1)


if __name__ == "__main__":
    main()
