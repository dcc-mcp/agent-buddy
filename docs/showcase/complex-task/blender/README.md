# Orrery 01 — Blender source and proof plates

A faceted heliolite sits inside two inclined brass rings over a graduated instrument dial. During rotation the outer red bearing acts as a visual reference: it is part of the instrument, not an animated screen overlay.

| Proof | What the host actually did |
| --- | --- |
| [Core](01-core.png) | Created the dial, spindle and 48-face crystal; rendered them in neutral clay before adding the rings. |
| [Assembly](02-assembly.png) | Added two inclined meridians, a parallel guide rail and five bearings; rendered again with the same camera and clay. |
| [Look development](03-lookdev.png) | Assigned the enamel, brass, titanium and mineral shaders; rendered the assembled model at frame 1. |
| [Turntable](turntable.mp4) | Rendered frames 1–96 from the saved scene at 24 fps. The camera, lights and dial stay fixed. |

**Inspect it.** Open [orrery.blend](orrery.blend) in Blender 5.1.1 or newer. The `Spindle | Z turntable` empty owns the rotating assembly; the Action Editor / Graph Editor shows its single linear Z Euler channel. Frames 1, 25, 49, 73 and 97 are keyed at 0°, 90°, 180°, 270° and 360°. Frame 97 exists as the loop endpoint, not a duplicated film frame. [verification.json](verification.json) records the channel and evaluated intermediate angles read from the reopened file.

**Production route.** Original procedural geometry, shaders, studio lights and fixed camera, authored with the [Blender background script](build_orrery.py). The PNGs are Cycles renders, not desktop captures. No MCP call, Buddy overlay, manual input, third-party model, font file, texture, image generator or stock footage is represented by these files. Only Blender's built-in font is used. Any live UI footage or MCP inspection in the parent demo is separate evidence.

## Reproduce

Use a new output directory. Only background mode with a new unsaved document is accepted; `build` refuses to replace an existing `.blend`. CPU is the default; optionally append `--device OPTIX` to `build` and `frames` on a supported NVIDIA GPU.

```sh
blender -b -noaudio --factory-startup --python-exit-code 1 -P build_orrery.py -- build --out ./rebuild
blender -b -noaudio --factory-startup --python-exit-code 1 -P build_orrery.py -- verify --out ./rebuild
blender -b -noaudio --factory-startup --python-exit-code 1 -P build_orrery.py -- frames --out ./rebuild --frames ./rebuild/frames
ffmpeg -framerate 24 -start_number 1 -i ./rebuild/frames/orrery-%04d.png -frames:v 96 -c:v libx264 -crf 17 -pix_fmt yuv420p -movflags +faststart ./rebuild/turntable.mp4
```

**Reuse review (2026-12-08).** The local DCC-MCP production guide checker accepted the canonical `dcc-mcp-production-reuse/v1` guide. The bundled template catalog contains only a Godot game candidate; it does not open in Blender. A Blender-extension search for faceted gemstones surfaced *Extra Mesh Objects* and its brilliant-cut diamond operator: it neither provides this asymmetrically terminated mineral nor the index mechanism, and was not installed, executed or redistributed. The DCC-MCP CLI was unavailable on the selected PATH for isolated authoring; its marketplace and typed authoring were not verified. The native mesh, curve, material, animation and renderer APIs supplied the required editable representation without third-party assets or setup changes.
