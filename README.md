# dcc-buddy

Standalone cross-platform visual AI companion daemon & thin IPC SDK for **DCC-MCP** and **DCC-CUA**.

`dcc-buddy` decouples expressive AI character presence (**Voxy** & custom skins), operator-facing desk input visualization, 2D screen-space DCC viewport overlays, and atomic occlusion-safe capture gating from creative host processes (Maya, Blender, Houdini, 3ds Max, Unreal, Photoshop, Chrome, etc.) and agent runtimes.

![Voxy Operator-Facing Desk & Comic Smear Paws](docs/assets/voxy/desk-pose-study.webp)

> **Interactive Specification**: Open [`docs/dcc-buddy-spec.html`](docs/dcc-buddy-spec.html) in any browser to explore the 12-chapter live model book (interactive CUA desk, 3D DCC viewport operations lab, real-mouse pet physics, and contextual acting theatre).

---

## Visual Companion & State System

### 1. CUA Desk Mode vs. MCP Specialist Swarm

| Execution Route | Visual Staging | Hand & Eye Choreography | Window Adaptation |
| :--- | :--- | :--- | :--- |
| **CUA (Main Agent at Desk)** | Single crowned `Lead` Voxy behind an operator-facing 65% keyboard & mouse (mouse on viewer-left / Voxy's right hand; `Space` nearest Voxy) | Pupils acquire target key/button **before** contact; detached **white-circle paws** pull 2D crescent smear arcs in fast transit, squash on press, and pop upright keycap badges | **Mode A** outer ear-tab (`≥ 42 pt`) · **Mode B** top ceiling pod (`< 42 pt`, 48 pt cursor evade) · **Mode C** bottom-right corner dock (`18%` ghost click-through on hover) |
| **MCP (Specialist Dispatch)** | `Lead` stays perched in the top ear-tab and dispatches role-hued specialists (`220 ms` stagger) to the exact pane or control they own | Each specialist locks gaze onto its assigned widget/gizmo, taps or scrubs with detached white-circle paws (`≥ 1.4r` stand-off), and awaits read-back before ticking `✓` | Per-pane ear-tabs & timeline corner peeks; 70% of host UI remains untouched |

### 2. Core Lifecycle & Dynamic Island States

Voxy communicates runtime status through silhouette, gaze, and capsule motion before you even read a label:

| Status ID | State / 中文 | Trigger | Character Acting & Safe Visual Signal |
| :--- | :--- | :--- | :--- |
| `status.idle` | **Idle · 待机** | Window focused, queue empty | Weight settled on window ledge, white-circle paws gripping edge, `4.2–5.7 s` desynchronized blink |
| `status.capture` | **Screenshot · 纯净截图** | ORAV `Observe` (`pixels_only`) | Braces frame → **entire overlay hides within `≤ 16 ms` (`0 px` inside host)**; shutter corners stay strictly in outer margin |
| `status.search` | **Search · 搜索寻址** | Querying scene tree, UI control, or text | Leans forward, pupils lead pointing paw, outlined magnifier stops on each hit with match counter |
| `status.busy` | **Busy · 忙碌连打** | Multi-step batch or background job | Counter-lean rhythm, alternating white-circle paw strikes with 2D smear arcs and keycap travel |
| `status.connecting` | **Connecting · 等待连接** | Gateway / DCC adapter unreachable | Raised single brow, `73%` opacity tentative reach, slack plug counting down retry |
| `status.done` | **Done · 回读完成** | All `Verify` read-back gates passed | Anticipation crouch → `\o/` dual-paw jump & sparkle, emerald `✓` seal |
| `status.failed` | **Failed · 异常受阻** | Action error or diff mismatch | `X` eyes, short recoil holding evidence in place for `Retry` |

**Extended Dynamic Island & ORAV States (`island.*`)**:
`listening` (倾听输入声波) · `observing` (快照观察) · `reflecting` (托腮比对差异) · `planning` (拆解派工 `220 ms` 错峰亮签) · `typing` (预写浅字 → 角色色落墨 → 回读 `✓`) · `acting` (单爪外角点按) · `handoff` (面板间抛弧移交) · `background` (前台敲字 + 后台烘焙进度环) · `verifying` (逐项清单回读核验) · `blocked` (`Needs you` 琥珀色待拍板) · `rollback` (`> <` 自动撤销重试) · `yield` (`Paused` 真鼠标介入即刻捂眼让位) · `purring` (桌宠抚摸揉爪呼噜).

---

## DCC Viewport Object Selection & Software Operations

All DCC feedback renders on a transparent, click-through 2D screen-space overlay (`BuddyViewportOverlay`) without injecting OpenGL, Vulkan, or DirectX hooks into host viewports.

![DCC Viewport Selection & 3D Transform Gizmo Lab](docs/assets/voxy/showcase-dcc-ops.webp)

| Overlay Primitive | DCC Operation | Expressive & Anti-Error Visual Design |
| :--- | :--- | :--- |
| `SelectionReticle` | **Object & Sub-object Pick** (`点选与组件`) | Gaze locks first; white paw taps outside AABB (`≥ 1.4r` stand-off so vertices stay visible) + comic corner brackets & 5 component signs: `Object [ ]` · `Vertex ●` · `Edge —` · `Face ▢` · `Bone ◆` |
| `MarqueeRegion` | **Box & Lasso Multi-select** (`框选与套索`) | Left paw pins anchor, right smear paw sweeps dashed marquee or freehand lasso; enclosed items pop `1 → 2 → 3` into a `+N objects ✓` pill |
| `GizmoTransform` | **Move `W` / Rotate `E` / Scale `R`** (`三维变换轴`) | Keeps a **dashed pre-transform ghost silhouette** at the origin while dragging constrained axes or `15°`-snapped gimbal arcs (`ΔX +0.48m`, `ΔRz +35.0°`), clearing only after matrix read-back `✓` |
| `HierarchyDrop` | **Outliner & Reparenting** (`大纲父子层级`) | Taps visibility eye icons and drags tilted node chips into parent bone slots with crisp indentation guides |
| `GraphWire` | **Node Graph Socket Wiring** (`节点连线与烘焙`) | Left paw steadies output socket while right smear paw whips a Bezier noodle into target input (`✦` snap + node header cook sweep) |
| `TimelineKey` | **Timeline Scrub & Keyframe** (`时间轴拨帧与 K帧`) | Pupils track scrubbing playhead (`f01 → f42`) before stamping a crimson-gold `◆` keyframe diamond |
| `CameraNav` | **Read-Only Camera Orbit / Pan** (`纯相机观察`) | Neutral slate-cyan dashed orbit ring + corner 3D axis gizmo spin labeled **`0` scene mutations**, ensuring camera inspection is never mistaken for moving an asset |

---

## Character Acting Theatre, Roster & Priority Contract

![Voxy Character Acting Theatre — Tasks, Weather & Wardrobe](docs/assets/voxy/showcase-theatre.webp)

### Contextual Acting & Wardrobe (`#theatre`)
- **4 Task Modes**: `Routine` (日常清单点名) · `Work` (专注核对样片) · `Consult` (托腮接住问题、双点头倾听) · `Chat` (侧耳陪伴、交换暗号).
- **11 Micro-Expression Beats & Touch Physics**: `listen`, `ponder`, `eureka`, `focus`, `cheer`, `purr`, `startle`, `reassure`, `yawn`, single-eye `wink`, plus real-mouse Gaussian body denting, scruff pick-up stretch, gravity bounce, and `44 pt` window-edge magnetic latch.
- **Time, Weather & Collar-Slot Outfits**: Morning / Day / Dusk / Night palettes, manual Clear / Rain / Snow / Wind window scenes, and 7 collar-slot accessories (`none`, `scarf`, `bow`, `satchel`, `pin`, `kerchief`, `leaf`) strictly anchored below the mouth (`y ≥ 0.46r`) and clipped behind moving white paws.

### Canonical 8-Role Artist Roster

| Role ID | Specialist | Primary Hex | Iconic Prop | Typical Studio Ownership |
| :--- | :--- | :--- | :--- | :--- |
| `lead` | **Voxy·Lead ♛** | `#16B9E6` Cyan | 3-Point Gold Crown (`#FACC15`) | Top-bezel orchestrator, CUA desk operator, task dispatch & final verify |
| `model` | **Voxy·Model** | `#3B82F6` Blue | Wireframe Cube | Blockout, polygon topology, sub-object edits, UVs |
| `rig` | **Voxy·Rig** | `#8B5CF6` Violet | Octahedral Bone | Skeleton chains, IK/FK controls, constraints, outliner parenting |
| `skin` | **Voxy·Skin** | `#10B981` Emerald | Weight Brush | `skinCluster` binding, weight painting, deformer smoothing |
| `anim` | **Voxy·Anim** | `#F43F5E` Crimson | Keyframe Diamond `◆` | Timeline scrubbing, keyframe stamping, curve tangents |
| `param` | **Voxy·Param** | `#F59E0B` Amber | Precision Slider | Channel Box, Attribute Editor, procedural numeric scrubbing |
| `lookdev` | **Voxy·Lookdev** | `#F97316` Orange | Shader Sphere | Shader/GeoNode wiring, lighting, turntable & Karma/Cycles cook |
| `code` | **Voxy·Code** | `#EC4899` Magenta | `</>` Brackets | Python/MEL scripts, tool panels, documentation |

### 5-Tier Deterministic Priority Arbitrator (`P0 → P4`)

1. **`P0` Capture Gate (`pixels_only`, `≤ 16 ms`)**: Synchronous `!IsWindowVisible` hide before capture — `0` overlay pixels on host evidence.
2. **`P1` Human Preemption (`≤ 120 ms`)**: Immediate paw release & `52%` / `18%` click-through ghosting whenever the artist moves the real mouse or types.
3. **`P2` Active Tool & Gaze Lock**: Pupils and paws lock onto the active key, gizmo axis, or node socket; suppresses idle yawns/winks; requires scene read-back before showing `✓`.
4. **`P3` ORAV / Task Score Beat**: Drives body lean and idle acting (`Plan`, `Handoff`, `Routine/Work/Consult/Chat`) when hands are off controls.
5. **`P4` Ambient Mood & Collar Wardrobe**: Applies time/weather tint and below-mouth outfits (`r ≥ 14 pt`), automatically stripped at `r < 14 pt` island micro-scale.

---

## Architecture Highlights

- **Single-Process Machine-Wide Daemon (`dcc-buddy-daemon`)**: Owns the OS transparent overlay surface, 60–120 FPS Voxy / `dcc-buddy.skin.v2` animation loop (supporting `Tier A` parametric SubD rigs, `Tier B` anchor-slotted custom PNG mascots, and `Tier C` sprite-atlas pets), and non-intrusive viewport primitives in one isolated process.
  - Windows endpoint: `\\.\pipe\dcc-buddy-v1`
  - macOS / Linux endpoint: `~/.dcc-mcp/buddy.sock`
- **Ultra-Thin Non-Blocking Client SDKs (Rust & Python)**:
  - `< 5µs` non-blocking fire-and-forget IPC emit path (ring-buffered / immediate drop-on-full so host UI threads and Python GIL are never blocked).
  - `< 2ns` zero-cost headless / no-daemon no-op via atomic availability gate (`DCC_BUDDY_DISABLE=1` or absent daemon).
- **Atomic Occlusion Handoff (`YieldOverlay`)**: `15 ms` synchronous `YieldOverlay { hwnd, token }` → `YieldOverlayAck` protocol guaranteeing clean zero-trust captures.
- **Zero-Plugin `dcc-mcp-obs` Spotlight Integration**: Native privacy-blur spotlight and cursor-tracked region metadata for clean demo/tutorial recordings.

## Repository Layout

```text
dcc-buddy/
├── Cargo.toml                              # Rust workspace
├── crates/
│   ├── dcc-buddy-protocol/                 # Wire types (BuddyEvent, BuddyCommand, roster, YieldOverlay)
│   ├── dcc-buddy-client/                   # Thin non-blocking Rust client SDK with headless no-op
│   └── dcc-buddy-daemon/                   # Standalone cross-platform companion daemon
├── python/
│   ├── pyproject.toml                      # Zero-dep pure-Python package metadata
│   ├── dcc_buddy/__init__.py               # Zero-dep Python thin client SDK
│   └── tests/test_client.py                # Python SDK unit tests
├── docs/
│   ├── dcc-buddy-spec.html                 # 12-chapter interactive Voxy model book & DCC ops lab
│   ├── DESIGN-SPEC-voxy-family.md          # Canonical geometry ratios, 8-role roster & skin v2 rules
│   ├── RFC-0001-dcc-buddy-architecture.md  # Full daemon architecture & IPC specification
│   ├── assets/                             # Cover study, showcase WebPs, modular JS & real DCC captures
│   └── tests/voxy-model-book.test.cjs      # Node geometry, gaze, DCC ops & priority arbitration tests
└── .github/workflows/ci.yml                # Rust + Python CI
```

## Quick Start

### Rust Workspace & Spec Tests

```bash
cargo test --workspace
cargo run -p dcc-buddy-daemon -- --version
node --test docs/tests/voxy-model-book.test.cjs
```

### Python Thin Client (Zero Dependencies)

```python
from dcc_buddy import BuddyClient, BuddyPhase, BuddyMood

client = BuddyClient.try_connect()
client.emit_phase(BuddyPhase.OBSERVE, summary="Scanning Maya viewport", mood=BuddyMood.CURIOUS)
ack = client.yield_overlay(hwnd=0x001A0B2C, timeout_ms=15)
```

When `dcc-buddy-daemon` is not running (CI, headless farm, or `DCC_BUDDY_DISABLE=1`), all calls degrade cleanly to an in-memory no-op without raising exceptions or blocking the caller.

## Documentation

- [Voxy Interactive Comic Model Book (`docs/dcc-buddy-spec.html`)](docs/dcc-buddy-spec.html) — [DCC Viewport Ops (`#dcc-ops`)](docs/dcc-buddy-spec.html#dcc-ops) · [Operator Desk (`#desk`)](docs/dcc-buddy-spec.html#desk) · [Acting Theatre (`#theatre`)](docs/dcc-buddy-spec.html#theatre) · [Priority & Skin v2 Contract (`#architecture`)](docs/dcc-buddy-spec.html#architecture)
- [Voxy Family Design Specification (`docs/DESIGN-SPEC-voxy-family.md`)](docs/DESIGN-SPEC-voxy-family.md)
- [RFC-0001: dcc-buddy Architecture (`docs/RFC-0001-dcc-buddy-architecture.md`)](docs/RFC-0001-dcc-buddy-architecture.md)

## License

MIT
