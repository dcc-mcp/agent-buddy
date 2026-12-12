# Agent Buddy brand kit

The Studio lockups in [light](lockup-light.svg) and [dark](lockup-dark.svg) go with the [Windows application icon](../crates/agent-buddy-daemon/studio/brand/app.ico). The daemon build embeds that icon in both Windows executables. The source is the Buddy kit from DCC-MCP Studio.

## Legacy Voxy kit

The original Voxy files below use `voxy.spec.v1`. Regenerate only those files with the scripts below.

Run from `brand/`:

```powershell
uv run --no-project python generate_logo.py .
uv run --no-project --with resvg-py --with pillow python export_png.py
```

| File | Use |
|---|---|
| `agent-buddy-app-icon.svg` / `png/agent-buddy-{48..1024}.png` / `ico/agent-buddy.ico` | App icon (dark tile): installer, dock, taskbar, Tauri `src-tauri/icons` |
| `agent-buddy-app-icon-bright.svg` | Bright tile for marketing and light surfaces |
| `agent-buddy-mark.svg` | Voxy mark for web nav, README, in-app header |
| `agent-buddy-favicon.svg` / `ico/favicon.ico` / `png/agent-buddy-{16,24,32}.png` | Small sizes (≤ 32 px): no hands, larger eyes |
| `agent-buddy-tray-template.svg` / `agent-buddy-tray-light.svg` | macOS menu-bar template image / Windows tray on dark taskbar |
| `agent-buddy-lockup-{light,dark}.svg` | Mark + wordmark |

Rules:

- The crown is not part of the logo. Gold is reserved for the Lead agent at runtime.
- Keep clear space of at least one hand-width (0.53 r) around the mark.
- Do not recolour the cube outside the role palette.
- Outline the wordmark text before print or store submission.
- See the [distribution RFC](../docs/RFC-0002-product-distribution-and-cli.md) for historical brand provenance; it does not establish trademark clearance for Agent Buddy.
