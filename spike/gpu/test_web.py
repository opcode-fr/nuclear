"""Runs web/index.html in headless Chromium on software Vulkan, then checks that a wrong shader is caught."""
import pathlib, sys
from playwright.sync_api import sync_playwright

page_file = pathlib.Path(__file__).parent / "web/index.html"
text = page_file.read_text()
bad = page_file.with_name("bad.html")
bad.write_text(text.replace("x * 1664525u + y", "x * 1664525u + y + 1u"))
assert bad.read_text() != text
flags = ["--enable-unsafe-webgpu", "--enable-features=Vulkan", "--use-vulkan=native", "--use-webgpu-adapter=default",
         "--ignore-gpu-blocklist", "--disable-vulkan-surface"]
def play(browser, file, query):
    page = browser.new_page()
    page.goto(f"file://{file.resolve()}?{query}")
    page.click("#go")
    page.wait_for_function("!document.getElementById('copy').disabled", timeout=500_000)
    out = page.input_value("#log")
    print(out)
    return out
try:
    with sync_playwright() as p:
        b = p.chromium.launch(args=flags)
        good = play(b, page_file, "runs=1")
        wrong = play(b, bad, "runs=1&only=mix")
        b.close()
finally:
    bad.unlink()
assert "integers identical" in good and good.count("GPU |") == 7, "good page"
assert "DIFFERENT" in wrong and "FAIL" in wrong, "a wrong result must be caught"
print("OK")
