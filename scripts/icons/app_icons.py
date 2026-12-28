# SPDX-License-Identifier: MIT OR Apache-2.0
"""Batch 09: All 40 original layered 1024x1024 DLDesktop application icons.

Each entry: (category, kebab_name, label, grad_top, grad_bottom, accent_glow, layers)
Coordinates inside `layers` map cleanly from 24x24 design units into the
1024x1024 safe box (200..824, scale 26.0) with grounded offset shadows and
Horizon Glass specular rim bezels.
"""

from .svg_core import Prim, arc, circle, dot, ellipse, line, poly, polygon, rect


def _c(p: Prim, color: str, opacity: float = 1.0) -> Prim:
    return Prim(
        p.kind, p.args, tier=p.tier, filled=p.filled, stroke_scale=p.stroke_scale,
        color=color, stroke_color=color, opacity=opacity, no_stroke=p.no_stroke,
    )


def get_app_icons():
    a = []

    def add(cat, name, label, top, bot, glow, layers):
        a.append((cat, name, label, top, bot, glow, layers))

    # ---- SYSTEM (11) ----
    add("system", "dldesktop", "DLDesktop", "#1E6BFF", "#0A2B7A", "#66D9FF", [
        _c(rect(3, 4.5, 18, 12.5, 3, filled=True), "#FFFFFF", 0.24),
        _c(rect(4.2, 5.7, 15.6, 10.1, 2.2, filled=True), "#163F9E", 0.85),
        _c(arc(12, 11.2, 4.2, 200, 355, sw=1.45), "#8CE8FF"),
        _c(polygon([(6.8, 13.8), (12, 9.2), (17.2, 13.8)], filled=True), "#FFFFFF", 0.92),
        _c(rect(8.5, 18.2, 7, 1.8, 0.9, filled=True), "#D7ECFF", 0.9),
    ])
    add("system", "droidlinux", "DroidLinux", "#15C28E", "#0C4E6E", "#7FFFD4", [
        _c(polygon([(12, 2.5), (20, 7.2), (20, 16.8), (12, 21.5), (4, 16.8), (4, 7.2)], filled=True), "#FFFFFF", 0.22),
        _c(polygon([(12, 4.2), (18.5, 8), (12, 11.8), (5.5, 8)], filled=True), "#B8FFE8", 0.92),
        _c(polygon([(5.5, 8), (12, 11.8), (12, 19.6), (5.5, 15.8)], filled=True), "#FFFFFF", 0.88),
        _c(polygon([(12, 11.8), (18.5, 8), (18.5, 15.8), (12, 19.6)], filled=True), "#0A3A52", 0.72),
        _c(poly([(13.8, 12.6), (16.4, 14), (13.8, 15.4)], sw=1.0), "#7FFFD4"),
    ])
    add("system", "files", "Files", "#4FA6FF", "#1657D8", "#9BD4FF", [
        _c(polygon([(2.5, 6), (9, 6), (11.2, 8.5), (21.5, 8.5), (21.5, 19.5), (2.5, 19.5)], filled=True), "#1144AC", 0.85),
        _c(rect(2.5, 9.8, 19, 9.7, 2.2, filled=True), "#FFFFFF", 0.95),
        _c(rect(4.2, 11.5, 15.6, 2.4, 1.0, filled=True), "#D3E7FF", 0.9),
        _c(line(8.8, 15.8, 15.2, 15.8, sw=1.1), "#2E7BFF"),
    ])
    add("system", "terminal", "Terminal", "#2B3140", "#12151E", "#38E092", [
        _c(rect(2.5, 4, 19, 16, 3, filled=True), "#0B0E14", 0.88),
        _c(rect(2.5, 4, 19, 3.8, 2.0, filled=True), "#323A4D", 0.9),
        _c(rect(4.6, 5.1, 2.0, 1.6, 0.5, filled=True), "#64748B"),
        _c(rect(7.3, 5.1, 2.0, 1.6, 0.5, filled=True), "#38BDF8"),
        _c(rect(10.0, 5.1, 2.0, 1.6, 0.5, filled=True), "#38E092"),
        _c(poly([(6.2, 10.5), (10.2, 13.2), (6.2, 15.9)], sw=1.45), "#38E092"),
        _c(line(12.2, 16, 17.5, 16, sw=1.35), "#E8EEF7"),
    ])
    add("system", "settings", "Settings", "#8A96AB", "#424B5C", "#D0DCED", [
        _c(circle(12, 12, 7.6, filled=True), "#E8EDF5", 0.25),
        _c(circle(12, 12, 6.2, sw=1.8), "#FFFFFF"),
        _c(circle(12, 12, 2.6, filled=True), "#3E4A60", 0.95),
        _c(line(12, 2.2, 12, 5.0, sw=1.6), "#FFFFFF"),
        _c(line(12, 19.0, 12, 21.8, sw=1.6), "#FFFFFF"),
        _c(line(2.2, 12, 5.0, 12, sw=1.6), "#FFFFFF"),
        _c(line(19.0, 12, 21.8, 12, sw=1.6), "#FFFFFF"),
        _c(line(5.1, 5.1, 7.1, 7.1, sw=1.5), "#E2E9F4"),
        _c(line(16.9, 16.9, 18.9, 18.9, sw=1.5), "#E2E9F4"),
        _c(line(18.9, 5.1, 16.9, 7.1, sw=1.5), "#E2E9F4"),
        _c(line(7.1, 16.9, 5.1, 18.9, sw=1.5), "#E2E9F4"),
    ])
    add("system", "system-monitor", "System Monitor", "#1C2E3F", "#0D1824", "#2CE59B", [
        _c(rect(2.5, 4, 19, 16, 3, filled=True), "#0A141E", 0.85),
        _c(line(4.5, 16, 19.5, 16, sw=0.5), "#2E4E68"),
        _c(line(4.5, 11.5, 19.5, 11.5, sw=0.5), "#2E4E68"),
        _c(line(4.5, 7, 19.5, 7, sw=0.5), "#2E4E68"),
        _c(poly([(4, 13.5), (7.5, 13.5), (9.8, 6.8), (13.6, 16.8), (16.2, 11.5), (20, 11.5)], sw=1.55), "#2CE59B"),
    ])
    add("system", "software-center", "Software Center", "#3DA5FF", "#6956FF", "#B8B0FF", [
        _c(polygon([(5.2, 8.5), (18.8, 8.5), (20.2, 20.2), (3.8, 20.2)], filled=True), "#FFFFFF", 0.94),
        _c(arc(12, 8.5, 3.8, 180, 360, sw=1.5), "#FFFFFF"),
        _c(polygon([(12, 11.2), (15.5, 13.2), (15.5, 17), (12, 19), (8.5, 17), (8.5, 13.2)], filled=True), "#5568FF", 0.95),
    ])
    add("system", "app-launcher", "App Launcher", "#4A78FF", "#8842FF", "#D5B5FF", [
        _c(rect(3.5, 3.5, 5, 5, 1.4, filled=True), "#FFFFFF"),
        _c(rect(9.5, 3.5, 5, 5, 1.4, filled=True), "#FFD166"),
        _c(rect(15.5, 3.5, 5, 5, 1.4, filled=True), "#64DFDF"),
        _c(rect(3.5, 9.5, 5, 5, 1.4, filled=True), "#FF758F"),
        _c(rect(9.5, 9.5, 5, 5, 1.4, filled=True), "#FFFFFF"),
        _c(rect(15.5, 9.5, 5, 5, 1.4, filled=True), "#80ED99"),
        _c(rect(3.5, 15.5, 5, 5, 1.4, filled=True), "#9BD4FF"),
        _c(rect(9.5, 15.5, 5, 5, 1.4, filled=True), "#F7A1C4"),
        _c(rect(15.5, 15.5, 5, 5, 1.4, filled=True), "#FFFFFF"),
    ])
    add("system", "about-dldesktop", "About DLDesktop", "#2380FF", "#0E3C99", "#8FE1FF", [
        _c(circle(12, 12, 8.8, filled=True), "#FFFFFF", 0.22),
        _c(circle(12, 12, 7.6, sw=1.3), "#FFFFFF"),
        _c(dot(12, 7.6, 1.35), "#FFFFFF"),
        _c(line(12, 11, 12, 16.8, sw=1.8), "#FFFFFF"),
    ])
    add("system", "help-center", "Help Center", "#36BFFA", "#026AA2", "#A5E9FF", [
        _c(circle(12, 12, 8.8, filled=True), "#FFFFFF", 0.94),
        _c(arc(12, 9.2, 2.8, 195, 25, sw=1.6), "#026AA2"),
        _c(line(14.2, 10.6, 12, 13, sw=1.6), "#026AA2"),
        _c(dot(12, 16.8, 1.3), "#026AA2"),
    ])
    add("system", "display-manager", "Display Manager", "#3B9EFF", "#1D4ED8", "#A5D8FF", [
        _c(rect(2.5, 4, 19, 12.8, 2.5, filled=True), "#FFFFFF", 0.95),
        _c(rect(4.2, 5.7, 15.6, 9.4, 1.5, filled=True), "#1D4ED8", 0.85),
        _c(arc(12, 10.4, 3.0, 0, 360, sw=1.1), "#99F6E4"),
        _c(rect(8.2, 18.2, 7.6, 2, 1, filled=True), "#DCEBFF"),
    ])

    # ---- PRODUCTIVITY (9) ----
    add("productivity", "browser", "Browser", "#1FA2FF", "#1258DC", "#84EAFF", [
        _c(circle(12, 12, 8.6, filled=True), "#FFFFFF", 0.92),
        _c(circle(12, 12, 6.8, filled=True), "#1A73E8", 0.88),
        _c(polygon([(12, 5.8), (14.4, 12), (12, 18.2), (9.6, 12)], filled=True), "#FFFFFF", 0.96),
        _c(polygon([(12, 5.8), (14.4, 12), (12, 12)], filled=True), "#FF5E57", 0.96),
    ])
    add("productivity", "text-editor", "Text Editor", "#FBBF24", "#D97706", "#FEF08A", [
        _c(polygon([(5, 2.8), (15.2, 2.8), (19.2, 6.8), (19.2, 21.2), (5, 21.2)], filled=True), "#FFFFFF", 0.96),
        _c(polygon([(15.2, 2.8), (15.2, 6.8), (19.2, 6.8)], filled=True), "#FDE68A", 0.96),
        _c(line(8, 10.5, 16, 10.5, sw=1.1), "#D97706"),
        _c(line(8, 14, 16, 14, sw=1.1), "#F59E0B"),
        _c(line(8, 17.5, 13.5, 17.5, sw=1.1), "#F59E0B"),
    ])
    add("productivity", "calculator", "Calculator", "#383F4E", "#191D26", "#FF9F0A", [
        _c(rect(4.2, 2.8, 15.6, 18.4, 3, filled=True), "#141821", 0.86),
        _c(rect(6.2, 4.8, 11.6, 4.2, 1.2, filled=True), "#394257", 0.95),
        _c(circle(7.8, 12, 1.45, filled=True), "#9AA4B8"),
        _c(circle(12, 12, 1.45, filled=True), "#9AA4B8"),
        _c(circle(16.2, 12, 1.45, filled=True), "#FF9F0A"),
        _c(circle(7.8, 16.5, 1.45, filled=True), "#9AA4B8"),
        _c(circle(12, 16.5, 1.45, filled=True), "#9AA4B8"),
        _c(circle(16.2, 16.5, 1.45, filled=True), "#FF9F0A"),
    ])
    add("productivity", "calendar", "Calendar", "#FFFFFF", "#E6ECF5", "#FF5E57", [
        _c(rect(3.5, 4, 17, 16.5, 3, filled=True), "#FFFFFF", 0.96),
        _c(rect(3.5, 4, 17, 5.2, 2.2, filled=True), "#EF4444", 0.98),
        _c(line(8, 2.5, 8, 5.6, sw=1.2), "#FFFFFF"),
        _c(line(16, 2.5, 16, 5.6, sw=1.2), "#FFFFFF"),
        _c(rect(7.2, 11.5, 3.8, 3.2, 0.8, filled=True), "#EF4444"),
        _c(rect(13, 11.5, 3.8, 3.2, 0.8, filled=True), "#CBD5E1"),
        _c(rect(7.2, 16, 3.8, 2.6, 0.8, filled=True), "#CBD5E1"),
        _c(rect(13, 16, 3.8, 2.6, 0.8, filled=True), "#CBD5E1"),
    ])
    add("productivity", "clock", "Clock", "#1F2937", "#0B0F19", "#FDE047", [
        _c(circle(12, 12, 8.8, filled=True), "#FFFFFF", 0.96),
        _c(circle(12, 12, 7.6, filled=True), "#111827", 0.96),
        _c(line(12, 12, 12, 6.8, sw=1.35), "#FFFFFF"),
        _c(line(12, 12, 16.2, 13.8, sw=1.25), "#FFFFFF"),
        _c(line(12, 12, 8.2, 16.2, sw=0.65), "#FF9F0A"),
        _c(dot(12, 12, 1.0), "#FF9F0A"),
    ])
    add("productivity", "notes", "Notes", "#FFE066", "#F59E0B", "#FFF3B0", [
        _c(rect(4, 3, 16, 18, 2.8, filled=True), "#FFFFFF", 0.96),
        _c(rect(4, 3, 16, 4.5, 2.0, filled=True), "#F59E0B", 0.96),
        _c(line(7.2, 10.8, 16.8, 10.8, sw=1.0), "#CBD5E1"),
        _c(line(7.2, 14.2, 16.8, 14.2, sw=1.0), "#CBD5E1"),
        _c(line(7.2, 17.6, 13.2, 17.6, sw=1.0), "#CBD5E1"),
    ])
    add("productivity", "contacts", "Contacts", "#8E9AAF", "#57627A", "#D8E2F2", [
        _c(rect(4.2, 3, 15.6, 18, 3, filled=True), "#FFFFFF", 0.92),
        _c(circle(12, 9.6, 3.3, filled=True), "#4F6280"),
        _c(arc(12, 19.2, 5.6, 196, 344, sw=2.1), "#4F6280"),
    ])
    add("productivity", "mail", "Mail", "#3B9EFF", "#1D4ED8", "#9BD4FF", [
        _c(rect(3, 5.5, 18, 13, 2.6, filled=True), "#FFFFFF", 0.96),
        _c(poly([(4, 6.8), (12, 13.2), (20, 6.8)], sw=1.3), "#1D4ED8"),
    ])
    add("productivity", "document-viewer", "Document Viewer", "#64748B", "#334155", "#CBD5E1", [
        _c(polygon([(5, 2.8), (14.8, 2.8), (19, 7), (19, 21.2), (5, 21.2)], filled=True), "#FFFFFF", 0.96),
        _c(line(8, 10.2, 15.8, 10.2, sw=1.0), "#475569"),
        _c(line(8, 13.6, 15.8, 13.6, sw=1.0), "#94A3B8"),
        _c(line(8, 17, 13, 17, sw=1.0), "#94A3B8"),
    ])

    # ---- DEVELOPMENT (4) ----
    add("development", "code-editor", "Code Editor", "#0EA5E9", "#1E3A8A", "#7DD3FC", [
        _c(rect(3, 4, 18, 16, 3, filled=True), "#0F172A", 0.86),
        _c(poly([(8.8, 8.2), (5.5, 12), (8.8, 15.8)], sw=1.45), "#38BDF8"),
        _c(poly([(15.2, 8.2), (18.5, 12), (15.2, 15.8)], sw=1.45), "#38BDF8"),
        _c(line(13.2, 7.2, 10.8, 16.8, sw=1.35), "#FDE047"),
    ])
    add("development", "developer-tools", "Developer Tools", "#6366F1", "#312E81", "#C4B5FD", [
        _c(polygon([(14.2, 3.8), (20.2, 9.8), (16.5, 13.5), (10.5, 7.5)], filled=True), "#FFFFFF", 0.95),
        _c(line(12.2, 11.8, 5, 19, sw=1.9), "#E0E7FF"),
        _c(circle(5, 19, 1.8, filled=True), "#A5B4FC"),
    ])
    add("development", "package-manager", "Package Manager", "#D97706", "#92400E", "#FDE68A", [
        _c(polygon([(12, 2.8), (20, 7.4), (20, 16.6), (12, 21.2), (4, 16.6), (4, 7.4)], filled=True), "#FFFFFF", 0.92),
        _c(polygon([(12, 2.8), (20, 7.4), (12, 11.8), (4, 7.4)], filled=True), "#FEF3C7", 0.95),
        _c(line(12, 11.8, 12, 21.2, sw=1.2), "#B45309"),
        _c(line(8, 5.1, 16, 9.6, sw=1.2), "#D97706"),
    ])
    add("development", "pdf-viewer", "PDF Viewer", "#EF4444", "#991B1B", "#FCA5A5", [
        _c(polygon([(5, 2.8), (14.8, 2.8), (19, 7), (19, 21.2), (5, 21.2)], filled=True), "#FFFFFF", 0.96),
        _c(rect(7.2, 10.8, 9.6, 5.8, 1.4, filled=True), "#DC2626"),
        _c(line(9.2, 13.7, 14.8, 13.7, sw=1.1), "#FFFFFF"),
    ])

    # ---- MEDIA (6) ----
    add("media", "camera", "Camera", "#4B5563", "#1F2937", "#9CA3AF", [
        _c(polygon([(3, 7.5), (7.5, 7.5), (9.2, 4.5), (14.8, 4.5), (16.5, 7.5), (21, 7.5), (21, 19.2), (3, 19.2)], filled=True), "#FFFFFF", 0.94),
        _c(circle(12, 13.2, 4.3, filled=True), "#1E293B", 0.95),
        _c(circle(12, 13.2, 2.6, filled=True), "#38BDF8", 0.92),
        _c(dot(10.8, 12, 0.8), "#FFFFFF"),
    ])
    add("media", "photos", "Photos", "#FF758F", "#4FACFE", "#FFE29F", [
        _c(circle(12, 7.2, 3.6, filled=True), "#FFBE0B", 0.92),
        _c(circle(16.8, 12, 3.6, filled=True), "#3A86FF", 0.88),
        _c(circle(12, 16.8, 3.6, filled=True), "#FF006E", 0.88),
        _c(circle(7.2, 12, 3.6, filled=True), "#06D6A0", 0.88),
        _c(circle(12, 12, 1.9, filled=True), "#FFFFFF", 0.95),
    ])
    add("media", "gallery", "Gallery", "#14B8A6", "#0F766E", "#99F6E4", [
        _c(rect(3, 4.5, 18, 15, 2.8, filled=True), "#FFFFFF", 0.95),
        _c(dot(8.2, 9.2, 1.7), "#F59E0B"),
        _c(polygon([(4.5, 18), (9.8, 11.8), (13.4, 15.8), (16.4, 12.6), (19.5, 18)], filled=True), "#0F766E", 0.95),
    ])
    add("media", "video-player", "Video Player", "#9333EA", "#4C1D95", "#E9D5FF", [
        _c(rect(3, 5, 18, 14, 3, filled=True), "#FFFFFF", 0.22),
        _c(polygon([(9.2, 7.6), (17.2, 12), (9.2, 16.4)], filled=True), "#FFFFFF", 0.96),
    ])
    add("media", "music-player", "Music Player", "#F43F5E", "#BE123C", "#FDA4AF", [
        _c(line(9.5, 16.5, 9.5, 5.5, sw=1.7), "#FFFFFF"),
        _c(line(18.5, 14.5, 18.5, 4, sw=1.7), "#FFFFFF"),
        _c(line(9.5, 5.5, 18.5, 4, sw=2.1), "#FFFFFF"),
        _c(circle(7.2, 17, 2.8, filled=True), "#FFFFFF"),
        _c(circle(16.2, 15, 2.8, filled=True), "#FFFFFF"),
    ])
    add("media", "image-viewer", "Image Viewer", "#2563EB", "#06B6D4", "#A5F3FC", [
        _c(rect(3, 4.5, 18, 15, 2.6, filled=True), "#FFFFFF", 0.96),
        _c(dot(8.2, 9.2, 1.5), "#FACC15"),
        _c(polygon([(4.5, 18), (9.5, 12.2), (13.5, 16.2), (16.5, 13.5), (19.5, 18)], filled=True), "#2563EB", 0.92),
    ])

    # ---- UTILITIES (10) ----
    add("utilities", "archive-manager", "Archive Manager", "#B45309", "#78350F", "#FCD34D", [
        _c(rect(3.5, 4, 17, 16.5, 2.8, filled=True), "#FFFFFF", 0.94),
        _c(rect(10.2, 4, 3.6, 11.2, 0.6, filled=True), "#92400E", 0.85),
        _c(rect(9.4, 13.2, 5.2, 4.2, 1.2, filled=True), "#F59E0B", 0.98),
    ])
    add("utilities", "task-manager", "Task Manager", "#059669", "#064E3B", "#6EE7B7", [
        _c(rect(3, 4, 18, 16, 2.8, filled=True), "#FFFFFF", 0.22),
        _c(rect(5.5, 11.5, 3, 6.2, 0.9, filled=True), "#6EE7B7"),
        _c(rect(10.5, 7, 3, 10.7, 0.9, filled=True), "#FFFFFF"),
        _c(rect(15.5, 9.5, 3, 8.2, 0.9, filled=True), "#A7F3D0"),
    ])
    add("utilities", "disk-utility", "Disk Utility", "#94A3B8", "#475569", "#E2E8F0", [
        _c(rect(4.5, 3, 15, 18, 3, filled=True), "#FFFFFF", 0.96),
        _c(circle(12, 10.2, 4.4, filled=True), "#64748B", 0.95),
        _c(circle(12, 10.2, 1.6, filled=True), "#FFFFFF", 0.95),
        _c(line(8, 17.5, 16, 17.5, sw=1.1), "#3B82F6"),
    ])
    add("utilities", "network-manager", "Network Manager", "#0284C7", "#1E40AF", "#7DD3FC", [
        _c(arc(12, 18, 12.5, 224, 316, sw=1.8), "#FFFFFF"),
        _c(arc(12, 18, 8.2, 224, 316, sw=1.8), "#CBEBFF"),
        _c(arc(12, 18, 4.2, 222, 318, sw=1.8), "#FFFFFF"),
        _c(dot(12, 17.8, 1.6), "#FFFFFF"),
    ])
    add("utilities", "bluetooth-manager", "Bluetooth Manager", "#2563EB", "#1E3A8A", "#93C5FD", [
        _c(poly([(7.2, 7.2), (16.5, 16), (12, 20.5), (12, 3.5), (16.5, 8), (7.2, 16.8)], sw=1.9), "#FFFFFF"),
    ])
    add("utilities", "audio-manager", "Audio Manager", "#EC4899", "#9D174D", "#FBCFE8", [
        _c(polygon([(3.8, 9), (8, 9), (13, 4.8), (13, 19.2), (8, 15), (3.8, 15)], filled=True), "#FFFFFF"),
        _c(arc(14.5, 12, 3.6, 305, 55, sw=1.5), "#FBCFE8"),
        _c(arc(14.5, 12, 6.6, 310, 50, sw=1.5), "#FFFFFF"),
    ])
    add("utilities", "power-manager", "Power Manager", "#22C55E", "#15803D", "#BBF7D0", [
        _c(rect(2.8, 7, 16.2, 10, 2.5, sw=1.6), "#FFFFFF"),
        _c(rect(19.6, 10, 1.8, 4, 0.7, filled=True), "#FFFFFF"),
        _c(polygon([(11.5, 8.2), (8.2, 12.6), (11, 12.6), (9.8, 16.2), (14, 11.4), (11, 11.4)], filled=True), "#FEF08A"),
    ])
    add("utilities", "screenshot", "Screenshot", "#38BDF8", "#6366F1", "#BAE6FD", [
        _c(poly([(4, 8.5), (4, 4.5), (8, 4.5)], sw=1.7), "#FFFFFF"),
        _c(poly([(16, 4.5), (20, 4.5), (20, 8.5)], sw=1.7), "#FFFFFF"),
        _c(poly([(20, 15.5), (20, 19.5), (16, 19.5)], sw=1.7), "#FFFFFF"),
        _c(poly([(8, 19.5), (4, 19.5), (4, 15.5)], sw=1.7), "#FFFFFF"),
        _c(circle(12, 12, 3.4, filled=True), "#FFFFFF"),
    ])
    add("utilities", "screen-recorder", "Screen Recorder", "#EF4444", "#7F1D1D", "#FECACA", [
        _c(rect(3, 5, 18, 14, 3, filled=True), "#FFFFFF", 0.24),
        _c(circle(12, 12, 5.2, sw=1.4), "#FFFFFF"),
        _c(circle(12, 12, 2.9, filled=True), "#FFFFFF"),
    ])
    add("utilities", "clipboard-manager", "Clipboard Manager", "#8B5CF6", "#5B21B6", "#DDD6FE", [
        _c(rect(5, 5.5, 14, 15.5, 2.6, filled=True), "#FFFFFF", 0.96),
        _c(rect(8.5, 2.8, 7, 4, 1.4, filled=True), "#C4B5FD", 0.98),
        _c(line(8.2, 11.5, 15.8, 11.5, sw=1.1), "#6D28D9"),
        _c(line(8.2, 15, 14, 15, sw=1.1), "#8B5CF6"),
    ])

    return a
