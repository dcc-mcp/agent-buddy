"""Zero-dependency cross-platform Python IPC SDK for DCC Buddy (RFC-0002 v2+).

Re-exports the public API from :mod:`agent_buddy.client` so callers can use
either ``import agent_buddy`` or ``from agent_buddy.client import BuddyClient``.
"""

from __future__ import annotations

from .client import (
    DEFAULT_ENDPOINT,
    DEFAULT_QUERY_TIMEOUT_MS,
    DEFAULT_YIELD_TIMEOUT_MS,
    DEFAULT_YIELD_TTL_MS,
    ENV_DISABLE,
    ENV_ENDPOINT,
    MAX_FRAME_BYTES,
    PROTOCOL_VERSION,
    BuddyClient,
    BuddyGesture,
    SEMANTIC_ACTIONS,
    gesture_for_action,
    BuddyRole,
    BuddySession,
    BuddyStatus,
    BuddyToolKind,
    CoordSpace,
    DaemonSnapshot,
    ExpressionState,
    GizmoMode,
    InteractionPhase,
    InteractionState,
    MarqueeShape,
    OravPhase,
    PointLike,
    PongAck,
    QuerySnapshotAck,
    RectLike,
    ScreenPoint,
    ScreenRect,
    SessionSnapshot,
    TargetLike,
    TargetRef,
    TimestampedBuddyEvent,
    WorkerSpec,
    YieldOverlayAck,
    _BaseTransport,
    dispatch,
    emit,
    emit_interaction,
    emit_orav,
    emit_status,
    express,
    focus,
    get_client,
    make_interaction_click,
    make_interaction_drag,
    make_interaction_gizmo_transform,
    make_interaction_long_press,
    make_interaction_marquee_select,
    make_interaction_relay,
    make_interaction_scrub,
    make_interaction_type,
    marquee_select,
    orbit_camera,
    ping,
    query,
    relay_asset,
    reset_client,
    resolve_endpoint,
    restore_overlay,
    say,
    scrub_timeline,
    select_object,
    session,
    session_end,
    session_start,
    spotlight,
    transform_gizmo,
    type_field,
    wire_nodes,
    yield_overlay,
)
from .client import __all__ as _CLIENT_ALL
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from .obs_privacy import ObsPrivacyDirector, ObsSelectivePrivacyStage, ObsTransitionPrivacyVeil


def __getattr__(name: str):
    # Import the optional recording integration only for consumers who use it.
    if name in {"ObsPrivacyDirector", "ObsSelectivePrivacyStage", "ObsTransitionPrivacyVeil"}:
        from . import obs_privacy
        return getattr(obs_privacy, name)
    # Choreography playback is optional: import it only when a consumer asks for it.
    if name in {"Choreography", "ChoreographyError", "Cue", "play_file", "CHOREOGRAPHY_SCHEMA"}:
        from . import choreo
        return getattr(choreo, name)
    raise AttributeError(name)

__all__ = list(_CLIENT_ALL) + [
    "ObsPrivacyDirector",
    "ObsSelectivePrivacyStage",
    "ObsTransitionPrivacyVeil",
    "CHOREOGRAPHY_SCHEMA",
    "Choreography",
    "ChoreographyError",
    "Cue",
    "play_file",
]
