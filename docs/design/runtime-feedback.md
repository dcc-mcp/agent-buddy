# Runtime feedback

An observed session start briefly shows the application name and a connected
label before returning to the quiet resting companion. It is driven by the
actual `session_start` event, so ordinary snapshots do not create false launch
notifications. A process without a window can report a connecting status on
the desktop stage; window attachment moves its companion to that window.

Capture feedback uses a narrow cyan laser sweep and corner brackets. A capture
that finishes immediately retains the visual scan for 450 ms without delaying
the operation or changing its reported result. A real click replaces that
animation immediately. Selection and recognition frames remain unfilled so
their content stays readable.

Window companions use window-relative header anchors. The native renderer
tracks the current window bounds and DPI on every frame, including movement,
resizing and switching between normal and maximized windows. Overlay yielding
preserves this state and restores presentation after capture or input.
Session-owned companions stay attached while idle and are removed by session
cleanup. Independent cursor events retain their ordinary inactivity timeout.

CUA can use its default feedback when the optional daemon is unavailable.
Only a confirmed companion handoff suppresses that feedback; presentation
never grants authority to click or to bypass a native input refusal.

For native visual acceptance, `AGENT_BUDDY_FRAME_EXPORT_DIR` can name an existing
local directory. Each live overlay exports its current `SWMR` BGRA frame there;
the underlying application is never copied. Export is disabled by default.
