#!/usr/bin/env python3
"""Render actual Ratatui cell exports, preserving text and ANSI colors.

ASSH_PREVIEW_DIR=dist/previews cargo test dashboard_sizes_and_visual_previews
python3 scripts/render-previews.py dist/previews
Requires Pillow; the macOS preview uses the system Menlo font.
"""
import json
import re
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont


def color(value, fallback):
    ansi = [(0, 0, 0), (205, 49, 49), (13, 188, 121), (229, 229, 16),
            (36, 114, 200), (188, 63, 188), (17, 168, 205), (229, 229, 229),
            (102, 102, 102), (241, 76, 76), (35, 209, 139), (245, 245, 67),
            (59, 142, 234), (214, 112, 214), (41, 184, 219), (255, 255, 255)]
    if value.startswith("Indexed("):
        index = int(re.search(r"\d+", value)[0])
        if index < 16:
            return ansi[index]
        if index >= 232:
            return (8 + 10 * (index - 232),) * 3
        index -= 16
        cube = [0, 95, 135, 175, 215, 255]
        return cube[index // 36], cube[(index // 6) % 6], cube[index % 6]
    if value.startswith("Rgb("):
        return tuple(map(int, re.findall(r"\d+", value)))
    return fallback


font_path = "/System/Library/Fonts/Menlo.ttc"
font = ImageFont.truetype(font_path, 17, index=0)
bold = ImageFont.truetype(font_path, 17, index=1)
cw, ch, pad = round(font.getlength("M")), 24, 16
for path in sorted(Path(sys.argv[1]).glob("preview-*.json")):
    data = json.loads(path.read_text())
    width, height = data["width"], data["height"]
    picture = Image.new("RGB", (width * cw + 2 * pad, height * ch + 2 * pad), (18, 18, 18))
    draw = ImageDraw.Draw(picture)
    for i, cell in enumerate(data["cells"]):
        x, y = pad + (i % width) * cw, pad + (i // width) * ch
        draw.rectangle((x, y, x + cw - 1, y + ch - 1), fill=color(cell["bg"], (18, 18, 18)))
    for i, cell in enumerate(data["cells"]):
        x, y = pad + (i % width) * cw, pad + (i // width) * ch
        ink = color(cell["fg"], (208, 208, 208))
        # Terminal emulators extend box-drawing strokes to cell boundaries.
        # Drawing those strokes explicitly avoids gaps from the font's leading.
        glyph = cell["text"]
        mx, my = x + cw // 2, y + ch // 2
        arms = {"─": "lr", "│": "ud", "┌": "rd",
                "┐": "ld", "└": "ru",
                "┘": "lu", "├": "urd", "┤": "uld",
                "┬": "lrd", "┴": "lru", "┼": "lrud"}.get(glyph)
        if glyph in "╭╮╰╯":
            r = min(cw // 2, ch // 2)
            right, down = glyph in "╭╰", glyph in "╭╮"
            bx = mx if right else mx - 2 * r
            by = my if down else my - 2 * r
            start = {"╭": 180, "╮": 270, "╰": 90, "╯": 0}[glyph]
            draw.arc((bx, by, bx + 2 * r, by + 2 * r), start, start + 90, fill=ink)
            draw.line(((mx, my + r if down else my - r),
                       (mx, y + ch if down else y)), fill=ink)
            draw.line(((mx + r if right else mx - r, my),
                       (x + cw if right else x, my)), fill=ink)
        elif arms:
            for arm in arms:
                end = {"l": (x, my), "r": (x + cw, my),
                       "u": (mx, y), "d": (mx, y + ch)}[arm]
                draw.line(((mx, my), end), fill=ink)
        else:
            draw.text((x, y + 1), glyph, font=bold if cell["bold"] else font, fill=ink)
    target = path.with_suffix(".png")
    picture.save(target)
    print(target)
