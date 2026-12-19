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


def _demo_event(source: Dict[str, Any], scope: str) -> Dict[str, Any]:
    """Project a scripted cue without writing receipts into a live session."""
    event = dict(source)
    for field in ("session", "parent"):
        if isinstance(event.get(field), str):
            event[field] = scope + event[field]

    for field in ("tool_kind", "companion_handoff", "ok"):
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
    # Keep the demo label visible even when a bubble is truncated.
    text_field = {"session_start": "label", "status": "detail", "orav": "detail",
                  "express": "text"}.get(kind)
    if text_field:
        text = event.get(text_field)
        event[text_field] = "Demo · " + text if isinstance(text, str) and text else "Demo"
    return event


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
        delegation and input-delivery markers.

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

        # Keep parent links within a run without reusing a live session ID.
        scope = "demo-" + uuid.uuid4().hex + ":"
        start = clock()
        delivered = 0
        for cue in self.cues:
            if stop_after_ms is not None and cue.at_ms > stop_after_ms:
                break
            target = start + (cue.at_ms / 1000.0) / speed
            remaining = target - clock()
            if remaining > 0:
                sleep(remaining)
            ok = client.emit(_demo_event(cue.event, scope)) is True
            if ok:
                delivered += 1
            if on_cue is not None:
                on_cue(cue, ok)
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
