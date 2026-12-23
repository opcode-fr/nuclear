#!/usr/bin/env python3
"""Browser gluon (crates/nuclear-web): bundle build and end-to-end test.

    python3 ci/web.py build                   # bundle in $CARGO_TARGET_DIR/web
    python3 ci/web.py e2e [chromium firefox]  # native source + browser gluon (Playwright)

Build: cargo (wasm32, small profile) → wasm-bindgen --target web → wasm-opt -Oz,
plus the files of crates/nuclear-web/web. Tools: wasm-bindgen at the version of
Cargo.lock, wasm-opt (binaryen) in the PATH.

e2e: for each browser, a native source (π of spike 1, 20 nucleons) and the
browser gluon alone; the source measures **every** pion (threshold 1000) by recomputing it
natively, so "decoherences = 0" proves that the browser returns the same pion as wasmtime
(output, fuel, outcome). Four passes per browser: WebCrypto key, same key
found again (IndexedDB), forced fallback (seed + ed25519-dalek in wasm), then through a local
relay (`nuclear relay`): the source announces itself only through the relay (`--no-direct`), the
browser gluon opens a circuit and does its handshake end to end.
Negative control (checking of design § 5.1): a cheating browser gluon (channel.js
modified for this test only, one unit of fuel too many) and an honest native gluon;
the source's copy contradicts it, it is banned and the result stays exact. Playwright
(Python package) is only used for this test; it distorts the background, which is not measured here.
"""
import functools
import http.server
import json
import os
import re
import secrets
import shutil
import subprocess
import sys
import threading
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TARGET = os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, "target"))
WEB = os.path.join(ROOT, "crates", "nuclear-web", "web")
MODULE = os.path.join(ROOT, "fixtures", "pi-spike1.wasm")
PI_HEX = "243f6a8885a308d313198a2e03707344a4093822299f31d0082efa98ec4e6c89"
# WASM features emitted by rustc for wasm32-unknown-unknown, which wasm-opt must keep.
WASM_OPT = ["-Oz", "--enable-bulk-memory", "--enable-bulk-memory-opt", "--enable-nontrapping-float-to-int",
            "--enable-sign-ext", "--enable-mutable-globals", "--enable-reference-types", "--enable-multivalue",
            "--strip-debug", "--strip-producers"]


def sh(cmd, **kw):
    return subprocess.run(cmd, check=True, capture_output=True, text=True, cwd=ROOT, **kw).stdout


def version_lock(name):
    lock = open(os.path.join(ROOT, "Cargo.lock")).read()
    return re.search(rf'name = "{name}"\nversion = "([^"]+)"', lock).group(1)


def build():
    """Builds the bundle; returns its directory."""
    expected = version_lock("wasm-bindgen")
    tool = sh(["wasm-bindgen", "--version"]).split()[-1]
    if tool != expected:
        raise SystemExit(f"wasm-bindgen {tool} installed, {expected} expected (Cargo.lock)")
    sh(["cargo", "build", "--locked", "-q", "--profile", "small", "--target", "wasm32-unknown-unknown",
        "-p", "nuclear-web"])
    raw = os.path.join(TARGET, "wasm32-unknown-unknown", "small", "nuclear_web.wasm")
    tmp = os.path.join(TARGET, "web-bindgen")
    dist = os.path.join(TARGET, "web")
    for d in (tmp, dist):
        shutil.rmtree(d, ignore_errors=True)
    sh(["wasm-bindgen", "--target", "web", "--no-typescript", "--out-dir", tmp, raw])
    os.makedirs(dist)
    sh(["wasm-opt", *WASM_OPT, os.path.join(tmp, "nuclear_web_bg.wasm"), "-o",
        os.path.join(dist, "nuclear_web_bg.wasm")])
    shutil.copy(os.path.join(tmp, "nuclear_web.js"), dist)
    for f in os.listdir(WEB):
        shutil.copy(os.path.join(WEB, f), dist)
    return dist


class Quiet(http.server.SimpleHTTPRequestHandler):
    extensions_map = {**http.server.SimpleHTTPRequestHandler.extensions_map, ".wasm": "application/wasm",
                      ".js": "text/javascript"}

    def log_message(self, *a):
        pass


def serve(dist):
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=dist))
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{srv.server_address[1]}/index.html"


# The cheating channel: same code, one unit of fuel too many (the verdict differs).
FUEL = "const fuelUsed = BigInt.asUintN(64, fmax - rest);"


def build_cheater(dist):
    """Copy of the bundle whose channel lies about the fuel; returns its directory."""
    wrong = dist + "-cheater"
    shutil.rmtree(wrong, ignore_errors=True)
    shutil.copytree(dist, wrong)
    channel = os.path.join(wrong, "channel.js")
    code = open(channel).read()
    if FUEL not in code:
        raise SystemExit("channel.js: fuel line not found, negative control impossible")
    open(channel, "w").write(code.replace(FUEL, FUEL.replace("fmax - rest", "fmax - rest + 1n")))
    return wrong


def native_binary():
    # Relay feature: the same test binary acts as the source and the relay.
    sh(["cargo", "build", "--locked", "-q", "-p", "nuclear-node", "--features", "relay"])
    return os.path.join(TARGET, "debug", "nuclear")


def launch_relay(nuclear):
    p = subprocess.Popen([nuclear, "relay", "--listen", "127.0.0.1:0"], stdout=subprocess.PIPE, text=True)
    return p, "ws://" + field(p.stdout.readline(), "listen")


def launch_source(nuclear, relay=None, wss=None):
    port = str(20_000 + secrets.randbelow(20_000))
    via_relay = ["--relay", relay, "--no-direct"] if relay else []
    via_relay += ["--relay-wss", wss] if wss else []
    p = subprocess.Popen([nuclear, "source", "--module", MODULE, "--a", "0", "--b", "2000", "--slice", "100", "--slice-max", "100",
                          "--threshold", "1000", "--announce", "127.0.0.1", "--photon-port", port, *via_relay],
                         stdout=subprocess.PIPE, text=True, cwd=ROOT)
    lines = {}
    while "LINK" not in lines:
        l = p.stdout.readline()
        if not l:
            raise SystemExit("the source stopped before its link")
        lines[l.split(" ", 1)[0]] = l.strip()
    return p, lines["LINK"].split(" ", 1)[1]


def field(line, k):
    return re.search(rf"\b{k}=(\S+)", line).group(1)


def pass_(ctx, base, nuclear, key=None, relay=None, wss=None):
    """A reaction of 20 nucleons served by a single browser gluon."""
    src, link = launch_source(nuclear, relay, wss)
    page = ctx.new_page()
    console = []
    page.on("console", lambda m: console.append(m.text))
    try:
        q = "?channels=2" + (f"&key={key}" if key else "")
        page.goto(f"{base}{q}#{link}")
        page.click("#compute")
        # Polling from Python: wait_for_function evaluates a string, which the page's CSP refuses.
        limit = time.monotonic() + 120
        while (state := page.evaluate("() => window.nuclear"))["state"] not in ("finished", "error"):
            if time.monotonic() > limit:
                break
            time.sleep(0.25)
        end = ""
        if state["state"] == "finished":
            out, _ = src.communicate(timeout=30)
            end = next((l for l in out.splitlines() if l.startswith("END ")), "")
        return state, end, console
    finally:
        page.close()
        if src.poll() is None:
            src.kill()
            src.wait()


def cheater_pass(ctx, base, nuclear):
    """Cheating browser gluon + honest native gluon: the cheater must be banned."""
    port = str(20_000 + secrets.randbelow(20_000))
    src = subprocess.Popen([nuclear, "source", "--module", MODULE, "--a", "0", "--b", "2000", "--slice", "100",
                            "--threshold", "1000", "--announce", "127.0.0.1", "--photon-port", port],
                           stdout=subprocess.PIPE, text=True, cwd=ROOT)
    lines = {}
    while "LINK" not in lines:
        l = src.stdout.readline()
        if not l:
            raise SystemExit("the source stopped before its link")
        lines[l.split(" ", 1)[0]] = l.strip()
    sid = lines["SOURCE"].split(" ")[1]
    page = ctx.new_page()
    native = None
    try:
        page.goto(f"{base}?channels=2#{lines['LINK'].split(' ', 1)[1]}")
        page.click("#compute")
        # The native one arrives only after the browser's first computation, so that the
        # cheater receives work (newcomers are limited by the copy capacity).
        limit = time.monotonic() + 60
        while (state := page.evaluate("() => window.nuclear")).get("computed", 0) < 1 and state["state"] != "error":
            if time.monotonic() > limit:
                break
            time.sleep(0.1)
        native = subprocess.Popen([nuclear, "gluon", "--follow", sid, "--channels", "2", "--once",
                                  "--photon-port", port], stdout=subprocess.DEVNULL, cwd=ROOT)
        out, _ = src.communicate(timeout=120)
        return state, out
    finally:
        page.close()
        for p in (src, native):
            if p and p.poll() is None:
                p.kill()
                p.wait()


def check_cheater(state, out):
    end = next((l for l in out.splitlines() if l.startswith("END ")), "")
    if not end:
        return ["cheater: the source did not print END"]
    errors = []
    if not field(end, "result").startswith(PI_HEX):
        errors.append("cheater: wrong result")
    me = state.get("me", "")
    if not me or f"BANNED {me}" not in out:
        errors.append(f"cheater: the browser gluon {me[:16]} was not banned")
    if field(end, "banned") != "1":
        errors.append(f"cheater: banned={field(end, 'banned')}, 1 expected")
    if any(g.startswith(me[:16]) for g in field(end, "gluons").split(",")) and me:
        errors.append("cheater: a result of the banned gluon was kept")
    return errors


def check_pass(state, end, expected_kind):
    errors = []
    if state.get("state") != "finished":
        return [f"gluon: {state}"]
    if not end:
        return ["the source did not print END"]
    if not field(end, "result").startswith(PI_HEX):
        errors.append("result: these are not the digits of π")
    for k, v in (("nucleons", "20"), ("copies", "20"), ("source", "20"), ("decoherences", "0")):
        if field(end, k) != v:
            errors.append(f"{k}={field(end, k)}, {v} expected")
    gluons = field(end, "gluons").split(",")
    if len(gluons) != 1 or not state["me"].startswith(gluons[0].split(":")[0]):
        errors.append(f"gluons={gluons}: only the browser gluon {state['me'][:16]} expected")
    if expected_kind and state.get("key") != expected_kind:
        errors.append(f"key {state.get('key')}, {expected_kind} expected")
    return errors


# What a script of the same origin gets from the key kept in IndexedDB.
KEY_PROBE = """async () => {
  const ed = await crypto.subtle.generateKey({name: 'Ed25519'}, false, ['sign', 'verify'])
    .then(() => true, (e) => String(e));
  const db = await new Promise((ok, ko) => { const r = indexedDB.open('nuclear', 1);
    r.onsuccess = () => ok(r.result); r.onerror = () => ko(r.error); });
  const rec = await new Promise((ok) => { const r = db.transaction('identity').objectStore('identity').get('gluon');
    r.onsuccess = () => ok(r.result); });
  db.close();
  if (!rec || rec.kind !== 'webcrypto') return {ed25519_webcrypto: ed, key: rec && rec.kind};
  const exp = await crypto.subtle.exportKey('pkcs8', rec.privateKey).then(() => 'exported!', (e) => e.name);
  return {ed25519_webcrypto: ed, key: 'webcrypto', extractable: rec.privateKey.extractable, export_pkcs8: exp};
}"""


def e2e(browser_names):
    from playwright.sync_api import sync_playwright

    dist = build()
    nuclear = native_binary()
    base = serve(dist)
    cheater_base = serve(build_cheater(dist))
    ok = True
    with sync_playwright() as pw:
        for name in browser_names:
            browser = getattr(pw, name).launch()
            ctx = browser.new_context()
            report = {"browser": f"{name} {browser.version}"}
            try:
                state1, end1, c1 = pass_(ctx, base, nuclear)
                err = check_pass(state1, end1, "webcrypto")
                state2, end2, c2 = pass_(ctx, base, nuclear)
                err += check_pass(state2, end2, "webcrypto")
                if state1.get("me") != state2.get("me"):
                    err.append("the key was not found again in IndexedDB")
                page = ctx.new_page()
                page.goto(base)
                report["key"] = page.evaluate(KEY_PROBE)
                page.close()
                if report["key"].get("extractable") is not False or report["key"].get("export_pkcs8") == "exported!":
                    err.append(f"extractable key: {report['key']}")
                state3, end3, c3 = pass_(ctx, base, nuclear, key="seed")
                err += check_pass(state3, end3, "seed")
                if state3.get("me") == state1.get("me"):
                    err.append("the fallback must have its own key")
                rel, relay_url = launch_relay(nuclear)
                try:
                    state4, end4, c4 = pass_(ctx, base, nuclear, relay=relay_url)
                finally:
                    rel.kill()
                    rel.wait()
                err += [f"relay: {e}" for e in check_pass(state4, end4, "webcrypto")]
                if state4.get("url") != relay_url:
                    err.append(f"relay: the gluon reached {state4.get('url')}, not the relay {relay_url}")
                report["relay"] = end4[:end4.find(" result=")] if end4 else ""
                state5, out5 = cheater_pass(ctx, cheater_base, nuclear)
                err += check_cheater(state5, out5)
                end5 = next((l for l in out5.splitlines() if l.startswith("END ")), "")
                report["cheater"] = end5[:end5.find(" hash=")] if end5 else ""
                report["gluon"] = state1.get("me", "")[:16]
                report["end"] = end1[:end1.find(" result=")] if end1 else ""
                report["errors"] = err
                if err:
                    report["console"] = (c1 + c2 + c3 + c4)[-10:]
            except Exception as e:  # a broken browser does not hide the others
                report["errors"] = [f"{type(e).__name__}: {str(e)[:300]}"]
            finally:
                browser.close()
            ok &= not report["errors"]
            print(("OK " if not report["errors"] else "FAILED ") + json.dumps(report, ensure_ascii=False),
                  flush=True)
    return ok


def main():
    what = sys.argv[1] if len(sys.argv) > 1 else ""
    if what == "build":
        print(build())
    elif what == "e2e":
        sys.exit(0 if e2e(sys.argv[2:] or ["chromium", "firefox"]) else 1)
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main()
