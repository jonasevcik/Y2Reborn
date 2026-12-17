#!/usr/bin/env python3
"""Pack CMUdict into assets/voice/english-words.gz for Voice Search.

Each line of the output is `word<TAB>PHONES`: the word in lower case without apostrophes, the
phones in ARPAbet without stress marks, except that a weak "AH" (AH0) is written "AX". Only the
first pronunciation of a word is kept, and only words of letters. The gzip header carries no
time or name, so the same CMUdict gives the same bytes.

Usage: make_words.py <cmudict.dict> <output.gz>
The CMUdict used is commit 74790861f652 of https://github.com/cmusphinx/cmudict (see
assets/voice/SOURCES.md).
"""
import gzip
import io
import re
import sys

WORD = re.compile(r"^[a-z']+$")


def entries(lines):
    seen = set()
    for line in lines:
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        word, *phones = line.split()
        if "(" in word or not WORD.match(word):
            continue
        key = word.replace("'", "")
        if not key or key in seen:
            continue
        seen.add(key)
        out = []
        for phone in phones:
            base = phone.rstrip("012")
            out.append("AX" if phone == "AH0" else base)
        yield key, " ".join(out)


def main():
    source, target = sys.argv[1], sys.argv[2]
    with open(source, encoding="utf-8") as f:
        text = "".join(f"{w}\t{p}\n" for w, p in sorted(entries(f)))
    buffer = io.BytesIO()
    with gzip.GzipFile(filename="", mode="wb", fileobj=buffer, mtime=0, compresslevel=9) as g:
        g.write(text.encode("utf-8"))
    with open(target, "wb") as f:
        f.write(buffer.getvalue())
    print(f"{target}: {text.count(chr(10))} words, {len(text)} bytes, {len(buffer.getvalue())} packed")


if __name__ == "__main__":
    main()
