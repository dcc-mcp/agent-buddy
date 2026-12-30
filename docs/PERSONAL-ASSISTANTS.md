# DCC Buddy personal assistants

The Windows overlay draws a small companion for a live session. The conversation, approvals, cancellation and results stay in the host. Other platforms and headless processes can use the same v2 reporting API. See the [offline motion study](../examples/personal-assistant/README.md) and [daemon guide](USING-DAEMON.md).

## Select a character

On Windows, a fresh configuration uses the lead portrait during a live session. Set `DCC_BUDDY_PROFILE` before startup to choose a different character. There is no background character when no session exists. Changing the producer's environment cannot change an already running overlay.

| Profile | Everyday portrait | Confirmed work pet | Work rhythm |
| --- | --- | --- | --- |
| `classic` (default) | 小L · Xiao L | 方糖 · Sugar | Paired keystrokes |
| `fold` | 小X · Xiao X | 折角团 · Fold | Sketching arc |
| `chick` | 小C · Xiao C | 小C · Guest duck | Reviewing nod |

小C is a boy. His portrait and yellow duck share a curl and two headset cups whose openings face forward. The profile stays `chick` and the skin stays `dcc-mcp.voxy.c` for both builds. Set `DCC_BUDDY_CHICK_BODY` before startup. A nonempty `AGENT_BUDDY_CHICK_BODY` takes precedence.

| Body setting | Windows rendering |
| --- | --- |
| `classic` (standard), missing or unknown | Use the original round silhouette. This setting is independent of the `classic` profile for 小L. |
| `active` (light) | Taper the lower part of each 小C cell by up to 15% at decode time. Height, face, headset and timing stay fixed. Hands and props in the same rows narrow too. |

There is one upstream set of 2D sheets. The light build applies to the embedded 小C portrait and duck PNGs, including reduced motion, and to matching WebPs verified against the compiled manifest. Changed or older external sheets, external PNGs and custom skins retain their artwork. A custom sheet can therefore differ in build from the embedded loading pose. Neither setting writes a preference or changes a role.

| Desired result | Startup choice |
| --- | --- |
| Default lead portrait | Leave `DCC_BUDDY_PORTRAIT` unset, blank or `auto` |
| Explicitly request a portrait | Set it to `1`, `yes`, `true` or `on` |
| Restore the previous pet overlay | Set it to `0`, `no`, `false` or `off` |
| Freeze body motion while keeping expressions | Set `DCC_BUDDY_REDUCED_MOTION=1` or disable Windows animations |
| Turn off the native overlay | Start with `--headless` |

An explicit CLI, environment, saved or drop-in skin always wins, even over `DCC_BUDDY_PORTRAIT=1`. A saved cursor style also keeps its existing appearance. Use `--skin voxy:classic`, `voxy:fold` or `voxy:chick` for pet-only choreography, `--skin voxy:rig` for a fixed specialist, or `--skin voxy` for the original vector renderer. Direct skin previews keep the selected skin. An invalid portrait preference falls back to pet mode. An unreadable expression uses neutral. An unavailable neutral portrait leaves the skin in control.

Run `agent-buddy skin show active --json` to inspect startup selection. `startup.appearance` distinguishes `default_portrait`, `selected_portrait`, `pet`, `invalid_preference`, `explicit_skin`, `cursor_style` and `no_portrait`. `startup.reduced_motion_requested` reports the process setting only. The presenter also honors the system preference. No inspection command opens a window.

The native start path reads the same layered config as `skin show active`. Restored dock, scale, typography and resolution preferences are applied to the window. Old built-in HUD captions migrate on read. A custom title, a skin definition, a package identifier and a pipe name keep their own meanings. No preferences are written back. Existing `AGENT_BUDDY_*` values take priority over shared `DCC_BUDDY_*` settings, followed by compatible `DCC_CUA_*` overlay settings.

## What drives the face

| Producer evidence | Portrait or pet |
| --- | --- |
| Live idle lead, no cue | Neutral portrait with short, irregular blinks |
| ORAV `reflect` or a `think` gesture | Thinking |
| `search`, `capture`, ORAV `observe`, a `search` or `read` gesture | Searching |
| Plain `busy`, ORAV `act` or an attributed interaction | Executing portrait |
| `connecting` or ORAV `verify` without a result | Waiting |
| `done` or ORAV `verify` with `ok: true` | Success |
| `failed` or ORAV `verify` with `ok: false` | Failure |
| A live speech bubble with no stronger cue | Speaking |
| A marked active `busy` or `search` status | The same profile's pet |

Terminal status wins over gestures. A pending verification keeps its waiting face. A new ordinary `busy` update shows execution even if a previous speech bubble or thinking gesture is still live. The renderer ignores ORAV evidence superseded by fresh work without changing the v2 query snapshot. `waiting` is reserved for a human-control pause and keeps the companion on its top perch until the host resumes safely. An active interaction can show work but cannot identify a protocol. Speech uses the presence of a bubble only. Labels, task detail, session IDs, host names, action verbs and words in a message never dispatch a pet. These expressions are renderer states. The protocol has eight statuses and eight roles.

A live unbound personal lead can rest at the desktop perch. No extra resident session is invented. When the last session ends, the overlay clears. Per-window grouping, quiet labels, capture exclusion and yield/restore still apply. Explicit capture visibility is unchanged. Docked tasks retain proximity avoidance without following arbitrary pointer movement. Windows animation preferences or `DCC_BUDDY_REDUCED_MOTION=1` select still PNG bodies and disable idle blinking. The existing status and progress indicators remain available.

## Windows motion pack

The default Windows release ZIP places `dcc-buddy-motion/` beside both executables. Keep that directory when extracting the archive. It contains the [Studio motion manifest](../crates/agent-buddy-daemon/studio/portraits/motion/manifest.json) and 30 transparent 2D cel sheets in WebP format. The [contact sheet](assets/voxy/assistant-cels.png) shows zero-based cell 42 in fixture order. Both executables share the same files. The installer manifest records their SHA-256 digests. The packager checks the Studio version, layout, full clip set, byte lengths and digests before creating the archive. Linux and macOS archives omit the pack.

For a standalone executable or a source install such as `cargo install`, copy the bundled directory beside the installed executable as `dcc-buddy-motion`, or set `DCC_BUDDY_MOTION_DIR` to the directory containing its manifest before launch. To deploy from this checkout with Node, use a new output directory. No image converter, Artwork checkout or network is required.

```powershell
node scripts/deploy-motion.mjs --check
node scripts/deploy-motion.mjs --out ./target/release/dcc-buddy-motion
node scripts/deploy-motion.mjs --check --out ./target/release/dcc-buddy-motion
```

With no arguments, the script copies the bundled pack to `DCC_BUDDY_MOTION_DIR` or to `dcc-buddy-motion` under the release directory of `CARGO_TARGET_DIR` (default `target`). To reproduce the mirror from a reviewed Artwork checkout, use `--artwork ../artwork --out <new-directory>`. Use `--artwork ../artwork --check` to compare the checked-in WebPs and manifest directly with Artwork. Restart after replacing a pack.

Each character has `idle`, `thinking`, `searching`, `executing`, `waiting`, `speaking`, `success`, `failed`, `mcp` and `cua`. Each sheet is 1536 × 1280 with 12 columns and 10 rows of 128 px cells in reading order. Elapsed time selects one of 120 frames at 60 Hz. Progress retains the clock. Changing confirmed tools switches clips. Idle includes blinking. Success and failure hold frame 119 until the state changes. Slow paints skip elapsed frames.

The desktop stage and foreground host target 60 Hz. A background host or reduced motion uses the built-in art at a slower tick. Hidden or yielded windows skip painting. Explicit skins, pet mode and specialists keep their own players. One worker handles WebP decoding on demand. Four resident sheets cost 30 MiB plus temporary buffers and in-flight paints. Local RGBA8 PNG packs remain compatible. Pending or unusable sheets fall back to built-in 2D bodies.

### Offline native rendering check

On Windows, set `DCC_BUDDY_MOTION_DIR` to the unpacked pack and run the following from the source tree. This opt-in test uses the native body rasterizer without creating a window. It checks all 3,600 paints for visible pixels, counts distinct frames per clip, verifies the two-second boundary and reports cold request and warm paint times separately. It measures CPU body painting only. Desktop composition, presentation timing and human visual review require separate validation.

```powershell
cargo test --locked --release -p agent-buddy-daemon --lib installed_motion_pack_renders_every_frame -- --ignored --nocapture
```

## Typed dispatch bridge

Use this source build's `emit --tool-kind` or the optional **top-level** `tool_kind` field on a v2 emit envelope. A producer supplies `mcp` or `cua` only after its dispatcher confirms the operation is running. This is a producer assertion for display only. It cannot authenticate a call, authorize input or verify permission. Existing CLI, gateway and CUA producers can send the same `busy`, ORAV or interaction events for different activities. Unmarked calls therefore keep the portrait.

```json
{"cmd":"emit","protocol_version":2,"tool_kind":"mcp","event":{"type":"status","session":"job-42","status":"busy"}}
```

For a detached producer, use a fresh session ID per independent operation. These commands report an example, and perform no tool call.

```sh
agent-buddy emit --session job-42 --status busy --tool-kind mcp
agent-buddy emit --session job-42 --status busy --tool-kind mcp --progress 0.6
agent-buddy emit --json '{"type":"orav","session":"job-42","phase":"verify"}'
agent-buddy emit --session job-42 --status done
agent-buddy emit --json '{"type":"session_end","session":"job-42"}'
```

Report `done` only after verifying the result. Send `failed` on failure and end the session on cancellation. The Rust SDK adds `emit_tool_sync(event, ToolKind::Mcp, timeout)` and `emit_owned_tool_sync(event, ToolKind::Cua, timeout)`. Start and end owned sessions with `emit_owned_sync` on the same connection. Use the matching method for each marked progress update. A ping barrier confirms transport delivery only.

- Only the winning producer claim for a session supplies the marker. A second connection, a grafted cue and another window cannot lend one.
- Renew the marker with a marked active status before **12 seconds** for longer calls. The clock starts when received, including for queued sessions. An unmarked status, a phase other than `act`, a CUA interaction end, cancellation or expiry, a changed binding, a restart, session end or owner disconnect clears the corresponding marker. Without a marker an active lead returns to its portrait.
- Unknown hints fall back to the normal status. The CLI rejects invalid combinations. Legacy v2 readers ignore the extra envelope field. Event history, HTTP feeds and query snapshots do not gain a tool field. Existing endpoints, commands and capability negotiation are unchanged.

| Producer | Confirmed active operation |
| --- | --- |
| Python | `client.emit_status("s", "busy", tool_kind=BuddyToolKind.MCP)` |
| Node / TypeScript | `client.emitStatus("s", "busy", { toolKind: "cua" })` |
| C++17 | `client.emit_tool_status("s", BuddyStatus::Busy, BuddyToolKind::Mcp)` |

Ordinary tools should emit plain `busy` or `search`. Do not send a family for queued work, a permission prompt, capture, verification or results. Unmarked SDK calls keep the old envelope.

## R2 specialists

![DCC Buddy specialists in five poses with 24 and 32 pixel checks](assets/voxy/specialists-r2.png)

The [Studio registry](../crates/agent-buddy-daemon/studio/system.json) maps `model`, `rig`, `skin`, `anim`, `param`, `lookdev` and `code` to seven separate R2 agents. Each keeps its own silhouette and work tool, including when it is the primary agent on an attached window. A specialist without a window can use a desktop station during work. A stale host binding never creates a replacement specialist there.

```sh
agent-buddy emit --session rig-review --role rig --status busy
agent-buddy emit --session rig-review --status done
agent-buddy emit --json '{"type":"session_end","session":"rig-review"}'
```

The first status with `--role` can start an unknown specialist without a label. Use `--label` to explicitly start a named session. Reuse its ID on subsequent updates. Standalone custom skins keep their own art. The proof above comes from Artwork Studio and shows the five states at normal and reduced sizes on light and dark backgrounds.

## Custom PNG skins

[Current 小C duck poses](../crates/agent-buddy-daemon/studio/pets/chick/) · [Earlier five-pose study, before the headset revision](assets/voxy/pet-poses.webp)

Use the [custom sprite contract](EXTENSIBILITY.md#your-own-png-mascot) or the [relative-path Fold pack](../crates/agent-buddy-daemon/studio/pets/fold/fold.skin.json). Standalone PNG packs and Studio pets share the same state selector.

| Slot | Status |
| --- | --- |
| `idle` | Idle |
| `look` | Searching, connecting or observing |
| `work` | Busy |
| `happy` | Done |
| `warn` | Failed |

An enabled one-shot gesture may glance, change pose and return to the live status. A warning or completion remains visible. A gesture cannot report success. Missing or undecodable frames use idle, then the first available work, look, happy or warn frame. A skin with no usable image falls back to the existing vector rendering path. Repeated images share decoded pixels. Studio art keeps its original orientation.
