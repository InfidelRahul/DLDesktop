#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Automated QA validator for assets/icons/."""

from __future__ import annotations

import hashlib
import json
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ICONS_DIR = ROOT / "assets" / "icons"
KEBAB_RE = re.compile(r"^[a-z0-9]+(-[a-z0-9]+)*\.svg$")
FORBIDDEN_RE = re.compile(r"\b(macos|appkit|golden gate|sf pro|san francisco|finder|spotlight|mission control)\b", re.I)


def _check_svg(path: Path, expected_vb: str) -> tuple[list[str], str]:
    errs = []
    text = path.read_text(encoding="utf-8")
    if not KEBAB_RE.match(path.name):
        errs.append(f"non-kebab filename: {path.name}")
    if FORBIDDEN_RE.search(text):
        errs.append(f"forbidden trademark reference in {path}")
    if "<image" in text.lower():
        errs.append(f"embedded raster <image> disallowed: {path}")
    try:
        root = ET.fromstring(text)
    except ET.ParseError as e:
        return [f"invalid XML {path}: {e}"], ""

    vb = root.attrib.get("viewBox", "")
    if vb != expected_vb:
        errs.append(f"viewBox mismatch {path}: got {vb!r}, expected {expected_vb!r}")

    shapes = [el for el in root.iter() if el.tag.split("}")[-1] in ("path", "line", "rect", "circle", "ellipse", "polyline", "polygon")]
    if not shapes:
        errs.append(f"empty artwork (zero primitives): {path}")

    # Bounds / accidental clipping check for 24x24 glyphs
    if expected_vb == "0 0 24 24":
        for el in shapes:
            tag = el.tag.split("}")[-1]
            nums = []
            if tag == "line":
                nums = [float(el.attrib[k]) for k in ("x1", "y1", "x2", "y2")]
            elif tag == "circle":
                cx, cy, r = float(el.attrib["cx"]), float(el.attrib["cy"]), float(el.attrib["r"])
                nums = [cx - r, cy - r, cx + r, cy + r]
            elif tag == "rect":
                x, y, w, h = float(el.attrib["x"]), float(el.attrib["y"]), float(el.attrib["width"]), float(el.attrib["height"])
                nums = [x, y, x + w, y + h]
            elif tag in ("polyline", "polygon"):
                for pair in el.attrib.get("points", "").split():
                    px, py = pair.split(",")
                    nums.extend([float(px), float(py)])
            if any(v < 0.0 or v > 24.0 for v in nums):
                errs.append(f"clipped outside 24x24 bounds in {path}: {tag} {nums}")

    sha = hashlib.sha256(text.encode("utf-8")).hexdigest()
    return errs, sha


def main() -> int:
    errors: list[str] = []
    glyph_shas: dict[str, str] = {}
    app_shas: dict[str, str] = {}

    glyph_files = sorted((ICONS_DIR / "glyphs").rglob("*.svg"))
    app_files = sorted((ICONS_DIR / "applications").rglob("*.svg"))
    variant_files = sorted((ICONS_DIR / "variants").rglob("*.svg"))

    for f in glyph_files:
        e, sha = _check_svg(f, "0 0 24 24")
        errors.extend(e)
        if sha:
            if sha in glyph_shas:
                errors.append(f"duplicate glyph SVG: {f} == {glyph_shas[sha]}")
            glyph_shas[sha] = str(f.relative_to(ROOT))

    for f in app_files:
        e, sha = _check_svg(f, "0 0 1024 1024")
        errors.extend(e)
        if sha:
            if sha in app_shas:
                errors.append(f"duplicate app SVG: {f} == {app_shas[sha]}")
            app_shas[sha] = str(f.relative_to(ROOT))

    for f in variant_files:
        exp = "0 0 1024 1024" if "app-" in f.parent.name else "0 0 24 24"
        e, _ = _check_svg(f, exp)
        errors.extend(e)

    # Check catalog consistency
    cat_path = ICONS_DIR / "metadata" / "catalog.json"
    cat = json.loads(cat_path.read_text(encoding="utf-8"))
    if len(glyph_files) != cat["glyphCount"]:
        errors.append(f"catalog glyphCount {cat['glyphCount']} != disk {len(glyph_files)}")
    if len(app_files) != cat["appIconCount"]:
        errors.append(f"catalog appIconCount {cat['appIconCount']} != disk {len(app_files)}")

    report = {
        "glyphFiles": len(glyph_files),
        "appFiles": len(app_files),
        "variantFiles": len(variant_files),
        "totalSvgFiles": len(glyph_files) + len(app_files) + len(variant_files),
        "errorCount": len(errors),
        "errors": errors,
        "status": "PASS" if not errors else "FAIL",
    }
    (ICONS_DIR / "metadata" / "validation-report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))
    return 0 if not errors else 1


if __name__ == "__main__":
    raise SystemExit(main())
