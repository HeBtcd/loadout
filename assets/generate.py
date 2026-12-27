#!/usr/bin/env python3
"""Generate pure-SVG logo, hero banners, and social previews for loadout.

Pure Python 3 standard library; no external runtime dependencies.
"""

from __future__ import annotations

import argparse
import math
import sys
from pathlib import Path

OUT_DIR = Path(__file__).resolve().parent
S3 = math.sqrt(3.0) / 2.0

# Exact Apple continuous squircle path (256x256 G2 superellipse).
TILE_D = (
    "M85.605,0L170.395,0C195.044,0 207.369,0 220.636,4.195C235.122,9.467 246.533,20.878 251.805,35.364"
    "C256,48.631 256,60.956 256,85.605L256,170.395C256,195.044 256,207.369 251.805,220.636"
    "C246.533,235.122 235.122,246.533 220.636,251.805C207.369,256 195.044,256 170.395,256"
    "L85.605,256C60.956,256 48.631,256 35.364,251.805C20.878,246.533 9.467,235.122 4.195,220.636"
    "C0,207.369 0,195.044 0,170.395L0,85.605C0,60.956 0,48.631 4.195,35.364"
    "C9.467,20.878 20.878,9.467 35.364,4.195C48.631,0 60.956,0 85.605,0Z"
)

HEX_LATTICE = [
    ("CTR", 0.0, 0.0),
    ("FRB", 1.0, 0.0),
    ("BC", 0.5, S3),
    ("MR", 0.5, -S3),
    ("LL", -0.5, S3),
    ("TR", -0.5, -S3),
    ("UL", -1.0, 0.0),
]


def wrap_svg(w: int, h: int, inner: str, label: str = "loadout") -> str:
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" '
        f'width="{w}" height="{h}" role="img" aria-label="{label}">\n'
        f"{inner}\n"
        f"</svg>\n"
    )


def project_hex_spheres(
    pitch_deg: float = 36.0,
    yaw_deg: float = 0.0,
    roll_deg: float = 45.0,
    d: float = 0.602,
    r3: float = 0.365,
    z_cam: float = 2.660,
    tx: float = -0.087,
    ty: float = -0.087,
    gap_0: float = 7.0,
) -> list[dict[str, float | str]]:
    th, ph, rl = map(math.radians, (pitch_deg, yaw_deg, roll_deg))
    ct, st = math.cos(th), math.sin(th)
    cp, sp = math.cos(ph), math.sin(ph)
    cr, sr = math.cos(rl), math.sin(rl)
    out: list[dict[str, float | str]] = []
    for name, lx, ly in HEX_LATTICE:
        x, y, z = lx * d, ly * d, 0.0
        x1, z1 = x * ct + z * st, -x * st + z * ct
        y1 = y
        y2, z2 = y1 * cp - z1 * sp, y1 * sp + z1 * cp
        x2 = x1
        x3, y3 = x2 * cr - y2 * sr, x2 * sr + y2 * cr
        z3 = z2
        xc, yc, zc = x3 + tx, y3 + ty, z3 + z_cam
        dist = math.sqrt(xc * xc + yc * yc + zc * zc)
        u = (0.5 + xc / zc) * 256.0
        v = (0.5 + yc / zc) * 256.0
        r = (r3 / math.sqrt(dist * dist - r3 * r3)) * 256.0
        halo = gap_0 * (z_cam / zc)
        out.append({"name": name, "u": u, "v": v, "r": r, "Z": zc, "halo": halo})
    out.sort(key=lambda s: -float(s["Z"]))
    return out


def build_logo() -> str:
    spheres = project_hex_spheres()
    defs = [
        '  <linearGradient id="bg" x1="0.85" y1="0.05" x2="0.12" y2="0.95">',
        '    <stop offset="0%" stop-color="#C6AAF7"/>',
        '    <stop offset="45%" stop-color="#9A78F7"/>',
        '    <stop offset="100%" stop-color="#7E5EEF"/>',
        "  </linearGradient>",
        f'  <clipPath id="tile"><path d="{TILE_D}"/></clipPath>',
    ]
    layers = [
        f'  <path d="{TILE_D}" fill="url(#bg)"/>',
        '  <g clip-path="url(#tile)">',
    ]
    for i, s in enumerate(spheres):
        if i == len(spheres) - 1:
            layers.append(
                f'    <circle cx="{s["u"]:.2f}" cy="{s["v"]:.2f}" r="{s["r"]:.2f}" fill="#141416"/>'
            )
        else:
            mid = f"m{i}"
            cuts = "".join(
                f'<circle cx="{f["u"]:.2f}" cy="{f["v"]:.2f}" r="{float(f["r"]) + float(f["halo"]):.2f}" fill="black"/>'
                for f in spheres[i + 1 :]
            )
            defs.append(
                f'  <mask id="{mid}"><rect width="256" height="256" fill="white"/>{cuts}</mask>'
            )
            layers.append(
                f'    <circle cx="{s["u"]:.2f}" cy="{s["v"]:.2f}" r="{s["r"]:.2f}" fill="#141416" mask="url(#{mid})"/>'
            )
    layers.append("  </g>")
    inner = "  <defs>\n" + "\n".join(defs) + "\n  </defs>\n" + "\n".join(layers)
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" '
        'width="256" height="256" fill="none" role="img" aria-label="loadout">\n'
        f"{inner}\n"
        "</svg>\n"
    )


def build_lattice_banner(
    w: int,
    h: int,
    *,
    is_dark: bool,
    pfx: str,
    focal: float,
    gap_0: float,
    q_stop: int,
    margin: float,
    strut_sw_base: float,
    strut_sw_gain: float,
    ring_sw_base: float,
    ring_sw_gain: float,
    dot_min: float,
    dot_max: float,
    fade_fn,
    fade_cutoff: float,
) -> str:
    pitch_deg, yaw_deg, roll_deg = 36.0, 0.0, 45.0
    d, z_cam = 0.602, 2.660
    r_core, r_outer = 0.365, 0.215
    cx0, cy0 = w * 0.5, h * 0.5

    th, ph, rl = map(math.radians, (pitch_deg, yaw_deg, roll_deg))
    ct, st = math.cos(th), math.sin(th)
    cp, sp = math.cos(ph), math.sin(ph)
    cr, sr = math.cos(rl), math.sin(rl)

    def proj_xyz(x: float, y: float, z: float = 0.0):
        x1, z1 = x * ct + z * st, -x * st + z * ct
        y1 = y
        y2, z2 = y1 * cp - z1 * sp, y1 * sp + z1 * cp
        x2 = x1
        x3, y3 = x2 * cr - y2 * sr, x2 * sr + y2 * cr
        xc, yc, zc = x3, y3, z2 + z_cam
        if zc <= 0.75:
            return None
        return cx0 + (xc / zc) * focal, cy0 + (yc / zc) * focal, xc, yc, zc

    def proj_sphere(lx: float, ly: float, r3: float):
        res = proj_xyz(lx * d, ly * d, 0.0)
        if res is None:
            return None
        u, v, xc, yc, zc = res
        dist = math.sqrt(xc * xc + yc * yc + zc * zc)
        if dist <= r3 + 0.05:
            return None
        rad = (r3 / math.sqrt(dist * dist - r3 * r3)) * focal
        halo = gap_0 * (z_cam / zc)
        return u, v, rad, zc, halo

    def analytical_ellipse(lx: float, ly: float, r_disc: float):
        cx_l, cy_l = lx * d, ly * d
        pxp = proj_xyz(cx_l + r_disc, cy_l, 0.0)
        pxm = proj_xyz(cx_l - r_disc, cy_l, 0.0)
        pyp = proj_xyz(cx_l, cy_l + r_disc, 0.0)
        pym = proj_xyz(cx_l, cy_l - r_disc, 0.0)
        if any(p is None for p in (pxp, pxm, pyp, pym)):
            return None
        u1x, u1y = (pxp[0] - pxm[0]) * 0.5, (pxp[1] - pxm[1]) * 0.5
        u2x, u2y = (pyp[0] - pym[0]) * 0.5, (pyp[1] - pym[1]) * 0.5
        a = u1x * u1x + u2x * u2x
        b = u1x * u1y + u2x * u2y
        c = u1y * u1y + u2y * u2y
        tr = a + c
        diff = math.hypot(a - c, 2.0 * b)
        l1 = (tr + diff) * 0.5
        l2 = max(0.0, (tr - diff) * 0.5)
        rx, ry = math.sqrt(l1), math.sqrt(l2)
        deg = math.degrees(0.5 * math.atan2(2.0 * b, a - c))
        return rx, ry, deg

    sites = {}
    for q in range(-12, q_stop):
        for r in range(-8, 9):
            ring = max(abs(q), abs(r), abs(q + r))
            lx, ly = q + r * 0.5, r * S3
            res = proj_sphere(lx, ly, r_core if ring <= 1 else r_outer)
            if res is None:
                continue
            u, v, rad, zc, halo = res
            if u < -margin or u > w + margin or v < -margin or v > h + margin:
                continue
            sites[(q, r)] = {
                "q": q,
                "r": r,
                "lx": lx,
                "ly": ly,
                "ring": ring,
                "u": u,
                "v": v,
                "rad": rad,
                "Z": zc,
                "halo": halo,
            }

    core_nodes = sorted([s for s in sites.values() if s["ring"] <= 1], key=lambda s: -s["Z"])
    assert len(core_nodes) == 7

    ws = [s["rad"] ** 2 for s in core_nodes]
    tot = sum(ws)
    dx = cx0 - sum(wt * s["u"] for wt, s in zip(ws, core_nodes)) / tot
    dy = cy0 - sum(wt * s["v"] for wt, s in zip(ws, core_nodes)) / tot
    for s in sites.values():
        s["u"] += dx
        s["v"] += dy

    x0 = min(s["u"] - s["rad"] for s in core_nodes)
    y0 = min(s["v"] - s["rad"] for s in core_nodes)
    x1 = max(s["u"] + s["rad"] for s in core_nodes)
    y1 = max(s["v"] + s["rad"] for s in core_nodes)

    if not is_dark:
        bg_def = (
            f'    <linearGradient id="{pfx}bg" x1="0.88" y1="0.06" x2="0.12" y2="0.94">'
            '<stop offset="0%" stop-color="#C6AAF7"/>'
            '<stop offset="48%" stop-color="#9A78F7"/>'
            '<stop offset="100%" stop-color="#7E5EEF"/>'
            "</linearGradient>\n"
            f'    <radialGradient id="{pfx}glow" cx="0.50" cy="0.50" r="0.54">'
            '<stop offset="0%" stop-color="#FFFFFF" stop-opacity="0.16"/>'
            '<stop offset="100%" stop-color="#FFFFFF" stop-opacity="0"/>'
            "</radialGradient>"
        )
        core_def = ""
        bg_el = f'  <rect width="{w}" height="{h}" fill="url(#{pfx}bg)"/>\n  <rect width="{w}" height="{h}" fill="url(#{pfx}glow)"/>'
        strut_col, ring_col, core_fill = "#FFFFFF", "#FFFFFF", "#141416"
    else:
        bg_def = (
            f'    <radialGradient id="{pfx}bg" cx="0.50" cy="0.50" r="0.60">'
            '<stop offset="0%" stop-color="#22193B"/>'
            '<stop offset="52%" stop-color="#110D1D"/>'
            '<stop offset="100%" stop-color="#0B0912"/>'
            "</radialGradient>"
        )
        core_def = (
            f'    <linearGradient id="{pfx}core" gradientUnits="userSpaceOnUse" '
            f'x1="{x0:.1f}" y1="{y0:.1f}" x2="{x1:.1f}" y2="{y1:.1f}">'
            '<stop offset="0%" stop-color="#D7BFFC"/>'
            '<stop offset="48%" stop-color="#9A78F7"/>'
            '<stop offset="100%" stop-color="#6F4CE6"/>'
            "</linearGradient>"
        )
        bg_el = f'  <rect width="{w}" height="{h}" fill="url(#{pfx}bg)"/>'
        strut_col, ring_col, core_fill = "#9A78F7", "#C4AAFA", f"url(#{pfx}core)"

    z_min = min(s["Z"] for s in sites.values())
    z_max = max(s["Z"] for s in sites.values())

    def z_t(z: float) -> float:
        return max(0.0, min(1.0, (z_max - z) / (z_max - z_min)))

    struts = []
    seen = set()
    for (q, r), s in sites.items():
        for dq, dr in ((1, 0), (0, 1), (-1, 1)):
            nb = sites.get((q + dq, r + dr))
            if not nb:
                continue
            key = tuple(sorted([(q, r), (q + dq, r + dr)]))
            if key in seen:
                continue
            seen.add(key)
            f = fade_fn((s["u"] + nb["u"]) * 0.5, (s["v"] + nb["v"]) * 0.5)
            if f < fade_cutoff:
                continue
            t = z_t((s["Z"] + nb["Z"]) * 0.5)
            struts.append(
                f'    <line x1="{s["u"]:.1f}" y1="{s["v"]:.1f}" x2="{nb["u"]:.1f}" y2="{nb["v"]:.1f}" '
                f'stroke="{strut_col}" stroke-width="{strut_sw_base + strut_sw_gain * t:.2f}" '
                f'stroke-opacity="{(0.11 + 0.22 * t) * f:.3f}"/>'
            )

    outer_els = []
    for s in sorted([s for s in sites.values() if s["ring"] >= 2], key=lambda s: -s["Z"]):
        f = fade_fn(s["u"], s["v"])
        if f < fade_cutoff:
            continue
        el = analytical_ellipse(s["lx"], s["ly"], r_outer)
        if not el:
            continue
        rx, ry, deg = el
        t = z_t(s["Z"])
        ring_fade = (
            0.94
            if s["ring"] == 2
            else (0.72 if s["ring"] == 3 else max(0.28, 0.58 - (s["ring"] - 4) * 0.05))
        )
        op = (0.20 + 0.40 * t) * ring_fade * f
        outer_els.append(
            f'    <ellipse cx="{s["u"]:.1f}" cy="{s["v"]:.1f}" rx="{rx:.1f}" ry="{ry:.1f}" '
            f'transform="rotate({deg:.1f} {s["u"]:.1f} {s["v"]:.1f})" fill="none" '
            f'stroke="{ring_col}" stroke-width="{ring_sw_base + ring_sw_gain * t:.2f}" stroke-opacity="{op:.3f}"/>'
        )
        outer_els.append(
            f'    <circle cx="{s["u"]:.1f}" cy="{s["v"]:.1f}" r="{max(dot_min, dot_max * t):.1f}" '
            f'fill="{ring_col}" fill-opacity="{op * 0.78:.3f}"/>'
        )

    masks = []
    core_els = []
    for i, s in enumerate(core_nodes):
        if i == len(core_nodes) - 1:
            core_els.append(
                f'  <circle cx="{s["u"]:.2f}" cy="{s["v"]:.2f}" r="{s["rad"]:.2f}" fill="{core_fill}"/>'
            )
        else:
            mid = f"{pfx}m{i}"
            cuts = "".join(
                f'<circle cx="{f["u"]:.2f}" cy="{f["v"]:.2f}" r="{f["rad"] + f["halo"]:.2f}" fill="black"/>'
                for f in core_nodes[i + 1 :]
            )
            masks.append(f'    <mask id="{mid}"><rect width="{w}" height="{h}" fill="white"/>{cuts}</mask>')
            core_els.append(
                f'  <circle cx="{s["u"]:.2f}" cy="{s["v"]:.2f}" r="{s["rad"]:.2f}" fill="{core_fill}" mask="url(#{mid})"/>'
            )

    clear_mask = (
        f'    <mask id="{pfx}clear"><rect width="{w}" height="{h}" fill="white"/>'
        + "".join(
            f'<circle cx="{s["u"]:.2f}" cy="{s["v"]:.2f}" r="{s["rad"] + s["halo"] * 1.18:.2f}" fill="black"/>'
            for s in core_nodes
        )
        + "</mask>"
    )

    inner = (
        f"  <defs>\n{bg_def}\n{core_def}\n{clear_mask}\n"
        + "\n".join(masks)
        + "\n  </defs>\n"
        + bg_el
        + "\n"
        + f'  <g mask="url(#{pfx}clear)">\n'
        + "\n".join(struts)
        + "\n"
        + "\n".join(outer_els)
        + "\n  </g>\n"
        + "\n".join(core_els)
    )
    return wrap_svg(w, h, inner)


def build_hero(theme: str) -> str:
    is_dark = theme == "dark"

    def fade(u: float, v: float) -> float:
        d_ell = math.hypot((u - 440.0) * 0.90, (v - 168.0) * 1.40)
        t = max(0.0, min(1.0, (465.0 - d_ell) / (465.0 - 150.0)))
        rf = t * t * (3.0 - 2.0 * t)
        hf = max(0.0, min(1.0, math.hypot(u - 165.0, v - 42.0) / 130.0))
        return rf * (0.28 + 0.72 * hf)

    return build_lattice_banner(
        880,
        336,
        is_dark=is_dark,
        pfx=f'lo-{"d" if is_dark else "l"}-',
        focal=360.0,
        gap_0=8.4,
        q_stop=7,
        margin=120.0,
        strut_sw_base=0.65,
        strut_sw_gain=0.95,
        ring_sw_base=0.75,
        ring_sw_gain=1.35,
        dot_min=1.2,
        dot_max=2.7,
        fade_fn=fade,
        fade_cutoff=0.025,
    )


def build_og(variant: str) -> str:
    is_dark = variant == "dark"

    def fade(u: float, v: float) -> float:
        d_ell = math.hypot((u - 640.0) * 0.90, (v - 320.0) * 1.15)
        t = max(0.0, min(1.0, (695.0 - d_ell) / (695.0 - 240.0)))
        rf = t * t * (3.0 - 2.0 * t)
        hf = max(0.0, min(1.0, math.hypot(u - 240.0, v - 80.0) / 180.0))
        return rf * (0.28 + 0.72 * hf)

    return build_lattice_banner(
        1280,
        640,
        is_dark=is_dark,
        pfx=f"lo-{variant[0]}-",
        focal=640.0,
        gap_0=15.0,
        q_stop=6,
        margin=200.0,
        strut_sw_base=0.8,
        strut_sw_gain=1.3,
        ring_sw_base=1.0,
        ring_sw_gain=1.9,
        dot_min=1.8,
        dot_max=4.4,
        fade_fn=fade,
        fade_cutoff=0.02,
    )


def render_all() -> dict[str, str]:
    return {
        "logo.svg": build_logo(),
        "hero-dark.svg": build_hero("dark"),
        "hero-light.svg": build_hero("light"),
        "og-dark.svg": build_og("dark"),
        "og-violet.svg": build_og("violet"),
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--check",
        action="store_true",
        help="Verify on-disk SVGs match generated output byte-for-byte.",
    )
    args = parser.parse_args(argv)

    assets = render_all()
    if args.check:
        ok = True
        for name, content in assets.items():
            path = OUT_DIR / name
            if not path.exists():
                print(f"MISSING {name}", file=sys.stderr)
                ok = False
            elif path.read_text(encoding="utf-8") != content:
                print(f"DIFF {name}", file=sys.stderr)
                ok = False
            else:
                print(f"OK {name} ({len(content.encode('utf-8'))} B)")
        return 0 if ok else 1

    for name, content in assets.items():
        path = OUT_DIR / name
        path.write_text(content, encoding="utf-8")
        print(f"WROTE {name} ({len(content.encode('utf-8'))} B)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
