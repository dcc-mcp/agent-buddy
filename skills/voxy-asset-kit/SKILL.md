---
name: voxy-asset-kit
description: Discover, filter, emit, and extend Voxy transparent sprite and FX assets or export dcc-cua.skin.v1 PNG and 4x5 atlas packs from an Agent Buddy checkout or extracted kit. Use when an agent needs Voxy sprites, overlay FX, skin JSONs, or new declarative FX recipes without scraping HTML.
---

# Voxy Asset Kit

Use the machine-readable asset catalog in a **agent-buddy** checkout or extracted portable kit (`KIT_ROOT`). Never resolve assets relative to where this skill was copied; always confirm `KIT_ROOT` contains `docs/design/sprites/index.v1.json` first.

## Quick Start (Run From `KIT_ROOT`)

```bash
# 1. Discover entries by stable ID (no HTML scraping required)
node docs/design/sprites/build-catalog.cjs list --profile fold --role model --state work

# 2. Emit one transparent SVG cel (frame 0..3 for sprites; frame is in ID for FX)
node docs/design/sprites/build-catalog.cjs emit sprite.fold.model.work --frame 2 --out ./model-contact.svg
node docs/design/sprites/build-catalog.cjs emit fx.selection-corners.1 --role rig --size 256 --out ./rig-select.svg

# 3. Export a 5-state PNG + 4x5 atlas skin pack into a NEW directory (needs ImageMagick 7)
node docs/design/sprites/export-skin.cjs --profile fold --role model --out ./my-fold-model
```

## Core Rules

- **Read JSON, not screenshots**: Parse `docs/design/sprites/index.v1.json` (`schema: "voxy.asset-index.v1"`, 104 entries / 344 frames). Sprite IDs are `sprite.<profile>.<role>.<state>`; FX IDs are `fx.<effect>.<frame>`.
- **Frame 0 vs. contact frame**: `entry.svg` is canonical frame `0` (also used for the 5-state PNG pack). For `work`, frames `0..3` map to `acquire / reach / contact / release`—pass `--frame 2` when you need the squashed contact cel.
- **Keep FX separate from body sprites**: Never bake checkmarks or warning icons into body PNGs. Map a live snapshot to `{body, effects}` via `docs/design/sprites/select-assets.cjs`, which enforces `P0` capture (`body: null`) and `P1` human yield.
- **Preserve handedness**: Keep `sprites.flip_with_gaze: false` so Fold's viewer-right cyan tab and Classic's left-bottom bevel never mirror.
- **Safe exports only**: Always export to a brand-new path (`--out` must not exist). Never write into `.dcc-mcp/`, `.dcc-cua/`, or claim a live daemon skin was activated.

## Adding a Declarative FX Without Editing HTML

1. Start from `docs/design/sprites/examples/double-tap.fx.json` (3 frames of bounded `path`, `circle`, or `line` primitives in a `128×128` viewBox, using `$primary`, `$bevel`, `$ink`, `$success`, or `$warning`).
2. Append the effect object to `docs/design/sprites/effects.v1.json` using an allowed `gate` (`reach`, `contact`, `selection`, `unverified-transform`, `rotate`, `graph`, `verified`, `mismatch`).
3. Rebuild and verify:

```bash
node docs/design/sprites/build-catalog.cjs
node docs/design/sprites/build-catalog.cjs --check
node --test docs/tests/voxy-sprite-library.test.cjs
```

## Without Node.js

- **Browser only**: Open `docs/design/sprites/index.html` directly to filter, inspect at `24 / 128 / 256 px`, and download transparent SVG, PNG, strip PNG, or inline 5-state `dcc-cua.skin.v1` JSON.
- **Python 3 stdlib**: Run `python examples/portable/voxy_assets.py --root <KIT_ROOT> list --profile fold --role model`.
- **Full guide**: Read `docs/design/sprites/README.md` and `docs/PORTABILITY.md`.
