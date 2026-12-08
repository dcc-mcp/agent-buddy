"""Pure routing, lifetime and geometry. Positions are Qt logical pixels, not OS handles."""
from __future__ import annotations

from collections import OrderedDict
from dataclasses import dataclass


@dataclass(frozen=True)
class Rect:
    x: int
    y: int
    w: int
    h: int

    def intersects(self, other: Rect) -> bool:
        return (self.x < other.x + other.w and other.x < self.x + self.w
                and self.y < other.y + other.h and other.y < self.y + self.h)


def surface(x: int, y: int, w: int, h: int) -> Rect:
    if not (-32768 <= x <= 32767 and -32768 <= y <= 32767
            and 256 <= w <= 16384 and 160 <= h <= 16384):
        raise ValueError("surface requires logical X/Y in ±32K, width 256–16384, height 160–16384")
    return Rect(x, y, w, h)


def valid_id(value: object) -> bool:
    if not isinstance(value, str) or not value.strip() or len(value) > 128:
        return False
    try:
        return len(value.encode("utf-8")) <= 128
    except UnicodeEncodeError:
        return False


def safe_label(value: object) -> str:
    # Bounded, single-line plain text. Drop controls incl. bidi override characters.
    if not isinstance(value, str):
        return ""
    return " ".join("".join(c if c.isprintable() else " " for c in value[:96]).split())[:48]


Point = tuple[float, float]
KINDS = {"click", "scroll", "tab_switch", "command", "keyframe", "tool_call", "verify"}
STATUSES = {"running", "succeeded", "failed", "cancelled"}
ACTION_TTL = 1.6
PROGRESS_TTL = 4.0
TRAVEL = .22


@dataclass(frozen=True)
class Action:
    source: str
    kind: str
    label: str
    origin: Point | None
    target: Point | None
    received: float

    def position(self, now: float) -> Point | None:
        if self.target is None or self.origin is None:
            return None
        u = min(1.0, max(0.0, (now - self.received) / TRAVEL))
        t = u * u * (3 - 2 * u)
        a, b = self.origin, self.target
        return a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t


@dataclass(frozen=True)
class Progress:
    task: str
    completed: int
    total: int | None
    status: str
    unit: str
    received: float

    @property
    def fraction(self) -> float | None:
        return self.completed / self.total if self.total else None


def u64(value: object) -> bool:
    return type(value) is int and 0 <= value < 2**64


class Model:
    """One explicitly selected agent on one owner-defined surface; latest badge per lane."""

    def __init__(self, agent: str, show_labels: bool = False, reduced_motion: bool = False):
        self.agent = agent
        self.show_labels = show_labels
        self.reduced_motion = reduced_motion
        self.action: Action | None = None
        self.progress: Progress | None = None
        self.recent: OrderedDict[str, Progress] = OrderedDict()

    def advance(self, now: float) -> None:
        if self.action and now >= self.action.received + ACTION_TTL:
            self.action = None
        if self.progress and now >= self.progress.received + PROGRESS_TTL:
            self.progress = None

    def accept(self, event: object, now: float) -> None:
        if not isinstance(event, dict) or event.get("agent_id") != self.agent:
            return
        self.advance(now)
        if event.get("type") == "action":
            source, kind, p = event.get("source"), event.get("kind"), event.get("target")
            if source not in ("cli", "cua", "mcp") or not isinstance(kind, str) or kind not in KINDS:
                return
            target = None
            if p is not None:
                if not isinstance(p, dict) or not all(type(p.get(k)) in (int, float)
                                                      and 0 <= p[k] <= 1 for k in ("x", "y")):
                    return  # Never treat desktop pixels as normalized coordinates.
                if source != "cli":
                    target = (p["x"], p["y"])
            origin = target
            if (target and source == "cua" and self.action and self.action.source == "cua"
                    and not self.reduced_motion):
                origin = self.action.position(now) or target
            self.action = Action(source, kind, safe_label(event.get("label")) if self.show_labels else "",
                                 origin, target, now)
        elif event.get("type") == "progress":
            task, done = event.get("task_id"), event.get("completed")
            total, status = event.get("total"), event.get("status")
            if (not valid_id(task) or not u64(done)
                    or not isinstance(status, str) or status not in STATUSES):
                return
            if total is not None and (not u64(total) or done > total or (status == "succeeded" and done != total)):
                return
            last = self.recent.get(task)
            if last and (last.status != "running" or done < last.completed):
                return
            self.progress = Progress(task, done, total, status,
                                     safe_label(event.get("unit")) if self.show_labels else "", now)
            self.recent[task] = self.progress
            self.recent.move_to_end(task)
            if len(self.recent) > 64:
                self.recent.popitem(last=False)


@dataclass(frozen=True)
class Layout:
    badge: Rect
    marker: Rect | None = None
    above: bool = False


def action_layout(s: Rect, point: Point | None, width: int, height: int = 32) -> Layout:
    """Leave a clear gap around the target. Flip to the other side before clipping an edge."""
    width = min(width, s.w - 16)
    if point is None:
        return Layout(Rect(s.x + 8, s.y + 8, width, height))
    x = s.x + round(point[0] * (s.w - 1))
    y = s.y + round(point[1] * (s.h - 1))
    left = min(max(x - 8, s.x), s.x + s.w - 16)
    above = y + 24 + height > s.y + s.h - 4
    marker = Rect(left, y - 22 if above else y + 6, 16, 16)
    badge = Rect(min(max(x - 8, s.x), s.x + s.w - width),
                 y - 24 - height if above else y + 24, width, height)
    return Layout(badge, marker, above)


def progress_layout(s: Rect, action: Layout | None, width: int, point: Point | None = None) -> Rect | None:
    w, h = min(width, s.w - 16), 46
    # Keep both the marker and its *true* destination readable.
    occupied = [action.badge, action.marker] if action else []
    if point is not None:
        occupied.append(Rect(s.x + round(point[0] * (s.w - 1)) - 5,
                             s.y + round(point[1] * (s.h - 1)) - 5, 11, 11))
    for y in (s.y + s.h - 8 - h, s.y + 8):
        for x in (s.x + 8, s.x + s.w - w - 8):
            dock = Rect(x, y, w, h)
            if not any(r and dock.intersects(r) for r in occupied):
                return dock
    return None  # A small rectangle may not have a free corner; prefer the action target.
