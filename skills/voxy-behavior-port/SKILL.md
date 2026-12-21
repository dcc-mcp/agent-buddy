---
name: voxy-behavior-port
description: Port DCC Buddy portraits, dispatch-only pets, Voxy visual tokens, P0-P4 priority gating, gaze-before-contact timing, and 40 golden test vectors from agent-buddy into any language or UI framework. Use when implementing a Voxy companion renderer, desktop widget, browser overlay, or game/DCC UI adapter.
metadata:
  dcc-mcp:
    version: 0.3.10 # x-release-please-version
  openclaw:
    homepage: https://github.com/dcc-mcp/agent-buddy/blob/main/skills/voxy-behavior-port/SKILL.md
---

# DCC Buddy appearance and Voxy behavior

Before designing or changing a DCC-MCP interface or visual, read `README.md`,
`studio/system.json`, `studio/ui/README.md`, `studio/ui/tokens.css` and
`studio/brand/README.md` in **dcc-mcp/artwork**. Reuse shared components and
semantic tokens across desktop, mobile, web and embedded DCC panels. Adapt the
layout to actual space, DPI and input method. Pin the source version and file
SHA-256 values downstream.

For an embedded panel, use the native controls and live theme first.
Resolve `studio/ui/hosts/profiles.json` by `hosts[].id`, `aliasIds` or a
verified `aliases` match. Use that host's `defaultTheme` and explicit
light or dark defaults only for missing values. Match native color, hover,
focus, selection, density and DPI. Respect `reserve` and `submitMode` in
their keyboard scope. Restore `focus` on exit. Require a documented profile
and native comparison before claiming support for another host.

Keep conversation portraits human. Select `classic` (小L), `fold` (小X) or
`chick` (小C) with `neutral` (base or `idle`), `thinking`, `searching`, `executing`,
`waiting`, `success`, `failed`, `speaking` and `blink`. Restore the underlying
state after a blink. Fall back to the same person and a label.

Display pets only for a real, explicitly dispatched, active MCP or CUA task.
A daemon, tool mention, ordinary chat or busy flag alone never qualifies.
Keep `lead` and seven actual specialists, `model`, `rig`, `skin`, `anim`, `param`,
`lookdev` and `code`. Never send a profile key as a role. Use the Studio skin
and `statusArt` mapping, preserve handedness and show a static label under
reduced motion. Suppress overlays for clean capture and human takeover.
Require matched readback for success. Clear the pet on completion, cancellation
or loss of the task binding.

For specialist design review, check `studio/specialists/review.json` for each role's parent, candidate, five poses, sample sizes and approval state. Keep active skin selection on `studio/system.json` → `profiles[key].skin` until a reviewed change is adopted. Preserve the existing `agent-buddy.skin.v1` contract and IDs. Verify receiver support separately.

Use `studio/portraits/<profile>.json` for human image stems. Keep status
text readable at 4.5:1 and visible focus at 3:1 or better in both themes.
Use the pinned Studio skin for each enabled specialist. Verify the idle,
look, work, happy and warn poses with no mirrored badge or attachment.
Exercise chat → dispatch → capture → resume → cancel with reduced motion.
Test that stale sessions cannot restore a pet over chat.

## Existing Voxy renderer compatibility

The two-profile reference below is a compatibility fixture. It cannot
certify the three human portrait sets or support for newer Studio skins.

Port the **agent-buddy** design contract into any target runtime (Rust, Python, TypeScript, C++, Swift, Unity, Godot, or Web) using an `agent-buddy` checkout or extracted portable kit (`KIT_ROOT`). First verify `KIT_ROOT` contains `docs/design/voxy-family.v1.json` and `docs/design/voxy-cases.v1.json`.

## Source Files (Under `KIT_ROOT/docs/design/`)

1. **`voxy-family.v1.json`**: Normative sRGB palette, 8-role roster (`lead`, `model`, `rig`, `skin`, `anim`, `param`, `lookdev`, `code`), normalized `R` geometry paths, layer order, and timing constants (`92 / 60 / 92 / 156 ms`, `standoffR: 1.4`, `microBelowPt: 14`).
2. **`resolve-voxy.cjs`**: Pure, clock-free reference projection `resolveVoxy(input) -> paintPlan`. Run `node docs/design/resolve-voxy.cjs` to inspect a sample frame.
3. **`voxy-cases.v1.json`**: 40 language-neutral golden fixtures (`[{ name, input, expect }]`) where `expect` is a recursive subset of the frame output.
4. **`README.md` & `voxy-family-plates.svg`**: Human handbook and side-by-side Classic vs. Fold visual specification.

## Porting Workflow

1. **Load tokens directly**: Consume `voxy-family.v1.json` instead of hardcoding hex swatches or sampling raster images. Keep `classic` as the default profile; treat `fold` as opt-in with identical role semantics.
2. **Implement pure state projection first**: Before drawing pixels, implement `resolveVoxy` in your target language and pass all 40 cases in `voxy-cases.v1.json`:
   - **P0 Capture (`capture: true`)**: `draw: false`, `layers: []`, release gaze/paws/ghost/tick; renderer must actively clear previous frame.
   - **P1 Human Yield (`human: true`)**: Release paws & gaze, `clickThrough: true`, `alpha: 0.52` (`0.18` when `dock: true`), no tick or ghost.
   - **P2 Active Tool**: Validate `key`/`mouse` on `desk` and DCC tools on `viewport`; eyes acquire before contact; honor `tool.held` for mouse drags; show `tick: true` only on matched same-`id` `readback.status === "ok"`; `camera` is always `view-only` (`sceneMutations: 0`, never `tick: true`).
   - **P3 Task / Handoff**: Explicit `routine / work / consult / chat` or `split / merge`; only full-size Fold Lead perched in `consult` expands to `pocket_artisan`.
   - **P4 Ambient**: Collar (`none / scarf / bow / satchel / pin / kerchief / leaf`) anchored at `y >= 0.46r`, omitted when `radiusPt < 14`.
3. **Fail closed on invalid input**: Reject unknown roles, profiles, enums, or non-finite coordinates; never promote an unknown role to `lead` (crown), and never retain a stale frame on error.
4. **Verify parity**: Confirm `classic` and `fold` emit identical `priority`, `phase`, `gaze`, `paws`, `tick`, `warning`, `ghost`, and `standoffPt` for every role and tool.

## Reference Check (Run From `KIT_ROOT`)

```bash
node --test docs/tests/voxy-family-contract.test.cjs
node docs/design/build-voxy-plates.cjs --check
```

Do not treat the JS reference or golden vectors as a live OS compositor or DCC plugin; native hosts still need real capture-occlusion and multi-DPI visual verification.
