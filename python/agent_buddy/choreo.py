"""Deterministic companion choreography player for demo / showcase recordings.

A choreography is a plain JSON document listing timed DCC Buddy v2 events. Playing
one drives the companion body (session, status, interaction, ORAV and one-shot
``express`` gestures / speech bubbles) on an exact, repeatable schedule, so a
StageCut-style recording can choreograph companion visuals instead of hoping that
live telemetry happens to look good.

This module only *emits* events. It never clicks, types, captures, or reports a
task result; every cue is presentation input for the daemon.

Example::

    from agent_buddy import BuddyClient
    from agent_buddy.choreo import Choreography

    client = BuddyClient.try_connect()
    Choreography.from_file("demo.choreo.json").play(client)

The schedule is absolute: ``at_ms`` is measured from the start of playback, so the
same document always produces the same beat order and relative timing. Use
``speed`` to compress or stretch the whole timeline without editing the document.
"""

from __future__ import annotations

import json
import math
import time
import uuid
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Callable, Dict, List, Optional, Sequence, Union

from .client import PROTOCOL_VERSION, BuddyClient

__all__ = [
    "CHOREOGRAPHY_SCHEMA",
    "PROTOCOL_VERSION",
    "Choreography",
    "ChoreographyError",
    "Cue",
    "play_file",
]

CHOREOGRAPHY_SCHEMA = "agent-buddy.choreography.v1"

_EVENT_TYPES = frozenset(
    {
        "session_start",
        "session_end",
        "status",
        "interaction",
        "orav",
        "focus",
        "spotlight",
        "express",
    }
)

_MAX_CUES = 10_000
_MAX_AT_MS = 3_600_000
# Renderer limits for humanize_session_label, humanize_detail_verb and speech.
_TEXT_FIELDS = {
    "session_start": ("label", 32),
    "status": ("detail", 34),
    "orav": ("detail", 34),
    "express": ("text", 96),
}
_DEFAULT_EXPRESSION_MS = 2_400
_MAX_EXPRESSION_MS = 15_000
# One 220 ms spawn interval plus the renderer's 560 ms child reveal delay.
_LAST_FRAME_MS = 800
_SPAWN_STAGGER_MS = 220


class ChoreographyError(ValueError):
    """A choreography document failed validation and must not be played."""


@dataclass(frozen=True)
class Cue:
    """One timed event in a choreography."""

    at_ms: float
    event: Dict[str, Any]
    note: Optional[str] = None

    def to_dict(self) -> Dict[str, Any]:
        out: Dict[str, Any] = {"at_ms": self.at_ms, "event": self.event}
        if self.note is not None:
            out["note"] = self.note
        return out


def _validate_event(event: Any, index: int) -> Dict[str, Any]:
    if not isinstance(event, dict):
        raise ChoreographyError(f"cue {index}: event must be a JSON object")
    kind = event.get("type")
    if kind not in _EVENT_TYPES:
        raise ChoreographyError(
            f"cue {index}: unknown event type {kind!r}; "
            f"valid values: {', '.join(sorted(_EVENT_TYPES))}"
        )
    # Spotlight is daemon-wide; every other event must name its session.
    if kind != "spotlight" and not isinstance(event.get("session"), str):
        raise ChoreographyError(f"cue {index}: {kind} requires a string 'session'")
    return event


def _demo_text(value: Any, field: str, limit: int) -> str:
    text = value.strip() if isinstance(value, str) else ""
    if not text:
        return "Demo"
    # The native renderer can replace an executable name with the host app,
    # or a dotted RPC identifier with its verb, dropping the prefix entirely.
    if field == "label" and text.lower().endswith(".exe"):
        text = text[:-4].rstrip()
    label = "Demo · " + text if text else "Demo"
    if len(label) > limit or (field == "label" and label.lower().endswith(".exe")):
        label = label[:limit - 1].rstrip() + "…"
    if field == "detail" and label.count(".") == 2:
        middle = label.split(".")[1]
        if len(middle) >= 4 and all(c in "0123456789abcdefABCDEF" for c in middle):
            label = label.replace(".", "·", 1)
    return label


def _demo_event(source: Dict[str, Any], scope: str) -> Dict[str, Any]:
    """Project a scripted cue without writing receipts into a live session."""
    event = dict(source)
    for field in ("session", "parent"):
        if isinstance(event.get(field), str):
            event[field] = scope + event[field]

    for field in ("tool_kind", "companion_handoff", "ok", "connection_owned"):
        event.pop(field, None)
    target = event.get("target")
    if isinstance(target, dict):
        event["target"] = target = dict(target)
        for field in ("process_start_ns", "worker_pid", "worker_start_ns"):
            target.pop(field, None)
        anchor = target.get("anchor")
        if isinstance(anchor, str) and anchor.startswith("delivered."):
            target.pop("anchor")
        interaction = event.get("kind")
        if isinstance(interaction, dict) and interaction.get("kind") == "type":
            for field in ("anchor", "label", "element_ref"):
                target.pop(field, None)

    kind = event["type"]
    if kind == "status" and event.get("status") in ("done", "failed"):
        event["status"] = "idle"
        event.pop("progress", None)
        event.pop("detail", None)
    if kind in _TEXT_FIELDS:
        field, limit = _TEXT_FIELDS[kind]
        event[field] = _demo_text(event.get(field), field, limit)
    return event


class _DemoRun:
    """One detached playback. Keep only identity fields for an in-place reset."""

    def __init__(self, client: BuddyClient) -> None:
        self.client = client
        self.scope = "demo-" + uuid.uuid4().hex + ":"
        self.active: Dict[str, Dict[str, Any]] = {}
        self.started_at_ms: Dict[str, float] = {}

    def emit(self, source: Dict[str, Any], at_ms: float = 0.0) -> bool:
        event = _demo_event(source, self.scope)
        kind = event["type"]
        if kind == "spotlight":
            return self.client.emit(event) is True
        sid = event["session"]
        if kind == "session_end":
            accepted = self.client.emit(event) is True
            if accepted:
                self.active.pop(sid, None)
                self.started_at_ms.pop(sid, None)
            return accepted

        start = self.active.get(sid) or {"type": "session_start", "session": sid, "label": "Demo"}
        if kind == "status" and event.get("status") == "idle":
            # Detached idle is rejected during active work. Actor::start(None)
            # clears progress, ORAV and interaction while preserving expression.
            # An absent target leaves the most recent binding in place.
            event = {**start, "target": event["target"]} if "target" in event else dict(start)
        elif kind != "session_start" and sid not in self.active:
            # Otherwise the daemon uses the long generated ID as a label.
            if self.client.emit(dict(start)) is not True:
                return False
            self.active[sid] = start
            self.started_at_ms[sid] = at_ms

        if self.client.emit(event) is not True:
            return False
        if event["type"] == "session_start":
            self.active[sid] = {
                key: event[key] for key in ("type", "session", "role", "parent", "label", "dcc_type")
                if key in event
            }
            self.started_at_ms[sid] = at_ms
        return True

    def close(self) -> None:
        # Children normally start after their parents. Never end an authored
        # ID or send an extra end for a session that already closed.
        deadline = time.monotonic() + 0.25
        flush = getattr(self.client, "flush", None)
        pending = list(self.active)[::-1]
        stalled = False
        while pending and time.monotonic() < deadline:
            rejected = []
            for sid in pending:
                if time.monotonic() >= deadline:
                    rejected.append(sid)
                    continue
                end = {"type": "session_end", "session": sid}
                if self.client.emit(end) is True:
                    del self.active[sid]
                    self.started_at_ms.pop(sid, None)
                else:
                    rejected.append(sid)
            if not rejected:
                break
            if len(rejected) == len(pending):
                if stalled:
                    break
                stalled = True
            else:
                stalled = False
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not callable(flush) or not flush(timeout_s=remaining):
                break
            pending = rejected


@dataclass(frozen=True)
class Choreography:
    """A validated, time-ordered list of companion cues."""

    cues: List[Cue]
    name: str = "untitled"
    duration_ms: Optional[float] = None

    # ------------------------------------------------------------------ load
    @classmethod
    def from_dict(cls, data: Dict[str, Any]) -> "Choreography":
        if not isinstance(data, dict):
            raise ChoreographyError("choreography must be a JSON object")
        schema = data.get("schema")
        if schema is not None and schema != CHOREOGRAPHY_SCHEMA:
            raise ChoreographyError(
                f"unsupported choreography schema {schema!r} "
                f"(expected {CHOREOGRAPHY_SCHEMA!r})"
            )
        raw_cues = data.get("cues")
        if not isinstance(raw_cues, list) or not raw_cues:
            raise ChoreographyError("choreography requires a non-empty 'cues' array")
        if len(raw_cues) > _MAX_CUES:
            raise ChoreographyError(f"choreography exceeds {_MAX_CUES} cues")

        cues: List[Cue] = []
        for index, raw in enumerate(raw_cues):
            if not isinstance(raw, dict):
                raise ChoreographyError(f"cue {index}: must be a JSON object")
            at_ms = raw.get("at_ms")
            if isinstance(at_ms, bool) or not isinstance(at_ms, (int, float)):
                raise ChoreographyError(f"cue {index}: 'at_ms' must be a number")
            at_ms = float(at_ms)
            if not math.isfinite(at_ms) or at_ms < 0 or at_ms > _MAX_AT_MS:
                raise ChoreographyError(
                    f"cue {index}: 'at_ms' must be between 0 and {_MAX_AT_MS}"
                )
            event = _validate_event(raw.get("event"), index)
            note = raw.get("note")
            if note is not None and not isinstance(note, str):
                raise ChoreographyError(f"cue {index}: 'note' must be a string")
            cues.append(Cue(at_ms=at_ms, event=event, note=note))

        cues.sort(key=lambda cue: cue.at_ms)
        name = data.get("name")
        if name is not None and not isinstance(name, str):
            raise ChoreographyError("'name' must be a string")
        duration = data.get("duration_ms")
        if duration is not None:
            if isinstance(duration, bool) or not isinstance(duration, (int, float)):
                raise ChoreographyError("'duration_ms' must be a number")
            duration = float(duration)
            if not math.isfinite(duration) or duration < 0:
                raise ChoreographyError("'duration_ms' must be a non-negative number")
        return cls(cues=cues, name=name or "untitled", duration_ms=duration)

    @classmethod
    def from_json(cls, raw: str) -> "Choreography":
        try:
            data = json.loads(raw)
        except json.JSONDecodeError as err:
            raise ChoreographyError(f"invalid choreography JSON: {err}") from err
        return cls.from_dict(data)

    @classmethod
    def from_file(cls, path: Union[str, Path]) -> "Choreography":
        return cls.from_json(Path(path).read_text(encoding="utf-8"))

    # ------------------------------------------------------------------ play
    @property
    def total_ms(self) -> float:
        """Playback length in milliseconds (explicit ``duration_ms`` or last cue)."""
        last = self.cues[-1].at_ms if self.cues else 0.0
        return max(last, self.duration_ms or 0.0)

    def _cleanup_at_ms(
        self,
        stop_after_ms: Optional[float],
        active_starts_ms: Sequence[float] = (),
        speed: float = 1.0,
    ) -> float:
        last = self.cues[-1]
        end = self.total_ms
        if end == last.at_ms:
            # Leave a final paint interval when no tail was authored. Sleep
            # gestures are sustained in the daemon, so they also need a bound.
            hold = _LAST_FRAME_MS
            if last.event["type"] == "express":
                ttl = last.event.get("ttl_ms")
                hold = ttl if type(ttl) is int and ttl > 0 else _DEFAULT_EXPRESSION_MS
            end += min(hold, _MAX_EXPRESSION_MS)
        # Detached starts are revealed in bounded daemon batches. Only starts
        # that actually arrive within one wall-clock stagger window share a
        # queue; authored duration already covers actors started earlier.
        starts = sorted(active_starts_ms)
        if starts:
            cluster_start = starts[0]
            cluster_size = 1
            required_end = cluster_start
            previous_ms = starts[0]
            for start_ms in starts[1:]:
                if (start_ms - previous_ms) / speed <= _SPAWN_STAGGER_MS:
                    cluster_size += 1
                else:
                    required_end = max(
                        required_end,
                        cluster_start + (cluster_size - 1) * _SPAWN_STAGGER_MS * speed,
                    )
                    cluster_start = start_ms
                    cluster_size = 1
                previous_ms = start_ms
            required_end = max(
                required_end,
                cluster_start + (cluster_size - 1) * _SPAWN_STAGGER_MS * speed,
                starts[-1],
            )
            end = max(end, required_end)
        return end if stop_after_ms is None else min(end, stop_after_ms)

    def to_dict(self) -> Dict[str, Any]:
        out: Dict[str, Any] = {
            "schema": CHOREOGRAPHY_SCHEMA,
            "name": self.name,
            "cues": [cue.to_dict() for cue in self.cues],
        }
        if self.duration_ms is not None:
            out["duration_ms"] = self.duration_ms
        return out

    def play(
        self,
        client: BuddyClient,
        *,
        speed: float = 1.0,
        on_cue: Optional[Callable[[Cue, bool], None]] = None,
        clock: Callable[[], float] = time.monotonic,
        sleep: Callable[[float], None] = time.sleep,
        stop_after_ms: Optional[float] = None,
    ) -> int:
        """Play a separate demo session and count only locally accepted cues.

        Original cues remain available to the recorder. Playback labels its
        text, clears scripted terminal outcomes, and omits verification,
        delegation and input-delivery markers. Implicit starts and final
        cleanup never count as authored cues or trigger recorder callbacks.
        Open actors stay through the authored duration. Without a trailing
        interval, the final pose gets 800 ms or the last expression's bounded
        lifetime. The speed and stop limit apply to this interval too.

        ``speed`` compresses (``> 1``) or stretches (``< 1``) the whole timeline.
        ``on_cue(cue, delivered)`` runs after each cue so a recorder can log or
        annotate it. ``delivered`` reports local handoff only — never daemon
        acceptance or proof that anything was rendered.
        """
        if not math.isfinite(speed) or speed <= 0:
            raise ChoreographyError("speed must be a finite number greater than 0")
        if stop_after_ms is not None and (
            not math.isfinite(stop_after_ms) or stop_after_ms < 0
        ):
            raise ChoreographyError("stop_after_ms must be a non-negative number")

        run = _DemoRun(client)
        start = clock()

        def wait_until(at_ms: float) -> None:
            remaining = start + (at_ms / 1000.0) / speed - clock()
            if remaining > 0:
                if remaining > _MAX_AT_MS / 1000.0:
                    raise ChoreographyError("playback wait exceeds one hour")
                sleep(remaining)

        delivered = 0
        try:
            for cue in self.cues:
                if stop_after_ms is not None and cue.at_ms > stop_after_ms:
                    break
                wait_until(cue.at_ms)
                ok = run.emit(cue.event, cue.at_ms)
                if ok:
                    delivered += 1
                if on_cue is not None:
                    on_cue(cue, ok)
            if run.active and delivered:
                wait_until(
                    self._cleanup_at_ms(
                        stop_after_ms, run.started_at_ms.values(), speed
                    )
                )
            elif self.duration_ms is not None:
                end = self.total_ms
                wait_until(end if stop_after_ms is None else min(end, stop_after_ms))
        finally:
            run.close()
        return delivered

    def frames(self, fps: float = 30.0) -> Sequence[int]:
        """Cue offsets expressed as frame indices at ``fps`` (handy for recorders)."""
        if not math.isfinite(fps) or fps <= 0:
            raise ChoreographyError("fps must be a finite number greater than 0")
        return [int(round(cue.at_ms * fps / 1000.0)) for cue in self.cues]


def play_file(
    path: Union[str, Path],
    client: Optional[BuddyClient] = None,
    *,
    speed: float = 1.0,
    on_cue: Optional[Callable[[Cue, bool], None]] = None,
) -> int:
    """Load ``path`` and play it; a missing daemon degrades to a clean no-op."""
    own = client is None
    active = client or BuddyClient.try_connect()
    try:
        return Choreography.from_file(path).play(active, speed=speed, on_cue=on_cue)
    finally:
        if own:
            active.flush()
            active.close()

def main(argv: Optional[Sequence[str]] = None) -> int:
    """``python -m agent_buddy.choreo play <file> [--speed N]`` (also ``check <file>``)."""
    import argparse

    ap = argparse.ArgumentParser(prog="agent_buddy.choreo")
    ap.add_argument("command", choices=["play", "check"])
    ap.add_argument("file")
    ap.add_argument("--speed", type=float, default=1.0)
    args = ap.parse_args(argv)
    try:
        if args.command == "check":
            doc = Choreography.from_file(args.file)
            print(f"OK: {len(doc.cues)} cues")
            return 0
        played = play_file(args.file, speed=args.speed)
    except ChoreographyError as err:
        print(f"error: {err}", file=sys.stderr)
        return 2
    print(f"played {played} cues")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
