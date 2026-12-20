"""Unit tests for agent_buddy.choreo and the one-shot `express` / `say` helpers."""

from __future__ import annotations

import json
import sys
import unittest
from pathlib import Path
from typing import Any, Dict, List
from unittest.mock import patch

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
        self.assertEqual(client.events[0]["label"], "Demo")
        for event in client.events[1:]:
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

        beats = []
        delivered = choreo.play(client, clock=fake_clock, sleep=fake_sleep,
                                on_cue=lambda cue, ok: beats.append((cue, ok, fake_clock())))
        self.assertEqual(delivered, 3)
        self.assertEqual([e["type"] for e in client.events], ["session_start", "status", "express", "session_end"])
        self.assertEqual(beats, [(cue, True, cue.at_ms / 1000) for cue in choreo.cues])
        self.assertAlmostEqual(sum(slept), 0.08 + 2.4, places=6)

    def test_speed_compresses_the_timeline(self) -> None:
        choreo = Choreography.from_dict(
            _doc([{"at_ms": 1000, "event": {"type": "status", "session": "s", "status": "idle"}}])
        )
        slept: List[float] = []
        clock = {"t": 0.0}

        def fake_sleep(seconds: float) -> None:
            slept.append(seconds)
            clock["t"] += seconds

        choreo.play(_FakeClient(), speed=4.0, clock=lambda: clock["t"], sleep=fake_sleep, stop_after_ms=1000)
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
        self.assertEqual([e["type"] for e in client.events], ["session_start", "status", "session_end"])
        self.assertEqual(client.events[1]["status"], "busy")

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
        self.assertEqual(doc.play(client, sleep=lambda _: None), len(events))
        start, busy, positive, negative, done, failed, bubble, end = client.events
        self.assertEqual(end, {"type": "session_end", "session": start["session"]})
        self.assertNotIn("companion_handoff", busy)
        self.assertNotIn("tool_kind", busy)
        self.assertNotIn("ok", positive)
        self.assertNotIn("ok", negative)
        for terminal in (done, failed):
            self.assertEqual(terminal, start)
            self.assertEqual(terminal["type"], "session_start")
            self.assertNotIn("status", terminal)
            self.assertNotIn("progress", terminal)
            self.assertIn("Demo", terminal["label"])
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
            doc.play(client, sleep=lambda _: None)
            self.assertEqual(client.events[1]["type"], "interaction")
            self.assertEqual(client.events[1]["target"], {"pid": 77, "hwnd": 42})
            self.assertEqual(target["anchor"], anchor)

    def test_playback_never_addresses_a_live_session_or_an_earlier_run(self) -> None:
        events = [
            {"type": "session_start", "session": "voice", "label": "Lead"},
            {"type": "session_start", "session": "child", "parent": "voice"},
            {"type": "session_end", "session": "voice"},
        ]
        doc = Choreography.from_dict(_doc([{"at_ms": 0, "event": e} for e in events]))
        client = _FakeClient()
        doc.play(client, sleep=lambda _: None)
        doc.play(client, sleep=lambda _: None)
        first, child, end, cleanup, second = client.events[:5]
        self.assertEqual(cleanup, {"type": "session_end", "session": child["session"]})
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


class TestDetachedPlayback(unittest.TestCase):
    def test_reset_reuses_identity_without_rebinding_an_old_target(self):
        for status in ("busy", "capture", "connecting", "search"):
            for outcome in ("idle", "done", "failed"):
                events = [
                    dict(type="session_start", role="model", session="s", parent="p", label="Model",
                         dcc_type="maya", target={"hwnd": 10}, connection_owned=True),
                    dict(type="status", session="s", status=status, progress=0.5, target={"hwnd": 20}),
                    dict(type="express", session="s", gesture="wave"),
                    dict(type="status", session="s", status=outcome, progress=1.0, detail="Result"),
                ]
                doc = Choreography.from_dict(_doc([{"at_ms": 0, "event": e} for e in events]))
                client = _FakeClient()
                self.assertEqual(doc.play(client, sleep=lambda _: None), 4)
                start, work, wave, reset, end = client.events
                # Actor::start(None) resets the existing record, whereas a
                # detached idle status would be refused by accepts_status.
                self.assertEqual(reset, {k: v for k, v in start.items() if k != "target"})
                self.assertEqual(reset["type"], "session_start")
                self.assertEqual(reset["role"], "model")
                self.assertTrue(reset["parent"].endswith(":p"))
                self.assertEqual(work["target"], {"hwnd": 20})
                self.assertEqual(wave["gesture"], "wave")
                self.assertEqual(end, {"type": "session_end", "session": start["session"]})
                self.assertFalse(any("connection_owned" in e for e in client.events))
                self.assertEqual(events[3]["status"], outcome)

    def test_label_and_detail_stay_inside_native_fallback_thresholds(self):
        for name in ("A" * 25, "长" * 80, "🎬" * 80, " Maya.exe ", "tool.exe.exe", "maya.abcd.get_scene_info"):
            events = [
                {"type": "session_start", "label": name},
                {"type": "status", "status": "busy", "detail": name},
                {"type": "orav", "phase": "act", "detail": name},
                {"type": "express", "text": name},
                {"type": "status", "status": "done", "target": {"app": "maya.exe"}},
            ]
            doc = Choreography.from_dict(_doc([
                {"at_ms": 0, "event": dict(e, session="s")} for e in events
            ]))
            client = _FakeClient()
            doc.play(client, sleep=lambda _: None)
            start, busy, act, bubble, reset, _ = client.events
            for event in (start, reset):
                self.assertTrue(event["label"].startswith("Demo"))
                self.assertLessEqual(len(event["label"]), 32)
                self.assertFalse(event["label"].strip().endswith(".exe"))
            for detail in (busy["detail"], act["detail"]):
                self.assertTrue(detail.startswith("Demo"))
                self.assertLessEqual(len(detail), 34)
                self.assertNotIn(".abcd.", detail)
            self.assertTrue(bubble["text"].startswith("Demo"))
            self.assertLessEqual(len(bubble["text"]), 96)
            self.assertEqual(reset["target"], {"app": "maya.exe"})
            self.assertEqual(doc.cues[0].event["label"], name)

    def test_explicit_close_then_reopen_drops_the_old_role_and_parent(self):
        events = [
            dict(type="session_start", session="s", role="model", label="Old", parent="parent"),
            dict(type="session_end", session="s"),
            dict(type="status", session="s", status="done"),
            dict(type="spotlight", active=False),
        ]
        doc = Choreography.from_dict(_doc([{"at_ms": 0, "event": e} for e in events]))
        client = _FakeClient()
        doc.play(client, sleep=lambda _: None)
        start, end, reopened, spotlight, cleanup = client.events
        self.assertEqual(end, cleanup)
        self.assertEqual(reopened, dict(type="session_start", session=start["session"], label="Demo"))
        self.assertEqual(spotlight, events[-1])

    def test_last_frame_uses_absolute_duration_or_bounded_hold_and_stop(self):
        for duration, stop, ttl, expected in (
            (3200, None, None, 1.6), (3200, 800, None, 0.4),
            (None, None, 600, 0.5), (None, None, None, 1.4),
            (None, None, 90000, 7.7), (None, 400, None, 0.2),
        ):
            event = dict(type="express", gesture="sleep", session="s", ttl_ms=ttl)
            doc = Choreography.from_dict(_doc([{"at_ms": 400, "event": event}], duration_ms=duration))
            client = _FakeClient()
            now = [0.0]
            observed = []

            def wait(seconds):
                self.assertGreater(seconds, 0)
                if client.events:
                    self.assertEqual(client.events[-1]["type"], "express")
                now[0] += seconds

            def record(cue, accepted):
                observed.append((cue, accepted, now[0]))

            doc.play(client, speed=2, clock=lambda: now[0], sleep=wait, on_cue=record, stop_after_ms=stop)
            self.assertEqual(observed, [(doc.cues[0], True, 0.2)])
            self.assertAlmostEqual(now[0], expected)
            self.assertEqual(client.events[-1]["type"], "session_end")

    def test_interruption_closes_implicit_actors_without_waiting_or_hiding_error(self):
        doc = Choreography.from_dict(_doc([
            {"at_ms": 0, "event": dict(type="status", session="a", status="busy")},
            {"at_ms": 0, "event": dict(type="express", session="b", gesture="sleep")},
        ]))
        client = _FakeClient()

        def abort(cue, accepted):
            if cue.event["session"] == "b":
                raise RuntimeError("recorder stopped")

        with self.assertRaisesRegex(RuntimeError, "recorder stopped"):
            doc.play(client, on_cue=abort, sleep=lambda _: self.fail("unexpected wait"))
        starts = [e["session"] for e in client.events if e["type"] == "session_start"]
        ends = [e["session"] for e in client.events if e["type"] == "session_end"]
        self.assertEqual(ends, starts[::-1])
        self.assertEqual(len(ends), 2)

    def test_explicit_end_does_not_erase_another_actors_last_frame(self):
        doc = Choreography.from_dict(_doc([
            {"at_ms": 0, "event": dict(type="session_start", session="a")},
            {"at_ms": 0, "event": dict(type="express", session="b", gesture="sleep")},
            {"at_ms": 0, "event": dict(type="session_end", session="a")},
        ]))
        client = _FakeClient()
        waits = []

        def hold(seconds):
            waits.append(seconds)
            self.assertEqual(client.events[-1]["session"], client.events[0]["session"])
            self.assertEqual(client.events[-1]["type"], "session_end")

        self.assertEqual(doc.play(client, clock=lambda: 0.0, sleep=hold), 3)
        self.assertEqual(waits, [0.8])
        self.assertEqual(client.events[-1], dict(type="session_end", session=client.events[1]["session"]))

    def test_cleanup_preserves_wall_clock_stagger_for_a_fast_concurrent_batch(self):
        doc = Choreography.from_dict(
            _doc(
                [
                    {"at_ms": 0, "event": dict(type="session_start", session=str(i))}
                    for i in range(5)
                ],
                duration_ms=100,
            )
        )
        now = [0.0]
        waits = []

        def sleep(seconds):
            waits.append(seconds)
            now[0] += seconds

        doc.play(
            _FakeClient(), speed=4.0, clock=lambda: now[0], sleep=sleep
        )
        self.assertAlmostEqual(now[0], 0.88, places=6)
        self.assertEqual(waits, [0.88])

    def test_repeated_idle_reset_does_not_restart_spawn_stagger_clock(self):
        doc = Choreography.from_dict(_doc([
            {"at_ms": 0, "event": dict(type="session_start", session="a")},
            {"at_ms": 0, "event": dict(type="session_start", session="b")},
            {"at_ms": 100, "event": dict(type="status", session="a", status="done")},
            {"at_ms": 100, "event": dict(type="status", session="b", status="done")},
        ], duration_ms=250))
        now = [0.0]
        doc.play(
            _FakeClient(), clock=lambda: now[0],
            sleep=lambda seconds: now.__setitem__(0, now[0] + seconds),
        )
        self.assertAlmostEqual(now[0], 0.25, places=6)

    def test_cleanup_waits_for_fifo_release_after_an_intermediate_start(self):
        doc = Choreography.from_dict(_doc([
            {"at_ms": 0, "event": dict(type="session_start", session=str(i))}
            for i in range(4)
        ] + [
            {"at_ms": 300, "event": dict(type="session_start", session="late")},
        ], duration_ms=700))
        now = [0.0]
        doc.play(
            _FakeClient(), clock=lambda: now[0],
            sleep=lambda seconds: now.__setitem__(0, now[0] + seconds),
        )
        self.assertAlmostEqual(now[0], 0.88, places=6)

    def test_cleanup_does_not_extend_an_already_satisfied_duration(self):
        doc = Choreography.from_dict(
            _doc(
                [
                    {"at_ms": at, "event": dict(type="session_start", session=str(i))}
                    for i, at in enumerate((0, 5200, 11800))
                ],
                duration_ms=32000,
            )
        )
        now = [0.0]
        doc.play(
            _FakeClient(), speed=4.0, clock=lambda: now[0],
            sleep=lambda seconds: now.__setitem__(0, now[0] + seconds),
        )
        self.assertAlmostEqual(now[0], 8.0, places=6)

    def test_no_unbounded_wait_or_orphan_if_duration_is_excessive(self):
        doc = Choreography.from_dict(_doc([
            {"at_ms": 0, "event": dict(type="express", session="s", gesture="sleep")},
        ], duration_ms=1e100))
        client = _FakeClient()
        with self.assertRaises(ChoreographyError):
            doc.play(client, clock=lambda: 0.0, sleep=lambda _: self.fail("unbounded sleep"))
        self.assertEqual(client.events[-1], dict(type="session_end", session=client.events[0]["session"]))

    def test_backpressure_retries_cleanup_once_without_inflating_cue_count(self):
        doc = Choreography.from_dict(_doc([
            {"at_ms": 0, "event": dict(type="session_start", session=s)} for s in ("a", "b")
        ]))
        client = _CleanupQueue(2, prefill=2)
        with patch("agent_buddy.choreo.time.monotonic", side_effect=lambda: client.now):
            self.assertEqual(doc.play(client, sleep=lambda _: None), 2)
        self.assertEqual(client.waits, [0.25])
        self.assertEqual([e["type"] for e in client.events], ["session_start"] * 2 + ["session_end"] * 2)

    def test_cleanup_drains_repeatedly_without_replaying_successes_or_callbacks(self):
        capacity = BuddyClient._QUEUE_CAPACITY
        names = [str(index) for index in range(2 * capacity + 1)]
        doc = Choreography.from_dict(_doc([
            {"at_ms": 0, "event": dict(type="session_start", session=name)} for name in names
        ]))
        for prefill in (0, capacity):
            client = _CleanupQueue(capacity, prefill)
            seen = []
            with patch("agent_buddy.choreo.time.monotonic", side_effect=lambda: client.now):
                accepted = doc.play(
                    client, clock=lambda: 0, sleep=lambda _: None,
                    on_cue=lambda cue, ok: seen.append((cue.event["session"], ok)),
                )
            self.assertEqual(accepted, len(names))
            self.assertEqual(seen, [(name, True) for name in names])
            starts = [e["session"] for e in client.events if e["type"] == "session_start"]
            ends = [e["session"] for e in client.events if e["type"] == "session_end"]
            self.assertEqual(len(starts), len(names))
            self.assertEqual(ends, starts[::-1])
            self.assertEqual(client.waits, [0.25, 0.1875, 0.125] if prefill else [0.25, 0.1875])

    def test_cleanup_stops_at_deadline_or_after_no_progress(self):
        doc = Choreography.from_dict(_doc([
            {"at_ms": 0, "event": dict(type="session_start", session=name)} for name in ("a", "b", "c")
        ]))
        for capacity, drain_time, waits, attempts in (
            (1, 0.1875, [0.25, 0.0625], 5),
            (1, 0.25, [0.25], 3),
            (0, 0, [0.25], 6),
        ):
            client = _CleanupQueue(capacity, drain_time=drain_time)
            with patch("agent_buddy.choreo.time.monotonic", side_effect=lambda: client.now):
                self.assertEqual(doc.play(client, clock=lambda: 0, sleep=lambda _: None), 3)
            self.assertEqual(client.waits, waits)
            self.assertEqual(client.attempts, attempts)
            self.assertLessEqual(client.now, 0.25)


class _CleanupQueue(_FakeClient):
    """Drain starts immediately, then simulate a bounded queue during cleanup."""

    def __init__(self, capacity, prefill=0, drain_time=0.0625):
        super().__init__()
        self.capacity = capacity
        self.pending = prefill
        self.drain_time = drain_time
        self.now = 0.0
        self.waits = []
        self.attempts = 0

    def emit(self, event):
        if event["type"] == "session_end":
            self.attempts += 1
            if self.pending >= self.capacity:
                return False
            self.pending += 1
        return super().emit(event)

    def flush(self, timeout_s):
        self.waits.append(timeout_s)
        if len(self.waits) > 3:
            raise AssertionError("Unbounded cleanup retry")
        self.now += min(self.drain_time, timeout_s)
        if self.drain_time > timeout_s:
            return False
        self.pending = 0
        return True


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
