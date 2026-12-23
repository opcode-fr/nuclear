"""Spike 2: throughput of a computing Web Worker when its tab goes to the background. Throwaway.
Usage: python3 background.py <chromium|firefox> <url_base> <fg_s> <bg_s> [--headless] [--freeze]
Tab A: a worker loops on a small nucleon (sink module); after fg_s seconds,
a tab B comes to the front (A becomes hidden); we measure for bg_s seconds.
--freeze (Chromium): at the end, freezes A through CDP (Page.setWebLifecycleState) for 30 s,
as Chrome does for a resource-hungry hidden tab in Energy Saver mode."""
import json, sys, time
from playwright.sync_api import sync_playwright

bn, base, fg_s, bg_s = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
headless = '--headless' in sys.argv
freeze = '--freeze' in sys.argv
A, B = 100000, 100004  # ~0.1 s per nucleon in wasm on this machine

def window(samples, t0, t1):
    s = [x for x in samples if 'dt' in x and t0 <= x['t0'] / 1000 < t1]
    return len(s) / (t1 - t0), (sum(x['dt'] for x in s) / len(s) if s else 0)

with sync_playwright() as p:
    # By default Playwright disables Chromium's backgrounding: we remove these flags
    # to get back the behavior of a real browser.
    ign = ['--disable-background-timer-throttling', '--disable-backgrounding-occluded-windows',
           '--disable-renderer-backgrounding'] if bn == 'chromium' else None
    br = getattr(p, bn).launch(headless=headless, ignore_default_args=ign)
    ctx = br.new_context()
    pa = ctx.new_page()
    pa.goto(f'{base}/index.html')
    pa.evaluate('([u,a,b,c]) => startLoop(u,a,b,c)', ['sink.wasm', A, B, 10_000_000])
    t_start = time.time()
    time.sleep(fg_s)
    t_switch = time.time()
    # a real tab in the same window (click on a target=_blank link): A becomes hidden
    with ctx.expect_page() as pinfo:
        pa.click('#tab')
    pb = pinfo.value
    pb.wait_for_load_state()
    time.sleep(bg_s)
    t_end = time.time()
    res = {'browser': bn, 'version': br.version, 'headless': headless}
    if freeze and bn == 'chromium':
        cdp = ctx.new_cdp_session(pa)
        cdp.send('Page.setWebLifecycleState', {'state': 'frozen'})
        time.sleep(30)
        cdp.send('Page.setWebLifecycleState', {'state': 'active'})
        time.sleep(5)
    samples = pa.evaluate('samples')
    ticks = pa.evaluate('ticks')
    vis = pa.evaluate('vis')
    res['visibility'] = vis
    res['fg'] = window(samples, t_start + 5, t_switch)
    res['bg_first_60s'] = window(samples, t_switch + 2, t_switch + 62)
    res['bg_after_5min'] = window(samples, t_switch + 300, t_end) if bg_s > 330 else None
    res['bg_all'] = window(samples, t_switch + 2, t_end)
    # 1 s timer of the page: number of ticks per minute, before / after
    def tick_rate(t0, t1):
        return len([t for t in ticks if t0 <= t / 1000 < t1]) / (t1 - t0) * 60
    res['page_timer_per_min_fg'] = tick_rate(t_start + 5, t_switch)
    res['page_timer_per_min_bg_after_5min'] = tick_rate(t_switch + 300, t_end) if bg_s > 330 else None
    if freeze and bn == 'chromium':
        res['frozen_30s'] = window(samples, t_end + 1, t_end + 29)
        res['after_unfreeze'] = window(samples, t_end + 31, t_end + 35)
    # series in 30 s slices, for the report
    res['series_per_30s'] = [round(window(samples, t, t + 30)[0], 2) for t in range(int(t_start), int(time.time()) - 30, 30)]
    print(json.dumps(res))
    br.close()
