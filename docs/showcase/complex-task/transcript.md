# Following an action — descriptive transcript

[Watch the silent film](operation-replay.mp4) · [WebVTT captions](operation-replay.vtt) · [Action envelopes](film/actions.jsonl) · [Rebuild](film/README.md)

55 s. This is a trace-driven **illustrative replay**, not a screen recording or an operating-system overlay. Agent names, dwell times, progress rail and target positions are authored for legibility. The browser route was observed; only the source-code insert is a screenshot. Blender media and the separate filesystem example are actual outputs. The modeling brief is original. **The MCP file example did not create the Blender model.**

| Time | Agent / source | What happens | Evidence / interpretation |
| --- | --- | --- | --- |
| 0:00 | Research · CUA | Search GitHub for “dcc mcp blender” in a clean browser session. | Observed browser route. Position and timing are illustrative. |
| 0:03 | Research · CUA | Inspect the matching dcc-mcp-blender repository. | Observed browser route; no search result count inferred. |
| 0:06 | Research · CUA | Open the repository in tab B. | Two observed browser tabs. This map is a reconstruction. |
| 0:09 | Research · CUA | Return to tab A to compare. | Tab A was revisited; replay dwell is editorial. |
| 0:11 | Research · CUA | Return to tab B for the README. | The active surface changes from results to repository. |
| 0:14 | Research · CUA | Scroll from the tool index to the animation guide and its keyframing advice. | Observed guide section: “Keyframing: pose first, then key”. |
| 0:17 | Research · CUA | The reference supports rotation_euler. It did not supply a prompt for this model. | Real source crop. The modeling brief that follows is our own, not a quoted web prompt. |
| 0:21 | Build · CLI | Our brief: model a faceted crystal, add two inclined rings, then key the spindle. | Original ORRERY 01 brief. Real Blender 5.1.1 CLI/bpy build; no DCC-MCP authoring. |
| 0:25 | Build · CLI | Build the dial, spindle and 48-face crystal. | Original Blender Cycles clay render; no viewport overlay was recorded. |
| 0:28 | Build · CLI | Fit the meridians, rail and five bearings. | Second Cycles clay pass, same camera, newly added geometry. |
| 0:30 | Build · CLI | Key Z rotation: F001, F025, F049, F073, F097. | Spindle \| Z turntable · rotation_euler[2]. F097 closes the loop. |
| 0:34 | Build · CLI | The actual turntable plays at 24 fps. The body turns; the dial stays put. | 96 real Blender-rendered frames. The playhead is a replay annotation. |
| 0:38 | Build · CLI | Reopen the saved scene; verify the keyed and intermediate angles from Blender. | Blender verification: 25 meshes, 12 materials. F097 = 360°, not a duplicate playback frame. |
| 0:41 | File audit · CLI | A separate plain program copies 200,000 bytes, reporting chunk boundaries. | Actual written-byte checkpoints. No model or WebView needed by the producer. |
| 0:45 | File audit · MCP | In an independent filesystem MCP run, read the fixture through read_text_file. | Separate file-copy task, not a Blender MCP call or an LLM invocation. |
| 0:48 | File audit · MCP | Write mcp-copy.txt: two of three calls complete. | The MCP server reports no byte progress inside this call. |
| 0:51 | File audit · MCP | Confirm the MCP destination’s size, then compare its SHA-256 locally. | Three MCP calls completed. Integrity was checked independently; progress units were not mixed. |

Sources: [Blender animation skill](https://github.com/dcc-mcp/dcc-mcp-blender/tree/main/src/dcc_mcp_blender/skills/blender-animation), [keyframe script](https://github.com/dcc-mcp/dcc-mcp-blender/blob/main/src/dcc_mcp_blender/skills/blender-animation/scripts/set_keyframe.py), [browser evidence crop](browser/set-keyframe-source.png), [Blender build and verification](blender/README.md), [portable progress log](../../../examples/portable-progress/observed.json).
