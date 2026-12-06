#!/usr/bin/env python3
"""Concept diagram for the README (docs/images/concept{,-dark}.svg)."""
import sys

dark = "--dark" in sys.argv
# The screen's design tokens (shadcn neutral, oklch → sRGB): foreground, muted-foreground,
# card, border, and colour only for status (success / destructive).
INK = "#fafafa" if dark else "#0a0a0a"
MUTED = "#a1a1a1" if dark else "#737373"
FILL = "#171717" if dark else "#ffffff"
BORDER = "#2e2e2e" if dark else "#e5e5e5"
ARROW = "#737373" if dark else "#a1a1a1"
ACC = "#ff6467" if dark else "#e7000b"
OK = "#00bc7d" if dark else "#009966"
W, H = 1200, 600
out = []
a = out.append
a(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" font-family="Geist, Inter, Helvetica Neue, Arial, sans-serif">')
a(f'<defs><marker id="ar" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0 0 L10 5 L0 10 z" fill="{ARROW}"/></marker></defs>')


def box(x, y, w, h, title, sub="", stroke=INK, bold=True):
    edge = BORDER if stroke == INK else stroke
    a(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="10" fill="{FILL}" stroke="{edge}" stroke-width="1.5"/>')
    ty = y + h / 2 + (0 if not sub else -8) + 6
    a(f'<text x="{x + w / 2}" y="{ty}" text-anchor="middle" font-size="16" font-weight="{600 if bold else 500}" fill="{stroke if stroke != INK else INK}">{title}</text>')
    if sub:
        a(f'<text x="{x + w / 2}" y="{ty + 21}" text-anchor="middle" font-size="13" fill="{MUTED}">{sub}</text>')


def arrow(x1, y1, x2, y2, label="", dash=False, curve=None):
    d = f"M {x1} {y1} " + (f"Q {curve[0]} {curve[1]} {x2} {y2}" if curve else f"L {x2} {y2}")
    a(f'<path d="{d}" fill="none" stroke="{ARROW}" stroke-width="1.5" {"stroke-dasharray=\"6 6\"" if dash else ""} marker-end="url(#ar)"/>')
    if label:
        lx, ly = ((x1 + x2) / 2, (y1 + y2) / 2 - 10) if not curve else (curve[0], curve[1] + (18 if curve[1] > y1 else -6))
        a(f'<text x="{lx}" y="{ly}" text-anchor="middle" font-size="14" fill="{MUTED}">{label}</text>')


def label(x, y, t, size=12, color=MUTED, anchor="start", weight=500):
    a(f'<text x="{x}" y="{y}" font-size="{size}" fill="{color}" text-anchor="{anchor}" font-weight="{weight}" letter-spacing="1">{t}</text>')


# Discovery (scale)
box(40, 30, 300, 64, "Discovery", "your repositories and organisations")
arrow(340, 62, 430, 62, "drafts")
box(430, 30, 300, 64, "Scan inputs", "any files · framework:SOC2 …")
arrow(580, 94, 580, 150)

# Promises and system
label(40, 140, "WHAT WAS PROMISED")
box(40, 150, 260, 56, "Controls · Privacy policy", bold=False)
box(40, 220, 260, 56, "Design · Frameworks", bold=False)
label(40, 330, "WHAT WAS BUILT")
box(40, 340, 260, 56, "Code · IaC · Pipelines", bold=False)
box(40, 410, 260, 56, "Endpoints · Tables (PII)", bold=False)

box(440, 150, 280, 130, "Properties", "requirements as TLA+")
box(440, 340, 280, 126, "Implementation spec", "what the code actually does")
arrow(300, 178, 440, 200)
arrow(300, 248, 440, 230)
arrow(300, 368, 440, 390)
arrow(300, 438, 440, 420)

box(800, 240, 160, 110, "Model checker", "every reachable state")
arrow(720, 215, 800, 270)
arrow(720, 403, 800, 320)
box(1020, 170, 150, 70, "Proof", "Passed", stroke=OK)
box(1005, 350, 180, 70, "Counterexample", "Failed, step by step", stroke=ACC)
arrow(960, 270, 1020, 205)
arrow(960, 320, 1005, 385)

# Recursive self-improvement
box(800, 480, 370, 64, "Triage → lessons", "confirmed / false positive, every later scan")
arrow(1095, 420, 1095, 480)
arrow(800, 512, 580, 466, "recursively self-improving", dash=True, curve=(660, 560))
a("</svg>")
print("\n".join(out))
