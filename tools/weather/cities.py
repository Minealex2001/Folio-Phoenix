#!/usr/bin/env python3
"""The cities Folio knows (crates/weather/data/cities.bin), from GeoNames (CC BY 4.0, https://www.geonames.org).

    python3 tools/weather/cities.py <folder>

<folder> holds cities5000.zip, admin1CodesASCII.txt and alternateNamesV2.zip, of
https://download.geonames.org/export/dump/. The file is raw deflate of UTF-8 lines, the most populated first:
name \t other names (|) \t region \t country code \t latitude \t longitude \t metres
"""
import io, pathlib, sys, zipfile, zlib

LANGS = {"es", "en", "ca", "eu", "gl", "pt"}
src = pathlib.Path(sys.argv[1])


def lines(name):
    z = zipfile.ZipFile(src / f"{name}.zip")
    return io.TextIOWrapper(z.open(f"{name}.txt"), "utf-8")


regions = dict(l.rstrip("\n").split("\t")[:2] for l in open(src / "admin1CodesASCII.txt", encoding="utf-8"))
cities = {}
for l in lines("cities5000"):
    c = l.rstrip("\n").split("\t")
    # A part of a city, or one that is no more, is not a place to ask for.
    if c[7] in ("PPLX", "PPLH", "PPLW", "PPLQ"):
        continue
    cities[c[0]] = c
names = {}
for l in lines("alternateNamesV2"):
    a = l.rstrip("\n").split("\t")
    if a[2] in LANGS and a[1] in cities and "1" not in (a[6], a[7]) and len(a[3]) < 40:
        names.setdefault(a[1], []).append(a[3])
out = []
for i, c in sorted(cities.items(), key=lambda x: (-int(x[1][14]), int(x[0]))):
    other = []
    for n in names.get(i, []):
        if n.lower() != c[1].lower() and n.lower() not in [o.lower() for o in other]:
            other.append(n)
    row = [c[1], "|".join(other[:8]), regions.get(f"{c[8]}.{c[10]}", ""), c[8], f"{float(c[4]):.2f}", f"{float(c[5]):.2f}", c[16] if c[16] != "-9999" else ""]
    out.append("\t".join(x.replace("\t", " ") for x in row))
z = zlib.compressobj(9, zlib.DEFLATED, -15)
data = z.compress("\n".join(out).encode()) + z.flush()
to = pathlib.Path(__file__).parents[2] / "crates/weather/data/cities.bin"
to.write_bytes(data)
print(len(out), "cities,", len(data) // 1024, "KiB")
