#!/usr/bin/env python3
"""Bench of the relay over the Internet (design § 6.4): a browser gluon (Chromium,
Firefox) computes for a source behind a NAT, through a remote relay
served over wss:// by Caddy. Source and browser reach each other only through the relay
(`--no-direct`). Native gluons behind a NAT: see README.md.

    python3 bench/relay-aws/bench.py ws://IP:7341 wss://HOST [chromium firefox]
"""
import json
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "ci"))
import web  # noqa: E402


def main():
    from playwright.sync_api import sync_playwright

    relay, wss = sys.argv[1], sys.argv[2]
    dist = web.build()
    nuclear = web.native_binary()
    base = web.serve(dist)
    ok = True
    with sync_playwright() as pw:
        for name in sys.argv[3:] or ["chromium", "firefox"]:
            browser = getattr(pw, name).launch()
            try:
                state, end, console = web.pass_(browser.new_context(), base, nuclear, relay=relay, wss=wss)
                err = web.check_pass(state, end, "webcrypto")
                if state.get("url") != wss:
                    err.append(f"the browser reached {state.get('url')}, not {wss}")
                r = {"browser": f"{name} {browser.version}", "url": state.get("url"),
                     "end": end[:end.find(" result=")] if end else "", "errors": err}
                if err:
                    r["console"] = console[-10:]
            finally:
                browser.close()
            ok &= not err
            print(("OK " if not err else "FAILED ") + json.dumps(r, ensure_ascii=False), flush=True)
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
