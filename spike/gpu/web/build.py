"""Builds web/index.html, one file with no dependency: shaders, expected hashes and script inlined.

Usage: build.py < output of the native program (its CPU lines are the expected results)."""
import json, pathlib, sys

here = pathlib.Path(__file__).parent
expected = {}
for line in sys.stdin:
    f = [x.strip() for x in line.split("|")]
    if f[0] == "CPU":
        expected[f[1]] = f[2]
if len(expected) != 7:
    sys.exit(f"7 expected hashes needed, got {len(expected)}")
shaders = {p.stem: p.read_text() for p in (here.parent / "shaders").glob("*.wgsl")}
page = (here / "page.html").read_text()
for mark, text in (("SHADERS", json.dumps(shaders)), ("EXPECTED", json.dumps(expected)), ("SCRIPT", (here / "page.js").read_text())):
    assert page.count(f"/*{mark}*/") == 1
    page = page.replace(f"/*{mark}*/", text)
(here / "index.html").write_text(page)
