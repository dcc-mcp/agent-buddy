# Agent Body brand kit

Generated from the canonical Voxy geometry (voxy.spec.v1). Do not hand-edit the SVGs; change `generate_logo.py` and re-export.

Run from `brand/`:

```powershell
uv run --no-project python generate_logo.py .
uv run --no-project --with resvg-py --with pillow python export_png.py
```

| File | Use |
|---|---|
| `agent-body-app-icon.svg` / `png/agent-body-{48..1024}.png` / `ico/agent-body.ico` | App icon (dark tile): installer, dock, taskbar, Tauri `src-tauri/icons` |
| `agent-body-app-icon-bright.svg` | Bright tile for marketing and light surfaces |
| `agent-body-mark.svg` | Voxy mark for web nav, README, in-app header |
| `agent-body-favicon.svg` / `ico/favicon.ico` / `png/agent-body-{16,24,32}.png` | Small sizes (≤ 32 px): no hands, larger eyes |
| `agent-body-tray-template.svg` / `agent-body-tray-light.svg` | macOS menu-bar template image / Windows tray on dark taskbar |
| `agent-body-lockup-{light,dark}.svg` | Mark + wordmark |

Rules:

- The crown is not part of the logo. Gold is reserved for the Lead agent at runtime.
- Keep clear space of at least one hand-width (0.53 r) around the mark.
- Do not recolour the cube outside the role palette.
- Outline the wordmark text before print or store submission.
- See the [distribution RFC](../docs/RFC-0002-product-distribution-and-cli.md) for historical brand provenance; it does not establish trademark clearance for Agent Body.
