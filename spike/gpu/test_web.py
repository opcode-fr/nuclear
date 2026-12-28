"""Runs the page in headless Chromium on software Vulkan, sends the result to the local server, then checks
that a wrong shader is caught and that the server refuses anything but a result."""
import json, pathlib, shutil, subprocess, sys, tempfile, time, urllib.error, urllib.request
from playwright.sync_api import sync_playwright

here = pathlib.Path(__file__).resolve().parent
flags = ["--enable-unsafe-webgpu", "--enable-features=Vulkan", "--use-vulkan=native", "--use-webgpu-adapter=default",
         "--ignore-gpu-blocklist", "--disable-vulkan-surface"]


def serve(site):
    p = subprocess.Popen(["node", here / "aws/local.mjs", "0", site], stdout=subprocess.PIPE, text=True)
    return p, p.stdout.readline().strip()


def play(browser, url, query, send=False):
    context = browser.new_context(viewport={"width": 1360, "height": 850}, permissions=["clipboard-read", "clipboard-write"])
    page, seen = context.new_page(), []
    page.on("console", lambda m: seen.append(m.text))
    page.on("request", lambda r: seen.append(f"{r.method} {r.url}") if r.method != "GET" else None)
    page.goto(f"{url}?{query}")
    page.click("#go:not([disabled])")
    end = time.time() + 900
    while page.evaluate("() => document.getElementById('after').hidden"):
        assert time.time() < end, "too long: " + page.inner_text("#state")
        time.sleep(1)
    state, rows = page.inner_text("#state"), page.inner_text("#rows")
    print(page.inner_text("#machine"), rows, state, sep="\n")
    assert not seen, f"nothing leaves before the click: {seen}"
    if send:
        page.click("#send")
        page.wait_for_selector("#sent:text('Sent')")
        if len(sys.argv) > 1:
            page.screenshot(path=sys.argv[1], full_page=True)
            page.set_viewport_size({"width": 390, "height": 844})
            assert page.evaluate("() => document.documentElement.scrollWidth") == 390, "wider than a phone"
            page.screenshot(path=sys.argv[1].replace(".png", "-phone.png"), full_page=True)
        page.evaluate("() => { navigator.share = undefined; }")
        page.click("header .invite")
        page.wait_for_selector("#invited:text('Link copied')")
        assert page.evaluate("() => navigator.clipboard.readText()") == url, "the invitation is the link, without the query"
    context.close()
    return state, rows


def post(url, body):
    try:
        return urllib.request.urlopen(urllib.request.Request(url, body.encode(), method="POST")).status
    except urllib.error.HTTPError as e:
        return e.code


good, url = serve(here / "web")
with tempfile.TemporaryDirectory() as tmp:
    site = pathlib.Path(tmp) / "web"
    shutil.copytree(here / "web", site)
    data = (site / "data.js").read_text()
    assert data.count("x * 1664525u + y") == 1
    (site / "data.js").write_text(data.replace("x * 1664525u + y", "x * 1664525u + y + 1u"))
    bad, bad_url = serve(site)
    try:
        with sync_playwright() as p:
            b = p.chromium.launch(args=flags)
            state, rows = play(b, url, "runs=1", send=True)
            wrong, wrong_rows = play(b, bad_url, "runs=1&only=mix")
            b.close()
        line = good.stdout.readline()
        assert line.startswith("RESULT "), line
        kept = json.loads(line[7:])
        case = kept["cases"][0]
        refused = [post(url + "result", x) for x in ("", "{}", json.dumps({**kept, "gpu": "x\ny"}),
                                                     json.dumps({**kept, "cases": [{**case, "gpu": "zz"}]}), "x" * 9000)]
        outside = [post(url.replace("/local/", "/other/") + "result", json.dumps(kept)), post(url + "a/result", "{}")]
        assert post(url + "result", json.dumps({**kept, "extra": 1, "cases": [{**case, "extra": 1}]})) == 204
        again = good.stdout.readline()
    finally:
        good.kill()
        bad.kill()
print(line)
assert "very integer matches" in state and len(kept["cases"]) == 7 and set(kept) == {"gpu", "browser", "cases"}
assert "DIFFERENT" in wrong_rows and "differ" in wrong, "a wrong result must be caught"
assert refused == [400, 400, 400, 400, 413] and outside == [404, 404], (refused, outside)
assert "extra" not in again, "unknown fields must be dropped"
print("OK")
