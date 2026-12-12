# DCC Buddy Voxy Design Specification (`voxy.spec.v1`)

> This reference covers the original Voxy vector renderer. The current [Studio runtime guide](PERSONAL-ASSISTANTS.md) describes DCC Buddy portraits, pets and specialists.
>
> Designed so both human artists and AI agents can deterministically generate new specialist variants without breaking brand coherence.
>
> **Scope:** This document records the classic (`voxy.spec.v1`) geometry and role contract. For the shared **classic + fold** implementation standard—including machine-readable tokens ([`voxy-family.v1.json`](design/voxy-family.v1.json)), executable behavior projection ([`resolve-voxy.cjs`](design/resolve-voxy.cjs)), 40 golden test cases, and the 344-frame sprite/FX workbench ([`docs/design/sprites/`](design/sprites/README.md))—start with the [Voxy Family Agent Handbook](design/README.md).

---

## 1. Anatomy & Geometry Ratios (Normalized to Radius `r`)

| Part | Formula / Ratio | Visual Rule |
| :--- | :--- | :--- |
| **Body (2.5D SubD Cube)** | `sd_round_box(p, b = 0.92r, cr)` | Front face luminous role color; left/bottom depth bevel shifted `-0.16r` in a darker shade (`-28%` L) for crisp 2.5D voxel volume. Antialiased to 1 device pixel. |
| **SubD Corner Morph (`cr`)** | `0.14r` (SubD-0 sharp) → `0.28r` (default) → `0.42r` (SubD-3 plush) | Reflects live DCC subdivision / idle softness. |
| **Eyes (Voxel Sockets)** | Socket `0.23r × 0.32r`, spacing `±0.17r`, pupil `0.12r × 0.18r` | `#E9F6FB` sockets, `#0B1F45` pupils + `0.045r` white specular catchlight. Eyes track `look_at`; blink every `4.2s` in idle; curve into `^ ^` on `happy` / settle. |
| **Crown Anchor (Master Only)** | `y = cy - 0.54r`, width `0.56r` | **Reserved exclusively for the Master Orchestrator (`Lead`)**: floating 3-point warm-gold Commander Crown (`#FACC15` / `#FEF3C7`). Specialists never wear the Commander Crown. |
| **Role Accessory Anchor** | `y = cy - 0.56r` or shoulder `(+0.52r, -0.42r)` | Each Artist specialist carries one minimal iconic micro-prop (e.g. wireframe cube, IK diamond, brush tip, keyframe diamond, dial, rim-light halo, code brackets). |
| **Floating Voxel Hands** | `0.25r` rounded-voxel nubs at `±1.08r` | Rest gently beside lower flanks; active hand reaches toward `look_at` (`1.24r`) with rhythmic tap/dial pulse; both hands raise `\o/` in cheer during completion. |
| **Precision Control Ray** | From reaching hand → `look_at` | Outer glow `3.4px` in role hue (`alpha 0.37`) + crisp `1.3px` `#E9F6FB` core + pulsing target reticle ring at `look_at`. |
| **Concave-Fillet Bezel Tab** | Matte dark `#1C1F26`, `r_top = 12pt`, `r_fillet = 14pt`, `h = 44pt` | Fused pixel-flush to the window's DWM extended frame (`DWMWA_EXTENDED_FRAME_BOUNDS`). Smoothly expands horizontally into a status capsule during `Scanning` / `Typing` / `Working`, and slims into a dim docked port (`h = 20pt`) when Master Voxy dives in-scene. |
| **Scale Hierarchy (`r`)** | `14pt` perched in tab · `16–18pt` in-scene specialist · `24pt` Master Orchestrator | Clear visual hierarchy between Master and spawned specialists. |

---

### Comic model-book treatment & DCC viewport contract

This document records the original v1 geometry. The [interactive comic model book](agent-buddy-spec.html) extends the visual language while keeping the SubD body, side bevel, role hues and Lead crown:

1. **Detached White-Circle Paws & Desk Orientation**: The visible hand is a separate white circle (`drawCirclePaw` / `drawSmearPaw`) that pulls a short 2D crescent smear only during fast transit and squashes back into a clean circle on contact — never a sleeve or multi-finger glove. Voxy sits across an operator-facing desk ([Chapter 10](agent-buddy-spec.html#desk)): its right-hand mouse is on the viewer's left, Spacebar is nearest Voxy, key legends face Voxy, floating keycaps face the reader, and pupils acquire the target key/button before the paw lands ([Chapter 09](agent-buddy-spec.html#motion)).
2. **Host-Agnostic 2D DCC Viewport & Panel Primitives** ([Chapter 07](agent-buddy-spec.html#dcc-ops)): All 3D/DCC operations project onto seven 2D screen-space overlay primitives without injecting GPU hooks into Maya, Blender, Houdini, 3ds Max or Unreal:
   - `SelectionReticle`: Outer-corner comic brackets (`>= 1.4r` stand-off so paws never cover active vertices) + five sub-object signs (`Object [ ]`, `Vertex ●`, `Edge —`, `Face ▢`, `Bone ◆`).
   - `MarqueeRegion`: Dual-paw `box` or `lasso` sweep with sequential hit pops and `+N` summary badge.
   - `GizmoTransform`: Constrained `Move (W)`, `Rotate (E)` (with `15°` snap ticks) and `Scale (R)` that keep a **dashed pre-transform ghost silhouette** at the origin until scene read-back passes.
   - `HierarchyDrop`, `GraphWire`, and `TimelineKey`: Dual-paw outliner reparenting, Bezier socket wiring with header cook sweep, and crimson/gold `◆` keyframe stamping.
   - `CameraNav`: Neutral slate-cyan orbit ring + corner axis-gizmo spin explicitly marked **`0` scene mutations** so camera inspection is never mistaken for moving an asset.
3. **5-Tier Priority Arbitrator & Skin v2 Fallback** ([Chapter 11](agent-buddy-spec.html#theatre) & [Chapter 12](agent-buddy-spec.html#architecture)):
   - Deterministic preemption: `P0 Capture Gate (pixels_only <= 16 ms, 0 overlay px)` > `P1 Human Yield (<= 120 ms, 52% / 18% ghost)` > `P2 Active Tool & Gaze Lock (read-back required before ✓)` > `P3 ORAV / Task Score Beat (routine / work / consult / chat)` > `P4 Ambient Mood & Collar Wardrobe (y >= 0.46r, skipped below r < 14 pt)`.
   - The historical `agent-buddy.skin.v2` design proposal (not an accepted daemon skin schema) decouples rig capabilities (`Tier A` parametric SubD Voxy, `Tier B` anchor-slotted custom PNG mascot, `Tier C` sprite-atlas pet) from the universal 2D viewport reticles, floating keycaps, island pill and `P0` capture gate.

## 2. Smooth-Minimum Split & Merge Physics (`smin`)

When the Master Orchestrator detects parallelizable work (e.g. simultaneous rigging, skinning, parameter tuning, and animation), sub-agents split using polynomial smooth-minimum metaball blending:

```text
h = max(k - |a - b|, 0) / k
smin(a, b, k) = min(a, b) - h^2 * k / 4
```

- **Docked / Perched (`k = 0.30 * 0.22r`)**: Slim concave neck fused to the window top bezel.
- **Splitting / Merging (`k = 0.75 * 0.22r`)**: Soft organic energy seam as a specialist detaches from or re-joins Master Voxy.
- **Independent Free Roam (`k = 0`)**: Crisp standalone voxel body with floating hands and role prop.

---

## 3. Canonical Artist-Role Roster & High-Contrast Color Families

The bevels below are for the illustrated family; `runtimeBevel` in the [role tokens](design/voxy-family.v1.json) mirrors the native roster. All colors share balanced studio saturation and luminance so every specialist is unmistakably distinct on dark DCC viewports (Maya, Blender, Houdini, Unreal, VS Code) while belonging to one cohesive visual language:

| Role ID | Chinese / Role | Color Family | Primary Hex | Bevel Hex | Iconic Hat / Micro-Prop | Typical Tasks |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `lead` | **主控 (Orchestrator)** | 青 Cyan | `#16B9E6` | `#0E84EE` | **3-Point Gold Commander Crown** (`#FACC15`) | Top-bezel supervisor, LiDAR scan, ORAV verify, task dispatch |
| `model` | **建模 (Modeler)** | 蓝 Blue | `#3B82F6` | `#1D4ED8` | Floating wireframe voxel / caliper | Mesh creation, sculpting, topology, UV unwrap |
| `rig` | **绑定 (Rigger)** | 紫 Violet | `#8B5CF6` | `#6D28D9` | Floating IK joint diamond + bone link | Skeleton chains, mirror joints, constraints, NURBS controls |
| `skin` | **蒙皮 (Skin / Weight)** | 绿 Emerald | `#10B981` | `#047857` | Mini weight-paint brush tip | `skinCluster` bind, weight smoothing, deformers |
| `anim` | **动画 (Animator)** | 红 Crimson | `#F43F5E` | `#BE123C` | Keyframe diamond halo (`◆`) | Keyframes, graph curves, walk cycles, timeline scrub |
| `param` | **调参 (Tech / Param)** | 黄 Amber | `#F59E0B` | `#B45309` | Precision dial ring + laser ray | Channel Box, Attribute Editor, procedural parameters |
| `lookdev` | **材质灯光 (Lookdev)** | 橙 Orange | `#F97316` | `#C2410C` | Rim-light halo + chrome sphere | Shaders, lighting, cameras, turntable, OBS capture |
| `code` | **代码文档 (Code / Writer)** | 粉 Magenta | `#EC4899` | `#BE185D` | Floating `< >` code brackets | VS Code typing, Python/MEL scripting, Markdown docs |

---

## 4. Generating New Specialist Variants (Agent Rule)

Any future AI agent creating a new DCC Buddy specialist (e.g., `fx` / Houdini Pyro, `compositor` / Nuke, `audio` / Sound) MUST follow these 4 invariants:
1. **Preserve the Voxy Silhouette**: 2.5D rounded SubD cube + big `#E9F6FB` voxel eyes + `#0B1F45` pupils + specular catchlight + floating voxel hands.
2. **Never Copy the Gold Commander Crown**: Reserve the 3-point gold crown exclusively for `lead`.
3. **Pick One Distinct Primary/Secondary Hue** with a `-28%` luminance bevel shade so the 2.5D depth stays legible on dark UIs.
4. **Assign One Minimal Role Prop** (`<= 0.35r`) anchored at the crown or top-right shoulder so the role reads cleanly at `16pt` without text clutter.
