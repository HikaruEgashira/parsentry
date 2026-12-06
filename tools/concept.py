#!/usr/bin/env python3
"""Concept diagram for the README (docs/images/concept{,-dark}.svg), on the screen's design tokens."""
import sys

dark = "--dark" in sys.argv
# shadcn neutral tokens (oklch → sRGB); colour only for status.
INK = "#fafafa" if dark else "#0a0a0a"
MUTED = "#a1a1a1" if dark else "#737373"
FILL = "#171717" if dark else "#ffffff"
BORDER = "#2e2e2e" if dark else "#e5e5e5"
ARROW = "#737373" if dark else "#a1a1a1"
BAD = "#ff6467" if dark else "#e7000b"
OK = "#00bc7d" if dark else "#009966"

# Lucide-style 24×24 stroke icons.
ICONS = {
    "search": '<circle cx="11" cy="11" r="7"/><path d="m20 20-4-4"/>',
    "files": '<path d="M14 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9z"/><path d="M14 3v6h6"/>',
    "shield": '<path d="M12 3 4 6v6c0 5 3.5 8 8 9 4.5-1 8-4 8-9V6z"/>',
    "layers": '<path d="m12 3 9 5-9 5-9-5z"/><path d="m3 13 9 5 9-5"/>',
    "code": '<path d="m16 18 6-6-6-6"/><path d="m8 6-6 6 6 6"/>',
    "database": '<ellipse cx="12" cy="5" rx="8" ry="3"/><path d="M4 5v14c0 1.7 3.6 3 8 3s8-1.3 8-3V5"/><path d="M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3"/>',
    "sigma": '<path d="M18 4H6l6 8-6 8h12"/>',
    "cpu": '<rect x="5" y="5" width="14" height="14" rx="2"/><path d="M9 9h6v6H9z"/><path d="M9 1v4M15 1v4M9 19v4M15 19v4M1 9h4M1 15h4M19 9h4M19 15h4"/>',
    "gauge": '<path d="M12 14 16 9"/><path d="M3.3 19a10 10 0 1 1 17.4 0"/>',
    "check": '<circle cx="12" cy="12" r="9"/><path d="m8 12 3 3 5-6"/>',
    "x": '<circle cx="12" cy="12" r="9"/><path d="m9 9 6 6M15 9l-6 6"/>',
    "loop": '<path d="M3 12a9 9 0 0 1 15-6.7L21 8"/><path d="M21 3v5h-5"/><path d="M21 12a9 9 0 0 1-15 6.7L3 16"/><path d="M3 21v-5h5"/>',
}

W, H = 1100, 520
out = []
a = out.append
a(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" font-family="Geist, Inter, Helvetica Neue, Arial, sans-serif">')
STAGES = []  # (focus rect, box titles) — the camera visits each in turn.
CYCLE = 16  # seconds
a("<style>@@STYLE@@</style>")
a(f'<defs><marker id="ar" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0 0 L10 5 L0 10 z" fill="{ARROW}"/></marker></defs>')
a('<rect width="100%" height="100%" fill="none"/><g class="cam">')


def box(x, y, w, h, title, icon, tone=None):
    color = tone or INK
    sid = next((i for i, (_, names) in enumerate(STAGES) if title in names), None)
    cls = f' class="hl s{sid}" style="--hc:{color}"' if sid is not None else ""
    a(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="10"{cls} fill="{FILL}" stroke="{tone or BORDER}" stroke-width="1.5"/>')
    # icon + title, centred as a group
    tw = len(title) * 8.6
    gx = x + (w - (22 + 10 + tw)) / 2
    cy = y + h / 2
    a(f'<g transform="translate({gx:.1f} {cy - 11:.1f}) scale(0.9167)" fill="none" stroke="{color}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{ICONS[icon]}</g>')
    a(f'<text x="{gx + 32:.1f}" y="{cy + 5.5:.1f}" font-size="16" font-weight="600" fill="{color}">{title}</text>')


def arrow(x1, y1, x2, y2, text="", dash=False, curve=None, tone=None):
    d = f"M {x1} {y1} " + (f"Q {curve[0]} {curve[1]} {x2} {y2}" if curve else f"L {x2} {y2}")
    dash_attr = ' stroke-dasharray="6 6"' if dash else ""
    a(f'<path d="{d}" fill="none" stroke="{ARROW}" stroke-width="1.5"{dash_attr} marker-end="url(#ar)"/>')
    # a spark travelling along the edge: the affordance of flow
    a(f'<path d="{d}" pathLength="100" class="spark" fill="none" stroke="{tone or INK}" stroke-width="2.5" stroke-linecap="round"/>')
    if text:
        lx, ly = (curve[0], curve[1] - 4) if curve else ((x1 + x2) / 2, (y1 + y2) / 2 - 10)
        a(f'<text x="{lx}" y="{ly}" text-anchor="middle" font-size="13" fill="{tone or MUTED}">{text}</text>')


STAGES[:] = [
    ((20, 14, 620, 76), {"Discovery", "Inputs"}),
    ((20, 130, 620, 330), {"Controls · Policies", "Designs · Frameworks", "Code · IaC", "Endpoints · Tables", "Properties", "Code spec"}),
    ((620, 140, 480, 310), {"Model checker", "Proof", "Counterexample"}),
    ((480, 370, 620, 150), {"Triage"}),
]
box(30, 24, 250, 56, "Discovery", "search")
arrow(280, 52, 380, 52, "drafts")
box(380, 24, 250, 56, "Inputs", "files")
arrow(505, 80, 505, 140)

box(30, 140, 250, 56, "Controls · Policies", "shield")
box(30, 214, 250, 56, "Designs · Frameworks", "layers")
box(30, 320, 250, 56, "Code · IaC", "code")
box(30, 394, 250, 56, "Endpoints · Tables", "database")

box(380, 140, 250, 130, "Properties", "sigma")
box(380, 320, 250, 130, "Code spec", "cpu")
for y1, y2 in ((168, 190), (242, 220), (348, 370), (422, 400)):
    arrow(280, y1, 380, y2)

box(710, 255, 170, 80, "Model checker", "gauge")
arrow(630, 205, 710, 280)
arrow(630, 385, 710, 310)
box(950, 150, 130, 56, "Proof", "check", OK)
box(925, 384, 170, 56, "Counterexample", "x", BAD)
arrow(880, 280, 950, 180, "passed", tone=OK)
arrow(880, 310, 940, 384, "failed", tone=BAD)

box(800, 460, 180, 50, "Triage", "loop")
arrow(1010, 440, 980, 470)
arrow(800, 485, 505, 450, "lessons", dash=True, curve=(640, 500))
a("</g></svg>")


def style():
    # camera: whole view → each stage (hold) → whole view
    n = len(STAGES)
    seg = 70 / n  # % of cycle spent on stages; rest is the overview
    cam, frames = [], ["0%,8%{transform:none}"]
    for i, ((x, y, w, h), _) in enumerate(STAGES):
        s = min(W / w, H / h, 2.2) * 0.92
        tx, ty = W / 2 - s * (x + w / 2), H / 2 - s * (y + h / 2)
        t0 = 8 + i * seg + seg * 0.35
        t1 = 8 + (i + 1) * seg
        frames.append(f"{t0:.1f}%,{t1:.1f}%{{transform:translate({tx:.1f}px,{ty:.1f}px) scale({s:.3f})}}")
        hi = f"{t0:.1f}%,{t1:.1f}%{{stroke:var(--hc);stroke-width:2.5px}}"
        cam.append(f"@keyframes h{i}{{0%,{t0 - seg * 0.3:.1f}%{{}}{hi}{t1 + 4:.1f}%,100%{{}}}}.s{i}{{animation:h{i} {CYCLE}s ease-in-out infinite}}")
    frames.append("86%,100%{transform:none}")
    return (
        f".cam{{transform-origin:0 0;animation:cam {CYCLE}s cubic-bezier(.65,0,.35,1) infinite}}"
        f"@keyframes cam{{{''.join(frames)}}}"
        + "".join(cam)
        + ".spark{stroke-dasharray:6 94;stroke-dashoffset:100;animation:spark 1.8s linear infinite}"
        "@keyframes spark{to{stroke-dashoffset:0}}"
        "@media (prefers-reduced-motion:reduce){.cam,.hl,.spark{animation:none}.spark{display:none}}"
    )


print("\n".join(out).replace("@@STYLE@@", style()))
