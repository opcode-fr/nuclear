#!/usr/bin/env python3
"""Downloads two Jules Verne novels (public domain, Project Gutenberg) and turns them into symbol files.

data/train.bin  first 90 % of "Vingt mille lieues sous les mers"
data/test.bin   last 10 % of the same book, never used for training
data/other.bin  "Le tour du monde en quatre-vingts jours", another book, never used for training
Each byte is a symbol index into ALPHABET (same order as src/model.rs).
"""
import hashlib
import pathlib
import re
import unicodedata
import urllib.request

BOOKS = {
    # Gutenberg id: sha256 of the downloaded file, pinned at the first download.
    5097: "53507b025cd3580f4fbfa546baabb36f25adfb48b581c5b5016d91ad69d36c68",
    800: "bd89ef4c406ae063a1eeba2ec0689532e8c83ecfb1fce742cdd22bc47cb888da",
}
ALPHABET = " abcdefghijklmnopqrstuvwxyzàâçéèêëîïôùûü.,;:!?'-\n0"
assert len(ALPHABET) <= 64
SPACE, NEWLINE = ALPHABET.index(" "), ALPHABET.index("\n")

HERE = pathlib.Path(__file__).parent
DATA = HERE / "data"


def fetch(book: int) -> str:
    path = DATA / f"pg{book}.txt"
    if not path.exists():
        url = f"https://www.gutenberg.org/cache/epub/{book}/pg{book}.txt"
        path.write_bytes(urllib.request.urlopen(url, timeout=60).read())
    raw = path.read_bytes()
    digest = hashlib.sha256(raw).hexdigest()
    if BOOKS[book] and BOOKS[book] != digest:
        raise SystemExit(f"pg{book}.txt: unexpected sha256 {digest}")
    print(f"pg{book}.txt sha256 {digest}")
    text = raw.decode("utf-8").replace("\r\n", "\n")
    # Keep the book only, without the Gutenberg licence header and footer.
    start = text.index("*** START OF")
    start = text.index("\n", start) + 1
    end = text.index("*** END OF")
    return text[start:end]


def encode(text: str) -> bytes:
    # A blank line ends a paragraph (one newline); a lone newline is only the wrapping of the file.
    text = re.sub(r"\n[ \t]*\n\s*", "\x01", text).replace("\n", " ").replace("\x01", "\n")
    out = []
    for ch in unicodedata.normalize("NFC", text.lower()):
        if ch in "\u2019\u2018`":
            ch = "'"
        elif ch in "\u2014\u2013_":
            ch = "-"
        elif ch.isdigit():
            ch = "0"
        elif ch == "œ":
            out += [ALPHABET.index("o"), ALPHABET.index("e")]
            continue
        elif ch in "\t\u00a0":
            ch = " "
        if ch not in ALPHABET:
            continue
        i = ALPHABET.index(ch)
        # Runs of spaces shrink to one, and no space sticks to a newline.
        if out and out[-1] in (SPACE, NEWLINE) and i == SPACE:
            continue
        if out and out[-1] == SPACE and i == NEWLINE:
            out[-1] = NEWLINE
            continue
        out.append(i)
    return bytes(out)


def main() -> None:
    DATA.mkdir(exist_ok=True)
    book = encode(fetch(5097))
    cut = len(book) * 9 // 10
    (DATA / "train.bin").write_bytes(book[:cut])
    (DATA / "test.bin").write_bytes(book[cut:])
    (DATA / "other.bin").write_bytes(encode(fetch(800)))
    for name in ("train", "test", "other"):
        print(name, (DATA / f"{name}.bin").stat().st_size, "symbols")


if __name__ == "__main__":
    main()