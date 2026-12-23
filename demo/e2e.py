#!/usr/bin/env python3
"""π demonstrator end to end, in real browsers (Playwright):

    python3 demo/e2e.py [chromium firefox webkit]     # the first one also serves as the root

In-memory directory (same code as the Lambda), position 10^8, published value. Scenarios:
1. one tab per browser, directly linked to each other, compute together;
2. the root closes its tab: another one takes over the role;
3. everyone closes: no more requests to the directory;
4. a newcomer resumes the logbook where it was, and finishes with a cheater in
   the network: it is banned and the result is the right one;
5. without a valid invitation, the directory refuses.

LINK=<invitation link>: same trial on the real deployment. CAPTURES=<directory>: screenshots.
"""
import json
import os
import re
import subprocess
import sys
import tempfile
import time
import urllib.request

import build
from playwright.sync_api import sync_playwright

HERE = os.path.dirname(os.path.abspath(__file__))
LIE = ("output: new Uint8Array(memory.buffer, outPtr, n).slice(), fuelUsed",
        "output: new Uint8Array(memory.buffer, outPtr, n).slice().map((x, i) => i ? x : x ^ 1), fuelUsed")


def state(p):
    return p.evaluate("() => { const { grid, ...e } = window.nuclear; return e; }")


def wait(what, f, delay=90):
    end = time.monotonic() + delay
    while time.monotonic() < end:
        if (r := f()):
            return r
        time.sleep(0.3)
    raise AssertionError(f"took too long: {what}")


def main():
    names = sys.argv[1:] or ["chromium", "firefox"]
    if link := os.environ.get("LINK"):  # real deployment (trial tier, empty logbook) instead of the local directory
        base, fragment = link.split("/#")
        with urllib.request.urlopen(f"{base}/config.json") as rep:
            if json.load(rep)["expected"] != build.TIERS["trial"]["expected"]:
                raise SystemExit("LINK does not point to the trial tier: a cheater must not enter the real logbook")
        with sync_playwright() as pw:
            return trial(pw, names, base, fragment)
    os.environ["NUCLEAR_SOURCE"] = "11" * 32  # trial key
    os.environ["NUCLEAR_STUN"] = ""
    with tempfile.TemporaryDirectory() as tmp:
        dist = os.path.join(tmp, "site")
        build.site(dist, "trial")
        link = build.source("invite", "trial", 1).strip()
        srv = subprocess.Popen(["node", os.path.join(HERE, "directory", "local.mjs"), dist], stdout=subprocess.PIPE, text=True)
        base = srv.stdout.readline().strip()
        try:
            with sync_playwright() as pw:
                trial(pw, names, base, link)
        finally:
            srv.kill()


def trial(pw, names, base, link):
    browsers = {n: getattr(pw, n).launch() for n in dict.fromkeys(names)}
    requests = []

    def open(name, cheat=False, fragment=link):
        ctx = browsers[name].new_context()
        p = ctx.new_page()
        p.on("console", lambda m: m.type == "error" and print(f"  [{name}] {m.text}", flush=True))
        p.on("pageerror", lambda e: print(f"  [{name}] {e}", flush=True))
        p.on("request", lambda r: r.url.endswith("/api") and requests.append(time.monotonic()))
        if cheat:
            def lie(route):
                code = route.fetch().text()
                assert LIE[0] in code, "channel.js has changed: cannot make a cheater"
                route.fulfill(body=code.replace(*LIE), content_type="text/javascript")
            ctx.route("**/channel.js", lie)
        p.goto(f"{base}/?channels=1#{fragment}")
        p.click("#join")
        return p

    t0 = time.monotonic()
    def say(m):
        print(f"{time.monotonic() - t0:6.1f} s  {m}", flush=True)

    pages = [open(names[0])]
    wait("root", lambda: state(pages[0]).get("root"))
    pages += [open(n) for n in names[1:]] + [open(names[0])]
    n = len(pages)
    wait(f"{n} nodes everywhere", lambda: all(state(p).get("nodes") == n for p in pages))
    say(f"1. {n} tabs linked ({', '.join(names)} + {names[0]})")
    wait("all have returned results", lambda: state(pages[-1]).get("participants", 0) >= n)
    say(f"   all are computing, {state(pages[-1])['completed']} blocks done, as seen from the last to arrive")

    # Sharing: the copied link is the guest's own; without a link, no button.
    pages[-1].evaluate("Object.defineProperty(navigator, 'share', { value: undefined }), Object.defineProperty(navigator, 'clipboard', { value: { writeText: async (x) => { window.copied = x; } } })")
    pages[-1].click("#share")
    wait("link shared", lambda: pages[-1].evaluate("window.copied") == f"{base}/#{link}", 5)
    visitor = pages[-1].context.new_page()
    visitor.goto(base + "/")
    visitor.wait_for_function("document.getElementById('percent').textContent")
    assert not visitor.is_visible("#share") and visitor.is_disabled("#join")
    visitor.close()
    b = pages[-1].locator("#join")
    b.click()
    wait("leaving for the pause", lambda: all(state(p).get("nodes") == n - 1 for p in pages[:-1]))
    assert "Resume" in b.inner_text()
    b.click()
    wait("back from the pause", lambda: all(state(p).get("nodes") == n for p in pages))
    assert state(pages[0])["participants"] == n, "the pause changed the identity"
    say("   a tab paused then resumed, same identity")
    pages[-1].click("#styles button")
    wait("music during the calculation", lambda: pages[-1].evaluate("audio.currentTime > 1"), 60)
    before = pages[-1].evaluate("audio.src")
    for i in (1, 4, 2):  # impatient clicks: only the last one counts
        pages[-1].click(f"#styles button >> nth={i}")
    wait("style change", lambda: pages[-1].evaluate("before => audio.src !== before && !audio.paused && audio.currentTime > .5", before), 60)
    assert pages[-1].inner_text("#styles [aria-pressed=true]") == "Jazz"
    before, place = pages[-1].evaluate("audio.src"), pages[-1].inner_text("#place")
    pages[-1].click("#elsewhere")
    wait("jump in π", lambda: pages[-1].evaluate("before => audio.src !== before && !audio.paused && audio.currentTime > .5", before), 60)
    assert pages[-1].inner_text("#place") != place and pages[-1].inner_text("#styles [aria-pressed=true]") == "Jazz"
    pages[-1].click("#play")
    assert pages[-1].evaluate("audio.paused"), "the music does not pause"
    say("   music played, style changed, random jump, then paused")
    if os.environ.get("CAPTURES"):
        pages[-1].screenshot(path=os.path.join(os.environ["CAPTURES"], "running.png"), full_page=True)
    p0 = pages.pop(0)
    t1 = time.monotonic()
    p0.goto('about:blank')  # like a tab being closed
    r = wait("handover", lambda: [p for p in pages if state(p).get("root")], 60)
    wait("network formed again", lambda: all(state(p).get("nodes") == n - 1 for p in pages), 60)
    say(f"2. the root left, handover and network formed again in {time.monotonic() - t1:.0f} s ({len(r)} root)")
    p0.context.close()
    time.sleep(20)  # one deposit
    completed = state(pages[0])["completed"]
    assert not state(pages[0])["finished"], "finished too early for the trial: use a more distant position"
    for p in pages:
        p.context.close()
    time.sleep(3)
    before = len(requests)
    time.sleep(30)
    assert len(requests) == before, "requests with nobody there"
    say(f"3. everyone left at {completed} blocks; 30 s without a single request")

    late = open(names[0])
    resumed = wait("resumption", lambda: state(late).get("completed"))
    assert resumed >= completed * 0.7, f"resumed {resumed} of {completed}"
    say(f"4. a newcomer resumes at {resumed} blocks")
    wait("root", lambda: state(late).get("root"), 60)
    wrong = open(names[-1], cheat=True)
    wait("cheater banned", lambda: state(late).get("banned") == 1, 120)
    say("   the cheater is banned")
    wait("end", lambda: state(late).get("finished"), 400)
    expected = build.TIERS["trial"]["expected"]
    assert late.inner_text("#result") == expected
    say(f"   finished: {expected}, the published value")
    wrong.context.close()

    if os.environ.get("CAPTURES"):
        late.screenshot(path=os.path.join(os.environ["CAPTURES"], "finished.png"), full_page=True)
    damaged = link[:-2] + ("00" if link[-2:] != "00" else "01")
    p = open(names[0], fragment=damaged)
    wait("refusal", lambda: state(p).get("error"))
    say(f"5. damaged invitation: '{p.inner_text('#status')}'")
    for x in browsers.values():
        x.close()


if __name__ == "__main__":
    main()