# DCC Buddy motion study

These historical PNG replay samples predate the paired headset revision. See the [current 2D cel samples](../../docs/assets/voxy/assistant-cels.png) for the Windows motion pack.

![Three assistants responding to the same typed example events](../../docs/assets/voxy/assistant-motion.webp)

[Still comparison](../../docs/assets/voxy/assistant-scenes.webp) · [Ten independent v2 examples](scenes.jsonl) · [Integration contract](../../docs/PERSONAL-ASSISTANTS.md)

Compare the fourth and fifth scenes. Both use a busy status. The fifth adds an explicit MCP marker and each assistant sends its own pet. Verification brings the portrait back. The final scenes show a failure, a separate CUA call, a verified result and a speech cue.

The examples are independent inputs. The [Rust replay](../../crates/agent-buddy-daemon/src/renderer/swarm_cursors/studio_demo.rs) creates a fresh reducer per example and keeps one animation clock per character. It renders the actual native PNG layer centered at 2.5× for comparison and checks the static layer at 1×. Captions and the light Studio canvas are added offline. The study contains no desktop pixels or real tool executions.

## Rebuild on Windows

Run from the repository root using an existing local Artwork checkout with its pinned Node dependencies. No daemon or native window is needed.

```powershell
$env:DCC_BUDDY_DEMO_BGRA = Join-Path $PWD 'target/studio.bgra'
cargo test --locked --offline -p agent-buddy-daemon --lib native_portrait_scene_replay
node examples/personal-assistant/render.mjs ../artwork target/studio.bgra
```
