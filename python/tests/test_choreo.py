"""Unit tests for agent_buddy.choreo and the one-shot `express` / `say` helpers."""

from __future__ import annotations

import json
import sys
import unittest
from pathlib import Path
from typing import Any, Dict, List

_PY_ROOT = str(Path(__file__).resolve().parents[1])
if _PY_ROOT not in sys.path:
    sys.path.insert(0, _PY_ROOT)

from agent_buddy.choreo import (  # noqa: E402
    CHOREOGRAPHY_SCHEMA,
    Choreography,
    ChoreographyError,
)
from agent_buddy.client import (  # noqa: E402
    BuddyClient,
    BuddyGesture,
    _BaseTransport,
)


class _RecordingTransport(_BaseTransport):
    def __init__(self) -> None:
        self.frames: List[str] = []

    def write_frame(self, jsonl: str) -> None:
        self.frames.append(jsonl)

    def read_line_timeout(self, timeout_s: float):
        return None

    def close(self) -> None:
        pass


class _FakeClient:
    """Minimal stand-in capturing emitted events without any transport."""

    def __init__(self, ok: bool = True) -> None:
        self.events: List[Dict[str, Any]] = []
        self.ok = ok

    def emit(self, event: Dict[str, Any]) -> bool:
        self.events.append(event)
        return self.ok


def _doc(cues: List[Dict[str, Any]], **extra: Any) -> Dict[str, Any]:
    return {"schema": CHOREOGRAPHY_SCHEMA, "cues": cues, **extra}


class TestChoreographyValidation(unittest.TestCase):
    def test_rejects_unknown_schema_and_empty_cues(self) -> None:
        with self.assertRaises(ChoreographyError):
            Choreography.from_dict({"schema": "nope", "cues": [{"at_ms": 0, "event": {}}]})
        with self.assertRaises(ChoreographyError):
            Choreography.from_dict(_doc([]))

    def test_rejects_unknown_event_type_and_missing_session(self) -> None:
        with self.assertRaises(ChoreographyError) as ctx:
            Choreography.from_dict(_doc([{"at_ms": 0, "event": {"type": "teleport"}}]))
        self.assertIn("unknown event type", str(ctx.exception))
        with self.assertRaises(ChoreographyError):
            Choreography.from_dict(_doc([{"at_ms": 0, "event": {"type": "status"}}]))

    def test_spotlight_needs_no_session(self) -> None:
        choreo = Choreography.from_dict(
            _doc([{"at_ms": 0, "event": {"type": "spotlight", "active": True}}])
        )
        self.assertEqual(choreo.cues[0].event["type"], "spotlight")

    def test_rejects_bad_timing(self) -> None:
        for at_ms in (-1, float("nan"), float("inf"), "0", True):
            with self.subTest(at_ms=at_ms):
                with self.assertRaises(ChoreographyError):
                    Choreography.from_dict(
                        _doc(
                            [
                                {
                                    "at_ms": at_ms,
                                    "event": {"type": "status", "session": "s", "status": "busy"},
                                }
                            ]
                        )
                    )

    def test_sorts_cues_by_absolute_time(self) -> None:
        choreo = Choreography.from_dict(
            _doc(
                [
                    {"at_ms": 500, "event": {"type": "status", "session": "s", "status": "done"}},
                    {"at_ms": 0, "event": {"type": "status", "session": "s", "status": "busy"}},
                ]
            )
        )
        self.assertEqual([c.at_ms for c in choreo.cues], [0.0, 500.0])

    def test_json_roundtrip_preserves_order_and_notes(self) -> None:
        original = Choreography.from_dict(
            _doc(
                [
                    {
                        "at_ms": 120,
                        "note": "arrive",
                        "event": {"type": "session_start", "session": "s", "label": "S"},
                    }
                ],
                name="demo",
                duration_ms=900,
            )
        )
        rebuilt = Choreography.from_json(json.dumps(original.to_dict()))
        self.assertEqual(rebuilt.name, "demo")
        self.assertEqual(rebuilt.duration_ms, 900.0)
        self.assertEqual(rebuilt.cues[0].note, "arrive")
        self.assertEqual(rebuilt.total_ms, 900.0)


class TestChoreographyPlayback(unittest.TestCase):
    def test_play_emits_every_cue_in_order(self) -> None:
        choreo = Choreography.from_dict(
            _doc(
                [
                    {"at_ms": 0, "event": {"type": "session_start", "session": "s", "label": "S"}},
                    {"at_ms": 40, "event": {"type": "status", "session": "s", "status": "busy"}},
                    {
                        "at_ms": 80,
                        "event": {"type": "express", "session": "s", "gesture": "wave", "text": "hi"},
                    },
                ]
            )
        )
        client = _FakeClient()
        slept: List[float] = []
        clock = {"t": 0.0}

        def fake_clock() -> float:
            return clock["t"]

        def fake_sleep(seconds: float) -> None:
            slept.append(seconds)
            clock["t"] += seconds

        delivered = choreo.play(client, clock=fake_clock, sleep=fake_sleep)
        self.assertEqual(delivered, 3)
        self.assertEqual([e["type"] for e in client.events], ["session_start", "status", "express"])
        self.assertAlmostEqual(sum(slept), 0.08, places=6)

    def test_speed_compresses_the_timeline(self) -> None:
        choreo = Choreography.from_dict(
            _doc([{"at_ms": 1000, "event": {"type": "status", "session": "s", "status": "idle"}}])
        )
        slept: List[float] = []
        clock = {"t": 0.0}

        def fake_sleep(seconds: float) -> None:
            slept.append(seconds)
            clock["t"] += seconds

        choreo.play(_FakeClient(), speed=4.0, clock=lambda: clock["t"], sleep=fake_sleep)
        self.assertAlmostEqual(sum(slept), 0.25, places=6)

    def test_stop_after_ms_skips_later_cues(self) -> None:
        choreo = Choreography.from_dict(
            _doc(
                [
                    {"at_ms": 0, "event": {"type": "status", "session": "s", "status": "busy"}},
                    {"at_ms": 900, "event": {"type": "status", "session": "s", "status": "done"}},
                ]
            )
        )
        client = _FakeClient()
        delivered = choreo.play(
            client, clock=lambda: 0.0, sleep=lambda _s: None, stop_after_ms=500
        )
        self.assertEqual(delivered, 1)
        self.assertEqual(client.events[0]["status"], "busy")

    def test_on_cue_reports_local_handoff_only(self) -> None:
        choreo = Choreography.from_dict(
            _doc([{"at_ms": 0, "event": {"type": "status", "session": "s", "status": "busy"}}])
        )
        seen = []
        choreo.play(
            _FakeClient(ok=False),
            on_cue=lambda cue, ok: seen.append((cue.event["type"], ok)),
            clock=lambda: 0.0,
            sleep=lambda _s: None,
        )
        self.assertEqual(seen, [("status", False)])

    def test_rejects_invalid_speed(self) -> None:
        choreo = Choreography.from_dict(
            _doc([{"at_ms": 0, "event": {"type": "status", "session": "s", "status": "idle"}}])
        )
        for speed in (0.0, -1.0, float("nan")):
            with self.subTest(speed=speed):
                with self.assertRaises(ChoreographyError):
                    choreo.play(_FakeClient(), speed=speed)

    def test_frames_maps_offsets_to_frame_indices(self) -> None:
        choreo = Choreography.from_dict(
            _doc(
                [
                    {"at_ms": 0, "event": {"type": "status", "session": "s", "status": "busy"}},
                    {"at_ms": 1000, "event": {"type": "status", "session": "s", "status": "done"}},
                ]
            )
        )
        self.assertEqual(list(choreo.frames(fps=30.0)), [0, 30])


class TestExpressAndSay(unittest.TestCase):
    def _client(self):
        emit_t = _RecordingTransport()
        sync_t = _RecordingTransport()
        client = BuddyClient(
            endpoint="mock://agent-buddy-v2",
            emit_transport=emit_t,
            sync_transport=sync_t,
        )
        return client, emit_t

    def _events(self, emit_t: _RecordingTransport) -> List[Dict[str, Any]]:
        client_flush = emit_t
        out = []
        for raw in client_flush.frames:
            obj = json.loads(raw)
            self.assertEqual(obj["cmd"], "emit")
            out.append(obj["event"])
        return out

    def test_express_emits_gesture_and_bubble(self) -> None:
        client, emit_t = self._client()
        client.flush(timeout_s=1.0)
        self.assertTrue(client.express("s", BuddyGesture.CHEER, text="done", ttl_ms=1500))
        client.flush(timeout_s=1.0)
        events = self._events(emit_t)
        self.assertEqual(
            events[-1],
            {
                "type": "express",
                "session": "s",
                "gesture": "cheer",
                "text": "done",
                "ttl_ms": 1500,
            },
        )

    def test_say_defaults_to_wave_gesture_and_rejects_empty(self) -> None:
        client, emit_t = self._client()
        self.assertTrue(client.say("s", "hello"))
        self.assertFalse(client.say("s", ""))
        client.flush(timeout_s=1.0)
        events = self._events(emit_t)
        self.assertEqual(events[-1]["gesture"], "wave")
        self.assertEqual(events[-1]["text"], "hello")

    def test_express_accepts_plain_string_gesture(self) -> None:
        client, emit_t = self._client()
        self.assertTrue(client.express("s", "nod"))
        client.flush(timeout_s=1.0)
        self.assertEqual(self._events(emit_t)[-1]["gesture"], "nod")


if __name__ == "__main__":
    unittest.main()
