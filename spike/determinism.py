"""Spike 1: same pion (hash) in wasmtime, Chromium and Firefox? Throwaway.
Usage: python3 determinism.py <runner> <mods_dir> <url_base> [--browsers chromium,firefox]"""
import json, subprocess, sys
from playwright.sync_api import sync_playwright

runner, mods, base = sys.argv[1], sys.argv[2], sys.argv[3]
browsers = ['chromium', 'firefox']
if '--browsers' in sys.argv:
    browsers = sys.argv[sys.argv.index('--browsers') + 1].split(',')
MAX = 9223372036854775807
CASES = [  # (module, a, b, fuel)
    ('raw', 0, 64, MAX), ('nan_only', 0, 64, MAX), ('sink', 0, 64, MAX),
    ('sink', 0, 64, 12345), ('fuel_only', 0, 64, 12345),
    ('raw', 300000, 300016, MAX), ('nan_only', 300000, 300016, MAX),
    ('sink_only', 300000, 300016, MAX), ('sink', 300000, 300016, MAX),
    ('sink', 300000, 300016, 7000000001), ('sink', 300000, 300016, 15065090035),
    ('sink', 300000, 300016, 15065090034), ('sink', 5, 2, MAX),
]

def pion(outcome, fuel_left, hexout):
    r = subprocess.run([runner, 'pion'], input=f'{outcome} {fuel_left} {hexout}\n', capture_output=True, text=True)
    return r.stdout.strip()

rows = {}
for (m, a, b, fuel) in CASES:
    out = subprocess.run([runner, 'wasm', f'{mods}/{m}.wasm', str(a), str(b), str(fuel)], capture_output=True, text=True).stdout
    j = json.loads(out)
    rows[(m, a, b, fuel)] = {'wasmtime': (j['outcome'], j['fuel_left'], j['hash'][:16], j['wall'])}

with sync_playwright() as p:
    for bn in browsers:
        br = getattr(p, bn).launch()
        pg = br.new_page()
        pg.on('pageerror', lambda e: print('pageerror', e, file=sys.stderr))
        pg.on('console', lambda m: print('console', m.text, file=sys.stderr))
        pg.goto(f'{base}/index.html')
        ver = br.version
        for key in CASES:
            m, a, b, fuel = key
            print('...', bn, key, file=sys.stderr, flush=True)
            r = pg.evaluate('([u,a,b,f]) => Promise.race([runOnce(u,a,b,f), new Promise(r => setTimeout(() => r({outcome: 9, fuel_left: "0", hex: "", wall: -1}), 120000))])', [f'{m}.wasm', a, b, str(fuel)])
            rows[key][f'{bn} {ver}'] = (r['outcome'], int(r['fuel_left']), pion(r['outcome'], r['fuel_left'], r['hex'])[:16], r['wall'])
        br.close()

ok = True
for key, v in rows.items():
    hashes = {x[2] for x in v.values()}
    same = len(hashes) == 1
    ok &= same or key[0] in ('raw', 'fuel_only')
    print(json.dumps({'case': key, 'same': same, **{k: list(x) for k, x in v.items()}}))
print('INSTRUMENTED_ALL_SAME' if ok else 'DIVERGENCE')
