#!/usr/bin/env python3
"""Generate the parsentry v4 logo (logo.svg) from geometry alone.

The mark redraws the original hand-drawn logo on exact construction lines:

* Everything hangs off one centre O and one unit U = 1024 / 2φ³ (φ = golden ratio).
  Radii step by powers of φ, so ring, arcs, gears and medallion stay in proportion.
* The central "A" is the equilateral triangle inscribed in the hub's orbit, with its
  base pulled toward the hub by a circular arc — three-fold symmetry, one spoke up.
* Satellites sit on the outer orbit at angles in steps of 30°/45°; gear teeth are
  constant-angle trapezoids (12 and 16 teeth), the medallion is a hexagram in a circle.
* The tick ring has 72 marks (5° each) and leaves gaps exactly where satellites cross it.

Run: python3 tools/logo.py > logo.svg
     python3 tools/logo.py --dark > logo-dark.svg
     python3 tools/logo.py --current > web/src/public/logo.svg
"""
from math import cos, sin, pi, radians, sqrt

PHI = (1 + sqrt(5)) / 2
S = 1024
O = (512.0, 512.0)
import sys
# `--current` draws with currentColor for inline use (follows the page theme).
# `--dark` draws a light ink for dark backgrounds (README <picture> dark variant).
INK = "currentColor" if "--current" in sys.argv else "#e6e8f5" if "--dark" in sys.argv else "#1d2140"

R_TICK = 452           # tick ring (outer)
R_RING = 404           # main orbit
R_ARC = R_RING / PHI ** 0.5   # inner arcs (≈ 318)
W = 9                  # base stroke width
W_THIN = W * 0.7


def pt(c, r, deg):
    a = radians(deg)
    return (c[0] + r * cos(a), c[1] + r * sin(a))


def f(p):
    return f"{p[0]:.2f} {p[1]:.2f}"


def arc(c, r, a0, a1, sweep=1):
    """SVG arc from angle a0 to a1 (degrees, clockwise when sweep=1)."""
    p0, p1 = pt(c, r, a0), pt(c, r, a1)
    span = (a1 - a0) % 360 if sweep else (a0 - a1) % 360
    large = 1 if span > 180 else 0
    return f"M {f(p0)} A {r:.2f} {r:.2f} 0 {large} {sweep} {f(p1)}"


def gear(c, r_root, r_tip, teeth, duty=0.5):
    """Closed gear outline: trapezoidal teeth with a constant angular duty cycle."""
    step = 360 / teeth
    top, flank = step * duty * 0.62, step * duty * 0.19
    d = []
    for i in range(teeth):
        a = i * step - 90
        pts = [
            pt(c, r_root, a - top / 2 - flank),
            pt(c, r_tip, a - top / 2),
            pt(c, r_tip, a + top / 2),
            pt(c, r_root, a + top / 2 + flank),
        ]
        d.append(("M " if i == 0 else "L ") + f(pts[0]))
        d.extend("L " + f(p) for p in pts[1:])
        # root arc to next tooth
        nxt = pt(c, r_root, (i + 1) * step - 90 - top / 2 - flank)
        d.append(f"A {r_root:.2f} {r_root:.2f} 0 0 1 {f(nxt)}")
    return " ".join(d) + " Z"


def polygon(c, r, n, rot):
    pts = [pt(c, r, rot + i * 360 / n) for i in range(n)]
    return "M " + " L ".join(f(p) for p in pts) + " Z"


def main():
    out = []
    add = out.append
    add(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {S} {S}" width="{S}" height="{S}" '
        f'fill="none" stroke="{INK}" stroke-linecap="round" stroke-linejoin="round">')
    add("<title>parsentry</title>")

    # Satellites on the main orbit.
    gear_a = pt(O, R_RING * 0.95, -56.25)  # small gear, upper right (-45° - 11.25°)
    gear_b = pt(O, R_RING * 0.84, 0)       # large gear, right
    medal = pt(O, R_RING * 1.02, 146.25)   # medallion, lower left (135° + 11.25°)
    r_ga, r_gb, r_m = 112, 132, 124

    # Tick ring: 72 marks, skipped where a satellite crosses.
    def clear(p, r, pad):
        return lambda q: (q[0] - p[0]) ** 2 + (q[1] - p[1]) ** 2 > (r + pad) ** 2
    tests = [clear(gear_a, r_ga, 18), clear(gear_b, r_gb, 18), clear(medal, r_m, 18)]
    ticks = []
    for i in range(72):
        a = i * 5
        p0, p1 = pt(O, R_TICK - 14, a), pt(O, R_TICK + 14, a)
        if all(t(p0) and t(p1) for t in tests):
            ticks.append(f"M {f(p0)} L {f(p1)}")
    add(f'<path d="{" ".join(ticks)}" stroke-width="{W * 0.9:.1f}"/>')

    # Main orbit, broken around the satellites.
    # Gap half-angles follow from each satellite's distance and radius.
    from math import atan2, degrees, hypot, asin
    gaps = []
    for c, r in ((gear_a, r_ga), (gear_b, r_gb), (medal, r_m)):
        d, th = hypot(c[0] - O[0], c[1] - O[1]), degrees(atan2(c[1] - O[1], c[0] - O[0]))
        half = degrees(asin(min(1, (r + 22) / max(d, R_RING)))) + max(0, (R_RING - d)) * 0.04
        gaps.append(((th - half) % 360, (th + half) % 360))
    gaps.sort()
    segs = []
    for i, (g0, g1) in enumerate(gaps):
        n0 = gaps[(i + 1) % len(gaps)][0]
        if (n0 - g1) % 360 > 4:
            segs.append(arc(O, R_RING, g1, n0 if n0 > g1 else n0 + 360))
    add(f'<path d="{" ".join(segs)}" stroke-width="{W * 0.8:.1f}"/>')

    # Inner arcs ending in nodes (the two "orbits" of the original).
    a_top0, a_top1 = 268, 162
    a_bot0, a_bot1 = 112, 28
    add(f'<path d="{arc(O, R_ARC, a_top0, a_top1, 0)} {arc(O, R_ARC, a_bot0, a_bot1, 0)}" stroke-width="{W_THIN:.1f}"/>')
    for a in (a_top0, a_bot0):
        p = pt(O, R_ARC, a)
        add(f'<circle cx="{p[0]:.2f}" cy="{p[1]:.2f}" r="{W * 3:.1f}" fill="{INK}" stroke="none"/>')

    # The "A": equilateral triangle around the hub, base pulled in by an arc.
    hub = (O[0], O[1] + 48)
    r_tri = 300
    apex, left, right = pt(hub, r_tri, -90), pt(hub, r_tri, 150), pt(hub, r_tri, 30)
    sag = r_tri * PHI  # radius of the concave base arcs
    add(f'<path d="M {f(apex)} L {f(left)} A {sag:.2f} {sag:.2f} 0 0 0 {f(hub)} A {sag:.2f} {sag:.2f} 0 0 0 {f(right)} Z" '
        f'stroke-width="{W * 2.1:.1f}"/>')
    add(f'<path d="M {f(apex)} L {f(hub)}" stroke-width="{W_THIN:.1f}"/>')
    add(f'<circle cx="{hub[0]:.2f}" cy="{hub[1]:.2f}" r="{r_tri / PHI ** 2.5:.2f}" stroke-width="{W:.1f}"/>')
    add(f'<circle cx="{hub[0]:.2f}" cy="{hub[1]:.2f}" r="{W * 3.6:.1f}" fill="{INK}" stroke="none"/>')

    # Small gear: 12 teeth, a lemniscate of Bernoulli in its eye (the original glyph, made exact).
    add(f'<path d="{gear(gear_a, r_ga * 0.84, r_ga, 12)}" stroke-width="{W * 0.8:.1f}"/>')
    add(f'<circle cx="{gear_a[0]:.2f}" cy="{gear_a[1]:.2f}" r="{r_ga * 0.66:.2f}" stroke-width="{W * 1.4:.1f}"/>')
    lem = []
    a = r_ga * 0.36
    for i in range(0, 361, 3):
        t = radians(i)
        den = 1 + sin(t) ** 2
        lem.append((gear_a[0] + a * cos(t) / den * 1.25, gear_a[1] + a * sin(t) * cos(t) / den * 1.25))
    add(f'<path d="M {" L ".join(f(p) for p in lem)} Z" stroke-width="{W:.1f}"/>')

    # Large gear: 16 solid teeth, 8 square studs, an axle ring.
    # The eye is a hole (even-odd), so the mark works on any background.
    ri = r_gb * 0.70
    eye = (f"M {gear_b[0] + ri:.2f} {gear_b[1]:.2f} A {ri:.2f} {ri:.2f} 0 1 0 {gear_b[0] - ri:.2f} {gear_b[1]:.2f} "
           f"A {ri:.2f} {ri:.2f} 0 1 0 {gear_b[0] + ri:.2f} {gear_b[1]:.2f} Z")
    add(f'<path d="{gear(gear_b, r_gb * 0.82, r_gb, 16, 0.62)} {eye}" fill="{INK}" fill-rule="evenodd" stroke="none"/>')
    for i in range(8):
        p = pt(gear_b, r_gb * 0.52, i * 45 - 90)
        s = r_gb * 0.075
        add(f'<rect x="{p[0] - s:.2f}" y="{p[1] - s:.2f}" width="{2 * s:.2f}" height="{2 * s:.2f}" '
            f'transform="rotate({i * 45} {p[0]:.2f} {p[1]:.2f})" fill="{INK}" stroke="none"/>')
    add(f'<circle cx="{gear_b[0]:.2f}" cy="{gear_b[1]:.2f}" r="{r_gb * 0.30:.2f}" stroke-width="{W * 1.3:.1f}"/>')

    # Medallion: circle, hexagram, concentric rings at φ ratios, a point.
    add(f'<circle cx="{medal[0]:.2f}" cy="{medal[1]:.2f}" r="{r_m:.2f}" stroke-width="{W * 1.1:.1f}"/>')
    rh = r_m * 0.86
    add(f'<path d="{polygon(medal, rh, 3, -90)} {polygon(medal, rh, 3, 90)}" stroke-width="{W * 0.55:.1f}"/>')
    for k, w in ((1, 0.6), (2, 0.6)):
        add(f'<circle cx="{medal[0]:.2f}" cy="{medal[1]:.2f}" r="{rh / 2 / PHI ** (k - 1):.2f}" stroke-width="{W * w:.1f}"/>')
    add(f'<circle cx="{medal[0]:.2f}" cy="{medal[1]:.2f}" r="{rh / 2 / PHI ** 2.4:.2f}" fill="{INK}" stroke="none"/>')

    add("</svg>")
    print("\n".join(out))


if __name__ == "__main__":
    main()
