#!/usr/bin/env python3
"""Draws crates/app/assets/stickers/stickers.png, one picture holding every
emoji of stickers.txt in its order, from the Noto Color Emoji font.

    pip install fonttools pillow
    python3 tools/make_stickers.py /usr/share/fonts/truetype/noto/NotoColorEmoji.ttf
"""
import io
import pathlib
import sys

from fontTools.ttLib import TTFont
from PIL import Image

CELL, COLUMNS = 128, 12

folder = pathlib.Path(__file__).resolve().parent.parent / "crates/app/assets/stickers"
emoji = [e for line in (folder / "stickers.txt").read_text().splitlines() for e in line.split()[1:]]
font = TTFont(sys.argv[1])
names = font.getBestCmap()
strike = font["CBDT"].strikeData[0]
rows = -(-len(emoji) // COLUMNS)
sheet = Image.new("RGBA", (COLUMNS * CELL, rows * CELL))
for i, e in enumerate(emoji):
    picture = Image.open(io.BytesIO(strike[names[ord(e[0])]].imageData)).convert("RGBA")
    picture.thumbnail((CELL - 4, CELL - 4), Image.LANCZOS)
    x, y = i % COLUMNS * CELL, i // COLUMNS * CELL
    sheet.alpha_composite(picture, (x + (CELL - picture.width) // 2, y + (CELL - picture.height) // 2))
sheet.quantize(256, method=Image.Quantize.FASTOCTREE, dither=Image.Dither.NONE).save(folder / "stickers.png", optimize=True)
print(f"{len(emoji)} stickers, {sheet.size}, {(folder / 'stickers.png').stat().st_size // 1024} KB")
