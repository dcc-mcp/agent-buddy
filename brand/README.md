# DCC Buddy brand kit

Generated from the canonical Voxy geometry (voxy.spec.v1). Do not hand-edit the SVGs; change `generate_logo.py` and re-export.

```powershell
uv run --no-project python generate_logo.py .
uv run --no-project --with resvg-py --with pillow python export_png.py
```

| File | Use |
|---|---|
| `dcc-buddy-app-icon.svg` / `png/dcc-buddy-{48..1024}.png` / `ico/dcc-buddy.ico` | App icon (dark tile): installer, dock, taskbar, Tauri `src-tauri/icons` |
| `dcc-buddy-app-icon-bright.svg` | Bright tile for marketing and light surfaces |
| `dcc-buddy-mark.svg` | Voxy mark for web nav, README, in-app header |
| `dcc-buddy-favicon.svg` / `ico/favicon.ico` / `png/dcc-buddy-{16,24,32}.png` | Small sizes (≤ 32 px): no hands, larger eyes |
| `dcc-buddy-tray-template.svg` / `dcc-buddy-tray-light.svg` | macOS menu-bar template image / Windows tray on dark taskbar |
| `dcc-buddy-lockup-{light,dark}.svg` | Mark + wordmark |

Rules:

- The crown is not part of the logo. Gold is reserved for the Lead agent at runtime.
- Keep clear space of at least one hand-width (0.53 r) around the mark.
- Do not recolour the cube outside the role palette.
- Outline the wordmark text before print or store submission.
- Trademark clearance for "DCC Buddy" is pending. See `docs/RFC-0002-product-distribution-and-cli.md`.
