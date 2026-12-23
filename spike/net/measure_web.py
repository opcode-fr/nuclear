#!/usr/bin/env python3
"""Spike 2: does the wasm bundle really connect, and how much memory when idle?

Usage: python3 measure_web.py BIN_DIR WEB_DIR OUT.json
WEB_DIR contains lp2p_web.js/lp2p_web_bg.wasm and mini_web.js/mini_web_bg.wasm (output of wasm-bindgen
--target web then wasm-opt -Oz, small profile). Headless Chromium (Playwright): enough here, we do not
measure the background. Memory = wasm linear memory + JS heap (performance.memory).
"""
import http.server, json, subprocess, sys, threading, time
from functools import partial
from playwright.sync_api import sync_playwright

BIN, WEB, OUT = sys.argv[1], sys.argv[2], sys.argv[3]
PAGE = """<!doctype html><script type=module>
const p = new URLSearchParams(location.search);
const m = await import('./' + p.get('pkg') + '.js');
const w = await m.default();
m.start(p.get('addr'));
window.probe = () => ({state: m.state(), wasm_mem: w.memory.buffer.byteLength,
  js_heap: performance.memory ? performance.memory.usedJSHeapSize : null});
</script>"""


def main():
    open(f"{WEB}/index.html", "w").write(PAGE)
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0),
                                          partial(http.server.SimpleHTTPRequestHandler, directory=WEB))
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{srv.server_address[1]}/index.html"
    cases = [("mini_web", "mini", "127.0.0.1:0"), ("lp2p_web", "lp2p-full", "/ip4/127.0.0.1/tcp/0/ws")]
    res = {}
    with sync_playwright() as pw:
        b = pw.chromium.launch(args=["--enable-precise-memory-info"])
        for pkg, binary, laddr in cases:
            lis = subprocess.Popen([f"{BIN}/bin-{binary}-small", "listen", laddr],
                                   stdout=subprocess.PIPE, text=True, bufsize=1)
            addr = None
            while not addr:
                line = lis.stdout.readline()
                if line.startswith("LISTEN") and (pkg == "mini_web" or "/ws/" in line):
                    addr = line.split()[1]
            pg = b.new_page()
            logs = []
            pg.on("console", lambda m: logs.append(m.text))
            pg.goto(f"{base}?pkg={pkg}&addr={addr}")
            try:
                pg.wait_for_function("window.probe && window.probe().state.startsWith('connected')",
                                     timeout=20000)
            except Exception as e:
                res[pkg] = {"error": str(e)[:300], "state": pg.evaluate("window.probe && window.probe()"),
                            "console": logs[-5:]}
                print(pkg, json.dumps(res[pkg]), flush=True)
                pg.close(); lis.kill()
                continue
            first = pg.evaluate("window.probe()")
            time.sleep(60)
            after = pg.evaluate("window.probe()")
            res[pkg] = {"connected": first, "after_60s": after, "console": logs[-5:]}
            print(pkg, json.dumps(res[pkg]), flush=True)
            pg.close()
            lis.kill()
        b.close()
    json.dump(res, open(OUT, "w"), indent=1)


if __name__ == "__main__":
    main()
