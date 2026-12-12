# Build your own companion

DCC Buddy ships **Voxy**, but the companion is a data-driven skin, not hard-coded art.
Anyone can ship their own avatar — a parametric body, their own PNG mascot, an animated
spritesheet, or a Codex pet — and put their own brand on it, with **no Rust recompilation**.

Everything on this page is presentation-only. A skin never grants input authority, never
changes a session's reduced status, and never reports that a task succeeded.

## Three ways to make an avatar

| You have | Use | `body_shape` |
| --- | --- | --- |
| A brand palette and a shape idea | Parametric SDF body | `voxy_subd`, `orb_bot`, `diamond_prism`, `hexie_protocol`, `nody_bezier`, `goop_cat` |
| A transparent PNG mascot | Bring-your-own-agent sprite | `custom_sprite` |
| An animated spritesheet | Sprite atlas (Codex Pet v1/v2 compatible) | `sprite_atlas` |

## Start from a scaffold

```sh
agent-buddy skin init --output .dcc-mcp/cua-skin.json --id studio.my-agent --name "My Agent"
agent-buddy skin validate .dcc-mcp/cua-skin.json
agent-buddy daemon --skin .dcc-mcp/cua-skin.json
```

`skin init` refuses to overwrite an existing file, so you never lose hand-edited work.
`skin list` shows built-in presets, discovered `.skin.json` packs, and installed Codex pets;
`skin show <spec>` prints the fully resolved pack with its provenance.

## A minimal brand pack

Only `id` and `name` are required. Every other field is optional and defaults to Voxy.

```json
{
  "schema": "agent-buddy.skin.v1",
  "id": "studio.nova",
  "name": "Nova",
  "body_shape": "orb_bot",
  "palette": { "primary": "#FF6B4A", "secondary": "#D9482B", "eye": "#FFF7ED" },
  "brand": {
    "organization": "Studio Nova",
    "tagline": "Crafted companions",
    "hud_title": "NOVA"
  }
}
```

`brand` carries your identity: `hud_title` replaces the default `DCC Buddy` HUD prefix on screen.
`organization`, `tagline` and `homepage` are validated pack metadata (visible in `agent-buddy skin show`);
`logo` is validated and bounded but **not drawn yet** - on-screen logo/tagline rendering is planned.
Use `effects.pill_bg` / `pill_text` today for brand-coloured chips.

## Your own PNG mascot

The [five-pose examples](PERSONAL-ASSISTANTS.md#custom-png-skins) use the same motion and gesture selector as a custom sprite. An explicit pack stays in control of its own art even when the startup environment requests personal portraits.

```json
{
  "schema": "agent-buddy.skin.v1",
  "id": "studio.mascot",
  "name": "Studio Mascot",
  "body_shape": "custom_sprite",
  "palette": { "primary": "#FF6B4A", "secondary": "#D9482B" },
  "sprites": {
    "idle": "mascot-idle.png",
    "work": "mascot-work.png",
    "look": "mascot-look.png",
    "happy": "mascot-happy.png",
    "warn": "mascot-warn.png",
    "flip_with_gaze": true,
    "scale": 1.15
  }
}
```

Relative `.png` paths are resolved beside the skin JSON and inlined at load time, so the
resolved pack stays portable. Your mascot inherits the whole physics layer for free: spring
motion, idle hover and hop, velocity squash-and-stretch, gaze flip, multi-agent split sizing,
click bursts, and done badges.

**Guardrails (fail-closed):** a sprite must be at most 256 KiB encoded and 256×256 px. Remote
URLs, absolute paths, drive prefixes, `..` traversal, and corrupt PNG headers are rejected, and
the native renderer falls back to a clean Voxy body rather than drawing something unsafe.

## An animated spritesheet or Codex pet

```json
{
  "schema": "agent-buddy.skin.v1",
  "id": "studio.animated",
  "name": "Studio Animated",
  "body_shape": "sprite_atlas",
  "sprite_atlas": {
    "format": "codex_v1",
    "image": "spritesheet.webp",
    "cols": 8,
    "rows": 9,
    "fps": 9.0
  }
}
```

A standard Codex desktop pet works with zero conversion:

```sh
agent-buddy daemon --skin codex:boba
```

The loader detects v1 (`8×9`) vs v2 (`8×11`) grids, harmonizes the palette from the sheet's
own pixels, and layers DCC Buddy's signal slots, multi-agent splitting, click bursts, and
celebration effects on top. Atlases are bounded at 4 MiB encoded and 4096×4096 px.

## Desktop-pet behaviors

```json
{
  "pet": {
    "enabled": true,
    "sleep_after_secs": 45,
    "gaze_follows_cursor": true,
    "react_to_petting": true,
    "speech_bubble": true,
    "gestures": true,
    "idle_look_around": true
  }
}
```

| Behavior | What it does | Turn it off with |
| --- | --- | --- |
| Sleep | Dozes off after a long idle, with drifting `Z`s; any producer event wakes it | `sleep_after_secs: 0` |
| Gaze | Eyes follow the human pointer while resting | `gaze_follows_cursor: false` |
| Petting | Rubbing the pointer across the body earns hearts and a blissful squint | `react_to_petting: false` |
| Speech bubble | Renders `express` text above the body | `speech_bubble: false` |
| Gestures | Plays `express` gestures (wave, nod, cheer, …) | `gestures: false` |
| Look around | Glances left and right instead of staring after a long idle | `idle_look_around: false` |

The overlay stays **100% click-through**: the companion senses the pointer passively and never
intercepts input. Petting is detected from pointer travel across the body, not from clicks.

## Let your agent drive the body

An agent asks for a one-shot gesture and/or speech bubble with an `express` event:

```sh
agent-buddy emit --session lead --gesture cheer --say "Mesh ready!"
```

```python
from agent_buddy import BuddyClient, BuddyGesture

client = BuddyClient.try_connect()
client.express("lead", BuddyGesture.THINK, text="Checking the topology…")
client.say("lead", "All done.")
```

Gestures: `wave`, `nod`, `shake`, `jump`, `spin`, `bow`, `cheer`, `think`, `love`, `shrug`,
`sleep`, `wake`, `attention`, plus 15 work-semantic gestures with anime-style timing (anticipation, overshoot, speed lines, dust, sparks): `run`, `dash`, `brake`, `search`, `code`, `click`, `delete`, `clean`, `tweak`, `keyframe`, `build`, `read`, `oops`, `stretch`, `yawn`. Only `sleep` is sustained; every other gesture expires on its own.

### Semantic actions

Agents rarely think in gestures, so `--action <verb>` (CLI), `client.act(session, verb)` (Python/Node) and the `buddy_act` MCP tool map ~85 work verbs (`web_search`, `grep`, `click`, `refactor`, `run_script`, `upload`, `uninstall`, `lint`, `set_param`, `set_key`, `render`, ...) onto gestures. The canonical table lives in `agent-buddy manifest` (`actions`); SDK copies are checked against it in CI. Agent-facing guidance: [`skills/agent-buddy-driver`](../skills/agent-buddy-driver/SKILL.md).
Speech-bubble text is bounded to 96 characters and stripped of control and bidi-override
characters.

## Composable FX layers

`effects.fx_layers` composes up to 8 conditional decorative elements purely from JSON:

```json
{
  "effects": {
    "fx_layers": [
      {
        "when_impressions": ["render", "sim"],
        "when_moods": ["work"],
        "element": {
          "shape": "orbiter",
          "motion": "orbit",
          "layer": "foreground",
          "color": "#FACC15",
          "radius_ratio": 1.55,
          "speed": 2.0,
          "count": 4,
          "opacity": 0.9,
          "offset": [0.0, 0.0]
        }
      }
    ]
  }
}
```

| Field | Values |
| --- | --- |
| `shape` | `ring`, `star`, `orbiter`, `spark_burst`, `halo`, `scanline`, `badge_dot`, `diamond` |
| `motion` | `static`, `pulse`, `orbit`, `rise`, `sweep`, `flash` |
| `layer` | `foreground` (default). `background` is accepted but reserved: all layers currently draw in front of the body |
| `when_impressions` / `when_moods` | Optional match filters; omit or leave empty to always render |

Out-of-range numbers are clamped, non-hex colors are dropped, and at most 8 layers survive
normalization — a malformed layer never breaks the pack.

## Resolution precedence

Highest priority first:

1. CLI `--skin <preset|id|codex:id|path|json>`
2. `AGENT_BUDDY_SKIN_JSON`, then `AGENT_BUDDY_SKIN_PATH`, then `AGENT_BUDDY_SKIN`
   (each also accepts the legacy `DCC_BUDDY_*` and `DCC_CUA_*` spellings)
3. Workspace `.dcc-mcp/cua-config.json` / `.dcc-mcp/cua-skin.json`
4. User home `$DCC_CUA_HOME/config.json` (default `~/.dcc-cua/config.json`)
5. The [default lead portrait and R2 specialist cast](PERSONAL-ASSISTANTS.md) when no skin or cursor style is selected. Set `DCC_BUDDY_PORTRAIT=0` for pet-only mode.

Skin search paths include `.dcc-mcp/skins`, `$DCC_CUA_HOME/skins`, `~/.dcc-mcp/skins`, and
`assets/skins`. Codex pets are discovered under `$CODEX_HOME/pets` and `~/.codex/pets`.

## Share your pack

A pack is a single `.skin.json` file plus any PNGs beside it. Keep relative sprite paths
inside the pack folder; the loader inlines them so the resolved pack is portable. Validate
before sharing:

```sh
agent-buddy skin validate my-pack.skin.json
agent-buddy skin show my-pack.skin.json
```

The formal contract is
[`docs/schemas/agent-buddy-skin-v1.schema.json`](schemas/agent-buddy-skin-v1.schema.json).
