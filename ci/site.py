#!/usr/bin/env python3
"""Website (site/) in real browsers:

    python3 ci/site.py [chromium firefox webkit]
    python3 ci/site.py card      # redraws site/card.png, the image of shared links

For each browser: every drawing answers, "Be a gluon" computes 10,000 digits of π with the
fixture module in the channel of the browser gluon, and their fingerprint is the expected one.
No error, no request to another host, nothing wider than the screen, and no frame drawn
once the page is at rest. Then the same page with animations turned off.
"""
import functools
import http.server
import os
import re
import sys
import threading

from playwright.sync_api import sync_playwright

SITE = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "site")
# Counts the frames the page asks for.
FRAMES = "const raf = requestAnimationFrame; window.frames_ = 0; window.requestAnimationFrame = (f) => { window.frames_++; return raf(f); };"


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *_):
        pass


def text(page, where, pattern, seconds=30):
    for _ in range(seconds * 5):
        if re.search(pattern, page.inner_text(where)):
            return
        page.wait_for_timeout(200)
    raise AssertionError(f"{where}: {page.inner_text(where)!r} instead of {pattern!r}")


def trial(browser, url, width, motion):
    page = browser.new_page(viewport={"width": width, "height": 844}, reduced_motion=motion)
    problems = []
    page.on("console", lambda m: problems.append(m.text) if m.type in ("error", "warning") else None)
    page.on("pageerror", lambda e: problems.append(str(e)))
    page.on("request", lambda r: None if r.url.startswith(url) else problems.append(f"request to {r.url}"))
    page.add_init_script(FRAMES)
    page.goto(url)
    assert page.inner_text("h1 .sr >> nth=1") == "Open computing runs on spare cycles."
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth"), "wider than the screen"

    page.evaluate("document.fonts.ready")
    assert page.evaluate("[...document.fonts].every((f) => f.status === 'loaded')"), "the π font did not load"

    page.click("[data-set=nuclear]")
    page.wait_for_selector(".git .n b >> text=Pion")
    page.wait_for_selector(".git .g b >> text=Commit", state="hidden")
    for _ in range(63):
        page.click("#split")
    text(page, "#fission-status", "^64 pieces")
    page.click("#unsplit")
    text(page, "#fission-status", "^One piece")

    page.click("#machines-again")
    page.click("[aria-label='Plug in: Server']")
    page.click("[aria-label='Unplug: Server']")
    text(page, "#machines-status", "[1-9].* went back on the pile")
    for _ in range(5):
        page.click("[aria-label='Plug in: Server']")
    text(page, "#machines-status", "^Done in")

    for i in (1, 4, 7):
        page.click(f"#liar-buttons button:nth-child({i})")
    page.click("#liar-go")
    text(page, "#liar-status", "all of them right. 3 liars out", 120)

    for n in ("100 gluons", "10,000 gluons", "1,000,000 gluons"):
        page.click("#zoom-next")
        text(page, "#cascade-count", f"^{n}$")

    while page.locator(".joint").count():
        page.click(".joint >> nth=-1")
    assert page.inner_text(".pion") == "3.243f6a8885a308d313198a2e03707344"

    page.click("#pi-go")
    text(page, "#pi-status", "^[1-9].* of 10,000 digits")
    page.click("#pi-go")
    text(page, "#pi-status", "^You left after")
    page.click("#pi-go")
    text(page, "#pi-status", "^You were a gluon", 240)
    page.wait_for_selector("#pi-plate[data-checked=true]", timeout=5000)
    print("  ", page.inner_text("#pi-status"), page.inner_text("#pi-detail"))

    page.evaluate("scrollTo(0, 0)")
    for _ in range(15):  # a slow browser takes longer to finish its drawing
        before = page.evaluate("window.frames_")
        page.wait_for_timeout(2000)
        if page.evaluate("window.frames_") == before:
            break
    else:
        raise AssertionError("the page still draws at rest")
    assert not problems, problems
    page.close()


def card(playwright, url):
    browser = playwright.chromium.launch()
    page = browser.new_page(viewport={"width": 1200, "height": 630}, reduced_motion="reduce")
    page.goto(url)
    page.evaluate("for (const e of document.querySelectorAll('nav span, .lead, .actions')) e.remove()")
    page.evaluate("document.querySelector('.hero').style.minHeight = '630px'")
    page.wait_for_timeout(500)
    page.screenshot(path=os.path.join(SITE, "card.png"))


def main():
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=SITE))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_port}/"
    with sync_playwright() as playwright:
        if sys.argv[1:] == ["card"]:
            return card(playwright, url)
        for name in sys.argv[1:] or ["chromium", "firefox"]:
            browser = getattr(playwright, name).launch()
            for width, motion in ((1366, "no-preference"), (390, "reduce")):
                print(f"{name}, {width} px, animations: {motion}", flush=True)
                trial(browser, url, width, motion)
            browser.close()
    print("site: OK")


if __name__ == "__main__":
    main()
