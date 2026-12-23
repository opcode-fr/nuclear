#!/usr/bin/env python3
"""Check of the lightness budgets of design § 1.1, in CI: fails if they are exceeded.

    python3 ci/budgets.py crates            # crates of the native gluon (cargo tree)
    python3 ci/budgets.py binary            # stripped binary, small profile
    python3 ci/budgets.py idle [WINDOW_S]   # idle gluon, following no source
    python3 ci/budgets.py idle-connected [WINDOW_S]  # idle gluon, connected to a relay
    python3 ci/budgets.py crates-web        # crates of the browser gluon (wasm32)
    python3 ci/budgets.py bundle            # bundle of the browser gluon, brotli (ci/web.py)
    python3 ci/budgets.py tab               # node of the demonstrator (design § 4.8): same browser budgets

Methods taken from spike 2 (spike/net/measure_*.py) to stay comparable:
crates = distinct (name, version) pairs of `cargo tree -e normal`, native target,
without the workspace crates; bundle = sum of the served files (.wasm after
wasm-opt -Oz, wasm-bindgen glue, JS and HTML of crates/nuclear-web/web), each
compressed in brotli quality 11 by Node's zlib; idle = sum of the context switches and of the
CPU time (schedstat) of all threads, RSS read from /proc (Linux only).
idle-connected = a local relay (`nuclear relay`, feature `relay`) and a gluon that
follows an absent source on it, 25 s ping forced (`--ping always`, the worst case: through
a NAT); network = bytes counted by a TCP proxy between the gluon and the relay,
in both directions, plus 2 × 66 bytes of Ethernet/IP/TCP headers per block received (one
segment and its ACK: an upper bound).
Python stdlib only.
"""
import json
import os
import re
import secrets
import socket
import subprocess
import sys
import threading
import time

# Design § 1.1 (Decision, v0.12). Changing them = changing the design.
CRATES_MAX = 130
BINARY_MAX = 6_000_000  # bytes
RSS_IDLE_MAX_KB = 16 * 1024  # full gluon, wasmtime loaded, no module
WAKEUPS_IDLE_MAX = 0  # following no source: 0 wakeups besides received multicast
CPU_IDLE_MAX_NS = 0
WAKEUPS_CONNECTED_MAX_PER_S = 0.1  # connected to a relay, through a NAT
CPU_CONNECTED_MAX_MS_PER_H = 100
NETWORK_CONNECTED_MAX_B_PER_MIN = 1000  # per open connection
SEGMENT_HEADERS = 66  # Ethernet 14 + IPv4 20 + TCP 20 + timestamp 12
CRATES_WEB_MAX = 60
BUNDLE_MAX = 150_000  # bytes, brotli
SOUNDS_MAX = 600_000  # bytes: instrument recordings of the π page, apart from the code

TARGET = os.environ.get("CARGO_TARGET_DIR", "target")


def sh(cmd):
    return subprocess.run(cmd, check=True, capture_output=True, text=True).stdout


def host():
    return re.search(r"^host: (\S+)", sh(["rustc", "-vV"]), re.M).group(1)


def crates(target, package="nuclear-node"):
    out = sh(["cargo", "tree", "--locked", "-q", "-p", package, "-e", "normal",
              "--prefix", "none", "--target", target])
    seen = set()
    for line in out.splitlines():
        p = line.replace("(*)", "").split()
        if len(p) >= 2 and not p[0].startswith("nuclear-"):
            seen.add((p[0], p[1]))
    return seen


def check(name, value, limit, unit=""):
    ok = value <= limit
    print(f"{'OK ' if ok else 'EXCEEDED'} {name}: {value}{unit} (budget ≤ {limit}{unit})")
    return ok


def budget_crates():
    native = crates(host())
    everything = crates("all")
    print(f"info: {len(everything)} crates across all targets")
    return check(f"crates of the native gluon ({host()})", len(native), CRATES_MAX)


def budget_crates_web():
    return check("crates of the browser gluon (wasm32-unknown-unknown)",
                    len(crates("wasm32-unknown-unknown", "nuclear-web")), CRATES_WEB_MAX)


def brotli(path):
    return int(sh(["node", "-e", "const z=require('zlib'),f=require('fs');process.stdout.write(String("
                   "z.brotliCompressSync(f.readFileSync(process.argv[1]),"
                   "{params:{[z.constants.BROTLI_PARAM_QUALITY]:11}}).length))", path]))


def budget_bundle():
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    import web

    dist = web.build()
    total, ok = 0, True
    for f in sorted(os.listdir(dist)):
        b = brotli(os.path.join(dist, f))
        total += b
        print(f"info: {f} {os.path.getsize(os.path.join(dist, f))} B, brotli {b} B")
        # No wakeup when idle: no timer in the browser gluon (design § 6.6).
        if f.endswith(".js") and re.search(r"\bset(Timeout|Interval)\b", open(os.path.join(dist, f)).read()):
            print(f"EXCEEDED {f}: timer forbidden (setTimeout/setInterval)")
            ok = False
    return check("bundle of the browser gluon (brotli)", total, BUNDLE_MAX, " B") and ok


def budget_tab():
    sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "demo"))
    import build

    os.environ["NUCLEAR_SOURCE"] = "11" * 32  # trial key
    dist = os.path.abspath(os.path.join(TARGET, "tab-budget"))
    build.site(dist, "trial")
    sounds = [f for f in os.listdir(dist) if f.endswith(".mp3")]
    total = sum(brotli(os.path.join(dist, f)) for f in os.listdir(dist) if f not in sounds)
    ok = check("sounds of the demonstrator (mp3)", sum(os.path.getsize(os.path.join(dist, f)) for f in sounds), SOUNDS_MAX, " B")
    ok &= check("crates of the browser node (demonstrator)",
                  len(crates("wasm32-unknown-unknown", "nuclear-tab")), CRATES_WEB_MAX)
    return check("page of the demonstrator, without sounds (brotli)", total, BUNDLE_MAX, " B") and ok


def small_binary():
    sh(["cargo", "build", "--locked", "-q", "--profile", "small", "-p", "nuclear-node"])
    return os.path.join(TARGET, "small", "nuclear")


def pulley_backends():
    # Pulley, wasmtime's portable interpreter: ~550 KB of dead code on x86-64, where
    # Cranelift compiles to native. Cut since wasmtime 52 (design § 1.1): a feature that
    # turns it back on (`wasmtime/pulley`, `all-arch`) must fail here, not eat the margin.
    out = sh(["cargo", "tree", "--locked", "-q", "-p", "nuclear-node", "-e", "features,normal",
              "--prefix", "none", "--target", host(), "-i", "cranelift-codegen"])
    return sorted(set(re.findall(r'cranelift-codegen feature "(pulley|all-arch)"', out)))


def budget_binary():
    pulley = pulley_backends()
    if pulley:
        print(f"EXCEEDED Pulley backends in the native gluon: {', '.join(pulley)} (design § 1.1)")
    return check("binary of the native gluon (small, stripped)", os.path.getsize(small_binary()), BINARY_MAX,
                    " B") and not pulley


def measurement(pid):
    ns = sw = 0
    for t in os.listdir(f"/proc/{pid}/task"):
        ns += int(open(f"/proc/{pid}/task/{t}/schedstat").read().split()[0])
        st = open(f"/proc/{pid}/task/{t}/status").read()
        sw += sum(int(x) for x in re.findall(r"ctxt_switches:\s+(\d+)", st))
    st = open(f"/proc/{pid}/status").read()
    rss = int(re.search(r"VmRSS:\s+(\d+)", st).group(1))
    return {"cpu_ns": ns, "ctxsw": sw, "rss_kb": rss, "threads": len(os.listdir(f"/proc/{pid}/task"))}


def budget_idle(window):
    # Gluon that follows a nonexistent source: it must only sleep on the multicast.
    # Random photon port: no traffic can wake it during the window.
    port = str(20_000 + secrets.randbelow(20_000))
    p = subprocess.Popen([small_binary(), "gluon", "--follow", secrets.token_hex(32), "--channels", "4",
                          "--photon-port", port], stdout=subprocess.PIPE, text=True)
    try:
        if not p.stdout.readline().startswith("GLUON "):
            raise SystemExit("the gluon did not start")
        time.sleep(5)  # end of startup
        before = measurement(p.pid)
        time.sleep(window)
        after = measurement(p.pid)
    finally:
        p.kill()
        p.wait()
    wakeups = after["ctxsw"] - before["ctxsw"]
    cpu = after["cpu_ns"] - before["cpu_ns"]
    print("info:", json.dumps({"window_s": window, "before": before, "after": after}))
    ok = check(f"idle wakeups without a source ({window} s)", wakeups, WAKEUPS_IDLE_MAX)
    ok &= check(f"idle CPU without a source ({window} s)", cpu, CPU_IDLE_MAX_NS, " ns")
    ok &= check("idle RSS, full gluon", after["rss_kb"], RSS_IDLE_MAX_KB, " KB")
    return ok


def proxy(to):
    """Local TCP proxy to `to` (host, port): returns (listening port, counters)."""
    count = {"bytes": 0, "blocks": 0}
    lock = threading.Lock()
    listener = socket.create_server(("127.0.0.1", 0))

    def copy(a, b):
        try:
            while d := a.recv(65536):
                with lock:
                    count["bytes"] += len(d)
                    count["blocks"] += 1
                b.sendall(d)
        except OSError:
            pass
        for x in (a, b):
            try:
                x.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

    def accept():
        while True:
            c, _ = listener.accept()
            r = socket.create_connection(to)
            threading.Thread(target=copy, args=(c, r), daemon=True).start()
            threading.Thread(target=copy, args=(r, c), daemon=True).start()

    threading.Thread(target=accept, daemon=True).start()
    return listener.getsockname()[1], count, lock


def budget_idle_connected(window):
    # Relay: debug binary with the relay feature (the gluon's binary stays without it).
    sh(["cargo", "build", "--locked", "-q", "-p", "nuclear-node", "--features", "relay"])
    relay = subprocess.Popen([os.path.join(TARGET, "debug", "nuclear"), "relay", "--listen", "127.0.0.1:0"],
                              stdout=subprocess.PIPE, text=True)
    gluon = None
    try:
        l = relay.stdout.readline()
        host, relay_port = re.search(r"listen=(\S+)", l).group(1).rsplit(":", 1)
        port_m, count, lock = proxy((host, int(relay_port)))
        url = f"ws://127.0.0.1:{port_m}"
        port = str(20_000 + secrets.randbelow(20_000))
        gluon = subprocess.Popen([small_binary(), "gluon", "--follow", secrets.token_hex(32), "--channels", "4",
                                  "--relay", url, "--ping", "always", "--photon-port", port],
                                 stdout=subprocess.PIPE, text=True)
        if not gluon.stdout.readline().startswith("GLUON ") or not gluon.stdout.readline().startswith("RELAY "):
            raise SystemExit("the gluon did not connect to the relay")
        time.sleep(5)
        with lock:
            io_before = dict(count)
        before = measurement(gluon.pid)
        time.sleep(window)
        after = measurement(gluon.pid)
        with lock:
            io_after = dict(count)
    finally:
        for p in (gluon, relay):
            if p:
                p.kill()
                p.wait()
    wakeups = after["ctxsw"] - before["ctxsw"]
    cpu_ms_h = (after["cpu_ns"] - before["cpu_ns"]) / 1e6 * 3600 / window
    d = {k: io_after[k] - io_before[k] for k in io_before}
    if d["blocks"] == 0:
        raise SystemExit("no byte exchanged with the relay: the 25 s ping is not sent")
    bytes_min = (d["bytes"] + 2 * SEGMENT_HEADERS * d["blocks"]) * 60 / window
    print("info:", json.dumps({"window_s": window, "before": before, "after": after, "io": d}))
    ok = check(f"idle wakeups, connected, ping 25 s ({window} s)", round(wakeups / window, 3),
                  WAKEUPS_CONNECTED_MAX_PER_S, "/s")
    ok &= check("idle CPU, connected", round(cpu_ms_h, 1), CPU_CONNECTED_MAX_MS_PER_H, " ms/h")
    ok &= check("idle network, connected (upper bound)", round(bytes_min), NETWORK_CONNECTED_MAX_B_PER_MIN,
                   " B/min")
    return ok


def main():
    what = sys.argv[1] if len(sys.argv) > 1 else ""
    if what == "crates":
        ok = budget_crates()
    elif what == "binary":
        ok = budget_binary()
    elif what == "crates-web":
        ok = budget_crates_web()
    elif what == "bundle":
        ok = budget_bundle()
    elif what == "tab":
        ok = budget_tab()
    elif what == "idle":
        ok = budget_idle(int(sys.argv[2]) if len(sys.argv) > 2 else 180)
    elif what == "idle-connected":
        ok = budget_idle_connected(int(sys.argv[2]) if len(sys.argv) > 2 else 180)
    else:
        raise SystemExit(__doc__)
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
