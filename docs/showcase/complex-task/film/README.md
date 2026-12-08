# Build the reference replay

[Watch MP4](../operation-replay.mp4) · [Captions](../operation-replay.vtt) · [Descriptive transcript](../transcript.md). This film is a **reference renderer**, not the native companion or a recording of browser/terminal/Blender UI. HyperFrames is a development tool for making this documentation asset; producers and the daemon do not depend on a browser or WebView.

## Reproduce

Use Node.js 22+, npm, Chromium/Chrome, FFmpeg and FFprobe on `PATH`. From this directory:

```sh
npm test
npm run check
npm run preview   # optional editor; stop before rendering if desired
npm run render
npm run verify    # stream metadata, decoded captions, Blender-only picture similarity
```

The script pins HyperFrames 0.10.22 and uses its bundled GSAP distribution. After rendering, it embeds the optional English captions without re-encoding the picture and extracts the poster from the actual F049 video frame. The first CLI installation needs the npm registry. No remote media, model, key or daemon is required. Build stages images/video from the adjacent [Blender](../blender/README.md) and [browser evidence](../browser) directories; the generated composition, staged copies and HyperFrames cache are ignored. At 24 fps the 55-second film contains 1,320 frames. Playback speed is editorial except for the real-time 96-frame Blender shot.

## Data and renderer

- [actions.jsonl](actions.jsonl) is the flat v1 `emit` stream; one illustrative `action` envelope per visible action. `source`, `kind`, `label`, `agent_id` and the optional normalized target are presentation input, not commands. The file does not contain captured wire traffic. Its historical v1 format is an input to this film only; do not submit it to the Agent Buddy v2 daemon. Coordinates are relative to the indicated action surface, with (0,0) at top-left. Agent labels describe editorial roles. These timed beats are not measurements of task latency.
- [cues.json](cues.json) is separate metadata keyed by index: ordered dwell, surface type, original imagery and what evidence supports each action. The generator enforces one cue per envelope. Replay time never runs a host action or reissues a tool call.
- [geometry.mjs](geometry.mjs) maps normalized targets into a shared work area; the cursor travels along eased curves. The pet searches four candidate quadrants, scores overlap with content, then chooses an in-bounds position. A pointer, terminal glyph and hexagonal tool badge identify CUA, CLI and MCP without relying on color. If an app has no safe area, use the source rail instead of hiding critical content.
- [build.mjs](build.mjs) generates the deterministic, seekable HyperFrames composition, captions and transcript from the trace and cues. [surface.mjs](surface.mjs) and [layout.css](layout.css) implement the original diagrams and companion treatment. [test.mjs](test.mjs) covers random seek, boundary handling, timing and Blender-versus-MCP attribution.

## Evidence boundaries

The navigation map represents actual browser actions but is not a pixel recording. Only the source-code crop comes from the public [`set_keyframe.py`](https://github.com/dcc-mcp/dcc-mcp-blender/blob/main/src/dcc_mcp_blender/skills/blender-animation/scripts/set_keyframe.py) page reviewed in that run. The modeling brief was authored here. The three staged plates and turntable came from Blender's actual CLI, not Blender MCP. Five keyed poses include a loop-closing F097; frames 1–96 are shown once at 24 fps.

The file-copy coda is a **separate** [real plain-program and stock filesystem MCP example](../../../../examples/portable-progress/README.md); the graphics summarize its [observed run](../../../../examples/portable-progress/observed.json). The ordinary writer reported 0, 65,536, 131,072, 196,608 and 200,000 bytes. The MCP client counted three successful tool returns, not byte progress within a tool. The checked 200,000-byte source/output SHA-256 was `d04b6a6dbc9aa3feac5833f0cbabc5102bee61c1908e13a505ff0a60130f843a`.
