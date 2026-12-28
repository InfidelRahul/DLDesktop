# SPDX-License-Identifier: MIT OR Apache-2.0
"""Core vector IR, SVG emitter (5 glyph variants + 1024x1024 app icons),
and pure-stdlib SDF anti-aliased PNG preview / contact-sheet renderer.

All icons are original Horizon Glass geometric designs authored on a 24x24
interface grid (live area 2..22, 1.75px default stroke, round caps/joins)
and a 1024x1024 dimensional application icon master grid.
"""

from __future__ import annotations

import math
import struct
import zlib
from dataclasses import dataclass, field
from typing import Iterable, List, Optional, Sequence, Tuple

STROKE_W = 1.75


@dataclass(frozen=True)
class Prim:
    """Single geometric vector primitive on the 24x24 or 1024x1024 grid.

    kind:
      - "line": (x1, y1, x2, y2)
      - "rect": (x, y, w, h, rx)
      - "circle": (cx, cy, r)
      - "ellipse": (cx, cy, rx, ry)
      - "poly": tuple of (x, y) points (open polyline)
      - "polygon": tuple of (x, y) points (closed polygon)
      - "arc": (cx, cy, r, start_deg, end_deg)  # 0=right, 90=down (SVG screen coords)
      - "path": SVG path d string (for smooth curves), optional bbox
    """

    kind: str
    args: tuple
    tier: int = 1        # 1=primary, 2=secondary (duotone/hierarchical), 3=tertiary
    filled: bool = False # True for solid accents/dots/badges inside an outline glyph
    stroke_scale: float = 1.0
    color: Optional[str] = None      # app icon override hex
    stroke_color: Optional[str] = None
    opacity: float = 1.0
    no_stroke: bool = False


def line(x1: float, y1: float, x2: float, y2: float, tier: int = 1, sw: float = 1.0) -> Prim:
    return Prim("line", (x1, y1, x2, y2), tier=tier, stroke_scale=sw)


def rect(x: float, y: float, w: float, h: float, rx: float = 0.0, tier: int = 1, filled: bool = False, sw: float = 1.0) -> Prim:
    return Prim("rect", (x, y, w, h, rx), tier=tier, filled=filled, stroke_scale=sw)


def circle(cx: float, cy: float, r: float, tier: int = 1, filled: bool = False, sw: float = 1.0) -> Prim:
    return Prim("circle", (cx, cy, r), tier=tier, filled=filled, stroke_scale=sw)


def dot(cx: float, cy: float, r: float = 1.05, tier: int = 1) -> Prim:
    return Prim("circle", (cx, cy, r), tier=tier, filled=True, no_stroke=True)


def ellipse(cx: float, cy: float, rx: float, ry: float, tier: int = 1, filled: bool = False, sw: float = 1.0) -> Prim:
    return Prim("ellipse", (cx, cy, rx, ry), tier=tier, filled=filled, stroke_scale=sw)


def poly(pts: Sequence[Tuple[float, float]], tier: int = 1, sw: float = 1.0) -> Prim:
    return Prim("poly", tuple(pts), tier=tier, stroke_scale=sw)


def polygon(pts: Sequence[Tuple[float, float]], tier: int = 1, filled: bool = False, sw: float = 1.0) -> Prim:
    return Prim("polygon", tuple(pts), tier=tier, filled=filled, stroke_scale=sw)


def arc(cx: float, cy: float, r: float, start_deg: float, end_deg: float, tier: int = 1, sw: float = 1.0) -> Prim:
    return Prim("arc", (cx, cy, r, start_deg, end_deg), tier=tier, stroke_scale=sw)


def _fmt(v: float) -> str:
    s = f"{v:.2f}".rstrip("0").rstrip(".")
    return "0" if s == "-0" else s


def _arc_svg_d(cx: float, cy: float, r: float, start_deg: float, end_deg: float) -> str:
    sweep = end_deg - start_deg
    if sweep < 0:
        sweep += 360.0
    if abs(sweep) >= 359.5:
        return (
            f"M {_fmt(cx + r)} {_fmt(cy)} "
            f"A {_fmt(r)} {_fmt(r)} 0 1 1 {_fmt(cx - r)} {_fmt(cy)} "
            f"A {_fmt(r)} {_fmt(r)} 0 1 1 {_fmt(cx + r)} {_fmt(cy)}"
        )
    a0 = math.radians(start_deg)
    a1 = math.radians(start_deg + sweep)
    x0, y0 = cx + r * math.cos(a0), cy + r * math.sin(a0)
    x1, y1 = cx + r * math.cos(a1), cy + r * math.sin(a1)
    large = 1 if abs(sweep) > 180 else 0
    return f"M {_fmt(x0)} {_fmt(y0)} A {_fmt(r)} {_fmt(r)} 0 {large} 1 {_fmt(x1)} {_fmt(y1)}"


def prim_to_svg(
    p: Prim,
    variant: str = "outline",
    fg: str = "#1D1D1F",
    accent: str = "#0A84FF",
    base_sw: float = STROKE_W,
) -> str:
    """Renders a 24x24 Prim into an SVG element string for the requested variant."""
    sw = base_sw * p.stroke_scale
    opacity = p.opacity
    fill = "none"
    stroke = fg
    stroke_attr = f'stroke-width="{_fmt(sw)}" stroke-linecap="round" stroke-linejoin="round"'

    closed_shape = p.kind in ("rect", "circle", "ellipse", "polygon")

    if variant == "outline":
        if p.filled or p.no_stroke:
            fill = fg
            stroke = "none"
            stroke_attr = ""
    elif variant == "monochrome":
        stroke = "currentColor"
        if p.filled or p.no_stroke:
            fill = "currentColor"
            stroke = "none"
            stroke_attr = ""
    elif variant == "filled":
        if p.filled or p.no_stroke:
            fill = fg
            stroke = "none"
            stroke_attr = ""
        elif closed_shape and p.tier == 1:
            fill = fg
            stroke = fg
            sw = max(0.8, sw * 0.5)
            stroke_attr = f'stroke-width="{_fmt(sw)}" stroke-linecap="round" stroke-linejoin="round"'
        elif closed_shape and p.tier >= 2:
            fill = fg
            opacity *= 0.35
            stroke = fg
            stroke_attr = f'stroke-width="{_fmt(sw)}" stroke-linecap="round" stroke-linejoin="round"'
        else:
            # Open line/poly/arc becomes bold filled stroke
            sw = sw * 1.25
            stroke_attr = f'stroke-width="{_fmt(sw)}" stroke-linecap="round" stroke-linejoin="round"'
    elif variant == "duotone":
        if p.filled or p.no_stroke:
            fill = accent if p.tier >= 2 else fg
            stroke = "none"
            stroke_attr = ""
        elif closed_shape:
            fill = accent
            opacity = 0.20 if p.tier == 1 else 0.32
            stroke = accent if p.tier >= 2 else fg
            if p.tier == 1:
                # Emit separate translucent fill + crisp opaque stroke for clean duotone
                f_elem = _svg_shape(p, accent, "none", "", 0.18)
                s_elem = _svg_shape(p, "none", fg, stroke_attr, 1.0)
                return f"{f_elem}\n  {s_elem}"
        else:
            stroke = accent if p.tier >= 2 else fg
            opacity = 0.85 if p.tier >= 2 else 1.0
    elif variant == "hierarchical":
        tier_alpha = {1: 1.0, 2: 0.56, 3: 0.30}.get(p.tier, 0.56)
        opacity *= tier_alpha
        stroke = accent if p.tier == 1 else fg
        if p.filled or p.no_stroke:
            fill = stroke
            stroke = "none"
            stroke_attr = ""
        elif closed_shape and p.tier >= 2:
            fill = fg
            opacity *= 0.42
            stroke = fg
    else:
        raise ValueError(f"unknown variant {variant!r}")

    return _svg_shape(p, fill, stroke, stroke_attr, opacity)


def _svg_shape(p: Prim, fill: str, stroke: str, stroke_attr: str, opacity: float) -> str:
    op = f' opacity="{_fmt(opacity)}"' if opacity < 0.999 else ""
    st = f'stroke="{stroke}" {stroke_attr}' if stroke != "none" else 'stroke="none"'
    fl = f'fill="{fill}"'
    if p.kind == "line":
        x1, y1, x2, y2 = p.args
        return f'<line x1="{_fmt(x1)}" y1="{_fmt(y1)}" x2="{_fmt(x2)}" y2="{_fmt(y2)}" {fl} {st}{op}/>'
    if p.kind == "rect":
        x, y, w, h, rx = p.args
        r_attr = f' rx="{_fmt(rx)}" ry="{_fmt(rx)}"' if rx > 0 else ""
        return f'<rect x="{_fmt(x)}" y="{_fmt(y)}" width="{_fmt(w)}" height="{_fmt(h)}"{r_attr} {fl} {st}{op}/>'
    if p.kind == "circle":
        cx, cy, r = p.args
        return f'<circle cx="{_fmt(cx)}" cy="{_fmt(cy)}" r="{_fmt(r)}" {fl} {st}{op}/>'
    if p.kind == "ellipse":
        cx, cy, rx, ry = p.args
        return f'<ellipse cx="{_fmt(cx)}" cy="{_fmt(cy)}" rx="{_fmt(rx)}" ry="{_fmt(ry)}" {fl} {st}{op}/>'
    if p.kind == "poly":
        pts = " ".join(f"{_fmt(x)},{_fmt(y)}" for x, y in p.args)
        return f'<polyline points="{pts}" fill="none" {st}{op}/>'
    if p.kind == "polygon":
        pts = " ".join(f"{_fmt(x)},{_fmt(y)}" for x, y in p.args)
        return f'<polygon points="{pts}" {fl} {st}{op}/>'
    if p.kind == "arc":
        cx, cy, r, s_deg, e_deg = p.args
        d = _arc_svg_d(cx, cy, r, s_deg, e_deg)
        return f'<path d="{d}" fill="none" {st}{op}/>'
    raise ValueError(f"unknown prim kind {p.kind!r}")


def _prim_bbox(p: Prim) -> Tuple[float, float, float, float]:
    k = p.kind
    if k == "line":
        x1, y1, x2, y2 = p.args
        return (min(x1, x2), min(y1, y2), max(x1, x2), max(y1, y2))
    if k == "rect":
        x, y, w, h, _ = p.args
        return (x, y, x + w, y + h)
    if k == "circle":
        cx, cy, r = p.args
        return (cx - r, cy - r, cx + r, cy + r)
    if k == "ellipse":
        cx, cy, rx, ry = p.args
        return (cx - rx, cy - ry, cx + rx, cy + ry)
    if k in ("poly", "polygon"):
        xs = [pt[0] for pt in p.args]
        ys = [pt[1] for pt in p.args]
        return (min(xs), min(ys), max(xs), max(ys))
    if k == "arc":
        cx, cy, r, _, _ = p.args
        return (cx - r, cy - r, cx + r, cy + r)
    return (0.0, 0.0, 0.0, 0.0)


def _split_filled_layers(prims: Sequence[Prim]) -> Tuple[List[Prim], List[Prim]]:
    """Splits a filled glyph into `(solid_parts, inside_cutout_parts)`."""
    t1_closed = [p for p in prims if p.tier == 1 and p.kind in ("rect", "circle", "ellipse", "polygon")]
    if not t1_closed:
        return list(prims), []
    bboxes = [_prim_bbox(p) for p in t1_closed]
    solid = [p for p in prims if p.tier == 1]
    cutouts: List[Prim] = []
    for p in prims:
        if p.tier == 1:
            continue
        bx0, by0, bx1, by1 = _prim_bbox(p)
        inside = any(bx0 >= x0 - 0.1 and by0 >= y0 - 0.1 and bx1 <= x1 + 0.1 and by1 <= y1 + 0.1 for x0, y0, x1, y1 in bboxes)
        if inside:
            cutouts.append(p)
        else:
            solid.append(p)
    return solid, cutouts


def _has_closed_tier1_container(prims: Sequence[Prim]) -> bool:
    return bool(_split_filled_layers(prims)[1])


def render_glyph_svg(name: str, prims: Sequence[Prim], variant: str = "outline") -> str:
    fg = "#1D1D1F"
    accent = "#0A84FF"
    if variant == "monochrome":
        fg = "currentColor"
        accent = "currentColor"

    # Filled glyphs with enclosed tier-2 inner details use a true transparent SVG <mask> cutout;
    # external tier-2 attachments (e.g., lock shackle, battery nub, calendar pegs) stay solid.
    if variant == "filled":
        base_shapes, cut_shapes = _split_filled_layers(prims)
        if cut_shapes:
            mid = f"cut_{name.replace('-', '_')}"
            base_svg = "\n  ".join(
                prim_to_svg(Prim(p.kind, p.args, tier=1, filled=p.filled, stroke_scale=p.stroke_scale, no_stroke=p.no_stroke), variant="filled", fg=fg, accent=accent)
                for p in base_shapes
            )
            cut_svg = "\n      ".join(
                prim_to_svg(p, variant="outline", fg="#000000", accent="#000000", base_sw=STROKE_W * 1.1)
                for p in cut_shapes
            )
            return (
                '<?xml version="1.0" encoding="UTF-8"?>\n'
                f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" '
                f'role="img" aria-label="{name}">\n'
                "  <defs>\n"
                f'    <mask id="{mid}">\n'
                '      <rect x="0" y="0" width="24" height="24" fill="#FFFFFF"/>\n'
                f"      {cut_svg}\n"
                "    </mask>\n"
                "  </defs>\n"
                f'  <g mask="url(#{mid})">\n'
                f"    {base_svg}\n"
                "  </g>\n"
                "</svg>\n"
            )

    body = "\n  ".join(prim_to_svg(p, variant=variant, fg=fg, accent=accent) for p in prims)
    return (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" '
        f'role="img" aria-label="{name}">\n'
        f"  {body}\n"
        "</svg>\n"
    )


def render_app_icon_svg(
    name: str,
    grad_top: str,
    grad_bottom: str,
    accent_glow: str,
    layers: Sequence[Prim],
    appearance: str = "standard",
) -> str:
    """Renders a dimensional 1024x1024 Horizon Glass rounded-squircle app icon."""
    if appearance == "dark":
        bg_top = _mix_hex(grad_top, "#0E111A", 0.56)
        bg_bot = _mix_hex(grad_bottom, "#07090F", 0.68)
        rim_top = "rgba(255,255,255,0.28)"
        rim_bot = "rgba(255,255,255,0.06)"
        badge_tint = "#FFFFFF"
        glow_op = "0.34"
    elif appearance == "light":
        bg_top = _mix_hex(grad_top, "#F7F9FE", 0.58)
        bg_bot = _mix_hex(grad_bottom, "#DCE4F5", 0.42)
        rim_top = "rgba(255,255,255,0.92)"
        rim_bot = "rgba(18,22,40,0.14)"
        badge_tint = _mix_hex(grad_bottom, "#121628", 0.55)
        glow_op = "0.22"
    else:
        bg_top = grad_top
        bg_bot = grad_bottom
        rim_top = "rgba(255,255,255,0.52)"
        rim_bot = "rgba(255,255,255,0.12)"
        badge_tint = "#FFFFFF"
        glow_op = "0.30"

    gid = name.replace("-", "_")
    elems = []
    # Soft ambient drop shadow & rounded squircle body (unique 212px radius on 880x880 inner frame).
    elems.append(
        f'<rect x="72" y="88" width="880" height="880" rx="212" ry="212" fill="rgba(5,8,20,0.34)"/>'
    )
    elems.append(
        f'<rect x="72" y="72" width="880" height="880" rx="212" ry="212" fill="url(#bg_{gid})"/>'
    )
    # Radial upper-left lighting sheen for dimensional glass depth.
    elems.append(
        f'<rect x="72" y="72" width="880" height="880" rx="212" ry="212" fill="url(#glow_{gid})"/>'
    )
    # Crisp subtle top-edge Horizon Glass bevel band.
    elems.append(
        f'<rect x="82" y="82" width="860" height="860" rx="202" ry="202" fill="none" stroke="url(#rim_{gid})" stroke-width="10"/>'
    )
    # Subtle inner glass horizon sheen across the upper 46%
    elems.append(
        f'<rect x="116" y="102" width="792" height="390" rx="176" ry="176" fill="url(#sheen_{gid})"/>'
    )

    for p in layers:
        col = p.color if p.color else (accent_glow if p.tier == 2 and appearance == "dark" else badge_tint)
        sc = p.stroke_color if p.stroke_color else col
        if p.filled or p.no_stroke:
            # Grounded subtle offset shadow behind main foreground shapes
            shadow_el = _app_prim_svg(p, fill="rgba(4,6,18,0.22)", stroke="none", sw=0, dy=18, opacity=p.opacity)
            fg_el = _app_prim_svg(p, fill=col, stroke="none", sw=0, dy=0, opacity=p.opacity)
            elems.append(shadow_el)
            elems.append(fg_el)
        else:
            sw = 46.0 * p.stroke_scale
            elems.append(_app_prim_svg(p, fill="none", stroke="rgba(4,6,18,0.20)", sw=sw, dy=16, opacity=p.opacity))
            elems.append(_app_prim_svg(p, fill="none", stroke=sc, sw=sw, dy=0, opacity=p.opacity))

    body = "\n  ".join(elems)
    return (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="1024" height="1024" '
        f'role="img" aria-label="{name}">\n'
        "  <defs>\n"
        f'    <linearGradient id="bg_{gid}" x1="0%" y1="0%" x2="100%" y2="100%">\n'
        f'      <stop offset="0%" stop-color="{bg_top}"/>\n'
        f'      <stop offset="100%" stop-color="{bg_bot}"/>\n'
        "    </linearGradient>\n"
        f'    <radialGradient id="glow_{gid}" cx="28%" cy="18%" r="72%">\n'
        f'      <stop offset="0%" stop-color="{accent_glow}" stop-opacity="{glow_op}"/>\n'
        f'      <stop offset="100%" stop-color="{accent_glow}" stop-opacity="0"/>\n'
        "    </radialGradient>\n"
        f'    <linearGradient id="rim_{gid}" x1="0%" y1="0%" x2="0%" y2="100%">\n'
        f'      <stop offset="0%" stop-color="{rim_top}"/>\n'
        f'      <stop offset="100%" stop-color="{rim_bot}"/>\n'
        "    </linearGradient>\n"
        f'    <linearGradient id="sheen_{gid}" x1="0%" y1="0%" x2="0%" y2="100%">\n'
        '      <stop offset="0%" stop-color="#FFFFFF" stop-opacity="0.22"/>\n'
        '      <stop offset="100%" stop-color="#FFFFFF" stop-opacity="0"/>\n'
        "    </linearGradient>\n"
        "  </defs>\n"
        f"  {body}\n"
        "</svg>\n"
    )


def _app_prim_svg(p: Prim, fill: str, stroke: str, sw: float, dy: float, opacity: float) -> str:
    # Map 24x24 symbol coordinates cleanly into 1024x1024 icon safe area (pad 200..824 -> scale 26.0, offset 200)
    sc = 26.0
    ox, oy = 200.0, 200.0 + dy
    op = f' opacity="{_fmt(opacity)}"' if opacity < 0.999 else ""
    st = f'stroke="{stroke}" stroke-width="{_fmt(sw)}" stroke-linecap="round" stroke-linejoin="round"' if stroke != "none" else 'stroke="none"'
    fl = f'fill="{fill}"'
    if p.kind == "line":
        x1, y1, x2, y2 = p.args
        return f'<line x1="{_fmt(ox + x1 * sc)}" y1="{_fmt(oy + y1 * sc)}" x2="{_fmt(ox + x2 * sc)}" y2="{_fmt(oy + y2 * sc)}" {fl} {st}{op}/>'
    if p.kind == "rect":
        x, y, w, h, rx = p.args
        ra = f' rx="{_fmt(rx * sc)}" ry="{_fmt(rx * sc)}"' if rx > 0 else ""
        return f'<rect x="{_fmt(ox + x * sc)}" y="{_fmt(oy + y * sc)}" width="{_fmt(w * sc)}" height="{_fmt(h * sc)}"{ra} {fl} {st}{op}/>'
    if p.kind == "circle":
        cx, cy, r = p.args
        return f'<circle cx="{_fmt(ox + cx * sc)}" cy="{_fmt(oy + cy * sc)}" r="{_fmt(r * sc)}" {fl} {st}{op}/>'
    if p.kind == "ellipse":
        cx, cy, rx, ry = p.args
        return f'<ellipse cx="{_fmt(ox + cx * sc)}" cy="{_fmt(oy + cy * sc)}" rx="{_fmt(rx * sc)}" ry="{_fmt(ry * sc)}" {fl} {st}{op}/>'
    if p.kind == "poly":
        pts = " ".join(f"{_fmt(ox + x * sc)},{_fmt(oy + y * sc)}" for x, y in p.args)
        return f'<polyline points="{pts}" fill="none" {st}{op}/>'
    if p.kind == "polygon":
        pts = " ".join(f"{_fmt(ox + x * sc)},{_fmt(oy + y * sc)}" for x, y in p.args)
        return f'<polygon points="{pts}" {fl} {st}{op}/>'
    if p.kind == "arc":
        cx, cy, r, s_deg, e_deg = p.args
        d = _arc_svg_d(ox + cx * sc, oy + cy * sc, r * sc, s_deg, e_deg)
        return f'<path d="{d}" fill="none" {st}{op}/>'
    raise ValueError(f"unknown prim kind {p.kind!r}")


def _hex_to_rgb(h: str) -> Tuple[int, int, int]:
    h = h.lstrip("#")
    return int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16)


def _mix_hex(a: str, b: str, t: float) -> str:
    ra, ga, ba = _hex_to_rgb(a)
    rb, gb, bb = _hex_to_rgb(b)
    r = int(round(ra + (rb - ra) * t))
    g = int(round(ga + (gb - ga) * t))
    bl = int(round(ba + (bb - ba) * t))
    return f"#{r:02X}{g:02X}{bl:02X}"


# ---------------------------------------------------------------------------
# Pure-stdlib SDF anti-aliased RGBA framebuffer + PNG encoder for contact sheets
# ---------------------------------------------------------------------------

def _clamp(v: float, lo: float = 0.0, hi: float = 1.0) -> float:
    return lo if v < lo else (hi if v > hi else v)


def _seg_dist(px: float, py: float, x1: float, y1: float, x2: float, y2: float) -> float:
    vx, vy = x2 - x1, y2 - y1
    wx, wy = px - x1, py - y1
    l2 = vx * vx + vy * vy
    if l2 <= 1e-9:
        return math.hypot(wx, wy)
    t = _clamp((wx * vx + wy * vy) / l2)
    return math.hypot(px - (x1 + t * vx), py - (y1 + t * vy))


def _rrect_sdf(px: float, py: float, x: float, y: float, w: float, h: float, rx: float) -> float:
    cx, cy = x + w * 0.5, y + h * 0.5
    hw, hh = w * 0.5, h * 0.5
    r = min(rx, hw, hh)
    qx = abs(px - cx) - (hw - r)
    qy = abs(py - cy) - (hh - r)
    return math.hypot(max(qx, 0.0), max(qy, 0.0)) + min(max(qx, qy), 0.0) - r


def _point_in_poly(px: float, py: float, pts: Sequence[Tuple[float, float]]) -> bool:
    inside = False
    n = len(pts)
    j = n - 1
    for i in range(n):
        xi, yi = pts[i]
        xj, yj = pts[j]
        if ((yi > py) != (yj > py)) and (px < (xj - xi) * (py - yi) / ((yj - yi) or 1e-9) + xi):
            inside = not inside
        j = i
    return inside


def _prim_stroke_sdf(px: float, py: float, p: Prim) -> float:
    k = p.kind
    if k == "line":
        x1, y1, x2, y2 = p.args
        return _seg_dist(px, py, x1, y1, x2, y2)
    if k == "rect":
        x, y, w, h, rx = p.args
        return abs(_rrect_sdf(px, py, x, y, w, h, rx))
    if k == "circle":
        cx, cy, r = p.args
        return abs(math.hypot(px - cx, py - cy) - r)
    if k == "ellipse":
        cx, cy, rx, ry = p.args
        if rx <= 1e-5 or ry <= 1e-5:
            return 999.0
        nx, ny = (px - cx) / rx, (py - cy) / ry
        d = math.hypot(nx, ny)
        return abs(d - 1.0) * min(rx, ry)
    if k == "poly":
        pts = p.args
        best = 999.0
        for i in range(len(pts) - 1):
            d = _seg_dist(px, py, pts[i][0], pts[i][1], pts[i + 1][0], pts[i + 1][1])
            if d < best:
                best = d
        return best
    if k == "polygon":
        pts = p.args
        best = 999.0
        n = len(pts)
        for i in range(n):
            j = (i + 1) % n
            d = _seg_dist(px, py, pts[i][0], pts[i][1], pts[j][0], pts[j][1])
            if d < best:
                best = d
        return best
    if k == "arc":
        cx, cy, r, s_deg, e_deg = p.args
        sweep = e_deg - s_deg
        if sweep < 0:
            sweep += 360.0
        if abs(sweep) >= 359.5:
            return abs(math.hypot(px - cx, py - cy) - r)
        # Discretize cleanly into 20+ segments (indistinguishable at preview scale)
        steps = max(10, int(abs(sweep) / 12))
        best = 999.0
        prev = None
        for i in range(steps + 1):
            a = math.radians(s_deg + sweep * (i / steps))
            pt = (cx + r * math.cos(a), cy + r * math.sin(a))
            if prev is not None:
                d = _seg_dist(px, py, prev[0], prev[1], pt[0], pt[1])
                if d < best:
                    best = d
            prev = pt
        return best
    return 999.0


def _prim_fill_sdf(px: float, py: float, p: Prim) -> float:
    k = p.kind
    if k == "rect":
        x, y, w, h, rx = p.args
        return _rrect_sdf(px, py, x, y, w, h, rx)
    if k == "circle":
        cx, cy, r = p.args
        return math.hypot(px - cx, py - cy) - r
    if k == "ellipse":
        cx, cy, rx, ry = p.args
        nx, ny = (px - cx) / max(rx, 1e-5), (py - cy) / max(ry, 1e-5)
        return (math.hypot(nx, ny) - 1.0) * min(rx, ry)
    if k == "polygon":
        pts = p.args
        d = _prim_stroke_sdf(px, py, p)
        return -d if _point_in_poly(px, py, pts) else d
    return 999.0


class ImageBuf:
    """Minimal RGBA8 canvas with alpha compositing and stdlib PNG export."""

    def __init__(self, width: int, height: int, bg: Tuple[int, int, int, int] = (20, 22, 30, 255)):
        self.w = width
        self.h = height
        r, g, b, a = bg
        self.data = bytearray([r, g, b, a] * (width * height))

    def blend_px(self, x: int, y: int, r: int, g: int, b: int, a: float) -> None:
        if x < 0 or y < 0 or x >= self.w or y >= self.h or a <= 0.002:
            return
        idx = (y * self.w + x) * 4
        ia = 1.0 - a
        self.data[idx] = int(self.data[idx] * ia + r * a + 0.5)
        self.data[idx + 1] = int(self.data[idx + 1] * ia + g * a + 0.5)
        self.data[idx + 2] = int(self.data[idx + 2] * ia + b * a + 0.5)
        self.data[idx + 3] = min(255, int(self.data[idx + 3] * ia + 255.0 * a + 0.5))

    def fill_rrect(self, x: int, y: int, w: int, h: int, rx: float, col: Tuple[int, int, int], alpha: float = 1.0) -> None:
        x0, y0 = max(0, x - 1), max(0, y - 1)
        x1, y1 = min(self.w, x + w + 2), min(self.h, y + h + 2)
        cr, cg, cb = col
        for py in range(y0, y1):
            for px in range(x0, x1):
                d = _rrect_sdf(px + 0.5, py + 0.5, x, y, w, h, rx)
                cov = _clamp(0.5 - d)
                if cov > 0.0:
                    self.blend_px(px, py, cr, cg, cb, cov * alpha)

    def draw_glyph(
        self,
        prims: Sequence[Prim],
        ox: int,
        oy: int,
        size: int,
        variant: str = "outline",
        fg: Tuple[int, int, int] = (242, 244, 248),
        accent: Tuple[int, int, int] = (10, 132, 255),
    ) -> None:
        scale = size / 24.0
        aa = 1.0 / scale  # 1 screen pixel in 24x24 coords
        half_sw = STROKE_W * 0.5
        base_parts, cut_parts = _split_filled_layers(prims) if variant == "filled" else ([], [])
        if cut_parts:
            for py in range(max(0, oy - 1), min(self.h, oy + size + 1)):
                gy = (py + 0.5 - oy) / scale
                for px in range(max(0, ox - 1), min(self.w, ox + size + 1)):
                    gx = (px + 0.5 - ox) / scale
                    base_a = 0.0
                    cut_a = 0.0
                    for p in base_parts:
                        closed = p.kind in ("rect", "circle", "ellipse", "polygon")
                        if p.filled or p.no_stroke or (p.tier == 1 and closed):
                            cov = _clamp(0.5 - _prim_fill_sdf(gx, gy, p) / aa)
                        else:
                            cov = _clamp(0.5 - (_prim_stroke_sdf(gx, gy, p) - half_sw * p.stroke_scale * 1.2) / aa)
                        if cov > base_a:
                            base_a = cov
                    for p in cut_parts:
                        if p.filled or p.no_stroke:
                            cov = _clamp(0.5 - _prim_fill_sdf(gx, gy, p) / aa)
                        else:
                            cov = _clamp(0.5 - (_prim_stroke_sdf(gx, gy, p) - half_sw * p.stroke_scale * 1.1) / aa)
                        if cov > cut_a:
                            cut_a = cov
                    final_a = base_a * (1.0 - cut_a)
                    if final_a > 0.002:
                        self.blend_px(px, py, fg[0], fg[1], fg[2], final_a)
            return

        for p in prims:
            closed = p.kind in ("rect", "circle", "ellipse", "polygon")
            # Determine paint style matching prim_to_svg
            layers = []
            if variant in ("outline", "monochrome"):
                if p.filled or p.no_stroke:
                    layers.append(("fill", fg, 1.0))
                else:
                    layers.append(("stroke", fg, 1.0, half_sw * p.stroke_scale))
            elif variant == "filled":
                if p.filled or p.no_stroke:
                    layers.append(("fill", fg, 1.0))
                elif closed and p.tier == 1:
                    layers.append(("fill", fg, 1.0))
                    layers.append(("stroke", fg, 1.0, max(0.4, half_sw * 0.5)))
                elif closed:
                    layers.append(("fill", fg, 0.35))
                    layers.append(("stroke", fg, 0.9, half_sw * p.stroke_scale))
                else:
                    layers.append(("stroke", fg, 1.0, half_sw * p.stroke_scale * 1.25))
            elif variant == "duotone":
                if p.filled or p.no_stroke:
                    layers.append(("fill", accent if p.tier >= 2 else fg, 1.0))
                elif closed and p.tier == 1:
                    layers.append(("fill", accent, 0.22))
                    layers.append(("stroke", fg, 1.0, half_sw * p.stroke_scale))
                elif closed:
                    layers.append(("fill", accent, 0.32))
                    layers.append(("stroke", accent, 1.0, half_sw * p.stroke_scale))
                else:
                    layers.append(("stroke", accent if p.tier >= 2 else fg, 0.92 if p.tier >= 2 else 1.0, half_sw * p.stroke_scale))
            elif variant == "hierarchical":
                ta = {1: 1.0, 2: 0.56, 3: 0.30}.get(p.tier, 0.56)
                col = accent if p.tier == 1 else fg
                if p.filled or p.no_stroke:
                    layers.append(("fill", col, ta))
                elif closed and p.tier >= 2:
                    layers.append(("fill", fg, ta * 0.42))
                    layers.append(("stroke", fg, ta, half_sw * p.stroke_scale))
                else:
                    layers.append(("stroke", col, ta, half_sw * p.stroke_scale))

            for py in range(max(0, oy - 1), min(self.h, oy + size + 1)):
                gy = (py + 0.5 - oy) / scale
                for px in range(max(0, ox - 1), min(self.w, ox + size + 1)):
                    gx = (px + 0.5 - ox) / scale
                    for item in layers:
                        if item[0] == "fill":
                            _, col, alpha = item
                            d = _prim_fill_sdf(gx, gy, p)
                            cov = _clamp(0.5 - d / aa)
                            if cov > 0.0:
                                self.blend_px(px, py, col[0], col[1], col[2], cov * alpha)
                        else:
                            _, col, alpha, hsw = item
                            d = _prim_stroke_sdf(gx, gy, p) - hsw
                            cov = _clamp(0.5 - d / aa)
                            if cov > 0.0:
                                self.blend_px(px, py, col[0], col[1], col[2], cov * alpha)

    def draw_app_icon(
        self,
        ox: int,
        oy: int,
        size: int,
        grad_top: str,
        grad_bottom: str,
        accent_glow: str,
        layers: Sequence[Prim],
        appearance: str = "standard",
    ) -> None:
        if appearance == "dark":
            gt = _hex_to_rgb(_mix_hex(grad_top, "#0E111A", 0.56))
            gb = _hex_to_rgb(_mix_hex(grad_bottom, "#07090F", 0.68))
            fg_def = (255, 255, 255)
            rim_a = 0.28
        elif appearance == "light":
            gt = _hex_to_rgb(_mix_hex(grad_top, "#F7F9FE", 0.58))
            gb = _hex_to_rgb(_mix_hex(grad_bottom, "#DCE4F5", 0.42))
            fg_def = _hex_to_rgb(_mix_hex(grad_bottom, "#121628", 0.55))
            rim_a = 0.72
        else:
            gt = _hex_to_rgb(grad_top)
            gb = _hex_to_rgb(grad_bottom)
            fg_def = (255, 255, 255)
            rim_a = 0.48
        glow = _hex_to_rgb(accent_glow)

        s = size / 1024.0
        bx, by, bw, bh, br = 72 * s, 72 * s, 880 * s, 880 * s, 212 * s
        # Drop shadow + squircle gradient + sheen + rim
        for py in range(max(0, oy), min(self.h, oy + size + 2)):
            ly = py + 0.5 - oy
            t_v = _clamp((ly - by) / max(bh, 1.0))
            for px in range(max(0, ox), min(self.w, ox + size)):
                lx = px + 0.5 - ox
                # Shadow
                sd = _rrect_sdf(lx, ly - 16 * s, bx, by, bw, bh, br)
                scov = _clamp(0.5 - sd / 1.5)
                if scov > 0.0:
                    self.blend_px(px, py, 4, 6, 18, scov * 0.28)
                # Body
                d = _rrect_sdf(lx, ly, bx, by, bw, bh, br)
                cov = _clamp(0.5 - d)
                if cov > 0.0:
                    t_d = _clamp(((lx - bx) / bw + (ly - by) / bh) * 0.5)
                    r = gt[0] + (gb[0] - gt[0]) * t_d
                    g = gt[1] + (gb[1] - gt[1]) * t_d
                    b = gt[2] + (gb[2] - gt[2]) * t_d
                    # Radial top-left glow
                    gd = math.hypot(lx - (bx + bw * 0.28), ly - (by + bh * 0.18)) / (bw * 0.72)
                    ga = max(0.0, 1.0 - gd) * 0.28
                    r = r * (1.0 - ga) + glow[0] * ga
                    g = g * (1.0 - ga) + glow[1] * ga
                    b = b * (1.0 - ga) + glow[2] * ga
                    # Subtle upper glass sheen
                    if t_v < 0.45:
                        sa = (1.0 - t_v / 0.45) * 0.16
                        r = r * (1.0 - sa) + 255.0 * sa
                        g = g * (1.0 - sa) + 255.0 * sa
                        b = b * (1.0 - sa) + 255.0 * sa
                    self.blend_px(px, py, int(r), int(g), int(b), cov)
                    # Specular inner rim
                    rim_d = abs(d + 8 * s)
                    rcov = _clamp(1.0 - rim_d / max(1.0, 6 * s))
                    if rcov > 0.0:
                        self.blend_px(px, py, 255, 255, 255, rcov * rim_a * (1.0 - t_v * 0.72))

        # Foreground layered symbol mapped 200..824 (624px inner box -> 26px per 24x24 unit)
        sym_sc = (26.0 * s)
        sym_ox = ox + 200.0 * s
        sym_oy = oy + 200.0 * s
        aa = 1.0 / max(sym_sc, 0.01)
        x0 = max(0, int(ox + 120 * s))
        x1 = min(self.w, int(ox + 904 * s))
        y0 = max(0, int(oy + 120 * s))
        y1 = min(self.h, int(oy + 904 * s))
        for p in layers:
            col = _hex_to_rgb(p.color) if p.color else (glow if p.tier == 2 and appearance == "dark" else fg_def)
            sc = _hex_to_rgb(p.stroke_color) if p.stroke_color else col
            is_fill = p.filled or p.no_stroke
            hsw = (23.0 / 26.0) * p.stroke_scale
            for py in range(y0, y1):
                gy = (py + 0.5 - sym_oy) / sym_sc
                gys = (py + 0.5 - (sym_oy + 16 * s)) / sym_sc
                for px in range(x0, x1):
                    gx = (px + 0.5 - sym_ox) / sym_sc
                    if is_fill:
                        ds = _prim_fill_sdf(gx, gys, p)
                        cs = _clamp(0.5 - ds / aa)
                        if cs > 0.0:
                            self.blend_px(px, py, 4, 6, 18, cs * 0.20 * p.opacity)
                        df = _prim_fill_sdf(gx, gy, p)
                        cf = _clamp(0.5 - df / aa)
                        if cf > 0.0:
                            self.blend_px(px, py, col[0], col[1], col[2], cf * p.opacity)
                    else:
                        ds = _prim_stroke_sdf(gx, gys, p) - hsw
                        cs = _clamp(0.5 - ds / aa)
                        if cs > 0.0:
                            self.blend_px(px, py, 4, 6, 18, cs * 0.18 * p.opacity)
                        df = _prim_stroke_sdf(gx, gy, p) - hsw
                        cf = _clamp(0.5 - df / aa)
                        if cf > 0.0:
                            self.blend_px(px, py, sc[0], sc[1], sc[2], cf * p.opacity)

    def draw_text_3x5(self, x: int, y: int, text: str, col: Tuple[int, int, int], scale: int = 1) -> None:
        cx = x
        for ch in text.upper():
            bits = _FONT_3X5.get(ch)
            if bits is not None:
                for ry, row in enumerate(bits):
                    for rx, c in enumerate(row):
                        if c == "#":
                            for sy in range(scale):
                                for sx in range(scale):
                                    self.blend_px(cx + rx * scale + sx, y + ry * scale + sy, col[0], col[1], col[2], 0.88)
            cx += 4 * scale

    def write_png(self, path: str) -> None:
        raw = bytearray()
        stride = self.w * 4
        for y in range(self.h):
            raw.append(0)
            start = y * stride
            raw.extend(self.data[start:start + stride])
        ihdr = struct.pack(">IIBBBBB", self.w, self.h, 8, 6, 0, 0, 0)
        comp = zlib.compress(bytes(raw), level=6)

        def chunk(tag: bytes, payload: bytes) -> bytes:
            return struct.pack(">I", len(payload)) + tag + payload + struct.pack(">I", zlib.crc32(tag + payload) & 0xFFFFFFFF)

        with open(path, "wb") as f:
            f.write(b"\x89PNG\r\n\x1a\n")
            f.write(chunk(b"IHDR", ihdr))
            f.write(chunk(b"IDAT", comp))
            f.write(chunk(b"IEND", b""))


_FONT_3X5 = {
    "A": [" # ", "# #", "###", "# #", "# #"], "B": ["## ", "# #", "## ", "# #", "## "],
    "C": [" ##", "#  ", "#  ", "#  ", " ##"], "D": ["## ", "# #", "# #", "# #", "## "],
    "E": ["###", "#  ", "## ", "#  ", "###"], "F": ["###", "#  ", "## ", "#  ", "#  "],
    "G": [" ##", "#  ", "# #", "# #", " ##"], "H": ["# #", "# #", "###", "# #", "# #"],
    "I": ["###", " # ", " # ", " # ", "###"], "J": ["  #", "  #", "  #", "# #", " # "],
    "K": ["# #", "# #", "## ", "# #", "# #"], "L": ["#  ", "#  ", "#  ", "#  ", "###"],
    "M": ["# #", "###", "###", "# #", "# #"], "N": ["###", "# #", "# #", "# #", "# #"],
    "O": [" # ", "# #", "# #", "# #", " # "], "P": ["## ", "# #", "## ", "#  ", "#  "],
    "Q": [" # ", "# #", "# #", " ##", "  #"], "R": ["## ", "# #", "## ", "# #", "# #"],
    "S": [" ##", "#  ", " # ", "  #", "## "], "T": ["###", " # ", " # ", " # ", " # "],
    "U": ["# #", "# #", "# #", "# #", " ###"[:3]], "V": ["# #", "# #", "# #", "# #", " # "],
    "W": ["# #", "# #", "###", "###", "# #"], "X": ["# #", "# #", " # ", "# #", "# #"],
    "Y": ["# #", "# #", " # ", " # ", " # "], "Z": ["###", "  #", " # ", "#  ", "###"],
    "0": ["###", "# #", "# #", "# #", "###"], "1": [" # ", "## ", " # ", " # ", "###"],
    "2": ["## ", "  #", " # ", "#  ", "###"], "3": ["## ", "  #", " # ", "  #", "## "],
    "4": ["# #", "# #", "###", "  #", "  #"], "5": ["###", "#  ", "## ", "  #", "## "],
    "6": [" ##", "#  ", "###", "# #", "###"], "7": ["###", "  #", " # ", " # ", " # "],
    "8": ["###", "# #", "###", "# #", "###"], "9": ["###", "# #", "###", "  #", "## "],
    "-": ["   ", "   ", "###", "   ", "   "], "_": ["   ", "   ", "   ", "   ", "###"],
    "/": ["  #", "  #", " # ", "#  ", "#  "], ".": ["   ", "   ", "   ", "   ", " # "],
    " ": ["   ", "   ", "   ", "   ", "   "],
}
