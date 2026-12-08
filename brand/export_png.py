"""Export PNG/ICO assets from the Agent Buddy SVG logo family.

Usage (from brand/):
    uv run --no-project python generate_logo.py .
    uv run --no-project --with resvg-py --with pillow python export_png.py
"""
import io
import pathlib

import resvg_py
from PIL import Image

D = pathlib.Path(__file__).resolve().parent
(D / "png").mkdir(exist_ok=True)
(D / "ico").mkdir(exist_ok=True)


def render(name, w, h=None):
    b = resvg_py.svg_to_bytes(svg_path=str(D / name), width=w, height=h or w)
    return Image.open(io.BytesIO(bytes(b))).convert("RGBA")


def main():
    icons = {}
    for s in (16, 24, 32, 48, 64, 128, 256, 512, 1024):
        src = "agent-buddy-favicon.svg" if s <= 32 else "agent-buddy-app-icon.svg"
        icons[s] = render(src, s)
        icons[s].save(D / "png" / f"agent-buddy-{s}.png")
    render("agent-buddy-app-icon-bright.svg", 512).save(D / "png" / "agent-buddy-bright-512.png")
    render("agent-buddy-mark.svg", 512).save(D / "png" / "agent-buddy-mark-512.png")
    for s in (16, 32, 64):
        render("agent-buddy-tray-template.svg", s).save(D / "png" / f"agent-buddy-tray-template-{s}.png")
        render("agent-buddy-tray-light.svg", s).save(D / "png" / f"agent-buddy-tray-light-{s}.png")
    render("agent-buddy-lockup-light.svg", 1360, 400).save(D / "png" / "agent-buddy-lockup-light.png")
    render("agent-buddy-lockup-dark.svg", 1360, 400).save(D / "png" / "agent-buddy-lockup-dark.png")
    ico_sizes = (16, 24, 32, 48, 64, 128, 256)
    icons[256].save(D / "ico" / "agent-buddy.ico", sizes=[(s, s) for s in ico_sizes],
                    append_images=[icons[s] for s in ico_sizes[:-1]])
    icons[32].save(D / "ico" / "favicon.ico", sizes=[(16, 16), (32, 32)], append_images=[icons[16]])
    print("exported to", D / "png", "and", D / "ico")


if __name__ == "__main__":
    main()
