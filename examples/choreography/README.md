# Choreographed companion recordings

A **choreography** is a JSON file listing timed DCC Buddy v2 events. Playing one drives
the companion body on an exact, repeatable schedule, so a demo or showcase recording can
choreograph companion visuals instead of hoping live telemetry happens to look good.

Playing a choreography only **emits presentation events**. It never clicks, types, captures,
or reports a task result — every cue is input for the daemon's renderer.

Each Python playback gets separate demo session IDs, including parent references.
Labels, status details and speech bubbles identify the demo. Scripted terminal
statuses return to idle. Verification results, delegation flags, delivered input
markers and typing target labels are omitted. The original document and the
recorder's callback retain the authored cues. Use synthetic content throughout.

## Play one

```python
from agent_buddy import BuddyClient
from agent_buddy.choreo import Choreography

client = BuddyClient.try_connect()
Choreography.from_file("brand-showcase.choreo.json").play(client)
```

Or with the helper, which flushes and closes a client it opened itself:

```python
from agent_buddy.choreo import play_file

play_file("examples/choreography/brand-showcase.choreo.json", speed=1.0)
```

A missing or disabled daemon degrades to a clean no-op; the schedule still advances.

## Shape

| Field | Meaning |
| --- | --- |
| `schema` | `agent-buddy.choreography.v1` |
| `name` | Human-readable title |
| `duration_ms` | Optional total length, including any time to hold the final pose |
| `cues[].at_ms` | Offset from the start of playback, in milliseconds |
| `cues[].note` | Annotation for the recorder or reviewer (not sent to the daemon) |
| `cues[].event` | One v2 `BuddyEvent` object |

Cues are sorted by `at_ms` on load, so authoring order does not matter. The same document
always produces the same beat order and relative timing. Use `speed` to compress (`> 1`) or
stretch (`< 1`) the whole timeline without editing the file:

```python
Choreography.from_file(path).play(client, speed=2.0)   # twice as fast
```

`play()` counts only cues accepted by the local client. `on_cue(cue, delivered)` runs after each cue
so a recorder can log or annotate it; `delivered` reports **local handoff only** — never
daemon acceptance, and never proof that anything was rendered.

Playback resets scripted terminal statuses with a fresh start on the same demo
session. It requests cleanup for any remaining demo sessions on exit, including
early stops. Automatic starts and cleanup do not count as authored cues.
If no time remains after the last cue, open actors get 800 ms for their last
pose or the last expression's lifetime (2.4 seconds by default, at most 15).
Playback speed and the stop limit also apply to this interval. A disconnected
client may be unable to deliver cleanup.

For frame-accurate capture, map offsets to frame indices:

```python
Choreography.from_file(path).frames(fps=30.0)
```

## Events you can cue

Every v2 event type is accepted: `session_start`, `session_end`, `status`, `interaction`,
`orav`, `focus`, `spotlight`, and `express`. Only `spotlight` is daemon-wide and needs no
`session`; every other cue must name one.

`express` is the one-shot companion expression — a gesture and/or a speech bubble:

```json
{ "at_ms": 4600, "event": { "type": "express", "session": "lead", "gesture": "think", "text": "Checking the topology…" } }
```

Gestures: `wave`, `nod`, `shake`, `jump`, `spin`, `bow`, `cheer`, `think`, `love`, `shrug`,
`sleep`, `wake`, `attention`. `sleep` is sustained; the others are transient and expire on
their own. `text` is a bounded speech bubble (at most 96 characters).

## Recording with StageCut

1. Start the daemon with the overlay visible to capture:
   `agent-buddy daemon --capture-visible --skin <preset|path|codex:id>`.
2. Verify it answers: `agent-buddy status --json`.
3. Start the recorder on the target window, then play the choreography.
4. Review the frames: a successful tool call or an encoder exit code is not proof that the
   companion was visible and moving.

Do not add pointers, telemetry, or a separately rendered companion in post. If only the app
or only the overlay was captured, say so rather than presenting it as a companion demo.

## Validation

Documents are validated fail-closed on load: unknown schemas, unknown event types, missing
sessions, non-numeric or out-of-range `at_ms`, and empty cue lists all raise
`ChoreographyError` instead of being silently dropped. See
[`docs/schemas/agent-buddy-choreography-v1.schema.json`](../../docs/schemas/agent-buddy-choreography-v1.schema.json).
