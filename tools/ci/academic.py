#!/usr/bin/env python3
"""The mail domains of universities and schools all over the world, for the students' plan (crates/cloud-server/data).

    python3 -I tools/ci/academic.py <a folder with https://github.com/JetBrains/swot unpacked>

swot is MIT, (c) 2013 Lee Reilly. What is no school's goes with a «!»; schools whose addresses were misused, with a «?»: the
administrator looks at them (some regions of Spain are there; academic-es.txt comes before).
"""
import os
import sys

root = os.path.join(sys.argv[1], "lib", "domains")
good, bad, doubt = set(), set(), set()
for folder, _, files in os.walk(root):
    where = os.path.relpath(folder, root)
    parts = [] if where == "." else where.split(os.sep)
    for f in files:
        if not f.endswith(".txt"):
            continue
        if not parts and f in ("abused.txt", "stoplist.txt", "tlds.txt"):
            with open(os.path.join(folder, f), encoding="utf-8") as h:
                {"tlds.txt": good, "stoplist.txt": bad, "abused.txt": doubt}[f].update(l.strip().lower() for l in h if l.strip())
            continue
        good.add(".".join([f[:-4]] + parts[::-1]).lower())
ok = lambda d: d and all(c.isalnum() and c.isascii() or c in "-." for c in d)
out = os.path.join(os.path.dirname(__file__), "..", "..", "crates", "cloud-server", "data", "academic.txt")
with open(out, "w", encoding="utf-8", newline="\n") as h:
    h.write("# Made by tools/ci/academic.py from https://github.com/JetBrains/swot (MIT, (c) 2013 Lee Reilly). Do not edit.\n")
    h.writelines(d + "\n" for d in sorted(filter(ok, good - bad - doubt)))
    h.writelines("!" + d + "\n" for d in sorted(filter(ok, bad - doubt)))
    h.writelines("?" + d + "\n" for d in sorted(filter(ok, doubt)))
print(len(good - bad - doubt), "yes,", len(bad), "no,", len(doubt), "to look at")
