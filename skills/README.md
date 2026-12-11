# Voxy Portable Agent Skills

Two self-contained, host-neutral Agent Skills for reusing **agent-buddy** assets and behavior logic in any repository or agent platform without installing DCC plugins or modifying global machine config.

| Skill | What It Covers | File |
| :--- | :--- | :--- |
| **`voxy-asset-kit`** | Query `index.v1.json`, emit transparent SVGs, export 5-state PNG / 4×5 atlas skins, and add declarative FX recipes | [`voxy-asset-kit/SKILL.md`](voxy-asset-kit/SKILL.md) |
| **`voxy-behavior-port`** | Port `voxy-family.v1.json`, `resolve-voxy.cjs`, and 40 golden vectors (`P0 → P4`, read-back gates, reduced motion) to any language | [`voxy-behavior-port/SKILL.md`](voxy-behavior-port/SKILL.md) |
| **`agent-buddy-driver`** | Teach any agent when/how to trigger the companion reliably (status + semantic `--action` verbs, 4-call protocol, CLI/SDK/MCP transports) | `agent-buddy-driver/SKILL.md` (repo skill; not part of the portable asset kit) |

## Installing Into Your Agent Host

Copy only the skill folder(s) you want—never install globally unless you explicitly intend to:

| Agent Platform | Project-Local Skill Path | Notes |
| :--- | :--- | :--- |
| **Codex / Antigravity** | `.agents/skills/<skill-name>/SKILL.md` | Auto-discovered from repo root; start a new turn or rescan if already open |
| **Claude Code** | `.claude/skills/<skill-name>/SKILL.md` | Project-local skill directory; restart or start a new session to load |
| **Any Other Agent / IDE** | Pass `SKILL.md` directly in context | Both skills are plain Markdown with standard `name` / `description` YAML frontmatter |

Both skills expect you to point the agent at your `agent-buddy` checkout or an extracted portable kit (`node scripts/pack-voxy-kit.cjs --out ./voxy-portable-kit.zip`). They never search your home directory or write to `.dcc-mcp/` automatically.

## Starter Prompts

- **中文（素材与皮肤导出）**：
  > 使用 `voxy-asset-kit` 技能，从 `<KIT_ROOT>` 列出 `fold` 外观下所有 `model` 工种素材，导出 `sprite.fold.model.work` 的第 2 帧透明 SVG，并参考 `double-tap.fx.json` 新增一个 `contact` 触发的 FX 配方后跑通校验。
- **中文（跨语言移植行为逻辑）**：
  > 使用 `voxy-behavior-port` 技能，读取 `<KIT_ROOT>/docs/design/voxy-family.v1.json` 和 `voxy-cases.v1.json`，在当前项目用 Python / TypeScript 实现 `resolve_voxy`，跑通全部 40 条黄金用例并确保 `classic` 与 `fold` 行为一致。
- **English (Asset Export)**:
  > Using `voxy-asset-kit` against `<KIT_ROOT>`, list all `fold` `rig` sprites, emit frame 2 of `sprite.fold.rig.work` as a transparent 128px SVG, and export a new 5-state PNG pack to `./out/fold-rig`.
- **English (Behavior Port)**:
  > Using `voxy-behavior-port` against `<KIT_ROOT>`, port `resolveVoxy` to Rust/TypeScript and verify all 40 fixtures in `docs/design/voxy-cases.v1.json`, including `P0` capture clear, `P1` yield, stale read-back rejection, and read-only `camera`.

See [`docs/PORTABILITY.md`](../docs/PORTABILITY.md) for non-Node (Browser / Python / Game Engine) workflows.
