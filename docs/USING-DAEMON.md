# Using `dcc-buddy-daemon`

`dcc-buddy-daemon` is the standalone, machine-wide status bridge and visual companion daemon for the DCC-MCP ecosystem. Any producer (`dcc-mcp` Gateway, `dcc-cua` Host, `dccmcp` CLI, or a Python DCC adapter) can emit structured status and interaction events to it, and any consumer (the Voxy overlay, `dcc-mcp-desktop` / **DCC Buddy**, or web panels) can read the reduced live state.

When the daemon is not running (CI, render farms, or `DCC_BUDDY_DISABLE=1`), all client SDK calls degrade to a `< 2 ns` in-memory no-op and never block or raise.

---

## 1. Starting the daemon

| Platform | Default IPC endpoint |
|---|---|
| Windows | `\\.\pipe\dcc-buddy-v1` |
| macOS / Linux | `~/.dcc-mcp/buddy.sock` |

```bash
# Start on the platform default endpoint
dcc-buddy-daemon

# Override the endpoint (also honored by clients via DCC_BUDDY_ENDPOINT)
dcc-buddy-daemon --endpoint /tmp/my-buddy.sock

# Run in line-delimited JSONL stdio mode (useful for tests or embedded supervisors)
dcc-buddy-daemon --stdio

# Check version
dcc-buddy-daemon --version
```

Environment variables:

- `DCC_BUDDY_ENDPOINT` — custom pipe/socket path for both daemon and clients.
- `DCC_BUDDY_DISABLE=1` — disable all client emission (immediate no-op).

Only one daemon owns the endpoint at a time. When **DCC Buddy** (`dcc-mcp-desktop`) is running, it hosts or adopts the same endpoint; standalone producers connect automatically without extra configuration.

---

## 2. Core event model

Producers send fire-and-forget JSONL events (`BuddyEvent`); the daemon reduces them per session, enforces priority and decay timers, and staggers sub-agent spawns (`>= 220 ms` apart).

### Seven core statuses

| Status | Meaning | Default visual signature |
|---|---|---|
| `idle` | Window focused, nothing queued | Slow breath, 4.2 s blink, hands grip edge |
| `capture` | Window/viewport snapshot (`pixels_only` / Observe) | Laser scan line + viewfinder corners + shutter flash |
| `search` | Searching nodes, controls, tools, or text | Sweeping lens + highlighted hits + hit count |
| `busy` | Active work / background job running | Fast typing paws, SubD corner churn, stripe progress |
| `connecting` | Gateway or DCC adapter unreachable | 60% opacity, dashed tether to pulsing plug + retry timer |
| `done` | All verification gates passed | `^ ^` cheer, green check badge, auto-decays to `idle` after 2.4 s |
| `failed` | Action error or verification mismatch | `× ×` eyes, single shake, red badge, auto-decays after 6 s |

Priority order enforced by the reducer: `failed > connecting > capture > busy > search > done > idle`.

### Agent-attributed interactions

Every UI or text action carries the acting `session` and `role` (`lead`, `model`, `rig`, `skin`, `anim`, `param`, `lookdev`, `code`), so users can always tell which agent is acting:

- `type` — ghost preview → paw keystrokes → role-hue ink fade → read-back tick
- `click` — paw travels to control, presses, stamps `<role> · click`
- `long_press` — radial hold ring with elapsed duration (`hold_ms`)
- `drag` / `scrub` — continuous paw scrub across numeric or viewport targets

---

## 3. Integrating from Rust (`dcc-buddy-client`)

Add `dcc-buddy-client` and `dcc-buddy-protocol` to `Cargo.toml`, then emit non-blocking events from your gateway, CLI, or CUA host:

```rust
use dcc_buddy_client::BuddyClient;
use dcc_buddy_protocol::{BuddyEvent, BuddyMood, BuddyPhase};

let client = BuddyClient::try_connect();

// Fire-and-forget (< 5 us send, < 2 ns no-op when daemon is absent)
client.emit(BuddyEvent::PhaseChanged {
    session_id: "rig-session-01".into(),
    phase: BuddyPhase::Observe,
    summary: Some("Capturing Blender Pose Mode".into()),
    mood: Some(BuddyMood::Focused),
});

// Synchronous occlusion handoff before a pixels_only capture (15 ms budget)
let _ack = client.yield_overlay(hwnd, 500 /* ttl_ms */, 15 /* timeout_ms */);
```

---

## 4. Integrating from Python (`dcc_buddy`, zero dependencies)

The Python client has zero third-party runtime dependencies and is safe to import inside Maya, Blender, Houdini, Unreal, or standalone scripts:

```python
from dcc_buddy import BuddyClient, BuddyMood, BuddyPhase

client = BuddyClient.try_connect()

# Report ORAV progress from a DCC adapter or script
client.emit_phase(
    BuddyPhase.ACT,
    summary="Posing forearm.L at frame 42",
    mood=BuddyMood.FOCUSED,
)

# Before taking a zero-trust window screenshot, ask the overlay to hide
ack = client.yield_overlay(hwnd=0x001A0B2C, timeout_ms=15)
```

---

## 5. Raw JSONL wire protocol (`--stdio` or IPC)

Any language or shell script can talk directly to the daemon with one JSON object per line:

```json
{"protocol_version":1,"kind":"event","payload":{"type":"phase_changed","session_id":"lead","phase":"observe","summary":"Scanning Houdini viewport"}}
{"protocol_version":1,"kind":"command","token":"cap-42","payload":{"type":"yield_overlay","hwnd":1706796,"ttl_ms":500}}
```

The daemon replies to `yield_overlay` with a matching `token` after hiding the overlay surface:

```json
{"protocol_version":1,"kind":"ack","token":"cap-42","hidden":true}
```

If the caller crashes before restoring the overlay, the daemon automatically restores it after `ttl_ms` (default `500 ms`).

---

## 6. Reusing the design spec & brand assets in docs pipelines

This repository publishes two reusable static assets for documentation sites and automated release pipelines:

- **Interactive visual spec**: [`docs/dcc-buddy-spec.html`](dcc-buddy-spec.html) together with its real DCC capture assets in [`docs/assets/dcc/`](assets/dcc/). Copy both the HTML file and the `assets/dcc/` directory as siblings into any static docs target (VitePress `public/`, GitHub Pages, or internal portals) — all asset links are relative.
- **Deterministic brand kit**: [`brand/`](../brand/README.md) generates the full SVG/PNG/ICO set (`brand/generate_logo.py` + `brand/export_png.py`) mirrored into `dcc-mcp-desktop` (`src-tauri/icons/` and `public/branding/`).
