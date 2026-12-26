"""Draws the badges that Explorer puts on synced folders into assets/badges.

    uv run --with pillow assets/badges.py
"""
import math, pathlib

from PIL import Image, ImageDraw

# Explorer puts the whole picture over the icon: the badge is at the bottom
# right, as Windows has the arrow of shortcuts and its own signs at the left.
SIZES = {16: 10, 20: 12, 24: 14, 32: 17, 40: 21, 48: 24, 64: 30, 96: 40, 128: 50, 256: 88}
SCALE = 16


def arrows(draw, center, radius, width):
    for start in (200, 20):
        draw.arc([center - radius - width / 2, center - radius - width / 2, center + radius + width / 2, center + radius + width / 2], start, start + 125, fill="white", width=round(width))
        end = math.radians(start + 125)
        x, y = center + radius * math.cos(end), center + radius * math.sin(end)
        along, out = (-math.sin(end), math.cos(end)), (math.cos(end), math.sin(end))
        tip, half = width * 2.1, width * 1.55
        draw.polygon([(x + along[0] * tip, y + along[1] * tip), (x + out[0] * half, y + out[1] * half), (x - out[0] * half, y - out[1] * half)], fill="white")


def badge(size, color, sign):
    big = size * SCALE
    image = Image.new("RGBA", (big, big))
    draw = ImageDraw.Draw(image)
    edge = max(SCALE, big / 18)
    draw.ellipse([0, 0, big - 1, big - 1], fill="white")
    draw.ellipse([edge, edge, big - 1 - edge, big - 1 - edge], fill=color)
    at = lambda x, y: (x * big, y * big)
    line = big * 0.115

    def stroke(*points):
        draw.line(points, fill="white", width=round(line), joint="curve")
        for x, y in points:
            draw.ellipse([x - line / 2, y - line / 2, x + line / 2, y + line / 2], fill="white")

    if sign == "check":
        stroke(at(0.29, 0.52), at(0.44, 0.67), at(0.72, 0.37))
    elif sign == "arrows":
        arrows(draw, big / 2, big * 0.225, big * 0.095)
    elif sign == "mark":
        stroke(at(0.5, 0.27), at(0.5, 0.53))
        dot = line * 0.62
        draw.ellipse([big / 2 - dot, big * 0.71 - dot, big / 2 + dot, big * 0.71 + dot], fill="white")
    else:
        stroke(at(0.4, 0.35), at(0.4, 0.65))
        stroke(at(0.6, 0.35), at(0.6, 0.65))
    return image.resize((size, size), Image.LANCZOS)


folder = pathlib.Path(__file__).parent / "badges"
folder.mkdir(exist_ok=True)
for name, color, sign in (("off", "#6B7280", "pause"), ("in-sync", "#16A34A", "check"), ("syncing", "#2878D8", "arrows"), ("problem", "#DC2626", "mark")):
    frames = []
    for size, part in SIZES.items():
        frame = Image.new("RGBA", (size, size))
        frame.paste(badge(part, color, sign), (size - part, size - part))
        frames.append(frame)
    frames[-1].save(folder / f"{name}.ico", sizes=[(size, size) for size in SIZES], append_images=frames[:-1])