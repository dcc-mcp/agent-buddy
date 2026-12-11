---
name: agent-buddy-driver
description: Drive the agent-buddy desktop companion ("Voxy") from an agent so work is visible on screen - search, read, click, type/code, run, delete, clean, tweak parameters, set keyframes, build/render, errors, success, rest and sleep. Use at the start and end of any multi-step task, around tool calls, and whenever the user wants a visible, recordable companion.
---

# Agent Buddy Driver

The companion body shows what you are doing. Everything here is **presentation only**: it never
changes task results and never grants input authority. All calls are fire-and-forget and silently
no-op when no daemon is running, so you can always call them.

## Pick ONE transport (first that works)

1. **CLI** (zero install): `agent-buddy emit ...`  (or `agent-buddy-daemon emit ...`)
2. **Python SDK**: `from agent_buddy import BuddyClient`
3. **Node SDK**: `const { BuddyClient } = require("agent-buddy")`
4. **MCP** (only if your host has no shell): `python -m agent_buddy.mcp_server` - tools `buddy_act`, `buddy_status`, `buddy_say`, `buddy_actions`.

## The 4-call protocol (stable triggering)

Use a stable session id for the whole task (e.g. `<agent>-<task>`), never a new id per call.

```bash
agent-buddy emit --session task1 --status busy --role code --label "Refactor" --detail "starting"
agent-buddy emit --session task1 --action search --say "Looking for callers"   # per step
agent-buddy emit --session task1 --status done --detail "tests pass"            # or: failed
agent-buddy emit --session task1 --action success
```

Rules that keep it reliable:
- **Status first, gestures second.** `--status busy/search/done/failed` is the truth channel; `--action/--gesture/--say` decorate it.
- **One cue per meaningful step**, not per keystroke. Gestures last ~1.6 s; a newer cue replaces an older one. Space cues >= 1 s apart.
- **Keep `--say` short** (<= 96 chars, plain text, no secrets/paths/tokens). It is shown on screen and may be recorded.
- **Always close the loop**: finish with `done` or `failed` (+ `success`/`oops`), or `sleep` when idle for a long time. Wake with `--action wake`.
- Do not claim success via gestures; report real results in your answer.

## Verb -> body language (`--action <verb>`)

| What you are doing | Verbs | Gesture |
| --- | --- | --- |
| Searching code / web | `search` `web_search` `grep` `find` | search (magnifier sweep) |
| Opening a page / reading a file | `browse` `open_url` `read_file` `inspect` | read |
| Clicking / selecting in a UI | `click` `press` `tap` `select` | click (ripple) |
| Writing / editing code | `edit` `write` `code` `refactor` `type` | code (typing bob) |
| Running scripts / commands | `run` `execute` `run_script` `launch` | run (sprint, speed lines) |
| Batch / upload / download / hand-off | `accelerate` `batch` `upload` `download` `handoff` | dash (wind-up, launch, overshoot) |
| Waiting / settling | `wait` `slow_down` `settle` | brake (skid, dust) |
| Deleting / uninstalling | `delete` `remove` `uninstall` `discard` | delete (jolt, debris) |
| Cleaning / formatting / linting | `clean` `cleanup` `prune` `tidy` `format` `lint` | clean (wipe, sparkles) |
| Adjusting parameters | `tweak` `set_param` `adjust` `tune` | tweak (slider knob) |
| Keyframing / animating | `keyframe` `set_key` `animate` | keyframe (diamond pop) |
| Build / compile / bake / render / simulate | `build` `compile` `bake` `render` `simulate` | build (hammer, sparks) |
| Planning / reasoning | `think` `plan` `reason` | think |
| Error / retry | `error` `fail` `retry` `oops` | oops (sweat drop) |
| Success | `success` `done` `complete` | cheer |
| Needs the human | `notify` `need_input` | attention |
| Approve / reject / unsure | `confirm` / `reject` / `ask` | nod / shake / shrug |
| Rest | `rest` `sleep` / `wake` `resume` | sleep / wake |
| Idle flavor | `stretch` `yawn` `greet` `thank` `like` | stretch yawn wave bow love |

Full table: `agent-buddy manifest` (`actions`, `enums.gesture`). Unknown verbs are rejected (exit 2).

## Python / Node

```python
from agent_buddy import BuddyClient, BuddyRole, BuddyStatus
c = BuddyClient.try_connect()
c.session_start("task1", role=BuddyRole.CODE, label="Refactor")
c.emit_status("task1", BuddyStatus.BUSY, detail="starting")
c.act("task1", "search", text="Looking for callers")
c.act("task1", "success"); c.emit_status("task1", BuddyStatus.DONE)
```
```js
const c = await BuddyClient.tryConnect();
c.sessionStart("task1", "code", "Refactor"); c.act("task1", "keyframe", { text: "Key @ frame 24" });
```

## Where and which way (2D readability)

The body shows *what* (gesture) and *where/facing* (target). Always aim cues at the thing you act on:

```bash
agent-buddy emit --session task1 --action click --at 1240,380          # screen point
agent-buddy emit --session task1 --action keyframe --hwnd 394822       # a window
```
```python
c.act("task1", "search", target=TargetRef(hwnd=394822))               # Python
c.act("task1", "click", { target: { rect: { x: 1240, y: 380, width: 0, height: 0 } } })  // Node: c.act(session, verb, { target })
```

What the viewer sees: the companion stands at its target window, turns to face the target
(props and speed lines flip to the correct side), and a marching dotted **attention beam** ends
in a reticle on the exact point/rect being acted on (shown for search, read, click, code, delete,
clean, tweak, keyframe, build, dash). Moving between windows (hand-off) = `dash` toward the next
target. Keep `--at` in the same coordinate space as your `target` (screen px by default).

## Custom avatar / brand

The body is skinnable (`agent-buddy daemon --skin <preset|path|json>`; `agent-buddy skin list|validate|show|init`).
A skin changes looks only - every verb above works unchanged. Gestures can be switched off per skin with `pet.gestures: false`.
See `docs/EXTENSIBILITY.md` for what a brand pack renders today (HUD title, chip colors) versus metadata only.

## Recording demos (StageCut-style)

Script cues with a choreography file (`agent-buddy.choreography.v1`, see `examples/choreography/`)
and play it with `python -m agent_buddy.choreo play <file>`; use `speed` to time it to the video.

## Troubleshooting

- Nothing visible: `agent-buddy status` (daemon up?), `agent-buddy ensure`; check `AGENT_BUDDY_DISABLE` is unset.
- Wrong endpoint: set `AGENT_BUDDY_ENDPOINT` consistently for daemon and clients.
