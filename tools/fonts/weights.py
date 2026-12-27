#!/usr/bin/env python3
"""The weights of Inter as fonts of their own (`crates/ui/assets/fonts/Inter-*.ttf`), from the variable one.

GPUI's text system for Linux and the browser picks a face by its weight and does not move the axis of a variable font: with
only the variable file, bold is drawn as regular. Windows and macOS do not need them (`crates/ui/src/assets.rs`).
Needs `pip install fonttools`. Run from the root: `python3 tools/fonts/weights.py`.
"""
from pathlib import Path

from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

FONTS = Path("crates/ui/assets/fonts")
for source, name, weight, italic in [
    ("InterVariable", "Medium", 500, False),
    ("InterVariable", "SemiBold", 600, False),
    ("InterVariable", "Bold", 700, False),
    ("InterVariable-Italic", "BoldItalic", 700, True),
]:
    font = instantiateVariableFont(TTFont(FONTS / f"{source}.ttf"), {"wght": weight, "opsz": 14})
    font["OS/2"].usWeightClass = weight
    names = font["name"]
    # The family stays (Folio asks for it by name); the rest says which one it is.
    names.names = [n for n in names.names if n.nameID in (0, 1, 13, 14)]
    for i, text in ((2, "Italic" if italic else "Regular"), (4, f"Inter Variable {name}"), (6, f"InterVariable-{name}")):
        names.setName(text, i, 3, 1, 0x409)
    for tag in ("STAT", "DSIG"):
        if tag in font:
            del font[tag]
    font.save(FONTS / f"Inter-{name}.ttf")
