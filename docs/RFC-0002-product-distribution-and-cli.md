# RFC-0002: DCC Buddy — universal status bridge, desktop display brand, and distribution

> **Historical RFC.** This document records the design and distribution assumptions of the earlier DCC-focused project, not current installation instructions. For DCC Buddy, use the [daemon guide](USING-DAEMON.md) and [standalone integration guide](integration/skill-and-transports.md). Old names and external integration proposals below are preserved for provenance.

- Status: Accepted (slim architecture)
- Date: 2026-12-04
- Depends on: [RFC-0001](RFC-0001-agent-buddy-architecture.md) (daemon, IPC, Voxy lifecycle)
- Affects: `agent-buddy`, `dcc-mcp-desktop`, `dcc-mcp-cli` (`dccmcp`), `dcc-cua`, `dcc-mcp-core` (optional gateway hook)

## 1. Summary

The ecosystem keeps **four independent repositories with clean, orthogonal responsibilities**:

```text
DCC-MCP     (protocol, gateway, adapters, `dccmcp` CLI & `dcc-mcp` skills)  — dcc-mcp-core / dcc-mcp-cli
DCC-CUA     (desktop & DCC UI automation engine)                             — dcc-cua
DCC Buddy   (universal status-bridge daemon + Voxy visual companion + brand) — agent-buddy
Desktop App (Tauri desktop control plane, displayed externally as DCC Buddy) — dcc-mcp-desktop
```

Key boundaries:

1. **`agent-buddy` stays a standalone daemon repo.** It is a lightweight, zero-Node/zero-Tauri Rust + zero-dep Python status bridge and Voxy overlay daemon. Keeping it independent lets `dcc-mcp-core`, `dcc-cua`, `dcc-mcp-desktop`, and future web panels depend on it without pulling in Tauri/frontend builds or coupling release cadences.
2. **`dcc-mcp-desktop` keeps its own repo and displays externally as "DCC Buddy".** It uses the Voxy logo family from `agent-buddy/brand/`, bundles `agent-buddy-daemon` alongside `dcc-mcp-server` and `dccmcp` via `config/sidecars.json`, and subscribes to the daemon's read-only event stream.
3. **No forced CLI or skill rename.** `dccmcp` remains the CLI for DCC tools, gateway, and component management (`dccmcp components ensure agent-buddy`, parallel to `dcc-cua`); `dcc-cua` remains the UI automation CLI; `agent-buddy` only owns companion commands (`agent-buddy daemon | status | emit`). Existing `dcc-mcp` skills and scripts stay unbroken.

## 2. Brand

> Historical proposal. The [current companion brand kit](../brand/README.md) uses the DCC Buddy emblem from Artwork Studio. Desktop maintains a separate icon under the same product name.

`agent-buddy/brand/` is the single source of truth for the **DCC Buddy** logo family, generated deterministically from the canonical Voxy geometry (`brand/generate_logo.py`):

| Asset | File (`brand/`) | Use |
|---|---|---|
| App icon (dark tile) | `agent-buddy-app-icon.svg`, `png/agent-buddy-{48..1024}.png`, `ico/agent-buddy.ico` | Installer, dock/taskbar, `dcc-mcp-desktop` `src-tauri/icons/*` |
| App icon (bright tile) | `agent-buddy-app-icon-bright.svg` | Marketing, store tiles, light docs |
| Mark (Voxy + hands) | `agent-buddy-mark.svg` | Web nav, README, in-app header |
| Favicon (≤ 32 px) | `agent-buddy-favicon.svg`, `ico/favicon.ico`, `png/agent-buddy-{16,24,32}.png` | Browser tab, Windows small icon |
| Tray template | `agent-buddy-tray-template.svg` (black), `agent-buddy-tray-light.svg` | macOS menu bar (template image), Windows tray |
| Lockups | `agent-buddy-lockup-{light,dark}.svg` | Website hero, docs, splash |

Design rules:

- Living-SubD cube, 2.5D cobalt side bevel, voxel-square eyes with pupils and catchlight, two voxel hands gripping the window edge.
- The gold crown is **absent** from the logo; gold is reserved for the Lead orchestrator at runtime.
- Before public distribution, outline wordmark text to paths and run trademark clearance on "DCC Buddy" (given existing *CodeBuddy* / *WorkBuddy* products).

## 3. Universal status bus (the shared middle state)

### 3.1 Protocol (`agent-buddy-protocol` v2)

```text
BuddyEvent =
  SessionStart { session, role, parent?, label }          // Lead or sub-agent appears (stagger enforced by daemon)
  SessionEnd   { session }
  Status       { session, status, detail?, progress? }    // 7 core statuses
  Interaction  { session, kind, target, phase }           // agent-attributed input
  Orav         { session, phase: observe|reflect|act|verify, ok? }
  Focus        { session, target }                        // where Voxy perches / looks

status  = idle | capture | search | busy | connecting | done | failed
kind    = type{text_len} | click{button} | long_press{hold_ms} | drag{from,to} | scrub{value}
phase   = begin | update | end | cancel
target  = { pid?, hwnd?/window_id?, app, rect?, element_ref?, label? }

BuddyCommand (synchronous request/response)
  YieldOverlay { ttl_ms } -> Ack          // before pixels_only capture, 15 ms budget (RFC-0001)
  Query { session? } -> Snapshot          // Desktop / Web UIs fetch reduced state
```

### 3.2 Producers → daemon → consumers

```mermaid
flowchart LR
  subgraph Producers
    CUA["dcc-cua host<br/>capture / type / click / long-press"]
    GW["dcc-mcp gateway<br/>tool call lifecycle, search, instance health"]
    CLI["dccmcp CLI<br/>local call, search, ensure"]
    ADP["DCC adapters (Python)<br/>agent_buddy.emit()"]
  end
  subgraph Daemon["agent-buddy-daemon (single machine-wide instance)"]
    RED["reducer: per-session state machine<br/>priority, decay timers, spawn stagger"]
    OVL["overlay renderer<br/>Voxy, island, laser, paw"]
  end
  subgraph Consumers
    DESK["DCC Buddy desktop (dcc-mcp-desktop)<br/>dashboard, timeline, tray"]
    WEB["web panels / artifacts<br/>ws://127.0.0.1/…/events"]
    LOG["audit log / OBS spotlight"]
  end
  CUA -->|"pipe, fire-and-forget"| RED
  GW --> RED
  CLI --> RED
  ADP --> RED
  RED --> OVL
  RED -->|"WebSocket / SSE, read-only"| DESK
  RED --> WEB
  RED --> LOG
  CUA <-->|"YieldOverlay / Ack"| OVL
```

Reducer invariants:

- **Priority**: `failed > connecting > capture > busy > search > done > idle`.
- **Decay**: `done` and `failed` return to `idle` after 2.4 s and 6 s.
- **Spawn stagger**: at most one `SessionStart` per 220 ms.
- **Attribution**: every `Interaction` carries `session`, so the overlay always draws the acting agent's paw and role hue.
- **Zero-cost absence**: when no daemon is running, clients no-op in `< 2 ns` (RFC-0001).

### 3.3 Producer hooks

| Component | Hook point | Emits |
|---|---|---|
| `dcc-cua` | `request_handler` around snapshot/capture and input actions | `Status(capture)`, `Interaction(*)`, `YieldOverlay` before `pixels_only` |
| `dcc-mcp` gateway | `/v1/search`, `/v1/call` begin/end, instance probe loop | `Status(search/busy/done/failed)`, `Status(connecting)` |
| `dccmcp` CLI | `call`, `search`, `ensure` | Same as gateway in local mode |
| Python adapters | `agent_buddy.emit()` (zero-dep) | Adapter-specific progress (cook/render %) |

## 4. Distribution and auto-update

| Audience | Front door | What it installs | Updates |
|---|---|---|---|
| Artists / normal users | **DCC Buddy installer** (`dcc-mcp-desktop` MSI/NSIS/DMG) | Desktop app + Gateway + `dccmcp` + `agent-buddy-daemon` (sidecar) + optional `dcc-cua` | Tauri updater (minisign-signed) |
| Agent power users | Existing **`dcc-mcp` skill** + `dccmcp` CLI | `dccmcp` CLI; `dccmcp components ensure agent-buddy` installs the companion daemon on demand (same flow as `dcc-cua`) | `dccmcp update` / component manifests (SHA-256 + minisign) |
| Developers | `pip install dcc-mcp-core` / `agent-buddy`, `cargo add agent-buddy-client` | SDKs only | Package managers |

Operational notes:

- **Ownership**: whichever starts first (`dcc-mcp-desktop` or standalone `agent-buddy-daemon`) binds `\\.\pipe\agent-buddy-v1` (or `~/.dcc-mcp/buddy.sock`); the other adopts the live daemon.
- **Signing**: release artifacts publish a minisign signature alongside SHA-256; `dcc-mcp-desktop` requires Windows Authenticode signing and macOS notarization before its first public release.
- **Migration**: `dcc-cua`'s `swarm_cursors` renderer migrates into `agent-buddy-daemon` following RFC-0001's 4-phase plan, with a one-minor-release compatibility shim.
