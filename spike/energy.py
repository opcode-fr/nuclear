"""Spike 3: energy of a nucleon, native vs wasmtime vs browsers, through RAPL. Throwaway.
Usage: python3 energy.py <runner> <mods_dir> <url_base> <k> <reps>
Each engine runs k parallel streams of `reps` identical nucleons (a..b).
Energy read from /sys/class/powercap/intel-rapl:* (packages + DRAM), before/after;
we subtract the idle power measured just before (30 s), to keep only
the energy due to the computation. Joules per nucleon = (E - P_idle * t) / (k * reps)."""
import glob, json, subprocess, sys, time
from playwright.sync_api import sync_playwright

runner, mods, base, K, REPS = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4]), int(sys.argv[5])
A, B = 100000, 100016

def domains():
    out = []
    for d in sorted(glob.glob('/sys/class/powercap/intel-rapl:*')):
        name = open(f'{d}/name').read().strip()
        rng = int(open(f'{d}/max_energy_range_uj').read())
        out.append((d, name, rng))
    return out

DOM = domains()
# we only sum the top-level domains (package-N) and their dram (subdomain):
# intel-rapl:0 (package-0), intel-rapl:0:0 (core, included in package), intel-rapl:0:1 (dram, outside package)
SUM = [d for d in DOM if d[1].startswith('package') or d[1] == 'dram']

def read():
    return [int(open(f'{d}/energy_uj').read()) for d, _, _ in SUM]

def delta(e0, e1):
    tot = 0
    for (d, n, rng), x0, x1 in zip(SUM, e0, e1):
        tot += (x1 - x0) if x1 >= x0 else (x1 + rng - x0)
    return tot / 1e6

def measure(fn):
    e0, t0 = read(), time.time()
    fn()
    e1, t1 = read(), time.time()
    return delta(e0, e1), t1 - t0

def idle():
    return measure(lambda: time.sleep(30))

def par(cmds):
    ps = [subprocess.Popen(c, stdout=subprocess.DEVNULL) for c in cmds]
    for p in ps:
        p.wait()

res = {'domains': [n for _, n, _ in SUM], 'k': K, 'reps': REPS, 'nucleon': [A, B]}
e, t = idle(); res['idle_w'] = e / t
P = res['idle_w']

def record(name, e, t):
    res[name] = {'J': round(e, 1), 's': round(t, 2), 'J_net_per_nucleon': round((e - P * t) / (K * REPS), 3),
                 'W_net': round((e - P * t) / t, 1)}
    print(name, res[name], file=sys.stderr, flush=True)

for name, cmd in [
    ('native', lambda: par([[runner, 'native', str(A), str(B), str(REPS)]] * K)),
    ('wasmtime_raw', lambda: par([[runner, 'wasm', f'{mods}/raw.wasm', str(A), str(B), '0', str(REPS)]] * K)),
    ('wasmtime_sink', lambda: par([[runner, 'wasm', f'{mods}/sink.wasm', str(A), str(B), '9223372036854775807', str(REPS)]] * K)),
]:
    e, t = measure(cmd); record(name, e, t)
    e, t = idle(); P = (P + e / t) / 2  # we follow the thermal drift of the idle power

with sync_playwright() as p:
    for bn in ['chromium', 'firefox']:
        br = getattr(p, bn).launch()
        pg = br.new_page(); pg.goto(f'{base}/index.html')
        # warm-up: compiles the module once, outside the measurement
        pg.evaluate('([u,a,b]) => runMany(u,a,b,1,1)', ['sink.wasm', A, A + 1])
        e, t = measure(lambda: pg.evaluate('([u,a,b,c,k]) => runMany(u,a,b,c,k)', ['sink.wasm', A, B, REPS, K]))
        record(f'{bn}_{br.version}_sink', e, t)
        br.close()
        e, t = idle(); P = (P + e / t) / 2

print(json.dumps(res))
