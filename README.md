# agent-buddy

Standalone cross-platform **AI Agent Operation Visualization** daemon, thin multi-language SDKs (**Rust**, **Python**, **Node.js / TypeScript / Web**, **C++17**, and **Zero-SDK HTTP/JSONL**), Voxy design system, and portable sprite/FX asset kit for **any AI agent runtime, MCP workflow, CUA controller, or creative host** (**DCC Buddy** is the productized DCC edition).

`agent-buddy` decouples visual AI presence (**Voxy** `classic` & `fold` profiles + custom skins), operator-facing desk choreography, swarm cursors, LiDAR scan feedback, 2D screen-space viewport overlays, and occlusion-safe capture gating from host processes (Blender, Maya, Houdini, 3ds Max, Unreal, Photoshop, Chrome, Excel, Notepad, or any custom app) and agent runtimes — **without host hooks or WebView occlusion**.

---

## Visual Showcase

| Classic Desk Choreography | Offline Sprite & FX Workbench (104 entries · 344 frames) |
| :---: | :---: |
| ![Voxy Operator-Facing Desk & Comic Smear Paws](docs/assets/voxy/desk-pose-study.webp) | ![Voxy Sprite & FX Asset Workbench](docs/assets/voxy/sprite-workbench.webp) |
| **Foldbook Concept Study (Shape-First Specialists)** | **Classic vs. Fold Engineering Atlas (`voxy-family-plates.svg`)** |
| ![Fold Tab Specialist Silhouettes](docs/assets/persona/fold-tab/shape.webp) | ![Voxy Family Atlas](docs/design/voxy-family-plates.svg) |

### Interactive & Machine-Readable Entry Points

- **Daemon & SDK Guide**: [`docs/USING-DAEMON.md`](docs/USING-DAEMON.md) · [`brand/README.md`](brand/README.md) · [`assets/skins/`](assets/skins/voxy-default.skin.json)
- **Hook-Free Agent Integration & Token Accounting**: [`docs/integration/agent-context.md`](docs/integration/agent-context.md) · [中文集成指南 (`docs/integration/agent-guide.zh-CN.md`)](docs/integration/agent-guide.zh-CN.md) · [Skills & Transports (`docs/integration/skill-and-transports.md`)](docs/integration/skill-and-transports.md) · [Token Accounting (`docs/integration/token-accounting.md`)](docs/integration/token-accounting.md)
- **Multi-Language SDKs & Zero-SDK Examples**: [Rust (`crates/agent-buddy-client`)](crates/agent-buddy-client) · [Python (`python/`)](python/README.md) · [Node.js / TypeScript / Web (`js/`)](js/README.md) · [C++17 Header-Only (`cpp/`)](cpp/README.md) · [Zero-SDK Shell/curl (`examples/no-sdk/`)](examples/no-sdk/README.md) · [Portable Skill (`examples/skills/report-agent-work/`)](examples/skills/report-agent-work/README.md)
- **Agent Implementation Handbook**: [`docs/design/README.md`](docs/design/README.md) · [`voxy-family.v1.json`](docs/design/voxy-family.v1.json) (tokens) · [`resolve-voxy.cjs`](docs/design/resolve-voxy.cjs) (pure frame resolver) · [`voxy-cases.v1.json`](docs/design/voxy-cases.v1.json) (40 cross-language golden cases)
- **Sprite & FX Asset Workbench**: [`docs/design/sprites/index.html`](docs/design/sprites/index.html) (offline browser tool) · [`index.v1.json`](docs/design/sprites/index.v1.json) (agent/crawler manifest) · [`docs/design/sprites/README.md`](docs/design/sprites/README.md) (CLI & FX recipe guide)
- **Standalone / Cross-Platform Guide & Skills**: [`docs/PORTABILITY.md`](docs/PORTABILITY.md) · [`skills/README.md`](skills/README.md) · [`examples/portable/atlas-viewer.html`](examples/portable/atlas-viewer.html)
- **Interactive Artbooks**: [Classic 12-Chapter Comic Model Book (`docs/agent-buddy-spec.html`)](docs/agent-buddy-spec.html) · [Foldbook 6-Plate Concept Study (`docs/voxy-foldbook.html`)](docs/voxy-foldbook.html)

---

## Install

Install the official `dccmcp` CLI from the [dcc-mcp-cli repository](https://github.com/dcc-mcp/dcc-mcp-cli); `dcc-mcp-cli` remains as a compatibility command alias. The CLI is the standard path for enabling bundled DCC-MCP components, including the companion daemon and its thin client SDK.

Linux and macOS:

```bash
curl -fL https://raw.githubusercontent.com/dcc-mcp/dcc-mcp-cli/main/scripts/install-cli.sh -o install-cli.sh
cat install-cli.sh
sh ./install-cli.sh
```

Windows PowerShell:

```powershell
Invoke-WebRequest https://raw.githubusercontent.com/dcc-mcp/dcc-mcp-cli/main/scripts/install-cli.ps1 -OutFile .\install-cli.ps1
Get-Content -Raw .\install-cli.ps1
& .\install-cli.ps1
```

The installer places `dccmcp` on `PATH` and creates the `dcc-mcp-cli` compatibility alias beside it. To ensure the companion daemon on demand, use the CLI component flow described in [RFC-0002](docs/RFC-0002-product-distribution-and-cli.md):

```bash
dccmcp components ensure agent-buddy
```

Run `dccmcp update` to keep the CLI on the current release. The daemon itself can also be built from source or started directly as described in [Using `agent-buddy-daemon`](docs/USING-DAEMON.md).

## Architecture Highlights

- **Single-Process Machine-Wide Daemon (`agent-buddy-daemon`)**: Owns the OS transparent overlay surface, 60–120 FPS Voxy / custom-skin animation loop (`assets/skins/`), particle FX, and multi-window capture exclusion over unified `ipckit` IPC.
  - Windows endpoint: `\\.\pipe\agent-buddy-v1`
  - macOS / Linux endpoint: `~/.dcc-mcp/buddy.sock`
- **Ultra-Thin Non-Blocking Client SDKs (Rust & Python)**:
  - Non-blocking fire-and-forget IPC emit path (ring-buffered / drop-on-full so host UI threads and Python GIL are never blocked; target `< 5µs` emit, `< 2ns` headless no-op via `AGENT_BUDDY_DISABLE=1` or absent daemon — benchmarked via `vx just bench`).
  - Shared by **DCC-MCP Gateway**, **DCC-CUA Host**, and custom studio adapters.
- **Atomic Occlusion Handoff (`YieldOverlay`)**: 15 ms synchronous `YieldOverlay { hwnd, token }` → `YieldOverlayAck` protocol with multi-window tracking and stale ACK draining for CUA `pixels_only` zero-trust captures.
- **Native ORAV Closed-Loop Events**: First-class `Observe → Reflect → Act → Verify` lifecycle events and universal status bridge (`RFC-0002`).
- **5-Tier Deterministic Priority Arbitrator (`P0 → P4`)**:
  1. **`P0` Capture Gate (`pixels_only`, `≤ 16 ms`)**: Clear all overlay layers (`draw: false`, `layers: []`) before sampling host pixels.
  2. **`P1` Human Preemption (`≤ 120 ms`)**: Immediately release paws & gaze lock (`0.52` alpha, or `0.18` in corner dock; click-through).
  3. **`P2` Active Tool & Gaze Lock**: Pupils acquire target before contact (`92 / 60 / 92 / 156 ms` tap beat or explicit `tool.held`); `≥ 1.4r` viewport stand-off; matched same-ID read-back required before `✓`; read-only `camera` (`sceneMutations: 0`) never shows a write check.
  4. **`P3` Task & Dispatch Beat**: Explicit `routine / work / consult / chat` poses and `split / merge` staging (`220 ms` stagger).
  5. **`P4` Ambient Mood & Collar Wardrobe**: Optional below-mouth collar (`y ≥ 0.46r`), omitted at micro scale (`r < 14 pt`).

---

## Canonical 8-Role Artist Roster (`classic` & `fold`)

Both appearances share the exact same role IDs, primary/bevel colors (authoritative in [`crates/agent-buddy-protocol/src/roster.rs`](crates/agent-buddy-protocol/src/roster.rs)), targets, and read-back gates. `classic` is the default; `fold` turns each specialist's tool into its silhouette while keeping a shared milk face, detached white sphere paws, and cyan temple fold tab:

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

![DCC Viewport Selection & 3D Transform Gizmo Lab](docs/assets/voxy/showcase-dcc-ops.webp)

---

## Standalone & Cross-Platform Use (No DCC Required)

You do **not** need Maya, Blender, Rust, or `agent-buddy-daemon` to reuse Voxy's design system, 344-frame sprite/FX kit, or behavior contract in another product, web app, desktop pet, or AI agent host. See [`docs/PORTABILITY.md`](docs/PORTABILITY.md) for browser-only, Node.js, Python 3 stdlib, and game-engine workflows.

### Portable Agent Skills (`skills/`)

Copy either skill folder into your agent platform's skills directory (e.g. `.agents/skills/<name>/` for Codex/Antigravity, `.claude/skills/<name>/` for Claude Code, or pass `SKILL.md` directly to any agent):

| Skill | Purpose | Entry |
| :--- | :--- | :--- |
| **`voxy-asset-kit`** | Discover/filter sprites & FX by stable ID, emit standalone SVGs, export `dcc-cua.skin.v1` 5-state PNG or 4×5 atlas packs, and author new declarative FX recipes without editing HTML | [`skills/voxy-asset-kit/SKILL.md`](skills/voxy-asset-kit/SKILL.md) |
| **`voxy-behavior-port`** | Port `classic` + `fold` visual tokens, `P0 → P4` priority gating, gaze/paw timing, and 40 golden test vectors into Rust, Python, TypeScript, C++, Unity, or Web | [`skills/voxy-behavior-port/SKILL.md`](skills/voxy-behavior-port/SKILL.md) |

---

## Quick Start

### Rust Client SDK (`crates.io`) & Daemon

```toml
[dependencies]
agent-buddy-client = "0.2"
agent-buddy-protocol = "0.2"
```

```rust
use agent_buddy_client::BuddyClient;
use agent_buddy_protocol::{BuddyRole, BuddyStatus, OravPhase};

let client = BuddyClient::try_connect();
client.session_start("lead", BuddyRole::Lead, None, "Lead Orchestrator", Some("maya"), None);
client.status("lead", BuddyStatus::Capture, Some("Scanning Maya viewport"), None, None);
client.orav("lead", OravPhase::Observe, None, None, None);
let ack = client.yield_overlay_default(Some(0x001A_0B2C));
```

```bash
cargo install agent-buddy-daemon
```

### Python Thin Client (Zero Dependencies)

```python
from agent_buddy import BuddyClient, BuddyRole, BuddyStatus, OravPhase

client = BuddyClient.try_connect()
client.session_start("lead", role=BuddyRole.LEAD, label="Lead Orchestrator")
client.emit_status("lead", BuddyStatus.CAPTURE, detail="Scanning Maya viewport")
client.emit_orav("lead", OravPhase.OBSERVE)
ack = client.yield_overlay(hwnd=0x001A0B2C, timeout_ms=15)
```

When `agent-buddy-daemon` is not running (CI, headless farm, or `AGENT_BUDDY_DISABLE=1`), all calls degrade cleanly to an in-memory no-op without raising exceptions or blocking the caller.

### Node.js / TypeScript / Web (`js/`) & C++17 Header-Only (`cpp/`) & Zero-SDK (`examples/no-sdk/`)

- **Node.js / TypeScript / Browser**: [`js/README.md`](js/README.md) (`agent-buddy` + `agent-buddy/web` over loopback HTTP/SSE)
- **C++17 Header-Only**: [`cpp/README.md`](cpp/README.md) (`cpp/include/agent_buddy/client.hpp`, CMake/CTest verified)
- **Zero-SDK (PowerShell / POSIX `curl`)**: [`examples/no-sdk/README.md`](examples/no-sdk/README.md)
- **Hook-Free Context Injection & Portable Skill**: [`docs/integration/agent-context.md`](docs/integration/agent-context.md) · [`examples/skills/report-agent-work/SKILL.md`](examples/skills/report-agent-work/SKILL.md) · [`examples/portable-progress/README.md`](examples/portable-progress/README.md)
- **Complex-Task & Live Showcase Docs**: [`docs/showcase/complex-task/transcript.md`](docs/showcase/complex-task/transcript.md) · [`docs/showcase/live/README.md`](docs/showcase/live/README.md)

### Development (`vx` + `just`) & Design/Sprite Verification (`Node.js 22+`)

```bash
# Rust + Python + daemon smoke & benchmark
vx just --list
vx just test
vx just bench

# Design tokens, behavior golden cases, 344-frame sprite catalog & portability tests
node --test docs/tests/*.test.cjs
node docs/design/build-voxy-plates.cjs --check
node docs/design/sprites/build-catalog.cjs --check

# Query/emit sprites or build a reproducible offline portable ZIP
node docs/design/sprites/build-catalog.cjs list --profile fold --role model --state work
node docs/design/sprites/build-catalog.cjs emit sprite.fold.model.work --frame 2 --out model-contact.svg
node scripts/pack-voxy-kit.cjs --out ./voxy-portable-kit.zip
```

---

## Repository Layout

```text
agent-buddy/
├── Cargo.toml                              # Rust workspace
├── vx.toml / vx.lock / justfile            # Unified VX toolchain & task runner recipes
├── crates/
│   ├── agent-buddy-protocol/                 # Protocol v2 wire types, skins, YieldOverlay, 8-role roster
│   ├── agent-buddy-client/                   # Non-blocking Rust IPC client SDK with headless no-op
│   └── agent-buddy-daemon/                   # Cross-platform companion daemon & Voxy overlay renderer
├── python/
│   ├── pyproject.toml                      # Zero-dep pure-Python package metadata
│   ├── agent_buddy/__init__.py               # Zero-dep Python thin client SDK
│   └── tests/test_client.py                # Unit tests
├── assets/skins/                           # Built-in dcc-cua.skin.v1 presets & custom sprite example
├── brand/                                  # Deterministic Voxy logo family (SVG/PNG/ICO)
├── skills/                                 # Portable Agent Skills (voxy-asset-kit, voxy-behavior-port)
├── examples/portable/                      # Zero-DCC examples (HTML/CSS atlas viewer, Python stdlib CLI)
├── scripts/                                # Release packaging & reproducible portable kit ZIP builder
├── docs/
│   ├── USING-DAEMON.md                     # How to integrate & reuse agent-buddy-daemon
│   ├── PORTABILITY.md                      # Standalone & cross-platform integration guide
│   ├── design/                             # Agent handbook, voxy-family.v1.json, resolve-voxy.cjs,
│   │   ├── voxy-family-plates.svg          #   40 golden cases, generated atlas, and
│   │   └── sprites/                        #   104-entry / 344-frame sprite & FX workbench + examples
│   ├── agent-buddy-spec.html                 # 12-chapter interactive Classic Voxy model book & DCC ops lab
│   ├── voxy-foldbook.html                  # 6-plate Fold Tab character concept study
│   ├── DESIGN-SPEC-voxy-family.md          # Classic v1 SDF geometry & 8-role specification
│   ├── RFC-0001-agent-buddy-architecture.md  # Core daemon & IPC architecture specification
│   ├── RFC-0002-product-distribution-and-cli.md # Status bridge, desktop brand & distribution
│   └── tests/                              # Node.js contract, model-book, sprite & portability tests
└── .github/workflows/                      # Rust + Python CI & release workflows
```

## Documentation

- [Using `agent-buddy-daemon`](docs/USING-DAEMON.md) · [Brand Kit](brand/README.md)
- [Voxy Family Agent Implementation Handbook (`docs/design/README.md`)](docs/design/README.md)
- [Voxy Sprite & FX Asset Guide (`docs/design/sprites/README.md`)](docs/design/sprites/README.md) · [Offline Workbench (`docs/design/sprites/index.html`)](docs/design/sprites/index.html)
- [Standalone & Cross-Platform Portability Guide (`docs/PORTABILITY.md`)](docs/PORTABILITY.md) · [Portable Skills (`skills/README.md`)](skills/README.md)
- [Classic Interactive Comic Model Book (`docs/agent-buddy-spec.html`)](docs/agent-buddy-spec.html) · [Foldbook Concept Study (`docs/voxy-foldbook.html`)](docs/voxy-foldbook.html)
- [Classic Voxy Geometry Spec (`docs/DESIGN-SPEC-voxy-family.md`)](docs/DESIGN-SPEC-voxy-family.md) · [RFC-0001](docs/RFC-0001-agent-buddy-architecture.md) · [RFC-0002](docs/RFC-0002-product-distribution-and-cli.md)

## License

MIT
