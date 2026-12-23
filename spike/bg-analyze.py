"""Analysis of the bg-cdp.mjs dump: worker throughput per window, from its own timestamps. Throwaway."""
import json, sys
d = json.load(open(sys.argv[1]))
s = sorted([x for x in d['samples'] if 'dt' in x], key=lambda x: x['t0'])
t0s = [x['t0'] / 1000 for x in s]
def stats(a, b):
    xs = [x for x in s if a <= x['t0'] / 1000 < b]
    if len(xs) < 2:
        return None
    span = xs[-1]['t0'] / 1000 - xs[0]['t0'] / 1000
    return {'n': len(xs), 'nucleons_per_s': round((len(xs) - 1) / span, 2) if span else None,
            'dt_ms_med': round(sorted(x['dt'] for x in xs)[len(xs) // 2], 1)}
ts, tw, te = d['tStart'], d['tSwitch'], d['tEnd']
print('first/last sample vs window', round(t0s[0] - ts, 1), round(t0s[-1] - te, 1))
print('foreground         ', stats(ts + 5, tw))
print('background 0-60 s  ', stats(tw + 3, tw + 60))
print('background 60-300 s', stats(tw + 60, tw + 300))
print('background > 300 s ', stats(tw + 300, te))
print('frozen 30 s        ', stats(te + 1, te + 29))
print('after unfreeze     ', stats(te + 31, te + 36))
gaps = [(round(t0s[i] - ts, 1), round(t0s[i + 1] - t0s[i], 2)) for i in range(len(t0s) - 1) if t0s[i + 1] - t0s[i] > 1]
print('gaps > 1 s (instant, duration):', gaps)
tk = d['ticks']
print('1 s timer of the page, ticks/min: foreground',
      round(len([t for t in tk if ts + 5 <= t / 1000 < tw]) / (tw - ts - 5) * 60, 1),
      '; background > 300 s', round(len([t for t in tk if tw + 300 <= t / 1000 < te]) / max(te - tw - 300, 1) * 60, 1))
