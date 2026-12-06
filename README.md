# dcc-buddy

Cross-platform visual AI companion **design system, portable sprite/FX asset kit, and thin IPC SDK** for **DCC-MCP**, **DCC-CUA**, and standalone agent hosts.

`dcc-buddy` defines **Voxy** (`classic` SubD cube & `fold` soft-tab profiles), operator-facing desk choreography, 2D screen-space DCC viewport primitives, deterministic `P0 → P4` priority gating, and a non-blocking Rust/Python JSONL IPC layer designed to stay decoupled from creative host processes (Maya, Blender, Houdini, 3ds Max, Unreal, Photoshop, browsers, or custom apps).

---

## Visual Showcase

| Classic Desk Choreography | Offline Sprite & FX Workbench (104 entries · 344 frames) |
| :---: | :---: |
| ![Voxy Operator-Facing Desk & Comic Smear Paws](docs/assets/voxy/desk-pose-study.webp) | ![Voxy Sprite & FX Asset Workbench](docs/assets/voxy/sprite-workbench.webp) |
| **Foldbook Concept Study (Shape-First Specialists)** | **Classic vs. Fold Engineering Atlas (`voxy-family-plates.svg`)** |
| ![Fold Tab Specialist Silhouettes](docs/assets/persona/fold-tab/shape.webp) | ![Voxy Family Atlas](docs/design/voxy-family-plates.svg) |

### Interactive & Machine-Readable Entry Points

- **Agent Implementation Handbook**: [`docs/design/README.md`](docs/design/README.md) · [`voxy-family.v1.json`](docs/design/voxy-family.v1.json) (tokens) · [`resolve-voxy.cjs`](docs/design/resolve-voxy.cjs) (pure frame resolver) · [`voxy-cases.v1.json`](docs/design/voxy-cases.v1.json) (40 cross-language golden cases)
- **Sprite & FX Asset Workbench**: [`docs/design/sprites/index.html`](docs/design/sprites/index.html) (offline browser tool) · [`index.v1.json`](docs/design/sprites/index.v1.json) (crawler/agent manifest) · [`docs/design/sprites/README.md`](docs/design/sprites/README.md) (CLI & FX recipe guide)
- **Standalone / Cross-Platform Guide & Skills**: [`docs/PORTABILITY.md`](docs/PORTABILITY.md) · [`skills/README.md`](skills/README.md) · [`examples/portable/`](examples/portable/atlas-viewer.html)
- **Interactive Artbooks**: [Classic 12-Chapter Comic Model Book (`docs/dcc-buddy-spec.html`)](docs/dcc-buddy-spec.html) · [Foldbook 6-Plate Concept Study (`docs/voxy-foldbook.html`)](docs/voxy-foldbook.html)

---

## What Works Today vs. Planned Roadmap

To keep integration honest for both humans and AI agents, current deliverables and planned daemon phases are separated explicitly:

| Area | Status Today (This Checkout) | Planned (RFC-0001 Phase 2–4) |
| :--- | :--- | :--- |
| **Design Tokens & Reference Atlas** | **Shipped**: [`voxy-family.v1.json`](docs/design/voxy-family.v1.json), deterministic SVG generator (`build-voxy-plates.cjs --check`), mirrored against Rust `BuddyRole` | Additional specialist roles if added to `roster.rs` |
| **Behavior Contract & Golden Cases** | **Shipped**: Pure zero-dep [`resolve-voxy.cjs`](docs/design/resolve-voxy.cjs) + 40 golden cases (`P0` capture → `P4` ambient, matched read-back, `mouse.held`, reduced motion) | Native Rust port inside `dcc-buddy-daemon` |
| **Sprite & FX Asset Kit** | **Shipped**: 80 four-frame sprite sets (320 cels) + 8 three-frame FX (24 cels), offline HTML workbench, zero-JS JSON manifest, CLI emitter, PNG/atlas exporter (`export-skin.cjs`), ready-to-use `examples/fold-model/` pack | Live hot-swap loading inside native daemon |
| **Cross-Platform Portability & Skills** | **Shipped**: [`docs/PORTABILITY.md`](docs/PORTABILITY.md), pure HTML/CSS atlas viewer, Python stdlib asset CLI, 2 portable Agent Skills (`skills/`), reproducible ZIP packager (`scripts/pack-voxy-kit.cjs`) | — |
| **IPC Protocol & Client SDKs** | **Shipped (Phase 1)**: `dcc-buddy-protocol` (JSONL + 8-role roster), `dcc-buddy-client` (Rust non-blocking queue + headless no-op), `python/dcc_buddy` (stdlib client + unit tests) | Production OS pipe/socket stress benchmarks |
| **Daemon (`dcc-buddy-daemon`)** | **Phase 1 Scaffold**: CLI (`--endpoint`, `--stdio`, `--version`) & in-memory JSONL frame dispatcher (`DaemonState`) | Win32 DirectComposition / macOS CoreAnimation / Linux layer-shell transparent overlays, compositor-flushed `YieldOverlay` hide & TTL auto-restore, `dcc-mcp-obs` spotlight |

---

## Standalone & Cross-Platform Use (No DCC Required)

You do **not** need Maya, Blender, Rust, or `dcc-buddy-daemon` to reuse Voxy's design system, sprites, or behavior contract in another product, web app, desktop pet, or AI agent host. See [`docs/PORTABILITY.md`](docs/PORTABILITY.md) for the complete guide.

### Portable Agent Skills (`skills/`)

Copy either skill folder into your agent platform's skills directory (e.g. `.agents/skills/<name>/` for Codex/Antigravity, `.claude/skills/<name>/` for Claude Code, or pass the `SKILL.md` directly to any agent):

| Skill | Purpose | Entry |
| :--- | :--- | :--- |
| **`voxy-asset-kit`** | Discover/filter sprites & FX by stable ID, emit standalone SVGs, export `dcc-cua.skin.v1` 5-state PNG or 4×5 atlas packs, and author new declarative FX recipes without editing HTML | [`skills/voxy-asset-kit/SKILL.md`](skills/voxy-asset-kit/SKILL.md) |
| **`voxy-behavior-port`** | Port the `classic` + `fold` visual tokens, `P0 → P4` priority arbitrator, gaze/paw timing, and 40 golden test vectors into Rust, Python, TypeScript, C++, Unity, or Web | [`skills/voxy-behavior-port/SKILL.md`](skills/voxy-behavior-port/SKILL.md) |

### Pack a Self-Contained Offline Kit

Bundle the handbook, tokens, 344-frame sprite/FX catalog, offline workbench, portable examples, skills, and standalone tests into a single reproducible `.zip` (requires Node.js only):

```bash
node scripts/pack-voxy-kit.cjs --out ./voxy-portable-kit.zip
```

---

## Visual Companion & State System

### 1. Canonical 8-Role Artist Roster (`classic` & `fold`)

Both appearances share the exact same role IDs, primary/bevel colors (authoritative in [`crates/dcc-buddy-protocol/src/roster.rs`](crates/dcc-buddy-protocol/src/roster.rs)), targets, and read-back gates. `classic` is the default; `fold` turns each specialist's tool into its silhouette while keeping a shared milk face, detached white sphere paws, and cyan temple fold tab:

| Role ID | Specialist | Primary / Bevel | Classic Prop | Fold Silhouette | Typical Studio Ownership |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `lead` | **Voxy·Lead** | `#16B9E6` / `#0E84EE` | 3-Point Gold Crown (`#FACC15`) | `seed` (Milk Seed) | Top-bezel orchestrator, CUA desk operator, dispatch & verify |
| `model` | **Voxy·Model** | `#3B82F6` / `#1D4ED8` | Wireframe Cube | `topology_cube` (拓扑方糖) | Blockout, polygon topology, sub-object edits, UVs |
| `rig` | **Voxy·Rig** | `#8B5CF6` / `#6D28D9` | Joint Diamond | `joint_bean` (关节豆) | Skeleton chains, IK/FK controls, constraints, parenting |
| `skin` | **Voxy·Skin** | `#10B981` / `#047857` | Weight Brush | `brush_drop` (笔尖团) | `skinCluster` binding, weight painting, deformers |
| `anim` | **Voxy·Anim** | `#F43F5E` / `#BE123C` | Keyframe Halo (`◆`) | `frame_diamond` (帧章) | Timeline scrubbing, keyframe stamping, curve tangents |
| `param` | **Voxy·Param** | `#F59E0B` / `#B45309` | Param Dial | `detent_wheel` (刻度团) | Channel Box, Attribute Editor, numeric scrubbing |
| `lookdev` | **Voxy·Lookdev** | `#F97316` / `#C2410C` | Rim Light Orb | `light_drop` (灯滴) | Shader/GeoNode wiring, lighting, turntable & cook |
| `code` | **Voxy·Code** | `#EC4899` / `#BE185D` | `< >` Brackets | `folded_strip` (折页团) | Python/MEL scripts, tool panels, documentation |

### 2. 5-Tier Deterministic Priority Arbitrator (`P0 → P4`)

1. **`P0` Capture Gate (`pixels_only`, target `≤ 16 ms`)**: Clear all overlay layers (`draw: false`, `layers: []`) before sampling host pixels—zero residual pixels, labels, or ghosts.
2. **`P1` Human Preemption (target `≤ 120 ms`)**: Immediately release paws and gaze lock (`0.52` alpha, or `0.18` in corner dock; click-through) when the user moves the mouse or types.
3. **`P2` Active Tool & Gaze Lock**: Pupils acquire the target before contact (`92 / 60 / 92 / 156 ms` tap beat, or explicit `tool.held` for mouse drags); `≥ 1.4r` viewport stand-off; matched same-ID read-back required before `✓`; read-only `camera` never shows a write check.
4. **`P3` Task & Dispatch Beat**: Explicit `routine / work / consult / chat` poses and `split / merge` staging (`220 ms` stagger) when no tool is active.
5. **`P4` Ambient Mood & Collar Wardrobe**: Optional below-mouth collar (`y ≥ 0.46r`) for time/weather/mood; automatically omitted at micro scale (`r < 14 pt`).

### 3. DCC Viewport Primitives (`docs/dcc-buddy-spec.html#dcc-ops`)

![DCC Viewport Selection & 3D Transform Gizmo Lab](docs/assets/voxy/showcase-dcc-ops.webp)

All viewport feedback projects onto seven host-agnostic 2D screen-space primitives—`SelectionReticle`, `MarqueeRegion`, `GizmoTransform` (with pre-transform dashed ghost), `HierarchyDrop`, `GraphWire`, `TimelineKey`, and read-only `CameraNav` (`sceneMutations: 0`)—without injecting GPU hooks into host viewports.

---

## Quick Start

### Design System, Sprite Catalog & Portable Kit (Node.js 22+)

```bash
# Run all design, behavior, sprite library, and portability tests
node --test docs/tests/*.test.cjs

# Verify generated reference atlas & 104-entry sprite catalog are up to date
node docs/design/build-voxy-plates.cjs --check
node docs/design/sprites/build-catalog.cjs --check

# Project a single frame from the behavior contract
node docs/design/resolve-voxy.cjs

# Query or emit transparent SVG cels by stable ID
node docs/design/sprites/build-catalog.cjs list --profile fold --role model --state work
node docs/design/sprites/build-catalog.cjs emit sprite.fold.model.work --frame 2 --out model-contact.svg

# Export a 5-state PNG + 4x5 atlas skin pack (requires ImageMagick 7)
node docs/design/sprites/export-skin.cjs --profile fold --role model --out ./my-fold-model

# Build a self-contained portable ZIP (includes skills, examples, workbench, and tests)
node scripts/pack-voxy-kit.cjs --out ./voxy-portable-kit.zip
```

### Rust Workspace & Python Thin Client

```bash
cargo test --workspace
cargo run -p dcc-buddy-daemon -- --version
python -m unittest discover -s python/tests -v
```

```python
from dcc_buddy import BuddyClient, BuddyPhase, BuddyMood

client = BuddyClient.try_connect()
client.emit_phase(BuddyPhase.OBSERVE, summary="Scanning Maya viewport", mood=BuddyMood.CURIOUS)
ack = client.yield_overlay(hwnd=0x001A0B2C, timeout_ms=15)
```

When `dcc-buddy-daemon` is not running (CI, headless farm, or `DCC_BUDDY_DISABLE=1`), all SDK calls degrade cleanly to an in-memory no-op without raising exceptions or blocking the caller.

---

## Repository Layout

```text
dcc-buddy/
├── Cargo.toml                              # Rust workspace
├── crates/
│   ├── dcc-buddy-protocol/                 # JSONL wire types, YieldOverlay, authoritative 8-role roster
│   ├── dcc-buddy-client/                   # Non-blocking Rust IPC client SDK with headless no-op
│   └── dcc-buddy-daemon/                   # Phase 1 daemon CLI & in-memory JSONL frame dispatcher
├── python/
│   ├── dcc_buddy/__init__.py               # Zero-dependency Python thin IPC client SDK
│   └── tests/test_client.py                # Python SDK unit tests
├── skills/
│   ├── README.md                           # Cross-platform agent skill installation & starter prompts
│   ├── voxy-asset-kit/SKILL.md             # Portable skill: browse, emit & extend sprites/FX/skins
│   └── voxy-behavior-port/SKILL.md         # Portable skill: port tokens, P0–P4 gates & golden vectors
├── examples/
│   └── portable/                           # Zero-DCC examples (HTML/CSS atlas viewer, Python stdlib CLI)
├── scripts/
│   └── pack-voxy-kit.cjs                   # Zero-dependency reproducible ZIP kit packager
├── docs/
│   ├── PORTABILITY.md                      # Standalone & cross-platform integration guide
│   ├── design/                             # Agent handbook, voxy-family.v1.json, resolve-voxy.cjs,
│   │   ├── voxy-family-plates.svg          #   40 golden cases, generated atlas, and
│   │   └── sprites/                        #   104-entry / 344-frame sprite & FX workbench + examples
│   ├── dcc-buddy-spec.html                 # 12-chapter interactive Classic Voxy model book
│   ├── voxy-foldbook.html                  # 6-plate Fold Tab character concept book
│   ├── DESIGN-SPEC-voxy-family.md          # Classic v1 SDF geometry & 8-role specification
│   ├── RFC-0001-dcc-buddy-architecture.md  # Daemon architecture, IPC protocol & Phase 1–4 roadmap
│   └── tests/                              # Node.js contract, model-book, sprite & portability tests
└── .github/workflows/ci.yml                # Rust + Python CI
```

## Documentation

- [Voxy Family Agent Implementation Handbook (`docs/design/README.md`)](docs/design/README.md)
- [Voxy Sprite & FX Asset Guide (`docs/design/sprites/README.md`)](docs/design/sprites/README.md) · [Offline Workbench (`docs/design/sprites/index.html`)](docs/design/sprites/index.html)
- [Standalone & Cross-Platform Portability Guide (`docs/PORTABILITY.md`)](docs/PORTABILITY.md) · [Portable Skills (`skills/README.md`)](skills/README.md)
- [Classic Interactive Comic Model Book (`docs/dcc-buddy-spec.html`)](docs/dcc-buddy-spec.html) · [Foldbook Concept Study (`docs/voxy-foldbook.html`)](docs/voxy-foldbook.html)
- [Classic Voxy Geometry Spec (`docs/DESIGN-SPEC-voxy-family.md`)](docs/DESIGN-SPEC-voxy-family.md) · [RFC-0001 Architecture (`docs/RFC-0001-dcc-buddy-architecture.md`)](docs/RFC-0001-dcc-buddy-architecture.md)

## License

MIT
