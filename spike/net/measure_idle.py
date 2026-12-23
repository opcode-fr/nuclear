#!/usr/bin/env python3
"""Spike 2: idle cost of a connected peer (RSS, CPU, wakeups, network), two processes on loopback.

Usage: python3 measure_idle.py BIN_DIR WINDOW_S OUT.json
Each scenario: one peer listens, the other connects to it, we wait for the connection on both sides,
15 s of settling, then we measure for WINDOW_S seconds without any application traffic.
Wakeups = context switches (voluntary + forced) of all threads, per second.
Network: counters of `lo` (/proc/net/dev); the container has no other loopback traffic
(baseline measured at the start). The scenarios run one after the other.
"""
import json, os, re, subprocess, sys, time

BIN, WINDOW, OUT = sys.argv[1], int(sys.argv[2]), sys.argv[3]
SETTLE = 15

SCENARIOS = [  # name, binary, listen address, env
    ("mini-ws", "mini", "127.0.0.1:0", {}),
    ("mini-ws-keepalive25", "mini", "127.0.0.1:0", {"KEEPALIVE_S": "25"}),
    ("lp2p-strict-tcp", "lp2p-strict", "/ip4/127.0.0.1/tcp/0", {}),
    ("lp2p-strict-quic", "lp2p-strict", "/ip4/127.0.0.1/udp/0/quic-v1", {}),
    ("lp2p-strict-quic-ka25", "lp2p-strict", "/ip4/127.0.0.1/udp/0/quic-v1",
     {"QUIC_KEEPALIVE_S": "25", "QUIC_IDLE_S": "60"}),
    ("lp2p-full-tcp", "lp2p-full", "/ip4/127.0.0.1/tcp/0", {}),
]


def lo():
    for line in open("/proc/net/dev"):
        if line.strip().startswith("lo:"):
            f = line.split(":")[1].split()
            return {"tx_bytes": int(f[8]), "tx_packets": int(f[9])}


def proc(pid):
    st = open(f"/proc/{pid}/status").read()
    kb = lambda k: int(re.search(rf"^{k}:\s+(\d+)", st, re.M).group(1))
    ns, sw = 0, 0
    for t in os.listdir(f"/proc/{pid}/task"):
        ns += int(open(f"/proc/{pid}/task/{t}/schedstat").read().split()[0])
        ts = open(f"/proc/{pid}/task/{t}/status").read()
        sw += sum(int(x) for x in re.findall(r"ctxt_switches:\s+(\d+)", ts))
    pss = int(re.search(r"^Pss:\s+(\d+)", open(f"/proc/{pid}/smaps_rollup").read(), re.M).group(1))
    return {"rss_kb": kb("VmRSS"), "hwm_kb": kb("VmHWM"), "pss_kb": pss, "threads": kb("Threads"),
            "cpu_ns": ns, "ctxsw": sw}


def wait_line(p, prefix, timeout=20):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        line = p.stdout.readline()
        if line.startswith(prefix):
            return line.split(maxsplit=1)[1].strip()
    raise RuntimeError(f"no {prefix}")


def run(name, binary, laddr, env):
    e = dict(os.environ, **env)
    exe = f"{BIN}/bin-{binary}-small"
    lis = subprocess.Popen([exe, "listen", laddr], stdout=subprocess.PIPE, text=True, env=e, bufsize=1)
    addr = wait_line(lis, "LISTEN")
    dia = subprocess.Popen([exe, "dial", addr], stdout=subprocess.PIPE, text=True, env=e, bufsize=1)
    wait_line(dia, "CONNECTED")
    wait_line(lis, "CONNECTED")
    time.sleep(SETTLE)
    a0, b0, n0, t0 = proc(lis.pid), proc(dia.pid), lo(), time.monotonic()
    time.sleep(WINDOW)
    a1, b1, n1, t1 = proc(lis.pid), proc(dia.pid), lo(), time.monotonic()
    alive = lis.poll() is None and dia.poll() is None
    for p in (lis, dia):
        p.kill()
    dt = t1 - t0
    side = lambda x0, x1: {
        "rss_kb": x1["rss_kb"], "pss_kb": x1["pss_kb"], "hwm_kb": x1["hwm_kb"], "threads": x1["threads"],
        "cpu_ms_per_h": round((x1["cpu_ns"] - x0["cpu_ns"]) / 1e6 / dt * 3600, 1),
        "wakeups_per_s": round((x1["ctxsw"] - x0["ctxsw"]) / dt, 3),
    }
    r = {"window_s": round(dt, 1), "both_alive": alive, "listener": side(a0, a1), "dialer": side(b0, b1),
         "lo_bytes_per_min": round((n1["tx_bytes"] - n0["tx_bytes"]) / dt * 60, 1),
         "lo_packets_per_min": round((n1["tx_packets"] - n0["tx_packets"]) / dt * 60, 2)}
    print(name, json.dumps(r), flush=True)
    return r


def main():
    n0 = lo()
    time.sleep(30)
    n1 = lo()
    res = {"lo_baseline_packets_30s": n1["tx_packets"] - n0["tx_packets"], "scenarios": {}}
    only = os.environ.get("ONLY")
    for s in SCENARIOS:
        if only and s[0] not in only.split(","):
            continue
        res["scenarios"][s[0]] = run(*s)
    json.dump(res, open(OUT, "w"), indent=1)


if __name__ == "__main__":
    main()
