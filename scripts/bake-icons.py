#!/usr/bin/env python3
"""Bakes Bootstrap Icons 1.11.3 SVGs (16x16 viewBox <path>) into a crisp
supersampled 64x64 anti-aliased alpha atlas (`DLIA` format) using Cairo.

Usage:
    ./scripts/bake-icons.py <bootstrap-icons-svg-dir> <output.dlia>

Binary format "DLIA" (little-endian):
    header (8 bytes): magic("DLIA"), size(u16 = 64), count(u16)
    blob: count * size * size grayscale alpha bytes (1 byte/pixel)
"""

import math
import os
import re
import struct
import subprocess
import sys
import tempfile

ICON_FILES = [
    "wifi.svg",
    "bluetooth.svg",
    "volume-up-fill.svg",
    "battery-full.svg",
    "battery-charging.svg",
    "bell-fill.svg",
    "sliders.svg",
    "grid-3x3-gap-fill.svg",
    "window-stack.svg",
    "folder-fill.svg",
    "terminal-fill.svg",
    "gear-fill.svg",
    "activity.svg",
    "display.svg",
    "phone.svg",
    "moon-stars-fill.svg",
    "sun-fill.svg",
    "brightness-high-fill.svg",
    "palette-fill.svg",
    "lock-fill.svg",
    "eye-fill.svg",
    "power.svg",
    "search.svg",
    "x.svg",
    "dash.svg",
    "plus.svg",
    "check.svg",
    "chevron-right.svg",
    "shield-check.svg",
    "globe.svg",
    "file-earmark-text-fill.svg",
    "image-fill.svg",
    "music-note-beamed.svg",
    "play-btn-fill.svg",
    "cpu-fill.svg",
    "hdd-fill.svg",
    "house-fill.svg",
    "layers-fill.svg",
]

TOKEN_RE = re.compile(
    r"[MmZzLlHhVvCcSsQqTtAa]|[-+]?(?:\d+\.\d+|\.\d+|\d+)(?:[eE][-+]?\d+)?"
)


def arc_to_beziers(x1, y1, rx, ry, phi_deg, large_arc, sweep, x2, y2):
    if abs(x1 - x2) < 1e-9 and abs(y1 - y2) < 1e-9:
        return []
    rx, ry = abs(rx), abs(ry)
    if rx < 1e-9 or ry < 1e-9:
        return [("L", x2, y2)]
    phi = math.radians(phi_deg % 360.0)
    cos_p, sin_p = math.cos(phi), math.sin(phi)
    dx, dy = (x1 - x2) * 0.5, (y1 - y2) * 0.5
    x1p = cos_p * dx + sin_p * dy
    y1p = -sin_p * dx + cos_p * dy

    lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry)
    if lam > 1.0:
        s = math.sqrt(lam)
        rx *= s
        ry *= s

    rx2, ry2 = rx * rx, ry * ry
    x1p2, y1p2 = x1p * x1p, y1p * y1p
    num = max(0.0, rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2)
    den = rx2 * y1p2 + ry2 * x1p2
    factor = math.sqrt(num / den) if den > 1e-12 else 0.0
    if bool(large_arc) == bool(sweep):
        factor = -factor
    cxp = factor * (rx * y1p / ry)
    cyp = factor * (-ry * x1p / rx)
    cx = cos_p * cxp - sin_p * cyp + (x1 + x2) * 0.5
    cy = sin_p * cxp + cos_p * cyp + (y1 + y2) * 0.5

    def vec_angle(ux, uy, vx, vy):
        dot = ux * vx + uy * vy
        mag = math.hypot(ux, uy) * math.hypot(vx, vy)
        ang = math.acos(max(-1.0, min(1.0, dot / max(mag, 1e-12))))
        return -ang if (ux * vy - uy * vx) < 0 else ang

    theta1 = vec_angle(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry)
    dtheta = vec_angle(
        (x1p - cxp) / rx,
        (y1p - cyp) / ry,
        (-x1p - cxp) / rx,
        (-y1p - cyp) / ry,
    )
    if not sweep and dtheta > 0:
        dtheta -= 2.0 * math.pi
    elif sweep and dtheta < 0:
        dtheta += 2.0 * math.pi

    segs = max(1, int(math.ceil(abs(dtheta) / (math.pi * 0.5))))
    delta = dtheta / segs
    out = []
    t = theta1
    for _ in range(segs):
        t_next = t + delta
        alpha = math.sin(delta) * (math.sqrt(4.0 + 3.0 * math.tan(delta * 0.5) ** 2) - 1.0) / 3.0
        cos_t, sin_t = math.cos(t), math.sin(t)
        cos_n, sin_n = math.cos(t_next), math.sin(t_next)

        def pt(ct, st):
            return (
                cx + cos_p * rx * ct - sin_p * ry * st,
                cy + sin_p * rx * ct + cos_p * ry * st,
            )

        def deriv(ct, st):
            return (
                -cos_p * rx * st - sin_p * ry * ct,
                -sin_p * rx * st + cos_p * ry * ct,
            )

        p1 = pt(cos_t, sin_t)
        d1 = deriv(cos_t, sin_t)
        p2 = pt(cos_n, sin_n)
        d2 = deriv(cos_n, sin_n)
        out.append((
            "C",
            p1[0] + alpha * d1[0],
            p1[1] + alpha * d1[1],
            p2[0] - alpha * d2[0],
            p2[1] - alpha * d2[1],
            p2[0],
            p2[1],
        ))
        t = t_next
    return out


def svg_path_to_cairo(d):
    tokens = TOKEN_RE.findall(d)
    i = 0
    cmd = ""
    cx = cy = sx = sy = 0.0
    prev_ctrl = None
    prev_cmd = ""
    ops = []

    def next_f():
        nonlocal i
        v = float(tokens[i])
        i += 1
        return v

    def is_num():
        return i < len(tokens) and not tokens[i].isalpha()

    while i < len(tokens):
        if tokens[i].isalpha():
            cmd = tokens[i]
            i += 1
        rel = cmd.islower()
        uc = cmd.upper()
        if uc == "M":
            x, y = next_f(), next_f()
            if rel:
                x, y = cx + x, cy + y
            ops.append(("M", x, y))
            cx, cy, sx, sy = x, y, x, y
            prev_ctrl = None
            cmd = "l" if rel else "L"
        elif uc == "L":
            while is_num():
                x, y = next_f(), next_f()
                if rel:
                    x, y = cx + x, cy + y
                ops.append(("L", x, y))
                cx, cy = x, y
                prev_ctrl = None
        elif uc == "H":
            while is_num():
                x = next_f()
                if rel:
                    x += cx
                ops.append(("L", x, cy))
                cx = x
                prev_ctrl = None
        elif uc == "V":
            while is_num():
                y = next_f()
                if rel:
                    y += cy
                ops.append(("L", cx, y))
                cy = y
                prev_ctrl = None
        elif uc == "C":
            while is_num():
                x1, y1, x2, y2, x, y = [next_f() for _ in range(6)]
                if rel:
                    x1, y1 = cx + x1, cy + y1
                    x2, y2 = cx + x2, cy + y2
                    x, y = cx + x, cy + y
                ops.append(("C", x1, y1, x2, y2, x, y))
                prev_ctrl = (x2, y2)
                cx, cy = x, y
        elif uc == "S":
            while is_num():
                x2, y2, x, y = [next_f() for _ in range(4)]
                if rel:
                    x2, y2 = cx + x2, cy + y2
                    x, y = cx + x, cy + y
                if prev_cmd in ("C", "S", "c", "s") and prev_ctrl is not None:
                    x1, y1 = 2 * cx - prev_ctrl[0], 2 * cy - prev_ctrl[1]
                else:
                    x1, y1 = cx, cy
                ops.append(("C", x1, y1, x2, y2, x, y))
                prev_ctrl = (x2, y2)
                cx, cy = x, y
                prev_cmd = cmd
        elif uc == "Q":
            while is_num():
                qx, qy, x, y = [next_f() for _ in range(4)]
                if rel:
                    qx, qy = cx + qx, cy + qy
                    x, y = cx + x, cy + y
                c1x = cx + (2.0 / 3.0) * (qx - cx)
                c1y = cy + (2.0 / 3.0) * (qy - cy)
                c2x = x + (2.0 / 3.0) * (qx - x)
                c2y = y + (2.0 / 3.0) * (qy - y)
                ops.append(("C", c1x, c1y, c2x, c2y, x, y))
                prev_ctrl = (qx, qy)
                cx, cy = x, y
        elif uc == "T":
            while is_num():
                x, y = next_f(), next_f()
                if rel:
                    x, y = cx + x, cy + y
                if prev_cmd in ("Q", "T", "q", "t") and prev_ctrl is not None:
                    qx, qy = 2 * cx - prev_ctrl[0], 2 * cy - prev_ctrl[1]
                else:
                    qx, qy = cx, cy
                c1x = cx + (2.0 / 3.0) * (qx - cx)
                c1y = cy + (2.0 / 3.0) * (qy - cy)
                c2x = x + (2.0 / 3.0) * (qx - x)
                c2y = y + (2.0 / 3.0) * (qy - y)
                ops.append(("C", c1x, c1y, c2x, c2y, x, y))
                prev_ctrl = (qx, qy)
                cx, cy = x, y
                prev_cmd = cmd
        elif uc == "A":
            while is_num():
                rx, ry, rot, large_f, sweep_f, x, y = [next_f() for _ in range(7)]
                if rel:
                    x, y = cx + x, cy + y
                for seg in arc_to_beziers(cx, cy, rx, ry, rot, int(round(large_f)), int(round(sweep_f)), x, y):
                    ops.append(seg)
                cx, cy = x, y
                prev_ctrl = None
        elif uc == "Z":
            ops.append(("Z",))
            cx, cy = sx, sy
            prev_ctrl = None
        else:
            raise ValueError(f"Unsupported SVG path cmd: {cmd}")
        prev_cmd = cmd
    return ops


def main():
    if len(sys.argv) != 3:
        sys.exit(f"Usage: {sys.argv[0]} <icons-dir> <out.dlia>")
    icons_dir, out_path = sys.argv[1], sys.argv[2]
    size = 64
    scale = 4  # 256x256 supersampled -> box-downsample to 64x64
    hi = size * scale

    lines = [
        "#include <cairo/cairo.h>",
        "#include <stdint.h>",
        "#include <stdio.h>",
        "#include <stdlib.h>",
        "#include <string.h>",
        f"#define SIZE {size}",
        f"#define HI {hi}",
        f"#define COUNT {len(ICON_FILES)}",
        "static void emit_icon(cairo_t *cr, int idx, FILE *fp) {",
        "  cairo_save(cr);",
        "  cairo_set_operator(cr, CAIRO_OPERATOR_CLEAR);",
        "  cairo_paint(cr);",
        "  cairo_set_operator(cr, CAIRO_OPERATOR_OVER);",
        "  cairo_set_source_rgba(cr, 1, 1, 1, 1);",
        "  cairo_scale(cr, HI / 16.0, HI / 16.0);",
        "  switch (idx) {",
    ]
    for idx, fname in enumerate(ICON_FILES):
        svg_path = os.path.join(icons_dir, fname)
        txt = open(svg_path, "r", encoding="utf-8").read()
        paths = re.findall(r'<path\b([^>]*)/?>', txt)
        lines.append(f"    case {idx}: {{ /* {fname} */")
        for attrs in paths:
            dm = re.search(r'\bd="([^"]+)"', attrs)
            if not dm:
                continue
            eo = 'fill-rule="evenodd"' in attrs
            lines.append(
                f"      cairo_set_fill_rule(cr, {'CAIRO_FILL_RULE_EVEN_ODD' if eo else 'CAIRO_FILL_RULE_WINDING'});"
            )
            lines.append("      cairo_new_path(cr);")
            for op in svg_path_to_cairo(dm.group(1)):
                k = op[0]
                if k == "M":
                    lines.append(f"      cairo_move_to(cr, {op[1]:.5f}, {op[2]:.5f});")
                elif k == "L":
                    lines.append(f"      cairo_line_to(cr, {op[1]:.5f}, {op[2]:.5f});")
                elif k == "C":
                    lines.append(
                        f"      cairo_curve_to(cr, {op[1]:.5f}, {op[2]:.5f}, {op[3]:.5f}, {op[4]:.5f}, {op[5]:.5f}, {op[6]:.5f});"
                    )
                elif k == "Z":
                    lines.append("      cairo_close_path(cr);")
            lines.append("      cairo_fill(cr);")
        lines.append("      break; }")
    lines += [
        "  }",
        "  cairo_restore(cr);",
        "  cairo_surface_t *surf = cairo_get_target(cr);",
        "  cairo_surface_flush(surf);",
        "  const uint8_t *src = cairo_image_surface_get_data(surf);",
        "  int stride = cairo_image_surface_get_stride(surf);",
        "  uint8_t out[SIZE * SIZE];",
        "  for (int y = 0; y < SIZE; y++) {",
        "    for (int x = 0; x < SIZE; x++) {",
        "      unsigned int sum = 0;",
        f"      for (int sy = 0; sy < {scale}; sy++)",
        f"        for (int sx = 0; sx < {scale}; sx++)",
        f"          sum += src[(y * {scale} + sy) * stride + (x * {scale} + sx)];",
        f"      out[y * SIZE + x] = (uint8_t)((sum + {(scale*scale)//2}) / {scale*scale});",
        "    }",
        "  }",
        "  fwrite(out, 1, sizeof(out), fp);",
        "}",
        "int main(int argc, char **argv) {",
        "  FILE *fp = fopen(argv[1], \"wb\");",
        "  if (!fp) return 1;",
        "  uint8_t hdr[8] = {'D','L','I','A', SIZE & 0xFF, SIZE >> 8, COUNT & 0xFF, COUNT >> 8};",
        "  fwrite(hdr, 1, 8, fp);",
        "  cairo_surface_t *surf = cairo_image_surface_create(CAIRO_FORMAT_A8, HI, HI);",
        "  cairo_t *cr = cairo_create(surf);",
        "  cairo_set_antialias(cr, CAIRO_ANTIALIAS_BEST);",
        "  for (int i = 0; i < COUNT; i++) emit_icon(cr, i, fp);",
        "  cairo_destroy(cr);",
        "  cairo_surface_destroy(surf);",
        "  fclose(fp);",
        "  printf(\"Baked %d icons at %dx%d (total %zu bytes)\\n\", COUNT, SIZE, SIZE, (size_t)8 + (size_t)COUNT * SIZE * SIZE);",
        "  return 0;",
        "}",
    ]

    with tempfile.TemporaryDirectory() as tmp:
        c_path = os.path.join(tmp, "bake_icons.c")
        bin_path = os.path.join(tmp, "bake_icons")
        open(c_path, "w").write("\n".join(lines) + "\n")
        prefix = os.environ.get("PREFIX", "/data/data/com.termux/files/usr")
        cc = os.environ.get("CC", "clang")
        subprocess.check_call([
            cc, "-O2", f"-I{prefix}/include", c_path, f"-L{prefix}/lib", "-lcairo", "-lm", "-o", bin_path
        ])
        os.makedirs(os.path.dirname(os.path.abspath(out_path)), exist_ok=True)
        subprocess.check_call([bin_path, out_path])


if __name__ == "__main__":
    main()
