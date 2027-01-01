#!/usr/bin/env python3
"""Demonstrator 2 end to end (design § 4.9), in real browsers (Playwright):

    python3 demo/learn/e2e.py [chromium firefox webkit]     # the first one also serves as the root

In-memory directory (same code as the Lambda), trial tier. Scenarios:
1. one tab per browser, directly linked to each other, train together;
2. a cheater joins: it is banned, the training goes on;
3. the root closes its tab: another one takes over the role;
4. the training ends: every tab holds the same weights, and the model has learnt;
5. everyone closes, then a newcomer replays the logbook of the directory and finds
   the same weights, without computing anything;
6. without a valid invitation, the directory refuses.

CAPTURES=<directory>: screenshots.
"""
import os
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import build as pi  # noqa: E402  (the source's tool)
import importlib.util  # noqa: E402

spec = importlib.util.spec_from_file_location("learn_build", os.path.join(HERE, "build.py"))
build = importlib.util.module_from_spec(spec)
spec.loader.exec_module(build)
from playwright.sync_api import sync_playwright  # noqa: E402

# The cheater checks honestly what it replays to catch up, then lies from generation GEN on.
LIE = ("postMessage({ tag, outcome: 0, output }, [output.buffer]);",
       "if (new DataView(task.buffer, task.byteOffset).getUint32(4, true) >= GEN) output[0] ^= 1; "
       "postMessage({ tag, outcome: 0, output }, [output.buffer]);")


def state(p):
    return p.evaluate("() => { const { grid, ...e } = window.nuclear; return e; }")


def wait(what, f, delay=90, pages=()):
    end = time.monotonic() + delay
    while time.monotonic() < end:
        if (r := f()):
            return r
        time.sleep(0.3)
    seen = [{k: state(p).get(k) for k in ("nodes", "root", "g", "banned", "participants", "computed", "finished", "refused", "error")} for p in pages]
    raise AssertionError(f"took too long: {what} {seen}")


def main():
    names = sys.argv[1:] or ["chromium", "firefox"]
    os.environ["NUCLEAR_SOURCE"] = "11" * 32  # trial key
    os.environ["NUCLEAR_STUN"] = ""
    with tempfile.TemporaryDirectory() as tmp:
        dist = os.path.join(tmp, "site")
        build.site(dist, "trial")
        link = pi.source("invite", "trial", 1).strip()
        srv = subprocess.Popen(["node", os.path.join(os.path.dirname(HERE), "directory", "local.mjs"), dist],
                               stdout=subprocess.PIPE, text=True)
        base = srv.stdout.readline().strip()
        try:
            with sync_playwright() as pw:
                trial(pw, names, base, link)
        finally:
            srv.kill()


def trial(pw, names, base, link):
    browsers = {n: getattr(pw, n).launch() for n in dict.fromkeys(names)}
    requests = []
    generations = build.TIERS["trial"]["generations"]

    def open(name, cheat=None, fragment=link):
        ctx = browsers[name].new_context()
        p = ctx.new_page()
        p.on("console", lambda m: m.type == "error" and print(f"  [{name}] {m.text}", flush=True))
        p.on("pageerror", lambda e: print(f"  [{name}] {e}", flush=True))
        p.on("request", lambda r: r.url.endswith("/api") and requests.append(time.monotonic()))
        if cheat is not None:
            def lie(route):
                code = route.fetch().text()
                assert LIE[0] in code, "learn-channel.js has changed: cannot make a cheater"
                route.fulfill(body=code.replace(LIE[0], LIE[1].replace("GEN", str(cheat))), content_type="text/javascript")
            ctx.route("**/learn-channel.js", lie)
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
    wait("all have returned results", lambda: state(pages[-1]).get("participants", 0) >= n, 120)
    first = state(pages[-1])
    say(f"   all are training, generation {first['g']}, {first['bits']:.2f} bits per letter")

    wrong = open(names[-1], cheat=state(pages[0])["g"] + 1)
    wait("cheater banned", lambda: all(state(p).get("banned") == 1 for p in pages), 120, pages + [wrong])
    say(f"2. the cheater is banned, generation {state(pages[0])['g']}")
    wrong.context.close()

    assert state(pages[0])["g"] < generations - 5, "finished too early for the trial: more generations"
    p0 = pages.pop(0)
    t1 = time.monotonic()
    p0.goto("about:blank")  # like a tab being closed
    r = wait("handover", lambda: [p for p in pages if state(p).get("root")], 60)
    wait("network formed again", lambda: all(state(p).get("nodes") == n - 1 for p in pages), 60)
    say(f"3. the root left, handover and network formed again in {time.monotonic() - t1:.0f} s ({len(r)} root)")
    p0.context.close()

    wait("end", lambda: all(state(p).get("finished") for p in pages), 600)
    ends = [state(p) for p in pages]
    assert len({e["weights"] for e in ends}) == 1, f"different weights: {[e['weights'][:8] for e in ends]}"
    last = wait("last evaluation", lambda: (e := state(pages[0]))["g"] == generations and e.get("bits") and e, 30)
    assert last["bits"] < first["bits"] - 0.3, f"has not learnt: {first['bits']:.2f} -> {last['bits']:.2f}"
    say(f"4. finished: same weights in the {len(pages)} tabs, {first['bits']:.2f} -> {last['bits']:.2f} bits per letter")
    say(f"   it writes: {last['sample'][:70]!r}")
    if os.environ.get("CAPTURES"):
        pages[0].screenshot(path=os.path.join(os.environ["CAPTURES"], "finished.png"), full_page=True)

    time.sleep(6)  # the last deposit
    for p in pages:
        p.context.close()
    time.sleep(3)
    before = len(requests)
    time.sleep(20)
    assert len(requests) == before, "requests with nobody there"
    late = open(names[-1])
    e = wait("replay", lambda: (e := state(late)).get("finished") and e, 120, [late])
    assert e["weights"] == ends[0]["weights"] and e["computed"] == 0, f"replay: {e['weights'][:8]}, {e['computed']} computed"
    say("5. everyone left; a newcomer replays the directory: same weights, nothing computed")
    late.context.close()

    damaged = link[:-2] + ("00" if link[-2:] != "00" else "01")
    p = open(names[0], fragment=damaged)
    wait("refusal", lambda: state(p).get("error"))
    say(f"6. damaged invitation: '{p.inner_text('#status')}'")
    for x in browsers.values():
        x.close()


if __name__ == "__main__":
    main()
