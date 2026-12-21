---
name: agent-buddy-driver
description: Attribute DCC Buddy companion status, actions and readbacks during explicitly dispatched MCP or CUA work. Use for real task feedback or a requested recording of such a dispatch.
metadata:
  dcc-mcp:
    version: 0.3.10 # x-release-please-version
  openclaw:
    homepage: https://github.com/dcc-mcp/agent-buddy/blob/main/skills/agent-buddy-driver/SKILL.md
---

# DCC Buddy Driver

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

Keep the existing `agent-buddy` transport names. Sender calls can silently
no-op when a daemon is absent. Verify the receiving state before claiming
visible feedback. The companion grants no authority to control an app.

## Pick ONE transport (first that works)

1. **CLI** (zero install): `agent-buddy emit ...`  (or `agent-buddy-daemon emit ...`)
2. **Python SDK**: `from agent_buddy import BuddyClient`
3. **Node SDK**: `const { BuddyClient } = require("agent-buddy")`
4. **MCP** (only if your host has no shell): `python -m agent_buddy.mcp_server` - tools `buddy_act`, `buddy_status`, `buddy_say`, `buddy_actions`.

## The 4-call protocol (stable triggering)

Use a stable session id for the dispatched task. Reuse that same id across related calls.

```bash
agent-buddy emit --session task1 --status busy --role code --label "Refactor" --detail "starting"
agent-buddy emit --session task1 --action search --say "Looking for callers"   # during dispatch
agent-buddy emit --session task1 --status done --detail "tests pass"            # only after verified readback, otherwise report failed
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
# Only after the actual task result was verified
c.emit_status("task1", BuddyStatus.DONE)
c.act("task1", "success")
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
(directional effects turn while Studio badges keep their original side), and a marching dotted **attention beam** ends
in a reticle on the exact point/rect being acted on (shown for search, read, click, code, delete,
clean, tweak, keyframe, build, dash). Moving between windows (hand-off) = `dash` toward the next
target. Keep `--at` in the same coordinate space as your `target` (screen px by default).

## Custom avatar / brand

The body is skinnable (`agent-buddy daemon --skin <preset|path|json>`; `agent-buddy skin list|validate|show|init`).
A skin changes looks only - every verb above works unchanged. Gestures can be switched off per skin with `pet.gestures: false`.
See `docs/EXTENSIBILITY.md` for what a brand pack renders today (HUD title, chip colors) versus metadata only.

## Recording demos with StageCut

For application UI use scoped project dcc-cua through the DCC-MCP
`ui-control` route. Report `provider=dcc-cua runtime=<version> pid=<PID> hwnd=<HWND>`
for the authorized target before the first observation or input. If the route
or any binding is missing, stop UI work and report the gap. Never switch to a
generic browser or desktop controller. Record real demonstrations with
StageCut on the same target. Keep raw footage, timestamps and matching
readback separate from illustrative overlays or replay.

Label a timed choreography replay separately from live dispatch evidence.

Script cues with a choreography file (`agent-buddy.choreography.v1`, see `examples/choreography/`)
and play it with `python -m agent_buddy.choreo play <file>`; use `speed` to time it to the video.

## Self-Update Policy (`dcc-mcp-update-policy/v1`)

- Check `agent-buddy status --json` (`update` field) or `agent-buddy update check --json` (`policy`, `effective_policy`, `same_major`, `auto_eligible`, `update_command`, `policy_command`, `refreshes_skills`).
- Policy defaults to `ask`: ask the user before running `agent-buddy update apply`, or offer `agent-buddy update policy set auto --yes` for future same-major upgrades.
- Major version bumps (`same_major: false`) always drop back to `ask` even when policy is `auto`. Disable background checks with `agent-buddy update policy set off` or `DCC_MCP_DISABLE_UPDATE_CHECK=1`.
- `agent-buddy update apply` (legacy alias `--apply`) verifies SHA-256 checksums, atomically swaps binaries, and refreshes installed official skills across agent skill roots. If `reload_required` is `true` (`skills_refreshed > 0`), tell the user to start a new session / reload skills.

## Troubleshooting

- Nothing visible: `agent-buddy status` (daemon up?), `agent-buddy ensure`; check `AGENT_BUDDY_DISABLE` is unset.
- Wrong endpoint: set `AGENT_BUDDY_ENDPOINT` consistently for daemon and clients.
