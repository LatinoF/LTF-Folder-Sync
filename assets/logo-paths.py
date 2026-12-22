"""Rewrites SVG path data with absolute M, L, C and Z only, which every path parser reads the same."""
import json, sys
from svgelements import Path, Move, Line, QuadraticBezier, CubicBezier, Arc, Close

def fmt(v):
    s = f"{v:.3f}".rstrip("0").rstrip(".")
    return "0" if s in ("-0", "") else s

def norm(d):
    out = []
    for seg in Path(d):
        if isinstance(seg, Move):
            out.append(f"M{fmt(seg.end.x)} {fmt(seg.end.y)}")
        elif isinstance(seg, Close):
            out.append("Z")
        elif isinstance(seg, Line):
            out.append(f"L{fmt(seg.end.x)} {fmt(seg.end.y)}")
        elif isinstance(seg, QuadraticBezier):
            s, c, e = seg.start, seg.control, seg.end
            c1 = (s.x + 2 / 3 * (c.x - s.x), s.y + 2 / 3 * (c.y - s.y))
            c2 = (e.x + 2 / 3 * (c.x - e.x), e.y + 2 / 3 * (c.y - e.y))
            out.append(f"C{fmt(c1[0])} {fmt(c1[1])} {fmt(c2[0])} {fmt(c2[1])} {fmt(e.x)} {fmt(e.y)}")
        elif isinstance(seg, CubicBezier):
            out.append(f"C{fmt(seg.control1.x)} {fmt(seg.control1.y)} {fmt(seg.control2.x)} {fmt(seg.control2.y)} {fmt(seg.end.x)} {fmt(seg.end.y)}")
        elif isinstance(seg, Arc):
            for c in seg.as_cubic_curves():
                out.append(f"C{fmt(c.control1.x)} {fmt(c.control1.y)} {fmt(c.control2.x)} {fmt(c.control2.y)} {fmt(c.end.x)} {fmt(c.end.y)}")
    return "".join(out)

data = json.load(open(sys.argv[1]))
json.dump({k: norm(v) for k, v in data.items()}, open(sys.argv[2], "w"))