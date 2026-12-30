"""Zero-dependency cross-platform Python IPC SDK for DCC Buddy (RFC-0002 v2+).

For CLI tools, desktop apps, agent frameworks and creative hosts. Fire-and-forget
events use a bounded queue and a background writer; no GUI or framework imports.

Transport:
  - Windows: ``\\\\.\\pipe\\agent-buddy-v1`` via pure-stdlib ``ctypes`` overlapped
    ``WaitNamedPipeW`` / ``CreateFileW`` / ``WriteFile`` / ``ReadFile`` (with
    optional ``ipckit.LocalFrameStream`` acceleration when installed).
  - macOS / Linux: ``~/.dcc-mcp/buddy.sock`` via stdlib ``socket.AF_UNIX``.
  - Honors ``AGENT_BUDDY_ENDPOINT`` and ``AGENT_BUDDY_DISABLE=1``; degrades
    instantly to a headless no-op when ``agent-buddy-daemon`` is absent.
"""

from __future__ import annotations

import dataclasses
import enum
import json
import math
import os
import queue
import socket
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from typing import Any, Callable, Dict, Iterable, List, Mapping, Optional, Sequence, Tuple, Union

PROTOCOL_VERSION = 2
MAX_FRAME_BYTES = 262_144
ENV_ENDPOINT = "AGENT_BUDDY_ENDPOINT"
ENV_DISABLE = "AGENT_BUDDY_DISABLE"
DEFAULT_YIELD_TIMEOUT_MS = 15
DEFAULT_YIELD_TTL_MS = 500
DEFAULT_QUERY_TIMEOUT_MS = 200
DEFAULT_ENDPOINT = (
    r"\\.\pipe\agent-buddy-v1" if sys.platform == "win32" else "~/.dcc-mcp/buddy.sock"
)


class BuddyRole(str, enum.Enum):
    """Canonical specialist role in a DCC / creative-studio pipeline."""

    LEAD = "lead"
    MODEL = "model"
    RIG = "rig"
    SKIN = "skin"
    ANIM = "anim"
    PARAM = "param"
    LOOKDEV = "lookdev"
    CODE = "code"


class BuddyToolKind(str, enum.Enum):
    """Confirmed running tool families. This is optional emit metadata."""

    MCP = "mcp"
    CUA = "cua"


class BuddyStatus(str, enum.Enum):
    """Core companion statuses plus explicit human handoff."""

    IDLE = "idle"
    CAPTURE = "capture"
    SEARCH = "search"
    BUSY = "busy"
    WAITING = "waiting"
    CONNECTING = "connecting"
    DONE = "done"
    FAILED = "failed"

    @property
    def priority(self) -> int:
        """Priority rank with human handoff below capture and above active work."""
        return _STATUS_PRIORITY[self]


_STATUS_PRIORITY: Dict[BuddyStatus, int] = {
    BuddyStatus.IDLE: 0,
    BuddyStatus.DONE: 1,
    BuddyStatus.SEARCH: 2,
    BuddyStatus.BUSY: 3,
    BuddyStatus.WAITING: 4,
    BuddyStatus.CAPTURE: 5,
    BuddyStatus.CONNECTING: 6,
    BuddyStatus.FAILED: 7,
}


class OravPhase(str, enum.Enum):
    """Closed-loop ORAV (Observe -> Reflect -> Act -> Verify) lifecycle phase."""

    OBSERVE = "observe"
    REFLECT = "reflect"
    ACT = "act"
    VERIFY = "verify"


_ORAV_PHASE_VALUES = frozenset(phase.value for phase in OravPhase)


class InteractionPhase(str, enum.Enum):
    """Lifecycle phase of an agent-attributed UI interaction."""

    BEGIN = "begin"
    UPDATE = "update"
    END = "end"
    CANCEL = "cancel"


class BuddyGesture(str, enum.Enum):
    """One-shot companion gesture requested through an ``express`` event.

    Presentation only: a gesture never changes the reduced status, never implies
    task success, and never grants input authority.
    """

    WAVE = "wave"
    NOD = "nod"
    SHAKE = "shake"
    JUMP = "jump"
    SPIN = "spin"
    BOW = "bow"
    CHEER = "cheer"
    THINK = "think"
    LOVE = "love"
    SHRUG = "shrug"
    SLEEP = "sleep"
    WAKE = "wake"
    ATTENTION = "attention"
    RUN = "run"
    DASH = "dash"
    BRAKE = "brake"
    SEARCH = "search"
    CODE = "code"
    CLICK = "click"
    DELETE = "delete"
    CLEAN = "clean"
    TWEAK = "tweak"
    KEYFRAME = "keyframe"
    BUILD = "build"
    READ = "read"
    OOPS = "oops"
    STRETCH = "stretch"
    YAWN = "yawn"
    TAKEOVER = "takeover"
    QUEUE = "queue"
    CAPTURE = "capture"
    VERIFY = "verify"
    PAUSE = "pause"
    RESUME = "resume"


SEMANTIC_ACTIONS: Dict[str, str] = {
    "search": "search",
    "web_search": "search",
    "grep": "search",
    "find": "search",
    "lookup": "search",
    "browse": "read",
    "open_url": "read",
    "navigate": "read",
    "read": "read",
    "read_file": "read",
    "inspect": "read",
    "click": "click",
    "press": "click",
    "tap": "click",
    "select": "click",
    "type": "code",
    "edit": "code",
    "write": "code",
    "code": "code",
    "refactor": "code",
    "run": "run",
    "execute": "run",
    "run_script": "run",
    "launch": "run",
    "accelerate": "dash",
    "speed_up": "dash",
    "batch": "dash",
    "upload": "dash",
    "download": "dash",
    "handoff": "dash",
    "transfer": "dash",
    "takeover": "takeover",
    "human_takeover": "takeover",
    "human_control": "takeover",
    "queue": "queue",
    "queued": "queue",
    "capture": "capture",
    "screenshot": "capture",
    "verify": "verify",
    "readback": "verify",
    "pause": "pause",
    "paused": "pause",
    "resume_work": "resume",
    "slow_down": "brake",
    "settle": "brake",
    "wait": "brake",
    "delete": "delete",
    "remove": "delete",
    "uninstall": "delete",
    "discard": "delete",
    "clean": "clean",
    "cleanup": "clean",
    "prune": "clean",
    "tidy": "clean",
    "format": "clean",
    "lint": "clean",
    "tweak": "tweak",
    "set_param": "tweak",
    "adjust": "tweak",
    "tune": "tweak",
    "keyframe": "keyframe",
    "set_key": "keyframe",
    "animate": "keyframe",
    "build": "build",
    "compile": "build",
    "bake": "build",
    "render": "build",
    "simulate": "build",
    "install": "build",
    "think": "think",
    "plan": "think",
    "reason": "think",
    "error": "oops",
    "fail": "oops",
    "retry": "oops",
    "oops": "oops",
    "success": "cheer",
    "done": "cheer",
    "complete": "cheer",
    "rest": "sleep",
    "sleep": "sleep",
    "wake": "wake",
    "resume": "resume",
    "stretch": "stretch",
    "warmup": "stretch",
    "yawn": "yawn",
    "break": "yawn",
    "greet": "wave",
    "hello": "wave",
    "confirm": "nod",
    "approve": "nod",
    "reject": "shake",
    "deny": "shake",
    "unsure": "shrug",
    "ask": "shrug",
    "thank": "bow",
    "notify": "attention",
    "need_input": "attention",
    "like": "love",
}


def gesture_for_action(verb: str) -> Optional[BuddyGesture]:
    """Map a semantic verb (``search``, ``delete``, ``keyframe`` ...) to a gesture."""
    key = verb.strip().lower().replace("-", "_").replace(" ", "_")
    name = SEMANTIC_ACTIONS.get(key)
    if name:
        return BuddyGesture(name)
    try:  # every gesture name is also a valid verb
        return BuddyGesture(key)
    except ValueError:
        return None


class CoordSpace(str, enum.Enum):
    """Coordinate space for ``TargetRef.rect`` and interaction coordinates."""

    SCREEN_PHYSICAL = "screen_physical"
    SCREEN_LOGICAL = "screen_logical"
    WINDOW_NORMALIZED = "window_normalized"


class GizmoMode(str, enum.Enum):
    """3D viewport gizmo transform mode."""

    TRANSLATE = "translate"
    ROTATE = "rotate"
    SCALE = "scale"


class MarqueeShape(str, enum.Enum):
    """Region selection shape for ``InteractionKind::MarqueeSelect``."""

    BOX = "box"
    LASSO = "lasso"


PointLike = Union["ScreenPoint", Dict[str, Any], Tuple[float, float], List[float]]
RectLike = Union["ScreenRect", Dict[str, Any], Tuple[float, float, float, float], List[float]]
TargetLike = Union["TargetRef", Dict[str, Any]]


@dataclasses.dataclass(frozen=True)
class ScreenPoint:
    x: float
    y: float

    def to_dict(self) -> Dict[str, float]:
        return {"x": float(self.x), "y": float(self.y)}

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "ScreenPoint":
        return cls(x=float(data["x"]), y=float(data["y"]))

    @classmethod
    def coerce(cls, value: PointLike) -> "ScreenPoint":
        if isinstance(value, cls):
            return value
        if isinstance(value, dict):
            return cls.from_dict(value)
        if isinstance(value, (tuple, list)) and len(value) == 2:
            return cls(x=float(value[0]), y=float(value[1]))
        raise TypeError(f"Expected ScreenPoint, dict, or (x, y) sequence, got {type(value)!r}")


@dataclasses.dataclass(frozen=True)
class ScreenRect:
    x: float
    y: float
    width: float
    height: float

    def to_dict(self) -> Dict[str, float]:
        return {
            "x": float(self.x),
            "y": float(self.y),
            "width": float(self.width),
            "height": float(self.height),
        }

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "ScreenRect":
        return cls(
            x=float(data["x"]),
            y=float(data["y"]),
            width=float(data["width"]),
            height=float(data["height"]),
        )

    @classmethod
    def coerce(cls, value: RectLike) -> "ScreenRect":
        if isinstance(value, cls):
            return value
        if isinstance(value, dict):
            return cls.from_dict(value)
        if isinstance(value, (tuple, list)) and len(value) == 4:
            return cls(
                x=float(value[0]),
                y=float(value[1]),
                width=float(value[2]),
                height=float(value[3]),
            )
        raise TypeError(
            f"Expected ScreenRect, dict, or (x, y, width, height) sequence, got {type(value)!r}"
        )


def _normalize_coord_space(
    coord_space: Optional[Union[CoordSpace, str]],
) -> Optional[str]:
    if coord_space is None:
        return None
    if isinstance(coord_space, CoordSpace):
        return coord_space.value
    val = str(coord_space).strip()
    return val if val else None


@dataclasses.dataclass(frozen=True)
class TargetRef:
    pid: Optional[int] = None
    hwnd: Optional[int] = None
    app: Optional[str] = None
    rect: Optional[ScreenRect] = None
    element_ref: Optional[str] = None
    label: Optional[str] = None
    coord_space: Optional[Union[CoordSpace, str]] = None
    anchor: Optional[str] = None
    # Producer observations for scoped readback. Omitted from v2 display data.
    process_start_ns: Optional[int] = None
    worker_pid: Optional[int] = None
    worker_start_ns: Optional[int] = None

    def to_dict(self) -> Dict[str, Any]:
        out: Dict[str, Any] = {}
        if self.pid is not None:
            out["pid"] = int(self.pid)
        if self.hwnd is not None:
            out["hwnd"] = int(self.hwnd)
        if self.app is not None:
            out["app"] = str(self.app)
        if self.rect is not None:
            out["rect"] = self.rect.to_dict()
        if self.element_ref is not None:
            out["element_ref"] = str(self.element_ref)
        if self.label is not None:
            out["label"] = str(self.label)
        cs = _normalize_coord_space(self.coord_space)
        if cs is not None:
            out["coord_space"] = cs
        if self.anchor is not None:
            out["anchor"] = str(self.anchor)
        return out

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "TargetRef":
        if "hwnd" in data and "window_id" in data and (
            type(data["hwnd"]) is not type(data["window_id"]) or data["hwnd"] != data["window_id"]
        ):
            raise ValueError("Conflicting window identifiers")
        raw_hwnd = data.get("hwnd")
        if raw_hwnd is None:
            raw_hwnd = data.get("window_id")
        rect_raw = data.get("rect")
        cs_raw = data.get("coord_space")
        cs_val: Optional[Union[CoordSpace, str]] = None
        if cs_raw is not None:
            try:
                cs_val = CoordSpace(str(cs_raw))
            except ValueError:
                cs_val = str(cs_raw)
        return cls(
            pid=data.get("pid"),
            hwnd=raw_hwnd,
            app=data.get("app"),
            rect=ScreenRect.from_dict(rect_raw) if isinstance(rect_raw, dict) else None,
            element_ref=data.get("element_ref"),
            label=data.get("label"),
            coord_space=cs_val,
            anchor=data.get("anchor"),
            process_start_ns=data.get("process_start_ns"),
            worker_pid=data.get("worker_pid"),
            worker_start_ns=data.get("worker_start_ns"),
        )


@dataclasses.dataclass(frozen=True)
class _ExecutionTarget:
    """Stable identity, independent of labels, geometry and display hints."""

    pid: int
    hwnd: int
    process_start_ns: int
    app: Optional[str]
    element_ref: Optional[str]
    worker_pid: Optional[int]
    worker_start_ns: Optional[int]

    @classmethod
    def read(cls, target: Optional[TargetLike]) -> Optional["_ExecutionTarget"]:
        # Inspect original types before TargetRef.to_dict() can coerce True to 1.
        data = vars(target) if isinstance(target, TargetRef) else target
        if not isinstance(data, Mapping):
            return None

        def valid(value: Any, bits: int) -> bool:
            return type(value) is int and 0 < value < (1 << bits)

        pid = data.get("pid")
        hwnd = data.get("hwnd", data.get("window_id"))
        started = data.get("process_start_ns")
        if not (valid(pid, 32) and valid(hwnd, 64) and valid(started, 64)):
            return None
        if "window_id" in data and (not valid(data["window_id"], 64) or data["window_id"] != hwnd):
            return None
        worker = data.get("worker_pid")
        worker_start = data.get("worker_start_ns")
        if worker is not None or worker_start is not None:
            if not (valid(worker, 32) and valid(worker_start, 64)):
                return None
            if worker == pid and worker_start != started:
                return None
        app, element = data.get("app"), data.get("element_ref")
        for name in (app, element):
            if name is not None and (not isinstance(name, str) or not name.strip()):
                return None
        return cls(pid, hwnd, started, app, element, worker, worker_start)


@dataclasses.dataclass(frozen=True)
class WorkerSpec:
    """Worker specification entry accepted by :meth:`BuddyClient.dispatch`."""

    session: str
    role: Union[BuddyRole, str] = BuddyRole.MODEL
    label: str = ""
    dcc_type: Optional[str] = None
    target: Optional[TargetLike] = None
    parent: Optional[str] = None
    status: Optional[Union[BuddyStatus, str]] = None
    detail: Optional[str] = None


def make_interaction_type(text_len: int) -> Dict[str, Any]:
    return {"kind": "type", "text_len": int(text_len)}


def make_interaction_click(button: str = "left") -> Dict[str, Any]:
    return {"kind": "click", "button": str(button)}


def make_interaction_long_press(hold_ms: int) -> Dict[str, Any]:
    return {"kind": "long_press", "hold_ms": int(hold_ms)}


def make_interaction_drag(from_pt: PointLike, to_pt: PointLike) -> Dict[str, Any]:
    p0 = ScreenPoint.coerce(from_pt)
    p1 = ScreenPoint.coerce(to_pt)
    return {"kind": "drag", "from": p0.to_dict(), "to": p1.to_dict()}


def make_interaction_scrub(value: float) -> Dict[str, Any]:
    return {"kind": "scrub", "value": float(value)}


def make_interaction_gizmo_transform(
    mode: Union[GizmoMode, str] = GizmoMode.ROTATE,
    axis: Optional[str] = "Y",
    delta: Optional[str] = None,
) -> Dict[str, Any]:
    mode_val = mode.value if isinstance(mode, GizmoMode) else str(mode).strip().lower()
    out: Dict[str, Any] = {
        "kind": "gizmo_transform",
        "mode": mode_val,
    }
    if axis is not None:
        out["axis"] = str(axis)
    if delta is not None:
        out["delta"] = str(delta)
    return out


def make_interaction_marquee_select(
    shape: Union[MarqueeShape, str] = MarqueeShape.BOX,
) -> Dict[str, Any]:
    shape_val = shape.value if isinstance(shape, MarqueeShape) else str(shape).strip().lower()
    return {
        "kind": "marquee_select",
        "shape": shape_val,
    }


def make_interaction_relay(
    from_app: str,
    to_app: str,
    asset_kind: Optional[str] = "pbr_mesh",
) -> Dict[str, Any]:
    out: Dict[str, Any] = {
        "kind": "relay",
        "from_app": str(from_app),
        "to_app": str(to_app),
    }
    if asset_kind is not None:
        out["asset_kind"] = str(asset_kind)
    return out


@dataclasses.dataclass(frozen=True)
class ExpressionState:
    """Active one-shot expression tracked per session by the reducer."""

    gesture: BuddyGesture
    started_at_ms: int
    expires_at_ms: int
    text: Optional[str] = None
    # Presentation-only aim, kept separate from the session work target.
    aim: Optional["TargetRef"] = None

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "ExpressionState":
        aim_raw = data.get("aim")
        return cls(
            gesture=BuddyGesture(data.get("gesture", "wave")),
            text=data.get("text"),
            aim=TargetRef.from_dict(aim_raw) if isinstance(aim_raw, dict) else None,
            started_at_ms=int(data.get("started_at_ms", 0)),
            expires_at_ms=int(data.get("expires_at_ms", 0)),
        )


@dataclasses.dataclass(frozen=True)
class InteractionState:
    kind: Dict[str, Any]
    target: TargetRef
    phase: InteractionPhase
    started_at_ms: int
    updated_at_ms: int

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "InteractionState":
        return cls(
            kind=dict(data.get("kind", {})),
            target=TargetRef.from_dict(data.get("target", {})),
            phase=InteractionPhase(data["phase"]),
            started_at_ms=int(data["started_at_ms"]),
            updated_at_ms=int(data["updated_at_ms"]),
        )


@dataclasses.dataclass(frozen=True)
class TimestampedBuddyEvent:
    seq: int
    timestamp_ms: int
    event: Dict[str, Any]

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "TimestampedBuddyEvent":
        return cls(
            seq=int(data["seq"]),
            timestamp_ms=int(data["timestamp_ms"]),
            event=dict(data.get("event", {})),
        )


@dataclasses.dataclass(frozen=True)
class SessionSnapshot:
    session: str
    role: BuddyRole
    label: str
    status: BuddyStatus
    spawned_at_ms: int
    updated_at_ms: int
    parent: Optional[str] = None
    dcc_type: Optional[str] = None
    detail: Optional[str] = None
    progress: Optional[float] = None
    orav_phase: Optional[OravPhase] = None
    orav_ok: Optional[bool] = None
    active_interaction: Optional[InteractionState] = None
    expression: Optional[ExpressionState] = None
    target: Optional[TargetRef] = None

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "SessionSnapshot":
        orav_raw = data.get("orav_phase")
        inter_raw = data.get("active_interaction")
        expr_raw = data.get("expression")
        tgt_raw = data.get("target")
        prog_raw = data.get("progress")
        return cls(
            session=str(data["session"]),
            role=BuddyRole(data.get("role", "lead")),
            parent=data.get("parent"),
            label=str(data.get("label", "")),
            dcc_type=data.get("dcc_type"),
            status=BuddyStatus(data.get("status", "idle")),
            detail=data.get("detail"),
            progress=float(prog_raw) if prog_raw is not None else None,
            orav_phase=OravPhase(orav_raw) if orav_raw is not None else None,
            orav_ok=data.get("orav_ok"),
            active_interaction=(
                InteractionState.from_dict(inter_raw)
                if isinstance(inter_raw, dict)
                else None
            ),
            expression=(
                ExpressionState.from_dict(expr_raw)
                if isinstance(expr_raw, dict)
                else None
            ),
            target=TargetRef.from_dict(tgt_raw) if isinstance(tgt_raw, dict) else None,
            spawned_at_ms=int(data.get("spawned_at_ms", 0)),
            updated_at_ms=int(data.get("updated_at_ms", 0)),
        )


@dataclasses.dataclass(frozen=True)
class DaemonSnapshot:
    protocol_version: int
    seq: int
    timestamp_ms: int
    yielded: bool
    sessions: List[SessionSnapshot]
    recent_events: List[TimestampedBuddyEvent]
    active_focus: Optional[TargetRef] = None
    aggregate_status: BuddyStatus = BuddyStatus.IDLE

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "DaemonSnapshot":
        focus_raw = data.get("active_focus")
        sessions = [
            SessionSnapshot.from_dict(s)
            for s in data.get("sessions", [])
            if isinstance(s, dict)
        ]
        agg_raw = data.get("aggregate_status")
        if agg_raw is not None:
            agg_status = BuddyStatus(agg_raw)
        elif sessions:
            agg_status = max((s.status for s in sessions), key=lambda st: st.priority)
        else:
            agg_status = BuddyStatus.IDLE
        return cls(
            protocol_version=int(data.get("protocol_version", PROTOCOL_VERSION)),
            seq=int(data.get("seq", 0)),
            timestamp_ms=int(data.get("timestamp_ms", 0)),
            yielded=bool(data.get("yielded", False)),
            active_focus=(
                TargetRef.from_dict(focus_raw) if isinstance(focus_raw, dict) else None
            ),
            sessions=sessions,
            recent_events=[
                TimestampedBuddyEvent.from_dict(e)
                for e in data.get("recent_events", [])
                if isinstance(e, dict)
            ],
            aggregate_status=agg_status,
        )


@dataclasses.dataclass(frozen=True)
class YieldOverlayAck:
    """Synchronous acknowledgment returned by ``yield_overlay``."""

    token: int
    yielded: bool
    elapsed_ms: int = 0


@dataclasses.dataclass(frozen=True)
class QuerySnapshotAck:
    token: int
    snapshot: DaemonSnapshot

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "QuerySnapshotAck":
        return cls(
            token=int(data["token"]),
            snapshot=DaemonSnapshot.from_dict(data["snapshot"]),
        )


@dataclasses.dataclass(frozen=True)
class PongAck:
    pong: int
    version: str
    protocol_version: int
    pid: int
    http_addr: Optional[str] = None

    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "PongAck":
        return cls(
            pong=int(data["pong"]),
            version=str(data.get("version", "")),
            protocol_version=int(data.get("protocol_version", PROTOCOL_VERSION)),
            pid=int(data.get("pid", 0)),
            http_addr=data.get("http_addr"),
        )


def _shorten_unix_socket_path(path: str) -> str:
    """Keep POSIX AF_UNIX socket paths within sockaddr_un.sun_path limits."""
    if sys.platform == "win32" or path.startswith("\\\\.\\pipe\\"):
        return path
    encoded = path.encode("utf-8", errors="surrogateescape")
    if len(encoded) <= 103:
        return path
    # Shared with the Rust, Node and C++ resolvers: FNV-1a over UTF-8 bytes.
    value = 0xCBF29CE484222325
    for byte in encoded:
        value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    digest = "{:016x}".format(value)
    try:
        tmp_base = tempfile.gettempdir().rstrip("/\\")
    except Exception:
        tmp_base = "/tmp"
    candidate = "{}/agent-buddy-{}.sock".format(tmp_base or "/tmp", digest)
    if len(candidate.encode("utf-8", errors="surrogateescape")) <= 103:
        return candidate
    return "/tmp/agent-buddy-{}.sock".format(digest)


def _setting(suffix: str) -> str:
    """The first non-blank canonical or 0.2 setting, in that order."""
    for prefix in ("AGENT_BUDDY_", "DCC_BUDDY_"):
        value = os.environ.get(prefix + suffix, "").strip()
        if value:
            return value
    return ""


def resolve_endpoint() -> str:
    """Resolve the active IPC endpoint safely even in rootless Docker/CI containers."""
    return _expand_endpoint(_setting("ENDPOINT") or DEFAULT_ENDPOINT)


def _expand_endpoint(target: str) -> str:
    if target.startswith("~/"):
        rest = target[2:]
        home = ""
        for var in ("HOME", "USERPROFILE"):
            val = os.environ.get(var, "").strip().rstrip("/\\")
            if val:
                home = val
                break
        if home:
            return _shorten_unix_socket_path("{}/{}".format(home, rest))
        xdg = os.environ.get("XDG_RUNTIME_DIR", "").strip().rstrip("/\\")
        if xdg:
            return _shorten_unix_socket_path("{}/{}".format(xdg, rest))
        try:
            tmp_base = tempfile.gettempdir().rstrip("/\\")
        except Exception:
            tmp_base = "/tmp"
        return _shorten_unix_socket_path(
            "{}/{}".format(tmp_base or "/tmp", rest.lstrip("."))
        )
    return _shorten_unix_socket_path(target)


def _flag(suffix: str) -> bool:
    return _setting(suffix).lower() in {"1", "true", "yes", "on"}


def _is_disabled_by_env() -> bool:
    return _flag("DISABLE")


class _BaseTransport:
    def write_frame(self, jsonl: str) -> None:
        raise NotImplementedError

    def read_line_timeout(self, timeout_s: float) -> Optional[str]:
        raise NotImplementedError

    def close(self) -> None:
        pass


if sys.platform == "win32":
    import ctypes
    from ctypes import wintypes

    _kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)

    _GENERIC_READ = 0x80000000
    _GENERIC_WRITE = 0x40000000
    _OPEN_EXISTING = 3
    _FILE_ATTRIBUTE_NORMAL = 0x80
    _FILE_FLAG_OVERLAPPED = 0x40000000
    _SECURITY_SQOS_PRESENT = 0x00100000
    _SECURITY_IDENTIFICATION = 0x00010000
    _PIPE_READMODE_BYTE = 0x00000000
    _ERROR_FILE_NOT_FOUND = 2
    _ERROR_PIPE_BUSY = 231
    _ERROR_MORE_DATA = 234
    _ERROR_IO_PENDING = 997
    _WAIT_OBJECT_0 = 0x00000000
    _WAIT_TIMEOUT = 0x00000102
    _INVALID_HANDLE_VALUE = wintypes.HANDLE(-1).value

    class _OVERLAPPED(ctypes.Structure):
        _fields_ = [
            ("Internal", ctypes.c_size_t),
            ("InternalHigh", ctypes.c_size_t),
            ("Offset", wintypes.DWORD),
            ("OffsetHigh", wintypes.DWORD),
            ("hEvent", wintypes.HANDLE),
        ]

    _kernel32.CreateFileW.argtypes = [
        wintypes.LPCWSTR,
        wintypes.DWORD,
        wintypes.DWORD,
        ctypes.c_void_p,
        wintypes.DWORD,
        wintypes.DWORD,
        wintypes.HANDLE,
    ]
    _kernel32.CreateFileW.restype = wintypes.HANDLE

    _kernel32.WaitNamedPipeW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD]
    _kernel32.WaitNamedPipeW.restype = wintypes.BOOL

    _kernel32.SetNamedPipeHandleState.argtypes = [
        wintypes.HANDLE,
        ctypes.POINTER(wintypes.DWORD),
        ctypes.c_void_p,
        ctypes.c_void_p,
    ]
    _kernel32.SetNamedPipeHandleState.restype = wintypes.BOOL

    _kernel32.CreateEventW.argtypes = [
        ctypes.c_void_p,
        wintypes.BOOL,
        wintypes.BOOL,
        wintypes.LPCWSTR,
    ]
    _kernel32.CreateEventW.restype = wintypes.HANDLE

    _kernel32.ReadFile.argtypes = [
        wintypes.HANDLE,
        ctypes.c_void_p,
        wintypes.DWORD,
        ctypes.POINTER(wintypes.DWORD),
        ctypes.POINTER(_OVERLAPPED),
    ]
    _kernel32.ReadFile.restype = wintypes.BOOL

    _kernel32.WriteFile.argtypes = [
        wintypes.HANDLE,
        ctypes.c_void_p,
        wintypes.DWORD,
        ctypes.POINTER(wintypes.DWORD),
        ctypes.POINTER(_OVERLAPPED),
    ]
    _kernel32.WriteFile.restype = wintypes.BOOL

    _kernel32.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
    _kernel32.WaitForSingleObject.restype = wintypes.DWORD

    _kernel32.GetOverlappedResult.argtypes = [
        wintypes.HANDLE,
        ctypes.POINTER(_OVERLAPPED),
        ctypes.POINTER(wintypes.DWORD),
        wintypes.BOOL,
    ]
    _kernel32.GetOverlappedResult.restype = wintypes.BOOL

    _kernel32.CancelIoEx.argtypes = [wintypes.HANDLE, ctypes.POINTER(_OVERLAPPED)]
    _kernel32.CancelIoEx.restype = wintypes.BOOL

    _kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
    _kernel32.CloseHandle.restype = wintypes.BOOL


class _OsTransport(_BaseTransport):
    def __init__(self, endpoint: str) -> None:
        self._is_win = sys.platform == "win32"
        self._handle: Any = None
        self._sock: Optional[socket.socket] = None
        self._read_buf = bytearray()

        if self._is_win:
            flags = (
                _FILE_ATTRIBUTE_NORMAL
                | _FILE_FLAG_OVERLAPPED
                | _SECURITY_SQOS_PRESENT
                | _SECURITY_IDENTIFICATION
            )
            waited = False
            while True:
                handle = _kernel32.CreateFileW(
                    endpoint,
                    _GENERIC_READ | _GENERIC_WRITE,
                    0,
                    None,
                    _OPEN_EXISTING,
                    flags,
                    None,
                )
                if handle != _INVALID_HANDLE_VALUE:
                    break
                err = ctypes.get_last_error()
                if err == _ERROR_PIPE_BUSY and not waited:
                    waited = True
                    if _kernel32.WaitNamedPipeW(endpoint, 2):
                        continue
                    raise TimeoutError("named pipe busy beyond 2 ms budget")
                raise ctypes.WinError(err)

            mode = wintypes.DWORD(_PIPE_READMODE_BYTE)
            _kernel32.SetNamedPipeHandleState(handle, ctypes.byref(mode), None, None)
            self._handle = handle
        else:
            af_unix = getattr(socket, "AF_UNIX", None)
            if af_unix is None:
                raise OSError("AF_UNIX is unavailable in this environment")
            sock = socket.socket(af_unix, socket.SOCK_STREAM)
            try:
                sock.settimeout(0.05)
                sock.connect(endpoint)
                sock.settimeout(None)
            except BaseException:
                try:
                    sock.close()
                except Exception:
                    pass
                raise
            self._sock = sock

    def write_frame(self, jsonl: str) -> None:
        data = jsonl.encode("utf-8")
        if self._is_win and self._handle is not None:
            mv = memoryview(data)
            offset = 0
            while offset < len(data):
                chunk = bytes(mv[offset:])
                buf = ctypes.create_string_buffer(chunk, len(chunk))
                event = _kernel32.CreateEventW(None, True, False, None)
                if not event:
                    raise ctypes.WinError(ctypes.get_last_error())
                try:
                    ov = _OVERLAPPED()
                    ov.hEvent = event
                    written = wintypes.DWORD(0)
                    ok = _kernel32.WriteFile(
                        self._handle,
                        buf,
                        len(chunk),
                        ctypes.byref(written),
                        ctypes.byref(ov),
                    )
                    if ok:
                        if written.value == 0:
                            raise OSError("pipe write returned 0 bytes")
                        offset += written.value
                        continue
                    err = ctypes.get_last_error()
                    if err != _ERROR_IO_PENDING:
                        raise ctypes.WinError(err)
                    wait = _kernel32.WaitForSingleObject(event, 100)
                    if wait != _WAIT_OBJECT_0:
                        _kernel32.CancelIoEx(self._handle, ctypes.byref(ov))
                        drained = wintypes.DWORD(0)
                        _kernel32.GetOverlappedResult(
                            self._handle, ctypes.byref(ov), ctypes.byref(drained), True
                        )
                        raise TimeoutError("overlapped pipe write timed out")
                    transferred = wintypes.DWORD(0)
                    if not _kernel32.GetOverlappedResult(
                        self._handle, ctypes.byref(ov), ctypes.byref(transferred), True
                    ):
                        raise ctypes.WinError(ctypes.get_last_error())
                    if transferred.value == 0:
                        raise OSError("overlapped pipe write transferred 0 bytes")
                    offset += transferred.value
                finally:
                    _kernel32.CloseHandle(event)
        elif self._sock is not None:
            self._sock.sendall(data)

    def read_line_timeout(self, timeout_s: float) -> Optional[str]:
        nl = self._read_buf.find(b"\n")
        if nl != -1:
            line = bytes(self._read_buf[: nl + 1])
            del self._read_buf[: nl + 1]
            return line.decode("utf-8")

        deadline = time.monotonic() + max(0.0, timeout_s)

        if self._is_win and self._handle is not None:
            buf = ctypes.create_string_buffer(4096)
            while True:
                if len(self._read_buf) >= MAX_FRAME_BYTES:
                    raise ValueError("frame exceeds MAX_FRAME_BYTES")
                rem = deadline - time.monotonic()
                if rem <= 0:
                    return None
                wait_ms = max(1, int(rem * 1000))
                event = _kernel32.CreateEventW(None, True, False, None)
                if not event:
                    raise ctypes.WinError(ctypes.get_last_error())
                try:
                    ov = _OVERLAPPED()
                    ov.hEvent = event
                    read_bytes = wintypes.DWORD(0)
                    ok = _kernel32.ReadFile(
                        self._handle,
                        buf,
                        4096,
                        ctypes.byref(read_bytes),
                        ctypes.byref(ov),
                    )
                    n = 0
                    if ok:
                        n = read_bytes.value
                    else:
                        err = ctypes.get_last_error()
                        if err == _ERROR_MORE_DATA:
                            n = read_bytes.value
                        elif err == _ERROR_IO_PENDING:
                            wait = _kernel32.WaitForSingleObject(event, wait_ms)
                            if wait == _WAIT_OBJECT_0:
                                transferred = wintypes.DWORD(0)
                                got = _kernel32.GetOverlappedResult(
                                    self._handle,
                                    ctypes.byref(ov),
                                    ctypes.byref(transferred),
                                    True,
                                )
                                if not got:
                                    gerr = ctypes.get_last_error()
                                    if gerr != _ERROR_MORE_DATA:
                                        raise ctypes.WinError(gerr)
                                n = transferred.value
                            elif wait == _WAIT_TIMEOUT:
                                _kernel32.CancelIoEx(self._handle, ctypes.byref(ov))
                                drained = wintypes.DWORD(0)
                                _kernel32.GetOverlappedResult(
                                    self._handle,
                                    ctypes.byref(ov),
                                    ctypes.byref(drained),
                                    True,
                                )
                                if drained.value > 0:
                                    self._read_buf.extend(buf.raw[: drained.value])
                                nl = self._read_buf.find(b"\n")
                                if nl != -1:
                                    line = bytes(self._read_buf[: nl + 1])
                                    del self._read_buf[: nl + 1]
                                    return line.decode("utf-8")
                                return None
                            else:
                                _kernel32.CancelIoEx(self._handle, ctypes.byref(ov))
                                drained = wintypes.DWORD(0)
                                _kernel32.GetOverlappedResult(
                                    self._handle,
                                    ctypes.byref(ov),
                                    ctypes.byref(drained),
                                    True,
                                )
                                raise OSError("WaitForSingleObject failed")
                        else:
                            raise ctypes.WinError(err)

                    if n == 0:
                        if not self._read_buf:
                            return None
                        out = bytes(self._read_buf).decode("utf-8")
                        self._read_buf.clear()
                        return out

                    self._read_buf.extend(buf.raw[:n])
                    nl = self._read_buf.find(b"\n")
                    if nl != -1:
                        line = bytes(self._read_buf[: nl + 1])
                        del self._read_buf[: nl + 1]
                        return line.decode("utf-8")
                finally:
                    _kernel32.CloseHandle(event)

        if self._sock is not None:
            while True:
                if len(self._read_buf) >= MAX_FRAME_BYTES:
                    raise ValueError("frame exceeds MAX_FRAME_BYTES")
                rem = deadline - time.monotonic()
                if rem <= 0:
                    return None
                self._sock.settimeout(rem)
                try:
                    chunk = self._sock.recv(4096)
                except (socket.timeout, TimeoutError):
                    return None
                if not chunk:
                    if not self._read_buf:
                        return None
                    out = bytes(self._read_buf).decode("utf-8")
                    self._read_buf.clear()
                    return out
                self._read_buf.extend(chunk)
                nl = self._read_buf.find(b"\n")
                if nl != -1:
                    line = bytes(self._read_buf[: nl + 1])
                    del self._read_buf[: nl + 1]
                    return line.decode("utf-8")
        return None

    def close(self) -> None:
        try:
            if self._is_win and self._handle is not None:
                _kernel32.CloseHandle(self._handle)
                self._handle = None
            if self._sock is not None:
                self._sock.close()
                self._sock = None
        except OSError:
            pass


def _target_to_dict(target: Optional[TargetLike]) -> Optional[Dict[str, Any]]:
    if target is None:
        return None
    if isinstance(target, TargetRef):
        return target.to_dict()
    out = dict(target)
    for field in ("process_start_ns", "worker_pid", "worker_start_ns"):
        out.pop(field, None)
    if "window_id" in out:
        out.setdefault("hwnd", out.pop("window_id"))
    if "rect" in out and isinstance(out["rect"], ScreenRect):
        out["rect"] = out["rect"].to_dict()
    if "coord_space" in out and isinstance(out["coord_space"], CoordSpace):
        out["coord_space"] = out["coord_space"].value
    return out


def _merge_target(
    base: Optional[TargetLike],
    *,
    rect: Optional[RectLike] = None,
    label: Optional[str] = None,
    default_label: Optional[str] = None,
    coord_space: Optional[Union[CoordSpace, str]] = None,
    anchor: Optional[str] = None,
    element_ref: Optional[str] = None,
) -> Dict[str, Any]:
    merged: Dict[str, Any] = _target_to_dict(base) or {}
    if rect is not None:
        merged["rect"] = ScreenRect.coerce(rect).to_dict()
    if label is not None:
        merged["label"] = str(label)
    elif default_label is not None and not merged.get("label"):
        merged["label"] = str(default_label)
    cs = _normalize_coord_space(coord_space)
    if cs is not None:
        merged["coord_space"] = cs
    if anchor is not None:
        merged["anchor"] = str(anchor)
    if element_ref is not None and not merged.get("element_ref"):
        merged["element_ref"] = str(element_ref)
    # These helpers only animate a visual gesture. Host input receipts travel
    # through the low-level event API, never through a synthetic target.
    hint = merged.get("anchor")
    if isinstance(hint, str) and hint.startswith("delivered."):
        merged.pop("anchor")
    return merged


class _IpckitFrameTransport(_BaseTransport):
    """Adapter over native ``ipckit.LocalFrameStream`` when installed."""

    def __init__(self, stream: Any) -> None:
        self._stream = stream

    def write_frame(self, jsonl: str) -> None:
        if self._stream is None:
            raise OSError("ipckit stream closed")
        self._stream.write_all_timeout(jsonl.encode("utf-8"), 100)

    def read_line_timeout(self, timeout_s: float) -> Optional[str]:
        if self._stream is None:
            return None
        timeout_ms = max(1, int(max(0.0, timeout_s) * 1000))
        return self._stream.read_line_timeout(timeout_ms, MAX_FRAME_BYTES)

    def close(self) -> None:
        if self._stream is not None:
            try:
                close_fn = getattr(self._stream, "close", None)
                if callable(close_fn):
                    close_fn()
            except Exception:
                pass
            self._stream = None


def _open_best_transport(endpoint: str) -> _BaseTransport:
    """Prefer native ``ipckit.LocalFrameStream`` when installed; else stdlib."""
    if (
        not endpoint
        or "://" in endpoint
        or "\0" in endpoint
        or (sys.platform == "win32" and not endpoint.lower().startswith("\\\\.\\pipe\\"))
    ):
        raise OSError("expected a local named pipe or Unix-domain socket endpoint")
    try:
        import ipckit as _ipckit  # type: ignore[import-not-found]

        frame_cls = getattr(_ipckit, "LocalFrameStream", None)
        if frame_cls is not None and hasattr(frame_cls, "connect"):
            connect_ms = 2 if sys.platform == "win32" else 50
            return _IpckitFrameTransport(frame_cls.connect(endpoint, connect_ms))
    except ImportError:
        pass
    except Exception:
        # Native ipckit is installed and rejected the connection (e.g. daemon absent):
        # raise immediately so try_connect degrades to noop without probing twice.
        raise OSError("ipckit LocalFrameStream connect failed")
    return _OsTransport(endpoint)


def _open_pair(endpoint: str) -> Tuple[_BaseTransport, _BaseTransport]:
    emit_transport = _open_best_transport(endpoint)
    try:
        return emit_transport, _open_best_transport(endpoint)
    except BaseException:
        emit_transport.close()
        raise


def _should_auto_ensure_daemon() -> bool:
    if _is_disabled_by_env() or not _flag("AUTO_ENSURE") or _flag("HEADLESS"):
        return False
    if sys.platform.startswith("linux"):
        if not any(os.environ.get(k, "").strip() for k in ("DISPLAY", "WAYLAND_DISPLAY")):
            return False
    return True


def _find_daemon_executable() -> Optional[str]:
    explicit = _setting("DAEMON_BIN")
    if explicit:
        return explicit if os.path.isfile(explicit) else None
    directories: List[str] = []
    if sys.platform == "win32":
        local_app = os.environ.get("LOCALAPPDATA")
        if local_app:
            directories.append(os.path.join(local_app, "dcc-mcp", "bin"))
    home = os.environ.get("HOME") or os.environ.get("USERPROFILE")
    if home:
        directories.append(os.path.join(home, ".dcc-mcp", "bin"))
    directories.extend(d for d in os.get_exec_path() if os.path.isabs(d))
    suffix = ".exe" if sys.platform == "win32" else ""
    for directory in directories:
        candidate = os.path.join(directory, "agent-buddy-daemon" + suffix)
        if os.path.isfile(candidate) and os.access(candidate, os.X_OK):
            return candidate
    return None


def _spawn_guardian_daemon_silent(endpoint: str) -> None:
    exe = _find_daemon_executable()
    if not exe:
        return
    kwargs: Dict[str, Any] = {
        "stdin": subprocess.DEVNULL,
        "stdout": subprocess.DEVNULL,
        "stderr": subprocess.DEVNULL,
        "close_fds": True,
    }
    if sys.platform == "win32":
        kwargs["creationflags"] = 0x08000000  # CREATE_NO_WINDOW
    try:
        subprocess.Popen([exe, "daemon", "--guardian", "--endpoint", endpoint], **kwargs)
    except Exception:
        pass


class BuddySession:
    """Scoped companion session returned by :meth:`BuddyClient.session`.

    Local work completes on normal exit. Targeted work requires a fresh,
    matching verification. Positive receipts are held until scope exit.
    """

    def __init__(
        self,
        client: "BuddyClient",
        session_id: str,
        *,
        role: Union[BuddyRole, str] = BuddyRole.LEAD,
        parent: Optional[str] = None,
        label: str = "",
        dcc_type: Optional[str] = None,
        target: Optional[TargetLike] = None,
        done_detail: Optional[str] = None,
        end_on_exit: bool = True,
    ) -> None:
        self._client = client
        self.session_id = session_id
        self.role = role
        self.parent = parent
        self.label = label or session_id
        self.dcc_type = dcc_type
        self.target = target
        self._done_detail = done_detail
        self._end_on_exit = end_on_exit
        self._in_scope = False
        self._reset_outcome()

    def _reset_outcome(self) -> None:
        self._terminal_emitted = False
        self._requires_readback = self.target is not None
        self._started = False
        self._work_ref: Optional[TargetLike] = None
        self._identity = _ExecutionTarget.read(self.target)
        self._verified: Optional[bool] = None
        self._observation: Optional[TargetLike] = None
        self._verify_detail: Optional[str] = None
        self._completion_detail = self._done_detail
        self._completion_target: Optional[TargetLike] = None

    def _await_readback(self, target: Optional[TargetLike] = None) -> None:
        resolved = self._resolve_target(target)
        identity = _ExecutionTarget.read(resolved)
        # The first operation may override the session's display target.
        # Progress updates cannot silently adopt a replacement process.
        self._identity = identity if not self._started or identity == self._identity else None
        if not self._started:
            self._work_ref = resolved
        elif target is not None:
            self._work_ref = target
        self._started = True
        self._requires_readback = True
        self._verified = None
        self._observation = None
        self._completion_detail = self._done_detail
        self._completion_target = None

    def _record_delivery(self, sent: bool) -> bool:
        if sent is not True:
            # A later reconnect or heartbeat cannot repair a missing dispatch.
            self._requires_readback = True
            self._started = True
            self._identity = None
            self._verified = None
        return sent is True

    def _matches_work_target(self, target: Optional[TargetLike]) -> bool:
        return (
            isinstance(self.session_id, str) and bool(self.session_id.strip())
            and self._identity is not None
            and self._identity == _ExecutionTarget.read(self._resolve_target(self._work_ref))
            and self._identity == _ExecutionTarget.read(target)
        )

    def _publish_success(self) -> bool:
        # Both verify(true) and done independently display success. Keep both
        # local until the scope's outcome and process evidence agree.
        if self._verified is not True or not self._matches_work_target(self._observation):
            return False
        if self._completion_target is not None and not self._matches_work_target(self._completion_target):
            return False
        target = _target_to_dict(self._observation)
        if not self._client.emit_orav(
            self.session_id, OravPhase.VERIFY, ok=True, detail=self._verify_detail, target=target
        ):
            return self._record_delivery(False)
        self._terminal_emitted = True
        return self._client.emit_status(
            self.session_id, BuddyStatus.DONE, detail=self._completion_detail, progress=1.0, target=target
        )

    def child(
        self,
        role: Union[BuddyRole, str],
        *,
        label: str = "",
        session_id: Optional[str] = None,
    ) -> "BuddySession":
        """Allocate a child once per dispatched agent, or use its scheduler ID."""
        child_id = uuid.uuid4().hex if session_id is None else session_id
        if not child_id.strip() or child_id == self.session_id:
            raise ValueError("A child needs a nonempty session ID distinct from its parent")
        child_role = BuddyRole(role)
        return self._client.session(
            child_id, role=child_role, parent=self.session_id, label=label or child_role.value
        )

    def mcp_metadata(self) -> Dict[str, Any]:
        """Identity for tools/call params._meta. The receiving host binds the window."""
        context = {"session_id": self.session_id, "role": BuddyRole(self.role).value, "label": self.label}
        if self.parent is not None:
            context["parent_session_id"] = self.parent
        return {"agent_context": context}

    def worker_environment(self, base: Optional[Mapping[str, str]] = None) -> Dict[str, str]:
        """Return a private subprocess environment for this agent's CLI and CUA calls."""
        environment = dict(os.environ if base is None else base)
        context = self.mcp_metadata()["agent_context"]
        environment["DCC_MCP_AGENT_SESSION_ID"] = context["session_id"]
        environment["DCC_MCP_AGENT_ROLE"] = context["role"]
        environment["DCC_MCP_AGENT_LABEL"] = context["label"]
        if self.parent is None:
            environment.pop("DCC_MCP_AGENT_PARENT_SESSION_ID", None)
        else:
            environment["DCC_MCP_AGENT_PARENT_SESSION_ID"] = self.parent
        return environment

    def __enter__(self) -> "BuddySession":
        self._reset_outcome()
        self._in_scope = True
        started = self._client.session_start(
            self.session_id,
            role=self.role,
            parent=self.parent,
            label=self.label,
            dcc_type=self.dcc_type,
            target=self.target,
        )
        self._record_delivery(started)
        return self

    def __exit__(self, exc_type: Any, exc_val: Any, exc_tb: Any) -> bool:
        self._in_scope = False
        if exc_type is not None:
            # Exception text can contain paths, commands, credentials or user input.
            detail = exc_type.__name__
            self._client.emit_status(
                self.session_id,
                BuddyStatus.FAILED,
                detail=detail,
                target=self._resolve_target(self._work_ref),
            )
            self._terminal_emitted = True
        elif not self._terminal_emitted:
            if self._verified is False:
                self.fail(target=self._resolve_target(self._work_ref))
            elif self._verified is True:
                self._publish_success()
            elif not self._requires_readback:
                self.done(self._done_detail)
        if self._end_on_exit:
            self._client.session_end(self.session_id)
            self._terminal_emitted = True
        return False

    def _resolve_target(self, target: Optional[TargetLike]) -> Optional[TargetLike]:
        if target is not None:
            return target
        return self._work_ref if self._work_ref is not None else self.target

    def status(
        self,
        status: Union[BuddyStatus, str],
        *,
        detail: Optional[str] = None,
        progress: Optional[float] = None,
        target: Optional[TargetLike] = None,
        tool_kind: Optional[BuddyToolKind] = None,
    ) -> bool:
        st_val = status.value if isinstance(status, BuddyStatus) else str(status)
        if st_val in (BuddyStatus.DONE.value, BuddyStatus.FAILED.value):
            if self._terminal_emitted:
                return False
            if tool_kind is not None:
                self._await_readback(target)
                return False
            if st_val == BuddyStatus.DONE.value and (self._requires_readback or target is not None):
                self._requires_readback = True
                if self._verified is not True:
                    return False
                if (
                    not self._matches_work_target(self._observation)
                    or (target is not None and not self._matches_work_target(target))
                    or (progress is not None and (type(progress) not in (float, int) or progress != 1))
                ):
                    self._verified = None
                    return False
                self._completion_target = target
                self._completion_detail = detail
                return self._in_scope or self._publish_success()
            self._terminal_emitted = True
        elif tool_kind is not None or target is not None or self._requires_readback:
            self._await_readback(target)
        sent = self._client.emit_status(
            self.session_id,
            status,
            detail=detail,
            progress=progress,
            target=self._resolve_target(target),
            tool_kind=tool_kind,
        )
        return self._record_delivery(sent)

    def handoff(self, kind: BuddyToolKind, *, progress: Optional[float] = None) -> bool:
        """Mark work already delegated by the dispatcher. This does not launch it."""
        self._await_readback()
        # A window owner alone cannot identify a delegated worker.
        if self._identity is not None and self._identity.worker_pid is None:
            self._identity = None
        sent = self._client.emit_status(
            self.session_id, BuddyStatus.BUSY, target=self._resolve_target(None), progress=progress,
            tool_kind=kind, companion_handoff=True,
        )
        return self._record_delivery(sent)

    def busy(
        self,
        detail: Optional[str] = None,
        *,
        progress: Optional[float] = None,
        target: Optional[TargetLike] = None,
        tool_kind: Optional[BuddyToolKind] = None,
    ) -> bool:
        return self.status(BuddyStatus.BUSY, detail=detail, progress=progress, target=target, tool_kind=tool_kind)

    def waiting(
        self,
        detail: Optional[str] = "Waiting for your input",
        *,
        target: Optional[TargetLike] = None,
    ) -> bool:
        """Show a human-control pause without claiming that work completed."""
        return self.status(BuddyStatus.WAITING, detail=detail, target=target)

    def search(
        self,
        detail: Optional[str] = None,
        *,
        target: Optional[TargetLike] = None,
        tool_kind: Optional[BuddyToolKind] = None,
    ) -> bool:
        return self.status(BuddyStatus.SEARCH, detail=detail, target=target, tool_kind=tool_kind)

    def capture(
        self,
        detail: Optional[str] = None,
        *,
        target: Optional[TargetLike] = None,
    ) -> bool:
        return self.status(BuddyStatus.CAPTURE, detail=detail, target=target)

    def connecting(
        self,
        detail: Optional[str] = None,
        *,
        target: Optional[TargetLike] = None,
    ) -> bool:
        return self.status(BuddyStatus.CONNECTING, detail=detail, target=target)

    def done(
        self,
        detail: Optional[str] = None,
        *,
        target: Optional[TargetLike] = None,
    ) -> bool:
        return self.status(BuddyStatus.DONE, detail=detail, progress=1.0, target=target)

    def fail(
        self,
        detail: Optional[str] = None,
        *,
        target: Optional[TargetLike] = None,
    ) -> bool:
        return self.status(BuddyStatus.FAILED, detail=detail, target=target)

    def orav(
        self,
        phase: Union[OravPhase, str],
        *,
        ok: Optional[bool] = None,
        detail: Optional[str] = None,
        target: Optional[TargetLike] = None,
    ) -> bool:
        self._requires_readback = True
        if self._terminal_emitted:
            return False
        resolved = self._resolve_target(target)
        if phase != OravPhase.VERIFY:
            self._await_readback(target)
        elif self._verified is False:
            # Only new work can supersede a negative readback.
            return False
        else:
            self._verified = None
            if ok is True:
                # Never infer an observation by copying the dispatch target.
                if not self._matches_work_target(target) or not self._client.is_connected:
                    return False
                self._observation = target
                self._verify_detail = detail
                self._verified = True
                return True
            if target is not None and not self._matches_work_target(target):
                return False
        sent = self._client.emit_orav(
            self.session_id,
            phase,
            ok=ok,
            detail=detail,
            target=resolved,
        )
        if phase == OravPhase.VERIFY:
            if sent is not True:
                self._record_delivery(False)
            if ok is False:
                self._verified = False
            return sent is True
        return self._record_delivery(sent)

    def focus(self, target: Optional[TargetLike] = None) -> bool:
        resolved = self._resolve_target(target)
        if resolved is None:
            return False
        self._await_readback(resolved)
        return self._record_delivery(self._client.focus(self.session_id, resolved))

    def interaction(
        self,
        kind: Dict[str, Any],
        target: Optional[TargetLike] = None,
        phase: Union[InteractionPhase, str] = InteractionPhase.BEGIN,
    ) -> bool:
        self._await_readback(target)
        sent = self._client.emit_interaction(
            self.session_id,
            kind,
            target=self._resolve_target(target),
            phase=phase,
        )
        return self._record_delivery(sent)

    def select_object(
        self,
        rect: RectLike,
        *,
        target: Optional[TargetLike] = None,
        label: Optional[str] = None,
        coord_space: Optional[Union[CoordSpace, str]] = None,
        anchor: Optional[str] = None,
        hold_s: float = 0.0,
        button: str = "left",
    ) -> bool:
        self._await_readback(target)
        sent = self._client.select_object(
            self.session_id,
            self._resolve_target(target),
            rect,
            label=label,
            coord_space=coord_space,
            anchor=anchor,
            hold_s=hold_s,
            button=button,
        )
        return self._record_delivery(sent)

    def transform_gizmo(
        self,
        mode: str = "rotate",
        axis: str = "Y",
        delta: str = "旋转 Y +180°",
        *,
        target: Optional[TargetLike] = None,
        rect: Optional[RectLike] = None,
        hold_s: float = 0.0,
        label: Optional[str] = None,
        coord_space: Optional[Union[CoordSpace, str]] = None,
        anchor: Optional[str] = None,
    ) -> bool:
        self._await_readback(target)
        sent = self._client.transform_gizmo(
            self.session_id,
            self._resolve_target(target),
            mode=mode,
            axis=axis,
            delta=delta,
            rect=rect,
            hold_s=hold_s,
            label=label,
            coord_space=coord_space,
            anchor=anchor,
        )
        return self._record_delivery(sent)

    def wire_nodes(
        self,
        from_pt: PointLike,
        to_pt: PointLike,
        *,
        target: Optional[TargetLike] = None,
        label: Optional[str] = None,
        steps: int = 6,
        duration_s: float = 0.0,
        coord_space: Optional[Union[CoordSpace, str]] = None,
        anchor: Optional[str] = None,
    ) -> bool:
        self._await_readback(target)
        sent = self._client.wire_nodes(
            self.session_id,
            self._resolve_target(target),
            from_pt,
            to_pt,
            label=label,
            steps=steps,
            duration_s=duration_s,
            coord_space=coord_space,
            anchor=anchor,
        )
        return self._record_delivery(sent)

    def scrub_timeline(
        self,
        bar_rect: RectLike,
        v0: float,
        v1: float,
        *,
        target: Optional[TargetLike] = None,
        label: Optional[str] = None,
        steps: int = 8,
        duration_s: float = 0.0,
        on_step: Optional[Callable[[float], Any]] = None,
        coord_space: Optional[Union[CoordSpace, str]] = None,
        anchor: Optional[str] = None,
    ) -> bool:
        self._await_readback(target)
        sent = self._client.scrub_timeline(
            self.session_id,
            self._resolve_target(target),
            bar_rect,
            v0,
            v1,
            label=label,
            steps=steps,
            duration_s=duration_s,
            on_step=on_step,
            coord_space=coord_space,
            anchor=anchor,
        )
        return self._record_delivery(sent)

    def orbit_camera(
        self,
        from_pt: PointLike,
        to_pt: PointLike,
        *,
        target: Optional[TargetLike] = None,
        label: Optional[str] = None,
        steps: int = 6,
        duration_s: float = 0.0,
        coord_space: Optional[Union[CoordSpace, str]] = None,
        anchor: Optional[str] = None,
    ) -> bool:
        self._await_readback(target)
        sent = self._client.orbit_camera(
            self.session_id,
            self._resolve_target(target),
            from_pt,
            to_pt,
            label=label,
            steps=steps,
            duration_s=duration_s,
            coord_space=coord_space,
            anchor=anchor,
        )
        return self._record_delivery(sent)

    def marquee_select(
        self,
        rect: RectLike,
        *,
        shape: str = "box",
        target: Optional[TargetLike] = None,
        label: Optional[str] = None,
        hold_s: float = 0.0,
        coord_space: Optional[Union[CoordSpace, str]] = None,
        anchor: Optional[str] = None,
    ) -> bool:
        self._await_readback(target)
        sent = self._client.marquee_select(
            self.session_id,
            self._resolve_target(target),
            rect,
            shape=shape,
            label=label,
            hold_s=hold_s,
            coord_space=coord_space,
            anchor=anchor,
        )
        return self._record_delivery(sent)

    def type_field(
        self,
        rect: RectLike,
        text_len: int,
        *,
        target: Optional[TargetLike] = None,
        label: Optional[str] = None,
        phase: Union[InteractionPhase, str] = InteractionPhase.BEGIN,
        coord_space: Optional[Union[CoordSpace, str]] = None,
        anchor: Optional[str] = None,
    ) -> bool:
        self._await_readback(target)
        sent = self._client.type_field(
            self.session_id,
            self._resolve_target(target),
            rect,
            text_len,
            label=label,
            phase=phase,
            coord_space=coord_space,
            anchor=anchor,
        )
        return self._record_delivery(sent)

    def relay_asset(
        self,
        from_app: str,
        to_app: str,
        *,
        asset_kind: str = "pbr_mesh",
        target: Optional[TargetLike] = None,
        label: Optional[str] = None,
        hold_s: float = 0.0,
        coord_space: Optional[Union[CoordSpace, str]] = None,
        anchor: Optional[str] = None,
    ) -> bool:
        self._await_readback(target)
        sent = self._client.relay_asset(
            self.session_id,
            self._resolve_target(target),
            from_app,
            to_app,
            asset_kind=asset_kind,
            label=label,
            hold_s=hold_s,
            coord_space=coord_space,
            anchor=anchor,
        )
        return self._record_delivery(sent)


def _smoothstep(t: float) -> float:
    clamped = max(0.0, min(1.0, float(t)))
    return clamped * clamped * (3.0 - 2.0 * clamped)


class BuddyClient:
    """Thin non-blocking visual companion client with automatic headless no-op and self-healing reconnect."""

    _QUEUE_CAPACITY = 256
    _RECONNECT_COOLDOWN_S = 2.0

    def __init__(
        self,
        *,
        endpoint: Optional[str] = None,
        emit_transport: Optional[_BaseTransport] = None,
        sync_transport: Optional[_BaseTransport] = None,
        auto_reconnect: bool = False,
        auto_ensure: bool = False,
    ) -> None:
        self._endpoint = endpoint
        self._connected = emit_transport is not None and sync_transport is not None
        self._emit_transport = emit_transport
        self._sync_transport = sync_transport
        self._auto_reconnect = auto_reconnect and endpoint is not None
        self._auto_ensure = auto_ensure
        self._next_reconnect_mono = 0.0
        self._reconnecting = False
        self._reconn_lock = threading.Lock()
        self._sync_lock = threading.Lock()
        self._token_lock = threading.Lock()
        self._next_token = 1
        self._queue: Optional[queue.Queue] = None
        self._worker: Optional[threading.Thread] = None

        if self._connected and emit_transport is not None:
            self._start_worker(emit_transport)

    def _start_worker(self, emit_transport: _BaseTransport) -> bool:
        q: queue.Queue = queue.Queue(maxsize=self._QUEUE_CAPACITY)
        worker = threading.Thread(
            target=self._emit_worker,
            args=(emit_transport, q),
            name="agent-buddy-emit",
            daemon=True,
        )
        try:
            worker.start()
            self._queue = q
            self._worker = worker
            return True
        except Exception:
            self._connected = False
            self._emit_transport = None
            try:
                emit_transport.close()
            except Exception:
                pass
            if self._sync_transport is not None:
                try:
                    self._sync_transport.close()
                except Exception:
                    pass
                self._sync_transport = None
            return False

    @classmethod
    def noop(cls) -> "BuddyClient":
        """Return a permanently disconnected headless no-op client."""
        return cls()

    @classmethod
    def connect(cls, endpoint: Optional[str] = None, *, strict: bool = False) -> "BuddyClient":
        """Connect to ``agent-buddy-daemon``.

        By default (``strict=False``), honors ``AGENT_BUDDY_ENDPOINT`` and
        ``AGENT_BUDDY_DISABLE=1`` and degrades instantly to a headless no-op when
        the daemon is absent. Pass ``strict=True`` to raise ``OSError`` if the
        daemon cannot be reached.
        """
        if strict:
            if _is_disabled_by_env():
                raise OSError("agent-buddy disabled via AGENT_BUDDY_DISABLE")
            target = _expand_endpoint(endpoint) if endpoint is not None else resolve_endpoint()
            emit_t, sync_t = _open_pair(target)
            return cls(
                endpoint=target,
                emit_transport=emit_t,
                sync_transport=sync_t,
                auto_reconnect=True,
                auto_ensure=False,
            )
        return cls.try_connect(endpoint)

    @classmethod
    def try_connect(cls, endpoint: Optional[str] = None) -> "BuddyClient":
        """Attempt to connect to ``agent-buddy-daemon``; retains self-healing reconnect on miss."""
        if _is_disabled_by_env():
            return cls.noop()
        is_default = endpoint is None
        target = _expand_endpoint(endpoint) if endpoint is not None else resolve_endpoint()
        auto_ensure = is_default and _should_auto_ensure_daemon()
        try:
            emit_t, sync_t = _open_pair(target)
            return cls(
                endpoint=target,
                emit_transport=emit_t,
                sync_transport=sync_t,
                auto_reconnect=True,
                auto_ensure=auto_ensure,
            )
        except Exception:
            client = cls(
                endpoint=target,
                auto_reconnect=True,
                auto_ensure=auto_ensure,
            )
            if auto_ensure:
                client._maybe_schedule_reconnect()
            else:
                client._next_reconnect_mono = time.monotonic() + 0.25
            return client

    def _maybe_schedule_reconnect(self) -> None:
        if not self._auto_reconnect or not self._endpoint:
            return
        now = time.monotonic()
        if now < self._next_reconnect_mono:
            return
        with self._reconn_lock:
            if self._reconnecting or now < self._next_reconnect_mono:
                return
            self._reconnecting = True
            self._next_reconnect_mono = now + self._RECONNECT_COOLDOWN_S

        def _bg() -> None:
            try:
                ep = self._endpoint
                if not ep:
                    return
                try:
                    pair = _open_pair(ep)
                except OSError:
                    if not self._auto_reconnect or not self._auto_ensure:
                        return
                    _spawn_guardian_daemon_silent(ep)
                    time.sleep(0.18)
                    try:
                        pair = _open_pair(ep)
                    except OSError:
                        return
                e_t, s_t = pair
                with self._sync_lock:
                    if not self._auto_reconnect:  # close() won the race.
                        e_t.close()
                        s_t.close()
                        return
                    if self._sync_transport is not None:
                        self._sync_transport.close()
                    self._sync_transport = s_t
                    self._emit_transport = e_t
                    self._connected = True
                    self._start_worker(e_t)
            finally:
                with self._reconn_lock:
                    self._reconnecting = False

        try:
            threading.Thread(target=_bg, name="agent-buddy-reconn", daemon=True).start()
        except Exception:
            with self._reconn_lock:
                self._reconnecting = False

    @property
    def is_connected(self) -> bool:
        return self._connected

    @property
    def endpoint(self) -> Optional[str]:
        return self._endpoint if self._connected else None

    def _emit_worker(self, transport: _BaseTransport, q: queue.Queue) -> None:
        try:
            while self._connected and self._emit_transport is transport:
                try:
                    frame = q.get(timeout=0.25)
                except queue.Empty:
                    continue
                try:
                    if frame is None:
                        break
                    transport.write_frame(frame)
                except OSError:
                    if self._emit_transport is transport:
                        self._connected = False
                    break
                finally:
                    q.task_done()
        finally:
            transport.close()

    def flush(self, timeout_s: float = 1.0) -> bool:
        """Wait for the writer, including its in-flight frame; not a daemon ACK."""
        q = self._queue
        if q is None:
            return True
        # Equivalent to Queue.join(), with a caller-controlled deadline.
        with q.all_tasks_done:
            drained = q.all_tasks_done.wait_for(
                lambda: q.unfinished_tasks == 0, max(0.0, timeout_s)
            )
        return drained and self._connected

    def close(self) -> None:
        """Disconnect without draining queued frames. Use flush() first if needed."""
        with self._sync_lock:
            self._auto_reconnect = False
            self._connected = False
            q, self._queue = self._queue, None
            self._emit_transport = None  # The writer owns and closes its transport.
            if q is not None:
                try:
                    q.put_nowait(None)
                except queue.Full:
                    pass
            sync_t, self._sync_transport = self._sync_transport, None
            if sync_t is not None:
                sync_t.close()

    def __enter__(self) -> "BuddyClient":
        return self

    def __exit__(self, exc_type: Any, exc_val: Any, exc_tb: Any) -> bool:
        self.close()
        return False

    def _allocate_token(self) -> int:
        with self._token_lock:
            token = self._next_token
            self._next_token += 1
            return token

    def emit(self, event: Dict[str, Any]) -> bool:
        """Fire-and-forget event emit. Never blocks or raises."""
        return self._emit_frame(event)

    def _emit_frame(
        self, event: Dict[str, Any], tool_kind: Optional[BuddyToolKind] = None,
        *, companion_handoff: bool = False,
    ) -> bool:
        q = self._queue
        if not self._connected or q is None:
            self._maybe_schedule_reconnect()
            return False
        payload = {
            "cmd": "emit",
            "protocol_version": PROTOCOL_VERSION,
            "event": event,
        }
        if tool_kind is not None:
            payload["tool_kind"] = tool_kind.value
        if companion_handoff:
            payload["companion_handoff"] = True
        try:
            frame = json.dumps(payload, separators=(",", ":"), allow_nan=False) + "\n"
        except (TypeError, ValueError):
            return False
        if len(frame.encode("utf-8")) > MAX_FRAME_BYTES:
            return False
        try:
            q.put_nowait(frame)
            return True
        except queue.Full:
            return False

    def session(
        self,
        session: str,
        *,
        role: Union[BuddyRole, str] = BuddyRole.LEAD,
        parent: Optional[str] = None,
        label: str = "",
        dcc_type: Optional[str] = None,
        target: Optional[TargetLike] = None,
        done_detail: Optional[str] = None,
        end_on_exit: bool = True,
    ) -> BuddySession:
        """Create a context-managed :class:`BuddySession`."""
        return BuddySession(
            self,
            session,
            role=role,
            parent=parent,
            label=label,
            dcc_type=dcc_type,
            target=target,
            done_detail=done_detail,
            end_on_exit=end_on_exit,
        )

    def dispatch(
        self,
        parent: str,
        workers: Sequence[Union[WorkerSpec, Dict[str, Any]]],
        *,
        stagger_s: float = 0.06,
    ) -> List[str]:
        """Spawn a batch of specialist worker sessions under ``parent`` with optional stagger."""
        spawned: List[str] = []
        total = len(workers)
        for idx, spec in enumerate(workers):
            if isinstance(spec, WorkerSpec):
                sid = spec.session
                role = spec.role
                label = spec.label or sid
                dcc_type = spec.dcc_type
                target = spec.target
                w_parent = spec.parent if spec.parent is not None else parent
                init_status = spec.status
                init_detail = spec.detail
            elif isinstance(spec, dict):
                sid = str(spec.get("session") or spec.get("id") or f"{parent}-worker-{idx + 1}")
                role = spec.get("role", BuddyRole.MODEL)
                label = str(spec.get("label") or sid)
                dcc_type = spec.get("dcc_type")
                target = spec.get("target")
                w_parent = spec.get("parent", parent)
                init_status = spec.get("status")
                init_detail = spec.get("detail")
            else:
                raise TypeError(f"Unsupported worker spec type: {type(spec)!r}")

            self.session_start(
                sid,
                role=role,
                parent=w_parent,
                label=label,
                dcc_type=dcc_type,
                target=target,
            )
            if init_status is not None:
                self.emit_status(sid, init_status, detail=init_detail, target=target)
            spawned.append(sid)
            if stagger_s > 0.0 and idx + 1 < total and self._connected:
                time.sleep(stagger_s)
        return spawned

    def session_start(
        self,
        session: str,
        *,
        role: Union[BuddyRole, str] = BuddyRole.LEAD,
        parent: Optional[str] = None,
        label: str = "",
        dcc_type: Optional[str] = None,
        target: Optional[TargetLike] = None,
    ) -> bool:
        if not self._connected:
            self._maybe_schedule_reconnect()
            return False
        role_val = role.value if isinstance(role, BuddyRole) else str(role)
        event: Dict[str, Any] = {
            "type": "session_start",
            "session": session,
            "role": role_val,
            "label": label or session,
        }
        if parent is not None:
            event["parent"] = parent
        if dcc_type is not None:
            event["dcc_type"] = dcc_type
        t_dict = _target_to_dict(target)
        if t_dict is not None:
            event["target"] = t_dict
        return self.emit(event)

    def session_end(self, session: str) -> bool:
        if not self._connected:
            self._maybe_schedule_reconnect()
            return False
        return self.emit({"type": "session_end", "session": session})

    def emit_status(
        self,
        session: str,
        status: Union[BuddyStatus, str],
        *,
        detail: Optional[str] = None,
        progress: Optional[float] = None,
        target: Optional[TargetLike] = None,
        tool_kind: Optional[BuddyToolKind] = None,
        companion_handoff: bool = False,
    ) -> bool:
        if not self._connected:
            self._maybe_schedule_reconnect()
            return False
        status_val = status.value if isinstance(status, BuddyStatus) else str(status)
        if not isinstance(companion_handoff, bool) or (
            companion_handoff and (tool_kind is None or status_val != "busy")
        ):
            return False
        if tool_kind is not None and (
            not isinstance(tool_kind, BuddyToolKind) or status_val not in ("busy", "search")
            or not isinstance(session, str) or not session.strip()
        ):
            return False
        event: Dict[str, Any] = {
            "type": "status",
            "session": session,
            "status": status_val,
        }
        if detail is not None:
            event["detail"] = detail
        if progress is not None:
            p = float(progress)
            if math.isfinite(p):
                event["progress"] = p
        t_dict = _target_to_dict(target)
        if t_dict is not None:
            event["target"] = t_dict
        if tool_kind is None:
            return self.emit(event)
        return self._emit_frame(event, tool_kind, companion_handoff=companion_handoff)

    def emit_interaction(
        self,
        session: str,
        kind: Dict[str, Any],
        target: Optional[TargetLike] = None,
        phase: Union[InteractionPhase, str] = InteractionPhase.BEGIN,
    ) -> bool:
        if not self._connected:
            self._maybe_schedule_reconnect()
            return False
        phase_val = phase.value if isinstance(phase, InteractionPhase) else str(phase)
        event: Dict[str, Any] = {
            "type": "interaction",
            "session": session,
            "kind": dict(kind),
            "target": _target_to_dict(target) or {},
            "phase": phase_val,
        }
        return self.emit(event)

    def emit_orav(
        self,
        session: str,
        phase: Union[OravPhase, str],
        *,
        ok: Optional[bool] = None,
        detail: Optional[str] = None,
        target: Optional[TargetLike] = None,
    ) -> bool:
        if not self._connected:
            self._maybe_schedule_reconnect()
            return False
        if not isinstance(phase, str) or (ok is not None and not isinstance(ok, bool)):
            return False
        phase_val = phase.value if isinstance(phase, OravPhase) else str(phase)
        if phase_val not in _ORAV_PHASE_VALUES:
            return False
        event: Dict[str, Any] = {
            "type": "orav",
            "session": session,
            "phase": phase_val,
        }
        if ok is not None:
            event["ok"] = ok
        if detail is not None:
            event["detail"] = detail
        t_dict = _target_to_dict(target)
        if t_dict is not None:
            event["target"] = t_dict
        return self.emit(event)

    def focus(
        self,
        session: str,
        target: TargetLike,
    ) -> bool:
        if not self._connected:
            self._maybe_schedule_reconnect()
            return False
        return self.emit(
            {
                "type": "focus",
                "session": session,
                "target": _target_to_dict(target) or {},
            }
        )

    def spotlight(
        self,
        active: bool,
        *,
        focus_hwnd: Optional[int] = None,
        blur_hwnds: Optional[Iterable[int]] = None,
    ) -> bool:
        if not self._connected:
            self._maybe_schedule_reconnect()
            return False
        event: Dict[str, Any] = {"type": "spotlight", "active": bool(active)}
        if focus_hwnd is not None:
            event["focus_hwnd"] = int(focus_hwnd)
        if blur_hwnds is not None:
            blurs = [int(h) for h in blur_hwnds]
            if blurs:
                event["blur_hwnds"] = blurs
        return self.emit(event)

    def express(
        self,
        session: str,
        gesture: Union[BuddyGesture, str] = BuddyGesture.WAVE,
        *,
        text: Optional[str] = None,
        ttl_ms: Optional[int] = None,
        target: Optional[TargetLike] = None,
    ) -> bool:
        """Ask the companion to perform a one-shot gesture and/or show a speech bubble.

        Presentation only: this never changes the reduced status, never reports
        task success, and never grants input authority.
        """
        if not self._connected:
            self._maybe_schedule_reconnect()
            return False
        gesture_val = gesture.value if isinstance(gesture, BuddyGesture) else str(gesture)
        event: Dict[str, Any] = {
            "type": "express",
            "session": session,
            "gesture": gesture_val,
        }
        if text is not None:
            event["text"] = str(text)
        if ttl_ms is not None:
            event["ttl_ms"] = int(ttl_ms)
        t_dict = _target_to_dict(target)
        if t_dict is not None:
            event["target"] = t_dict
        return self.emit(event)

    def say(self, session: str, text: str, *, ttl_ms: Optional[int] = None) -> bool:
        """Show a speech bubble above the companion (shorthand for ``express``)."""
        if not text:
            return False
        return self.express(session, BuddyGesture.WAVE, text=text, ttl_ms=ttl_ms)

    def act(
        self,
        session: str,
        verb: str,
        *,
        text: Optional[str] = None,
        ttl_ms: Optional[int] = None,
        target: Optional[TargetLike] = None,
    ) -> bool:
        """Show the body language for a semantic work verb (``search``, ``delete`` ...).

        Unknown verbs return ``False`` without emitting anything. Presentation only.
        """
        gesture = gesture_for_action(verb)
        if gesture is None:
            return False
        return self.express(session, gesture, text=text, ttl_ms=ttl_ms, target=target)

    # ------------------------------------------------------------------
    # High-level ergonomic DCC visual interaction helpers (RFC-0002 v2+)
    # ------------------------------------------------------------------

    def select_object(
        self,
        session: str,
        target: Optional[TargetLike],
        rect: RectLike,
        *,
        label: Optional[str] = None,
        coord_space: Optional[Union[CoordSpace, str]] = None,
        anchor: Optional[str] = None,
        hold_s: float = 0.0,
        button: str = "left",
        phase: Optional[Union[InteractionPhase, str]] = None,
    ) -> bool:
        """Snap a selection reticle around ``rect`` in the target DCC viewport."""
        if not self._connected:
            self._maybe_schedule_reconnect()
            return False
        merged = _merge_target(
            target,
            rect=rect,
            label=label,
            default_label="Select Object",
            coord_space=coord_space,
            anchor=anchor,
            element_ref="selection_reticle",
        )
        kind = make_interaction_click(button)
        if phase is not None:
            return self.emit_interaction(session, kind, merged, phase)
        ok = self.emit_interaction(session, kind, merged, InteractionPhase.BEGIN)
        if hold_s > 0.0:
            time.sleep(hold_s)
        return self.emit_interaction(session, kind, merged, InteractionPhase.END) and ok

    def transform_gizmo(
        self,
        session: str,
        target: Optional[TargetLike],
        mode: str = "rotate",
        axis: str = "Y",
        delta: str = "旋转 Y +180°",
        rect: Optional[RectLike] = None,
        hold_s: float = 0.0,
        *,
        label: Optional[str] = None,
        coord_space: Optional[Union[CoordSpace, str]] = None,
        anchor: Optional[str] = None,
    ) -> bool:
        """Show a 3D transform gizmo overlay (translate/rotate/scale + axis + delta)."""
        if not self._connected:
            self._maybe_schedule_reconnect()
            return False
        merged = _merge_target(
            target,
            rect=rect,
            label=label,
            default_label=delta or f"{mode} {axis}",
            coord_space=coord_space,
            anchor=anchor,
            element_ref="gizmo_transform",
        )
        kind = make_interaction_gizmo_transform(mode=mode, axis=axis, delta=delta)
        ok = self.emit_interaction(session, kind, merged, InteractionPhase.BEGIN)
        if hold_s > 0.0:
            time.sleep(hold_s)
        return self.emit_interaction(session, kind, merged, InteractionPhase.END) and ok

    def wire_nodes(
        self,
        session: str,
        target: Optional[TargetLike],
        from_pt: PointLike,
        to_pt: PointLike,
        *,
        label: Optional[str] = None,
        steps: int = 6,
        duration_s: float = 0.0,
        coord_space: Optional[Union[CoordSpace, str]] = None,
        anchor: Optional[str] = None,
    ) -> bool:
        """Animate a node-graph Bezier wire drag from ``from_pt`` to ``to_pt``."""
        if not self._connected:
            self._maybe_schedule_reconnect()
            return False
        p0 = ScreenPoint.coerce(from_pt)
        p1 = ScreenPoint.coerce(to_pt)
        merged = _merge_target(
            target,
            label=label,
            default_label="Node Wire",
            coord_space=coord_space,
            anchor=anchor,
            element_ref="graph_wire",
        )
        n = max(1, int(steps))
        dt = (duration_s / n) if duration_s > 0.0 else 0.0
        ok = True
        for i in range(n + 1):
            t = _smoothstep(i / n)
            cur = ScreenPoint(
                x=p0.x + (p1.x - p0.x) * t,
                y=p0.y + (p1.y - p0.y) * t,
            )
            if i == 0:
                ph = InteractionPhase.BEGIN
            elif i == n:
                ph = InteractionPhase.END
            else:
                ph = InteractionPhase.UPDATE
            ok = self.emit_interaction(session, make_interaction_drag(p0, cur), merged, ph) and ok
            if dt > 0.0 and i < n:
                time.sleep(dt)
        return ok

    def scrub_timeline(
        self,
        session: str,
        target: Optional[TargetLike],
        bar_rect: RectLike,
        v0: float,
        v1: float,
        *,
        label: Optional[str] = None,
        steps: int = 8,
        duration_s: float = 0.0,
        on_step: Optional[Callable[[float], Any]] = None,
        coord_space: Optional[Union[CoordSpace, str]] = None,
        anchor: Optional[str] = None,
    ) -> bool:
        """Scrub a timeline or channel slider from ``v0`` to ``v1`` along ``bar_rect``."""
        n = max(1, int(steps))
        dt = (duration_s / n) if duration_s > 0.0 else 0.0
        merged = _merge_target(
            target,
            rect=bar_rect,
            label=label,
            default_label="Timeline Scrub",
            coord_space=coord_space,
            anchor=anchor,
            element_ref="timeline_scrub",
        )
        if not self._connected:
            if on_step is not None:
                for i in range(n + 1):
                    val = float(v0) + (float(v1) - float(v0)) * (i / n)
                    on_step(val)
            return False

        ok = True
        for i in range(n + 1):
            val = float(v0) + (float(v1) - float(v0)) * (i / n)
            if i == 0:
                ph = InteractionPhase.BEGIN
            elif i == n:
                ph = InteractionPhase.END
            else:
                ph = InteractionPhase.UPDATE
            if on_step is not None:
                on_step(val)
            ok = self.emit_interaction(session, make_interaction_scrub(val), merged, ph) and ok
            if dt > 0.0 and i < n:
                time.sleep(dt)
        return ok

    def orbit_camera(
        self,
        session: str,
        target: Optional[TargetLike],
        from_pt: PointLike,
        to_pt: PointLike,
        *,
        label: Optional[str] = None,
        steps: int = 6,
        duration_s: float = 0.0,
        coord_space: Optional[Union[CoordSpace, str]] = None,
        anchor: Optional[str] = None,
    ) -> bool:
        """Animate a read-only viewport camera orbit drag from ``from_pt`` to ``to_pt``."""
        if not self._connected:
            self._maybe_schedule_reconnect()
            return False
        p0 = ScreenPoint.coerce(from_pt)
        p1 = ScreenPoint.coerce(to_pt)
        merged = _merge_target(
            target,
            label=label,
            default_label="Camera Orbit",
            coord_space=coord_space,
            anchor=anchor,
            element_ref="camera_nav",
        )
        n = max(1, int(steps))
        dt = (duration_s / n) if duration_s > 0.0 else 0.0
        ok = True
        for i in range(n + 1):
            t = _smoothstep(i / n)
            cur = ScreenPoint(
                x=p0.x + (p1.x - p0.x) * t,
                y=p0.y + (p1.y - p0.y) * t,
            )
            if i == 0:
                ph = InteractionPhase.BEGIN
            elif i == n:
                ph = InteractionPhase.END
            else:
                ph = InteractionPhase.UPDATE
            ok = self.emit_interaction(session, make_interaction_drag(p0, cur), merged, ph) and ok
            if dt > 0.0 and i < n:
                time.sleep(dt)
        return ok

    def marquee_select(
        self,
        session: str,
        target: Optional[TargetLike],
        rect: RectLike,
        shape: str = "box",
        *,
        label: Optional[str] = None,
        hold_s: float = 0.0,
        coord_space: Optional[Union[CoordSpace, str]] = None,
        anchor: Optional[str] = None,
    ) -> bool:
        """Display a box or lasso marquee selection over ``rect``."""
        if not self._connected:
            self._maybe_schedule_reconnect()
            return False
        rect_obj = ScreenRect.coerce(rect)
        merged = _merge_target(
            target,
            rect=rect_obj,
            label=label,
            default_label=f"Marquee ({shape})",
            coord_space=coord_space,
            anchor=anchor,
            element_ref="marquee_select",
        )
        kind = make_interaction_marquee_select(shape=shape)
        ok = self.emit_interaction(session, kind, merged, InteractionPhase.BEGIN)
        if hold_s > 0.0:
            time.sleep(hold_s)
        return self.emit_interaction(session, kind, merged, InteractionPhase.END) and ok

    def type_field(
        self,
        session: str,
        target: Optional[TargetLike],
        rect: RectLike,
        text_len: int,
        *,
        label: Optional[str] = None,
        phase: Union[InteractionPhase, str] = InteractionPhase.BEGIN,
        coord_space: Optional[Union[CoordSpace, str]] = None,
        anchor: Optional[str] = None,
    ) -> bool:
        """Highlight an active text/parameter field with floating keycap typing FX."""
        if not self._connected:
            self._maybe_schedule_reconnect()
            return False
        merged = _merge_target(
            target,
            rect=rect,
            label=label,
            coord_space=coord_space,
            anchor=anchor,
            element_ref="type_field",
        )
        return self.emit_interaction(session, make_interaction_type(text_len), merged, phase)

    def relay_asset(
        self,
        session: str,
        target: Optional[TargetLike],
        from_app: str,
        to_app: str,
        asset_kind: str = "pbr_mesh",
        *,
        label: Optional[str] = None,
        hold_s: float = 0.0,
        coord_space: Optional[Union[CoordSpace, str]] = None,
        anchor: Optional[str] = None,
    ) -> bool:
        """Visualize a cross-DCC asset handoff relay from ``from_app`` to ``to_app``."""
        if not self._connected:
            self._maybe_schedule_reconnect()
            return False
        merged = _merge_target(
            target,
            label=label,
            default_label=f"{from_app} -> {to_app} ({asset_kind})",
            coord_space=coord_space,
            anchor=anchor,
            element_ref="asset_relay",
        )
        kind = make_interaction_relay(
            from_app=from_app, to_app=to_app, asset_kind=asset_kind
        )
        ok = self.emit_interaction(session, kind, merged, InteractionPhase.BEGIN)
        if hold_s > 0.0:
            time.sleep(hold_s)
        return self.emit_interaction(session, kind, merged, InteractionPhase.END) and ok

    # ------------------------------------------------------------------
    # Synchronous RPC commands (yield_overlay / query / ping)
    # ------------------------------------------------------------------

    def yield_overlay(
        self,
        *,
        hwnd: Optional[int] = None,
        timeout_ms: int = DEFAULT_YIELD_TIMEOUT_MS,
        ttl_ms: int = DEFAULT_YIELD_TTL_MS,
    ) -> YieldOverlayAck:
        """Request overlay handoff. A headless no-op is not proof of clean pixels."""
        token = self._allocate_token()
        if not self._connected or self._sync_transport is None:
            return YieldOverlayAck(token=token, yielded=True, elapsed_ms=0)

        start = time.monotonic()
        req_timeout_ms = max(1, int(timeout_ms))
        cmd: Dict[str, Any] = {
            "cmd": "yield_overlay",
            "protocol_version": PROTOCOL_VERSION,
            "token": token,
            "ttl_ms": ttl_ms,
            "timeout_ms": req_timeout_ms,
        }
        if hwnd is not None:
            cmd["hwnd"] = hwnd
        frame = json.dumps(cmd, separators=(",", ":"), allow_nan=False) + "\n"

        ok_io, data = self._request_matching_ack(
            frame,
            expected_token=token,
            token_key="token",
            timeout_ms=req_timeout_ms,
        )
        elapsed = int((time.monotonic() - start) * 1000)
        if not ok_io:
            return YieldOverlayAck(token=token, yielded=True, elapsed_ms=elapsed)
        if data is None:
            return YieldOverlayAck(token=token, yielded=False, elapsed_ms=elapsed)
        return YieldOverlayAck(
            token=token,
            yielded=bool(data.get("yielded", False)),
            elapsed_ms=int(data.get("elapsed_ms", elapsed)),
        )

    def _request_matching_ack(
        self,
        frame: str,
        *,
        expected_token: int,
        token_key: str,
        timeout_ms: int,
    ) -> Tuple[bool, Optional[Dict[str, Any]]]:
        """Write a synchronous command and read until ``expected_token`` arrives,
        draining any stale late reply frames (`< expected_token`) from earlier timeouts.
        Returns ``(io_healthy, matched_dict_or_none)``.
        """
        deadline = time.monotonic() + max(0.001, timeout_ms / 1000.0)
        with self._sync_lock:
            sync_t = self._sync_transport
            if sync_t is None:
                return False, None
            try:
                sync_t.write_frame(frame)
                while True:
                    rem = deadline - time.monotonic()
                    if rem <= 0:
                        return True, None
                    raw = sync_t.read_line_timeout(max(0.001, rem))
                    if not raw:
                        return True, None
                    try:
                        parsed = json.loads(raw.strip())
                    except json.JSONDecodeError:
                        return True, None
                    if not isinstance(parsed, dict):
                        return True, None
                    frame_token = parsed.get("token")
                    if not isinstance(frame_token, int) or isinstance(frame_token, bool):
                        frame_token = parsed.get("pong")
                    if not isinstance(frame_token, int) or isinstance(frame_token, bool):
                        return True, None
                    if frame_token < expected_token:
                        continue
                    got = parsed.get(token_key)
                    if (
                        isinstance(got, int)
                        and not isinstance(got, bool)
                        and got == expected_token
                    ):
                        return True, parsed
                    return True, None
            except (OSError, ValueError):
                self._connected = False
                return False, None

    def restore_overlay(self, token: int) -> bool:
        """Restore a previously yielded overlay early."""
        q = self._queue
        if not self._connected or q is None:
            return False
        frame = (
            json.dumps(
                {
                    "cmd": "restore_overlay",
                    "protocol_version": PROTOCOL_VERSION,
                    "token": token,
                },
                separators=(",", ":"),
                allow_nan=False,
            )
            + "\n"
        )
        try:
            q.put_nowait(frame)
            return True
        except queue.Full:
            return False

    def query(
        self,
        *,
        session: Optional[str] = None,
        timeout_ms: int = DEFAULT_QUERY_TIMEOUT_MS,
    ) -> Optional[DaemonSnapshot]:
        """Fetch reduced daemon state snapshot."""
        if not self._connected or self._sync_transport is None:
            return None
        token = self._allocate_token()
        cmd: Dict[str, Any] = {
            "cmd": "query",
            "protocol_version": PROTOCOL_VERSION,
            "token": token,
        }
        if session is not None:
            cmd["session"] = session
        frame = json.dumps(cmd, separators=(",", ":"), allow_nan=False) + "\n"
        ok_io, data = self._request_matching_ack(
            frame,
            expected_token=token,
            token_key="token",
            timeout_ms=max(1, int(timeout_ms)),
        )
        if not ok_io or data is None:
            return None
        try:
            ack = QuerySnapshotAck.from_dict(data)
        except (KeyError, TypeError, ValueError):
            return None
        return ack.snapshot

    def ping(self, *, timeout_ms: int = DEFAULT_QUERY_TIMEOUT_MS) -> Optional[PongAck]:
        """Probe daemon liveness and return ``PongAck``."""
        if not self._connected or self._sync_transport is None:
            return None
        token = self._allocate_token()
        frame = (
            json.dumps(
                {"cmd": "ping", "token": token},
                separators=(",", ":"),
                allow_nan=False,
            )
            + "\n"
        )
        ok_io, data = self._request_matching_ack(
            frame,
            expected_token=token,
            token_key="pong",
            timeout_ms=max(1, int(timeout_ms)),
        )
        if not ok_io or data is None:
            return None
        try:
            return PongAck.from_dict(data)
        except (KeyError, TypeError, ValueError):
            return None


_SINGLETON_LOCK = threading.Lock()
_SINGLETON_CLIENT: Optional[BuddyClient] = None


def get_client() -> BuddyClient:
    """Return the lazy process-wide ``BuddyClient`` singleton."""
    global _SINGLETON_CLIENT
    client = _SINGLETON_CLIENT
    if client is not None:
        return client
    with _SINGLETON_LOCK:
        if _SINGLETON_CLIENT is None:
            _SINGLETON_CLIENT = BuddyClient.try_connect()
        return _SINGLETON_CLIENT


def reset_client() -> None:
    """Reset the module-level singleton (intended for tests)."""
    global _SINGLETON_CLIENT
    with _SINGLETON_LOCK:
        old = _SINGLETON_CLIENT
        _SINGLETON_CLIENT = None
    if old is not None:
        old.close()


def emit(event: Dict[str, Any]) -> bool:
    return get_client().emit(event)


def session(
    session_id: str,
    *,
    role: Union[BuddyRole, str] = BuddyRole.LEAD,
    parent: Optional[str] = None,
    label: str = "",
    dcc_type: Optional[str] = None,
    target: Optional[TargetLike] = None,
    done_detail: Optional[str] = None,
    end_on_exit: bool = True,
) -> BuddySession:
    return get_client().session(
        session_id,
        role=role,
        parent=parent,
        label=label,
        dcc_type=dcc_type,
        target=target,
        done_detail=done_detail,
        end_on_exit=end_on_exit,
    )


def dispatch(
    parent: str,
    workers: Sequence[Union[WorkerSpec, Dict[str, Any]]],
    *,
    stagger_s: float = 0.06,
) -> List[str]:
    return get_client().dispatch(parent, workers, stagger_s=stagger_s)


def session_start(
    session: str,
    *,
    role: Union[BuddyRole, str] = BuddyRole.LEAD,
    parent: Optional[str] = None,
    label: str = "",
    dcc_type: Optional[str] = None,
    target: Optional[TargetLike] = None,
) -> bool:
    return get_client().session_start(
        session,
        role=role,
        parent=parent,
        label=label,
        dcc_type=dcc_type,
        target=target,
    )


def session_end(session: str) -> bool:
    return get_client().session_end(session)


def emit_status(
    session: str,
    status: Union[BuddyStatus, str],
    *,
    detail: Optional[str] = None,
    progress: Optional[float] = None,
    target: Optional[TargetLike] = None,
    tool_kind: Optional[BuddyToolKind] = None,
) -> bool:
    return get_client().emit_status(
        session, status, detail=detail, progress=progress, target=target, tool_kind=tool_kind
    )


def emit_interaction(
    session: str,
    kind: Dict[str, Any],
    target: Optional[TargetLike] = None,
    phase: Union[InteractionPhase, str] = InteractionPhase.BEGIN,
) -> bool:
    return get_client().emit_interaction(session, kind, target=target, phase=phase)


def emit_orav(
    session: str,
    phase: Union[OravPhase, str],
    *,
    ok: Optional[bool] = None,
    detail: Optional[str] = None,
    target: Optional[TargetLike] = None,
) -> bool:
    return get_client().emit_orav(
        session, phase, ok=ok, detail=detail, target=target
    )


def focus(session: str, target: TargetLike) -> bool:
    return get_client().focus(session, target)


def spotlight(
    active: bool,
    *,
    focus_hwnd: Optional[int] = None,
    blur_hwnds: Optional[Iterable[int]] = None,
) -> bool:
    return get_client().spotlight(active, focus_hwnd=focus_hwnd, blur_hwnds=blur_hwnds)


def express(
    session: str,
    gesture: Union[BuddyGesture, str] = BuddyGesture.WAVE,
    *,
    text: Optional[str] = None,
    ttl_ms: Optional[int] = None,
    target: Optional[TargetLike] = None,
) -> bool:
    return get_client().express(
        session, gesture, text=text, ttl_ms=ttl_ms, target=target
    )


def say(session: str, text: str, *, ttl_ms: Optional[int] = None) -> bool:
    return get_client().say(session, text, ttl_ms=ttl_ms)


def act(session: str, verb: str, *, text: Optional[str] = None, ttl_ms: Optional[int] = None, target: Optional[TargetLike] = None) -> bool:
    return get_client().act(session, verb, text=text, ttl_ms=ttl_ms, target=target)


def select_object(
    session: str,
    target: Optional[TargetLike],
    rect: RectLike,
    *,
    label: Optional[str] = None,
    coord_space: Optional[Union[CoordSpace, str]] = None,
    anchor: Optional[str] = None,
    hold_s: float = 0.0,
    button: str = "left",
    phase: Optional[Union[InteractionPhase, str]] = None,
) -> bool:
    return get_client().select_object(
        session,
        target,
        rect,
        label=label,
        coord_space=coord_space,
        anchor=anchor,
        hold_s=hold_s,
        button=button,
        phase=phase,
    )


def transform_gizmo(
    session: str,
    target: Optional[TargetLike],
    mode: str = "rotate",
    axis: str = "Y",
    delta: str = "旋转 Y +180°",
    rect: Optional[RectLike] = None,
    hold_s: float = 0.0,
    *,
    label: Optional[str] = None,
    coord_space: Optional[Union[CoordSpace, str]] = None,
    anchor: Optional[str] = None,
) -> bool:
    return get_client().transform_gizmo(
        session,
        target,
        mode=mode,
        axis=axis,
        delta=delta,
        rect=rect,
        hold_s=hold_s,
        label=label,
        coord_space=coord_space,
        anchor=anchor,
    )


def wire_nodes(
    session: str,
    target: Optional[TargetLike],
    from_pt: PointLike,
    to_pt: PointLike,
    *,
    label: Optional[str] = None,
    steps: int = 6,
    duration_s: float = 0.0,
    coord_space: Optional[Union[CoordSpace, str]] = None,
    anchor: Optional[str] = None,
) -> bool:
    return get_client().wire_nodes(
        session,
        target,
        from_pt,
        to_pt,
        label=label,
        steps=steps,
        duration_s=duration_s,
        coord_space=coord_space,
        anchor=anchor,
    )


def scrub_timeline(
    session: str,
    target: Optional[TargetLike],
    bar_rect: RectLike,
    v0: float,
    v1: float,
    *,
    label: Optional[str] = None,
    steps: int = 8,
    duration_s: float = 0.0,
    on_step: Optional[Callable[[float], Any]] = None,
    coord_space: Optional[Union[CoordSpace, str]] = None,
    anchor: Optional[str] = None,
) -> bool:
    return get_client().scrub_timeline(
        session,
        target,
        bar_rect,
        v0,
        v1,
        label=label,
        steps=steps,
        duration_s=duration_s,
        on_step=on_step,
        coord_space=coord_space,
        anchor=anchor,
    )


def orbit_camera(
    session: str,
    target: Optional[TargetLike],
    from_pt: PointLike,
    to_pt: PointLike,
    *,
    label: Optional[str] = None,
    steps: int = 6,
    duration_s: float = 0.0,
    coord_space: Optional[Union[CoordSpace, str]] = None,
    anchor: Optional[str] = None,
) -> bool:
    return get_client().orbit_camera(
        session,
        target,
        from_pt,
        to_pt,
        label=label,
        steps=steps,
        duration_s=duration_s,
        coord_space=coord_space,
        anchor=anchor,
    )


def marquee_select(
    session: str,
    target: Optional[TargetLike],
    rect: RectLike,
    shape: str = "box",
    *,
    label: Optional[str] = None,
    hold_s: float = 0.0,
    coord_space: Optional[Union[CoordSpace, str]] = None,
    anchor: Optional[str] = None,
) -> bool:
    return get_client().marquee_select(
        session,
        target,
        rect,
        shape=shape,
        label=label,
        hold_s=hold_s,
        coord_space=coord_space,
        anchor=anchor,
    )


def type_field(
    session: str,
    target: Optional[TargetLike],
    rect: RectLike,
    text_len: int,
    *,
    label: Optional[str] = None,
    phase: Union[InteractionPhase, str] = InteractionPhase.BEGIN,
    coord_space: Optional[Union[CoordSpace, str]] = None,
    anchor: Optional[str] = None,
) -> bool:
    return get_client().type_field(
        session,
        target,
        rect,
        text_len,
        label=label,
        phase=phase,
        coord_space=coord_space,
        anchor=anchor,
    )


def relay_asset(
    session: str,
    target: Optional[TargetLike],
    from_app: str,
    to_app: str,
    asset_kind: str = "pbr_mesh",
    *,
    label: Optional[str] = None,
    hold_s: float = 0.0,
    coord_space: Optional[Union[CoordSpace, str]] = None,
    anchor: Optional[str] = None,
) -> bool:
    return get_client().relay_asset(
        session,
        target,
        from_app,
        to_app,
        asset_kind=asset_kind,
        label=label,
        hold_s=hold_s,
        coord_space=coord_space,
        anchor=anchor,
    )


def yield_overlay(
    *,
    hwnd: Optional[int] = None,
    timeout_ms: int = DEFAULT_YIELD_TIMEOUT_MS,
    ttl_ms: int = DEFAULT_YIELD_TTL_MS,
) -> YieldOverlayAck:
    return get_client().yield_overlay(hwnd=hwnd, timeout_ms=timeout_ms, ttl_ms=ttl_ms)


def restore_overlay(token: int) -> bool:
    return get_client().restore_overlay(token)


def query(
    *,
    session: Optional[str] = None,
    timeout_ms: int = DEFAULT_QUERY_TIMEOUT_MS,
) -> Optional[DaemonSnapshot]:
    return get_client().query(session=session, timeout_ms=timeout_ms)


def ping(*, timeout_ms: int = DEFAULT_QUERY_TIMEOUT_MS) -> Optional[PongAck]:
    return get_client().ping(timeout_ms=timeout_ms)


__all__ = [
    "BuddyClient",
    "BuddyGesture",
    "BuddyRole",
    "BuddySession",
    "BuddyStatus",
    "BuddyToolKind",
    "CoordSpace",
    "DaemonSnapshot",
    "DEFAULT_ENDPOINT",
    "DEFAULT_QUERY_TIMEOUT_MS",
    "DEFAULT_YIELD_TIMEOUT_MS",
    "DEFAULT_YIELD_TTL_MS",
    "ENV_DISABLE",
    "ENV_ENDPOINT",
    "ExpressionState",
    "GizmoMode",
    "InteractionPhase",
    "InteractionState",
    "MarqueeShape",
    "MAX_FRAME_BYTES",
    "OravPhase",
    "PongAck",
    "PROTOCOL_VERSION",
    "QuerySnapshotAck",
    "ScreenPoint",
    "ScreenRect",
    "SessionSnapshot",
    "TargetRef",
    "TimestampedBuddyEvent",
    "PointLike",
    "RectLike",
    "TargetLike",
    "WorkerSpec",
    "YieldOverlayAck",
    "dispatch",
    "emit",
    "emit_interaction",
    "emit_orav",
    "emit_status",
    "express",
    "focus",
    "get_client",
    "make_interaction_click",
    "make_interaction_drag",
    "make_interaction_gizmo_transform",
    "make_interaction_long_press",
    "make_interaction_marquee_select",
    "make_interaction_relay",
    "make_interaction_scrub",
    "make_interaction_type",
    "marquee_select",
    "orbit_camera",
    "ping",
    "query",
    "relay_asset",
    "reset_client",
    "resolve_endpoint",
    "restore_overlay",
    "say",
    "scrub_timeline",
    "select_object",
    "session",
    "session_end",
    "session_start",
    "spotlight",
    "transform_gizmo",
    "type_field",
    "wire_nodes",
    "yield_overlay",
]
