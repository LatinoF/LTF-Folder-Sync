"""Draws the frames of the tray icon that turns while a sync runs."""
import math, pathlib, sys
from PIL import Image, ImageDraw

out = pathlib.Path(sys.argv[1]); out.mkdir(parents=True, exist_ok=True)
S = 512
BLUE = (59, 130, 246, 255)
FRAMES = 8

def frame(turn):
    image = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    c, r, w = S / 2, S * 0.33, S * 0.13
    for half in (0, 180):
        start = turn + half + 20
        end = start + 125
        box = (c - r, c - r, c + r, c + r)
        draw.arc(box, start, end, fill=BLUE, width=int(w))
        # Arrowhead at the end, pointing along the circle.
        a = math.radians(end)
        x, y = c + r * math.cos(a), c + r * math.sin(a)
        tx, ty = -math.sin(a), math.cos(a)  # direction of travel
        nx, ny = math.cos(a), math.sin(a)   # outwards
        size = w * 1.45
        tip = (x + tx * size * 0.9, y + ty * size * 0.9)
        left = (x + nx * size * 0.75 - tx * size * 0.15, y + ny * size * 0.75 - ty * size * 0.15)
        right = (x - nx * size * 0.75 - tx * size * 0.15, y - ny * size * 0.75 - ty * size * 0.15)
        draw.polygon([tip, left, right], fill=BLUE)
    return image

for index in range(FRAMES):
    image = frame(index * 180 / FRAMES)
    image.save(out / f"sync{index}.ico", sizes=[(16, 16), (20, 20), (24, 24), (32, 32), (40, 40), (48, 48), (64, 64)])
image.resize((128, 128), Image.LANCZOS).save(out / "preview.png")