"""Draws the tray icon: the Windows Fluent sync arrows (MIT), still when idle
and turning while a sync runs. Frames 0-7 are white for a dark taskbar,
8-15 black for a light one. Run: uv run --with resvg-py --with pillow frames.py <svg> <out>"""
import io, pathlib, sys
import resvg_py
from PIL import Image

body = pathlib.Path(sys.argv[1]).read_text()
out = pathlib.Path(sys.argv[2]); out.mkdir(parents=True, exist_ok=True)
FRAMES = 8
SIZES = [16, 20, 24, 32, 40, 48, 64]

def render(angle, color, size):
    svg = (f'<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 24 24">'
           f'<g transform="rotate({angle} 12 12)" fill="{color}">{body}</g></svg>')
    data = resvg_py.svg_to_bytes(svg_string=svg)
    return Image.open(io.BytesIO(bytes(data))).convert("RGBA")

for theme, color in (("dark", "#ffffff"), ("light", "#000000")):
    for index in range(FRAMES):
        # The arrows look the same after half a turn.
        angle = index * 180 / FRAMES
        images = [render(angle, color, size) for size in SIZES]
        images[-1].save(out / f"{theme}{index}.ico", sizes=[(s, s) for s in SIZES], append_images=images[:-1])
strip = Image.new("RGBA", (FRAMES * 40, 80), (32, 32, 32, 255))
for index in range(FRAMES):
    strip.paste(render(index * 180 / FRAMES, "#ffffff", 32), (index * 40 + 4, 4), render(index * 180 / FRAMES, "#ffffff", 32))
    light = render(index * 180 / FRAMES, "#000000", 32)
    bg = Image.new("RGBA", (40, 40), (240, 240, 240, 255)); bg.paste(light, (4, 4), light); strip.paste(bg, (index * 40, 40))
strip.resize((FRAMES * 80, 160), Image.NEAREST).save(out / "preview.png")