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
    def test_demo_cannot_reuse_live_session_or_worker_evidence(self) -> None:
        target = {"pid": 33, "hwnd": 44, "process_start_ns": 123, "worker_pid": 88, "worker_start_ns": 456}
        doc = Choreography.from_dict(_doc([
            {"at_ms": 0, "event": dict(event, session="shared", target=target)}
            for event in ({"type": "orav", "phase": "verify", "ok": True},
                          {"type": "status", "status": "done", "progress": 1.0},
                          {"type": "session_end"})
        ]))
        client = _FakeClient()
        self.assertEqual(doc.play(client), 3)
        self.assertEqual(len({event["session"] for event in client.events}), 1)
        for event in client.events:
            self.assertNotEqual(event["session"], "shared")
            self.assertEqual(event["target"], {"pid": 33, "hwnd": 44})
            self.assertNotIn("ok", event)
            self.assertNotEqual(event.get("status"), "done")
        self.assertEqual(target["worker_pid"], 88)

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

    def test_play_counts_only_accepted_frames(self) -> None:
        doc = Choreography.from_dict(_doc([
            {"at_ms": 0, "event": {"type": "status", "session": "s", "status": "busy"}},
            {"at_ms": 0, "event": {"type": "session_end", "session": "s"}},
        ]))
        self.assertEqual(doc.play(_FakeClient(ok=False)), 0)
        self.assertEqual(doc.play(_FakeClient()), 2)

    def test_playback_cannot_publish_a_host_result_or_delegation(self) -> None:
        events = [
            {"type": "status", "session": "voice", "status": "busy",
             "tool_kind": "cua", "companion_handoff": True, "detail": "preview"},
            {"type": "orav", "session": "voice", "phase": "verify", "ok": True},
            {"type": "orav", "session": "voice", "phase": "verify", "ok": False},
            {"type": "status", "session": "voice", "status": "done", "progress": 1.0},
            {"type": "status", "session": "voice", "status": "failed"},
            {"type": "express", "session": "voice", "gesture": "cheer", "text": "All set"},
        ]
        doc = Choreography.from_dict(_doc([{"at_ms": 0, "event": e} for e in events]))
        client = _FakeClient()
        self.assertEqual(doc.play(client), len(events))
        busy, positive, negative, done, failed, bubble = client.events
        self.assertNotIn("companion_handoff", busy)
        self.assertNotIn("tool_kind", busy)
        self.assertNotIn("ok", positive)
        self.assertNotIn("ok", negative)
        for terminal in (done, failed):
            self.assertEqual(terminal["status"], "idle")
            self.assertNotIn("progress", terminal)
            self.assertIn("Demo", terminal["detail"])
        self.assertTrue(bubble["text"].startswith("Demo"))
        self.assertEqual(events[3]["status"], "done")

    def test_demo_markers_and_typing_metadata_never_reach_the_wire(self) -> None:
        for kind, anchor in (
            ({"kind": "type", "text_len": 0}, "delivered.key.tap:w"),
            ({"kind": "click", "button": "left"}, "delivered.mouse.tap:left"),
            ({"kind": "drag"}, "delivered.mouse.drag:middle"),
        ):
            target = {"pid": 77, "hwnd": 42, "anchor": anchor}
            if kind["kind"] == "type":
                target.update(label="fake-label", element_ref="fake-field")
            event = {"type": "interaction", "session": "s", "target": target,
                     "phase": "end", "kind": kind}
            doc = Choreography.from_dict(_doc([{"at_ms": 0, "event": event}]))
            client = _FakeClient()
            doc.play(client)
            self.assertEqual(client.events[0]["target"], {"pid": 77, "hwnd": 42})
            self.assertEqual(target["anchor"], anchor)

    def test_playback_never_addresses_a_live_session_or_an_earlier_run(self) -> None:
        events = [
            {"type": "session_start", "session": "voice", "label": "Lead"},
            {"type": "session_start", "session": "child", "parent": "voice"},
            {"type": "session_end", "session": "voice"},
        ]
        doc = Choreography.from_dict(_doc([{"at_ms": 0, "event": e} for e in events]))
        client = _FakeClient()
        doc.play(client)
        doc.play(client)
        first, child, end, second = client.events[:4]
        self.assertNotEqual(first["session"], "voice")
        self.assertNotEqual(child["session"], "child")
        self.assertNotEqual(first["session"], second["session"])
        self.assertEqual(child["parent"], first["session"])
        self.assertEqual(end["session"], first["session"])
        self.assertTrue(first["label"].startswith("Demo"))
        self.assertEqual(events[0]["session"], "voice")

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
