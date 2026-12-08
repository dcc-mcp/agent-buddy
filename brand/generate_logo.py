"""Generate the Agent Buddy logo family from the canonical Voxy geometry (voxy.spec.v1).

Outputs SVGs into brand/ and PNG/ICO exports into brand/png, brand/ico.
Geometry follows crates/agent-buddy-daemon/src/renderer/swarm_cursors/goop.rs:
  body hx 1.02r, hy 0.96r, corner = r*subd; front face shifted by
  r*(bevel*.72 + look_x*.22); eyes at gaze_x +- .29r, sockets .35r x .44r,
  pupils .5 x .54 of socket, catchlight .28*pupil_w; hands .525r x .4625r.
"""
from __future__ import annotations

import pathlib
import sys

OUT = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "brand")

CYAN = "#16B9E6"
EYE = "#E9F6FB"
PUPIL = "#0B1F45"
INK = "#0E1116"


def side_of(h: str) -> str:
    c = [int(h[i:i + 2], 16) for i in (1, 3, 5)]
    k = (0x1E, 0x3A, 0x8A)
    s = [c[0] * .62, c[1] * .68, c[2] * .86]
    return "#" + "".join(f"{round(v + (k[i] - v) * .35):02X}" for i, v in enumerate(s))


def lighten(h: str, a: int) -> str:
    c = [min(255, int(h[i:i + 2], 16) + a) for i in (1, 3, 5)]
    return "#" + "".join(f"{v:02X}" for v in c)


SIDE = side_of(CYAN)
HAND = lighten(CYAN, 28)


def voxy(cx: float, bottom: float, r: float, *, look=(0.3, 0.1), subd=0.46, bevel=0.22,
         hands: str | None = "grip", pupils=True, mono: str | None = None, hand_stroke=EYE, eye=1.0) -> str:
    """Return SVG group markup for Voxy whose body bottom sits at `bottom`."""
    a, b = r * 1.02, r * .96
    cy = bottom - b
    rad = min(r * subd, b * .92)
    lx, ly = look
    fs = r * max(-.28, min(.34, bevel * .72 + lx * .22))
    a2 = max(r * .55, a - abs(fs) * .62)
    fy = ly * r * .06
    fb = r * (bevel * .48 + lx * .22)
    gx = cx + fb + lx * r * .16
    gy = cy + ly * r * .19 + r * .02
    sw, sh = r * .35 * eye, r * .44 * eye
    pw, ph = sw * .5, sh * .54
    parts = []
    body_fill = mono or SIDE
    front_fill = mono or CYAN
    if mono:
        parts.append(f'<rect x="{cx - a:.1f}" y="{cy - b:.1f}" width="{2 * a:.1f}" height="{2 * b:.1f}" rx="{rad:.1f}" fill="{mono}"/>')
    else:
        parts.append(f'<rect x="{cx - a:.1f}" y="{cy - b:.1f}" width="{2 * a:.1f}" height="{2 * b:.1f}" rx="{rad:.1f}" fill="{body_fill}"/>')
        parts.append(f'<rect x="{cx + fs - a2:.1f}" y="{cy + fy - b:.1f}" width="{2 * a2:.1f}" height="{2 * b - fy:.1f}" rx="{rad:.1f}" fill="{front_fill}"/>')
    for s in (-1, 1):
        ex = gx + s * r * .29 * (1 + (eye - 1) * .55)
        eye_fill = "#000" if mono else EYE
        if mono:
            # template image: punch the sockets out, keep the pupils
            pass
        else:
            parts.append(f'<rect x="{ex - sw / 2:.1f}" y="{gy - sh / 2:.1f}" width="{sw:.1f}" height="{sh:.1f}" rx="{sw * .34:.1f}" fill="{eye_fill}"/>')
        if pupils:
            px, py = ex + lx * sw * .29, gy + ly * sh * .24
            pf = mono or PUPIL
            parts.append(f'<rect x="{px - pw / 2:.1f}" y="{py - ph / 2:.1f}" width="{pw:.1f}" height="{ph:.1f}" rx="{pw * .38:.1f}" fill="{pf}"/>')
            if not mono:
                parts.append(f'<circle cx="{px - pw * .18:.1f}" cy="{py - ph * .22:.1f}" r="{max(1.0, pw * .28):.1f}" fill="#FFFFFF" fill-opacity=".93"/>')
    if hands:
        hw, hh = r * .525, r * .4625
        hr = r * .155
        for s in (-1, 1):
            hx = cx + s * r * .72
            hy = bottom + r * .02
            if not mono:
                parts.append(f'<rect x="{hx - hw / 2 + r * .02:.1f}" y="{hy - hh / 2 + r * .035:.1f}" width="{hw:.1f}" height="{hh:.1f}" rx="{hr:.1f}" fill="#081016" fill-opacity=".28"/>')
            hs = f' stroke="{hand_stroke}" stroke-width="{max(1.0, r * .035):.1f}"' if (hand_stroke and not mono) else ""
            parts.append(f'<rect x="{hx - hw / 2:.1f}" y="{hy - hh / 2:.1f}" width="{hw:.1f}" height="{hh:.1f}" rx="{hr:.1f}" fill="{mono or HAND}"{hs}/>')
    return "\n    ".join(parts)


def mono_mask_voxy(cx, bottom, r, color="#000", hands=True):
    """Single-colour template: body silhouette with socket cut-outs and pupils."""
    a, b = r * 1.02, r * .96
    cy = bottom - b
    rad = r * .46
    lx, ly = 0.0, 0.0
    gx, gy = cx, cy + r * .02
    sw, sh = r * .38, r * .48
    pw, ph = sw * .5, sh * .54
    mask = [f'<rect x="{cx - a:.1f}" y="{cy - b:.1f}" width="{2 * a:.1f}" height="{2 * b:.1f}" rx="{rad:.1f}" fill="#fff"/>']
    for s in (-1, 1):
        ex = gx + s * r * .3
        mask.append(f'<rect x="{ex - sw / 2:.1f}" y="{gy - sh / 2:.1f}" width="{sw:.1f}" height="{sh:.1f}" rx="{sw * .34:.1f}" fill="#000"/>')
        mask.append(f'<rect x="{ex - pw / 2 + sw * .08:.1f}" y="{gy - ph / 2:.1f}" width="{pw:.1f}" height="{ph:.1f}" rx="{pw * .38:.1f}" fill="#fff"/>')
    body = f'<mask id="vm"><rect width="100%" height="100%" fill="#000"/>{"".join(mask)}</mask>'
    out = [body, f'<rect x="{cx - a - 2:.1f}" y="{cy - b - 2:.1f}" width="{2 * a + 4:.1f}" height="{2 * b + 4:.1f}" fill="{color}" mask="url(#vm)"/>']
    if hands:
        hw, hh, hr = r * .5, r * .42, r * .15
        for s in (-1, 1):
            hx = cx + s * r * .74
            out.append(f'<rect x="{hx - hw / 2:.1f}" y="{bottom + r * .06 - hh / 2:.1f}" width="{hw:.1f}" height="{hh:.1f}" rx="{hr:.1f}" fill="{color}"/>')
    return "\n  ".join(out)


def svg(w, h, body, title):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" role="img" aria-label="{title}">\n'
            f'  <title>{title}</title>\n  {body}\n</svg>\n')


def app_icon(variant: str = "dark") -> str:
    S = 1024
    if variant == "dark":
        bg = ('<linearGradient id="bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#1A202B"/>'
              '<stop offset="1" stop-color="#0B0E13"/></linearGradient>')
        panel, dots = "#F4F7FA", "#9AA3AF"
    else:
        bg = ('<linearGradient id="bg" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#2A6BE0"/>'
              '<stop offset="1" stop-color="#16B9E6"/></linearGradient>')
        panel, dots = "#FFFFFF", "#9AA3AF"
    edge = 742
    body = f'''<defs>{bg}<clipPath id="tile"><rect width="{S}" height="{S}" rx="228"/></clipPath></defs>
  <g clip-path="url(#tile)">
    <rect width="{S}" height="{S}" fill="url(#bg)"/>
    <rect y="{edge}" width="{S}" height="{S - edge}" fill="{panel}"/>
    <rect y="{edge}" width="{S}" height="10" fill="#000" fill-opacity=".06"/>
    <circle cx="806" cy="{edge + 62}" r="15" fill="none" stroke="{dots}" stroke-width="7"/>
    <circle cx="856" cy="{edge + 62}" r="15" fill="none" stroke="{dots}" stroke-width="7"/>
    <circle cx="906" cy="{edge + 62}" r="15" fill="none" stroke="{dots}" stroke-width="7"/>
    <rect x="118" y="{edge + 112}" width="330" height="16" rx="8" fill="#D7DDE4"/>
    {voxy(512, edge, 262, eye=1.32)}
  </g>
  <rect x="2" y="2" width="{S - 4}" height="{S - 4}" rx="226" fill="none" stroke="#FFFFFF" stroke-opacity=".07" stroke-width="4"/>'''
    return svg(S, S, body, "Agent Buddy")


def mark() -> str:
    # Voxy alone, hands gripping an implied edge; square viewBox with padding
    S = 512
    return svg(S, S, voxy(256, 372, 150, eye=1.32), "Agent Buddy mark")


def favicon() -> str:
    # 32-unit grid simplified: no hands, bigger eyes, no catchlight shadow
    S = 64
    body = voxy(32, 60, 29, look=(0.25, 0.05), hands=None, eye=1.45)
    return svg(S, S, body, "Agent Buddy")


def tray(color="#000000") -> str:
    S = 32
    return svg(S, S, mono_mask_voxy(16, 28.5, 13.5, color=color, hands=False), "Agent Buddy")


def lockup(theme="light") -> str:
    W, H = 1360, 400
    ink = INK if theme == "light" else "#F5F7FA"
    sub = "#5B6472" if theme == "light" else "#AEB4BF"
    g = voxy(200, 300, 128, eye=1.32)
    edge = f'<rect x="40" y="300" width="320" height="8" rx="4" fill="{ink}" fill-opacity=".9"/>'
    txt = (f'<text x="400" y="246" font-family="Inter, Segoe UI, Helvetica Neue, Arial, sans-serif" font-size="150" '
           f'font-weight="800" letter-spacing="-4" fill="{ink}">Agent<tspan font-weight="500" dx="28">Buddy</tspan></text>'
           f'<text x="404" y="318" font-family="JetBrains Mono, Cascadia Code, Consolas, monospace" font-size="34" fill="{sub}" '
           f'letter-spacing="2">Visual feedback for AI agents</text>')
    bg = '' if theme == "light" else f'<rect width="{W}" height="{H}" rx="40" fill="{INK}"/>'
    return svg(W, H, bg + edge + g + txt, "Agent Buddy")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    files = {
        "agent-buddy-app-icon.svg": app_icon("dark"),
        "agent-buddy-app-icon-bright.svg": app_icon("bright"),
        "agent-buddy-mark.svg": mark(),
        "agent-buddy-favicon.svg": favicon(),
        "agent-buddy-tray-template.svg": tray("#000000"),
        "agent-buddy-tray-light.svg": tray("#FFFFFF"),
        "agent-buddy-lockup-light.svg": lockup("light"),
        "agent-buddy-lockup-dark.svg": lockup("dark"),
    }
    for name, text in files.items():
        (OUT / name).write_text(text, encoding="utf-8", newline="\n")
        print("wrote", OUT / name)


if __name__ == "__main__":
    main()
