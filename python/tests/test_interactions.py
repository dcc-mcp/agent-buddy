"""Comprehensive unit tests for agent_buddy.client (RFC-0002 v2+ Python SDK)."""

from __future__ import annotations

import json
import os
import queue
import sys
import time
import unittest
from pathlib import Path
from typing import Any, Dict, List, Optional
from unittest import mock

# Allow direct execution via `python python/tests/test_client.py`
_PY_ROOT = str(Path(__file__).resolve().parents[1])
if _PY_ROOT not in sys.path:
    sys.path.insert(0, _PY_ROOT)

import agent_buddy  # noqa: E402
from agent_buddy.client import (  # noqa: E402
    BuddyClient,
    BuddyRole,
    BuddyStatus,
    BuddyToolKind,
    CoordSpace,
    ENV_DISABLE,
    ENV_ENDPOINT,
    InteractionPhase,
    OravPhase,
    PROTOCOL_VERSION,
    ScreenPoint,
    ScreenRect,
    TargetRef,
    WorkerSpec,
    _BaseTransport,
    make_interaction_gizmo_transform,
    make_interaction_marquee_select,
    make_interaction_relay,
    resolve_endpoint,
)


class MockTransport(_BaseTransport):
    """In-memory mock IPC transport capturing exact JSONL frames."""

    def __init__(self, replies: Optional[List[str]] = None) -> None:
        self.frames: List[str] = []
        self._replies = list(replies or [])
        self.closed = False

    def write_frame(self, jsonl: str) -> None:
        self.frames.append(jsonl)

    def read_line_timeout(self, timeout_s: float) -> Optional[str]:
        if not self._replies:
            return None
        return self._replies.pop(0)

    def close(self) -> None:
        self.closed = True


def _make_mock_client() -> tuple[BuddyClient, MockTransport, MockTransport]:
    emit_t = MockTransport()
    sync_t = MockTransport()
    client = BuddyClient(
        endpoint="mock://agent-buddy-v2",
        emit_transport=emit_t,
        sync_transport=sync_t,
    )
    return client, emit_t, sync_t


def _drain_frames(client: BuddyClient, emit_t: MockTransport, expected: int) -> List[Dict[str, Any]]:
    deadline = time.monotonic() + 2.0
    while len(emit_t.frames) < expected and time.monotonic() < deadline:
        time.sleep(0.005)
    client.flush(timeout_s=1.0)
    parsed: List[Dict[str, Any]] = []
    for raw in emit_t.frames:
        assert raw.endswith("\n"), f"Frame missing trailing newline: {raw!r}"
        obj = json.loads(raw)
        assert obj["cmd"] == "emit"
        assert obj["protocol_version"] == PROTOCOL_VERSION
        parsed.append(obj)
    return parsed


class TestWireSchemaAndTargetRef(unittest.TestCase):
    def tearDown(self) -> None:
        agent_buddy.reset_client()

    def test_target_ref_coord_space_and_anchor_roundtrip(self) -> None:
        for cs in (
            CoordSpace.SCREEN_PHYSICAL,
            CoordSpace.SCREEN_LOGICAL,
            CoordSpace.WINDOW_NORMALIZED,
        ):
            tgt = TargetRef(
                pid=42,
                hwnd=0xBEEF,
                app="blender",
                rect=ScreenRect(10, 20, 300, 200),
                element_ref="viewport",
                label="Hero Mesh",
                coord_space=cs,
                anchor="mesh_bbox",
            )
            d = tgt.to_dict()
            self.assertEqual(d["coord_space"], cs.value)
            self.assertEqual(d["anchor"], "mesh_bbox")
            rebuilt = TargetRef.from_dict(d)
            self.assertEqual(rebuilt.coord_space, cs)
            self.assertEqual(rebuilt.anchor, "mesh_bbox")
            self.assertEqual(rebuilt, tgt)

        minimal = TargetRef(app="maya").to_dict()
        self.assertNotIn("coord_space", minimal)
        self.assertNotIn("anchor", minimal)

    def test_new_interaction_kind_factories(self) -> None:
        gizmo = make_interaction_gizmo_transform("rotate", "Y", "旋转 Y +180°")
        self.assertEqual(
            gizmo,
            {
                "kind": "gizmo_transform",
                "mode": "rotate",
                "axis": "Y",
                "delta": "旋转 Y +180°",
            },
        )
        marquee = make_interaction_marquee_select("lasso")
        self.assertEqual(
            marquee,
            {
                "kind": "marquee_select",
                "shape": "lasso",
            },
        )
        relay = make_interaction_relay("blender", "maya", "pbr_mesh")
        self.assertEqual(
            relay,
            {
                "kind": "relay",
                "from_app": "blender",
                "to_app": "maya",
                "asset_kind": "pbr_mesh",
            },
        )

    def test_endpoint_resolution_and_env_override(self) -> None:
        saved_ep = os.environ.get(ENV_ENDPOINT)
        try:
            os.environ[ENV_ENDPOINT] = r"\\.\pipe\custom-buddy-test"
            self.assertEqual(resolve_endpoint(), r"\\.\pipe\custom-buddy-test")

            os.environ.pop(ENV_ENDPOINT, None)
            with mock.patch("agent_buddy.client.sys.platform", "linux"):
                os.environ[ENV_ENDPOINT] = "~/.dcc-mcp/buddy.sock"
                resolved = resolve_endpoint()
                self.assertTrue(resolved.endswith(".sock"))
                self.assertFalse(resolved.startswith("~"))
        finally:
            if saved_ep is None:
                os.environ.pop(ENV_ENDPOINT, None)
            else:
                os.environ[ENV_ENDPOINT] = saved_ep


class TestScopedReadback(unittest.TestCase):
    def setUp(self) -> None:
        # Exercise the actual JSONL encoder with a local queue and no IPC worker.
        self.client = BuddyClient.noop()
        self.client._connected = True
        self.client._queue = queue.Queue()
        self.host = {"pid": 33, "hwnd": 44, "process_start_ns": 123456}
        self.delegated = dict(self.host, worker_pid=88, worker_start_ns=101)

    def frames(self):
        result = []
        while not self.client._queue.empty():
            result.append(json.loads(self.client._queue.get_nowait()))
        return result

    def statuses(self):
        return [f["event"]["status"] for f in self.frames() if f["event"]["type"] == "status"]

    def assertNoSuccess(self):
        for frame in self.frames():
            event = frame["event"]
            self.assertNotEqual(event.get("status"), "done")
            self.assertFalse(event.get("phase") == "verify" and event.get("ok") is True)

    def test_incomplete_and_malformed_targets_fail_closed_on_both_sides(self):
        targets = [None, {}, {"pid": 33}, {"hwnd": 44}, {"pid": 33, "hwnd": 44},
                   dict(self.host, window_id=999), dict(self.host, worker_pid=88),
                   dict(self.host, worker_start_ns=123), dict(self.host, worker_pid=33, worker_start_ns=456)]
        for field, bits in (("pid", 32), ("hwnd", 64), ("process_start_ns", 64)):
            for invalid in (True, 0, -1, 1.0, "33", None, 1 << bits):
                targets.append(dict(self.host, **{field: invalid}))
        for target in targets:
            for initial, observed in ((target, target), (self.host, target), (target, self.host)):
                with self.subTest(initial=initial, observed=observed):
                    with self.client.session("voice", target=initial) as job:
                        job.busy(tool_kind=BuddyToolKind.CUA)
                        self.assertFalse(job.orav("verify", ok=True, target=observed))
                        self.assertFalse(job.done())
                    self.assertNoSuccess()

    def test_dropped_start_or_activity_cannot_be_repaired_by_progress(self):
        for method in ("session_start", "emit_status", "emit_interaction"):
            with mock.patch.object(self.client, method, return_value=False):
                with self.client.session("voice", target=self.delegated) as job:
                    if method == "emit_interaction":
                        self.assertFalse(job.interaction({"kind": "click", "button": "left"}))
                    else:
                        job.handoff(BuddyToolKind.CUA)
                    job.busy(tool_kind=BuddyToolKind.CUA)
                    self.assertFalse(job.orav("verify", ok=True, target=dict(self.delegated)))
                    self.assertFalse(job.done())
            self.assertNoSuccess()
        with self.client.session("voice", target=self.delegated) as job:
            self.assertFalse(job.handoff(None))
            self.assertFalse(job.orav("verify", ok=True, target=dict(self.delegated)))
        self.assertNoSuccess()

    def test_handoff_needs_a_worker_but_in_process_work_can_bind_the_host(self):
        with self.client.session("voice", target=self.host) as job:
            self.assertTrue(job.handoff(BuddyToolKind.CUA))
            self.assertFalse(job.orav("verify", ok=True, target=dict(self.host)))
        self.assertNoSuccess()
        with self.client.session("voice", target=self.host) as job:
            self.assertTrue(job.busy(tool_kind=BuddyToolKind.MCP))
            self.assertTrue(job.orav("verify", ok=True, target=dict(self.host)))
        self.assertEqual(self.statuses(), ["busy", "done"])

    def test_process_incarnation_is_pinned_across_progress_and_readback(self):
        host = dict(self.delegated, app="maya", element_ref="control-1")
        for update in ({"pid": 34}, {"hwnd": 55}, {"process_start_ns": 456},
                       {"worker_pid": 89}, {"worker_start_ns": 102}, {"app": "blender"},
                       {"element_ref": "control-2"}, {"worker_pid": None, "worker_start_ns": None}):
            other = dict(host, **update)
            for refresh in (False, True):
                with self.subTest(update=update, refresh=refresh):
                    with self.client.session("voice", target=host) as job:
                        job.handoff(BuddyToolKind.MCP)
                        if refresh:
                            job.busy(target=other, tool_kind=BuddyToolKind.MCP)
                        self.assertFalse(job.orav("verify", ok=True, target=other))
                    self.assertNoSuccess()

    def test_manual_completion_cannot_override_a_conflicting_or_missing_receipt(self):
        for outcome in (False, None):
            with self.client.session("voice", target=self.delegated) as job:
                job.handoff(BuddyToolKind.CUA)
                job.orav("verify", ok=outcome, target=dict(self.delegated))
                self.assertFalse(job.done())
                self.assertFalse(job.status("done", progress=1.0))
            self.assertNoSuccess()
        for fields in ({"target": {}}, {"target": dict(self.delegated, hwnd=55)},
                       {"target": dict(self.delegated, process_start_ns=999)}, {"progress": 0.5}):
            with self.client.session("voice", target=self.delegated) as job:
                job.handoff(BuddyToolKind.CUA)
                self.assertTrue(job.orav("verify", ok=True, target=dict(self.delegated)))
                self.assertFalse(job.status("done", **fields))
            self.assertNoSuccess()

    def test_late_conflicts_discard_both_success_indicators(self):
        for changed in ("work", "observation", "completion", "failure", "exception"):
            host, observed, terminal = (dict(self.delegated) for _ in range(3))
            try:
                with self.client.session("voice", target=host) as job:
                    job.handoff(BuddyToolKind.CUA)
                    self.assertTrue(job.orav("verify", ok=True, target=observed))
                    self.assertTrue(job.done(target=terminal))
                    if changed == "exception":
                        raise RuntimeError("synthetic failure")
                    if changed == "failure":
                        job.fail()
                    else:
                        refs = {"work": host, "observation": observed, "completion": terminal}
                        refs[changed]["process_start_ns"] += 1
            except RuntimeError:
                self.assertEqual(changed, "exception")
            self.assertNoSuccess()

    def test_fresh_consistent_worker_and_window_produce_one_success_pair(self):
        host = dict(self.host, worker_pid=88, worker_start_ns=101)
        observed = dict(host, window_id=host["hwnd"])
        del observed["hwnd"]
        with self.client.session("voice", target=TargetRef(**host)) as job:
            job.handoff(BuddyToolKind.MCP)
            self.assertTrue(job.orav("verify", ok=True, target=observed))
            self.assertTrue(job.done(target=host))
        events = [frame["event"] for frame in self.frames()]
        self.assertEqual([e["type"] for e in events], ["session_start", "status", "orav", "status", "session_end"])
        self.assertIs(events[2]["ok"], True)
        self.assertEqual(events[3]["status"], "done")
        for event in events[:-1]:
            self.assertEqual(event["target"], {"pid": 33, "hwnd": 44})

    def test_handoff_is_busy_only_and_never_implies_completion(self):
        for kind in BuddyToolKind:
            with self.subTest(kind=kind), self.client.session("voice") as job:
                self.assertTrue(job.handoff(kind, progress=0.25))
            start, handoff, end = self.frames()
            self.assertEqual(start["event"]["type"], "session_start")
            self.assertEqual(handoff, {
                "cmd": "emit", "protocol_version": 2, "tool_kind": kind.value,
                "companion_handoff": True,
                "event": {"type": "status", "session": "voice", "status": "busy", "progress": 0.25},
            })
            self.assertEqual(end["event"]["type"], "session_end")

    def test_invalid_handoff_never_becomes_an_ordinary_success(self):
        for kind in (None, "mcp", "unknown"):
            with self.client.session("voice") as job:
                self.assertFalse(job.handoff(kind))
            self.assertEqual(self.statuses(), [])
        self.assertFalse(self.client.session(" ").handoff(BuddyToolKind.MCP))
        self.assertEqual(self.frames(), [])

    def test_status_and_visual_actions_are_not_readback(self):
        for action in (
            lambda job: job.busy(tool_kind=BuddyToolKind.CUA),
            lambda job: job.search(tool_kind=BuddyToolKind.MCP),
            lambda job: job.interaction({"kind": "click", "button": "left"}, phase="end"),
            lambda job: job.type_field((0, 0, 30, 20), 3, phase="cancel"),
            lambda job: job.orav("act", ok=True),
            lambda job: job.orav("verify"),
        ):
            with self.client.session("voice") as job:
                self.assertTrue(action(job))
            self.assertNotIn("done", self.statuses())

    def test_reserved_handoff_flag_requires_explicit_tool_and_busy(self):
        for status, kind, claim in (("busy", None, True), ("search", BuddyToolKind.MCP, True),
                                    ("busy", BuddyToolKind.CUA, "true"), ("done", BuddyToolKind.CUA, True)):
            self.assertFalse(self.client.emit_status("voice", status, tool_kind=kind, companion_handoff=claim))
        self.assertEqual(self.frames(), [])
        self.assertTrue(self.client.emit_status("voice", "busy", tool_kind=BuddyToolKind.CUA))
        self.assertNotIn("companion_handoff", self.frames()[0])

    def test_newer_pending_or_dropped_check_revokes_previous_success(self):
        with self.client.session("voice", target=self.host) as job:
            self.assertTrue(job.orav("verify", ok=True, target=dict(self.host)))
            job.orav("verify")
        self.assertEqual(self.statuses(), [])
        with mock.patch.object(self.client, "emit_orav", return_value=False) as rejected:
            with self.client.session("voice", target=self.host) as job:
                self.assertTrue(job.orav("verify", ok=True, target=dict(self.host)))
            rejected.assert_called_once()
        self.assertEqual(self.statuses(), [])

    def test_only_boolean_verification_can_report_an_outcome(self):
        for value in ("false", "true", 1, 0, [], {}):
            with self.subTest(value=value), self.client.session("voice") as job:
                self.assertFalse(job.orav("verify", ok=value))
            self.assertEqual([f["event"]["type"] for f in self.frames()], ["session_start", "session_end"])
        for value, status in ((True, "done"), (False, "failed")):
            with self.client.session("voice", done_detail="verified", target=self.host) as job:
                self.assertTrue(job.orav(OravPhase.VERIFY, ok=value, target=dict(self.host)))
            events = [f["event"] for f in self.frames()]
            self.assertIs(events[1]["ok"], value)
            self.assertEqual(events[2]["status"], status)
            self.assertEqual(events[2].get("detail"), "verified" if value else None)
            self.assertEqual(events[3]["type"], "session_end")

    def test_receipt_expires_on_new_work_and_session_reuse(self):
        task = self.client.session("voice", target=self.host)
        with task:
            self.assertTrue(task.orav("verify", ok=True, target=dict(self.host)))
            task.busy()
        self.assertEqual(self.statuses(), ["busy"])
        with task:
            self.assertTrue(task.orav("verify", ok=True, target=dict(self.host)))
            task.interaction({"kind": "type", "text_len": 0}, phase="begin")
        self.assertEqual(self.statuses(), [])
        with task:
            task.orav("verify", ok=False)
            task.orav("act")
            self.assertTrue(task.orav("verify", ok=True, target=dict(self.host)))
        self.assertEqual(self.statuses(), ["done"])
        with task:
            task.handoff(BuddyToolKind.MCP)
        self.assertEqual(self.statuses(), ["busy"])

    def test_wrong_window_cannot_verify_work_or_rebind_its_result(self):
        host = TargetRef(**self.delegated)
        other = TargetRef(pid=33, hwnd=55, process_start_ns=123456)
        with self.client.session("voice", target=host) as job:
            job.handoff(BuddyToolKind.CUA)
            self.assertFalse(job.orav("verify", ok=True, target=other))
            self.assertFalse(job.orav("verify", ok=True, target=TargetRef(pid=77, hwnd=44)))
            self.assertFalse(job.orav("verify", ok=True, target=TargetRef(pid=33)))
        self.assertEqual([f["event"]["type"] for f in self.frames()],
                         ["session_start", "status", "session_end"])
        with self.client.session("voice", target=host) as job:
            job.busy(tool_kind=BuddyToolKind.CUA, target=other)
            self.assertFalse(job.orav("verify", ok=True))
            self.assertTrue(job.orav("verify", ok=True, target=other))
        result = self.frames()[-2]["event"]
        self.assertEqual(result["status"], "done")
        self.assertEqual(result["target"], other.to_dict())

    def test_visual_helpers_do_not_attest_host_input(self):
        target = {"pid": 77, "hwnd": 42, "anchor": "delivered.key.tap:w"}
        with self.client.session("voice") as job:
            job.type_field((0, 0, 30, 20), 0, phase="end", target=target)
            job.select_object((0, 0, 30, 20), target=target, anchor="delivered.mouse.tap:left")
            job.select_object((0, 0, 30, 20), target=target, anchor="mesh_bbox")
        events = [f["event"] for f in self.frames() if f["event"]["type"] == "interaction"]
        self.assertEqual([e["target"].get("anchor") for e in events],
                         [None, None, None, "mesh_bbox", "mesh_bbox"])
        self.assertEqual(target["anchor"], "delivered.key.tap:w")

    def test_plain_scope_and_explicit_terminals_remain_compatible(self):
        with self.client.session("ordinary") as job:
            job.busy()
        self.assertEqual(self.statuses(), ["busy", "done"])
        with self.client.session("voice", target=self.host) as job:
            self.assertTrue(job.orav("verify", ok=True, target=dict(self.host)))
            job.fail()
        self.assertEqual(self.statuses(), ["failed"])
        with self.client.session("voice", end_on_exit=False) as job:
            job.orav("verify")
        self.assertEqual([f["event"]["type"] for f in self.frames()], ["session_start", "orav"])

    def test_dropped_verify_fails_closed_and_keeps_negative_verdict(self):
        with self.client.session("voice", target=self.host) as job:
            job.busy(tool_kind=BuddyToolKind.CUA)
            with mock.patch.object(self.client, "emit_orav", return_value=False):
                self.assertFalse(job.orav("verify", ok=False, target=dict(self.host)))
            # Cannot overwrite a negative readback without new work, and exit emits failed.
            self.assertFalse(job.orav("verify", ok=True, target=dict(self.host)))
        self.assertEqual(self.statuses(), ["busy", "failed"])

        with self.client.session("voice", target=self.host) as job:
            job.busy(tool_kind=BuddyToolKind.CUA)
            with mock.patch.object(self.client, "emit_orav", return_value=False):
                self.assertFalse(job.orav("verify"))
            self.assertFalse(job.orav("verify", ok=True, target=dict(self.host)))
        self.assertEqual(self.statuses(), ["busy"])

        for bad_ok in (0, [], "false"):
            with self.subTest(bad_ok=bad_ok), self.client.session("voice", target=self.host) as job:
                job.busy(tool_kind=BuddyToolKind.CUA)
                self.assertFalse(job.orav("verify", ok=bad_ok, target=dict(self.host)))
            self.assertEqual(self.statuses(), ["busy"])

    def test_done_outside_context_manager_and_dropped_publish(self):
        job = self.client.session("voice", target=self.host)
        self.assertTrue(job.orav("verify", ok=True, target=dict(self.host)))
        with mock.patch.object(self.client, "emit_orav", return_value=False):
            self.assertFalse(job.done())
        # Retry after reconnect cannot publish the stale verification.
        self.assertFalse(job.done())
        self.assertNoSuccess()

        job2 = self.client.session("voice-ok", target=self.host)
        self.assertTrue(job2.orav("verify", ok=True, target=dict(self.host)))
        self.assertTrue(job2.done())
        self.assertFalse(job2.done())
        events = [f["event"] for f in self.frames()]
        self.assertEqual([e["type"] for e in events], ["orav", "status"])
        self.assertIs(events[0]["ok"], True)
        self.assertEqual(events[1]["status"], "done")

    def test_first_operation_binding_and_override_persist_across_omitted_targets(self):
        other = {"pid": 33, "hwnd": 55, "process_start_ns": 123456, "worker_pid": 99, "worker_start_ns": 202}
        # Untargeted session bound by first operation keeps target across progress updates.
        with self.client.session("voice") as job:
            self.assertTrue(job.busy(target=self.host, tool_kind=BuddyToolKind.CUA))
            self.assertTrue(job.busy(progress=0.5, tool_kind=BuddyToolKind.CUA))
            self.assertTrue(job.orav("act"))
            self.assertFalse(job.orav("verify", ok=True))
            self.assertTrue(job.orav("verify", ok=True, target=dict(self.host)))
        events = [f["event"] for f in self.frames()]
        self.assertEqual(
            [(e["type"], e.get("status") or e.get("phase")) for e in events],
            [("session_start", None), ("status", "busy"), ("status", "busy"),
             ("orav", "act"), ("orav", "verify"), ("status", "done"), ("session_end", None)],
        )
        for event in events[1:-1]:
            self.assertEqual(event["target"], {"pid": 33, "hwnd": 44})

        # Targeted session overridden by first operation uses the new target consistently.
        with self.client.session("voice", target=self.delegated) as job:
            self.assertTrue(job.busy(target=other, tool_kind=BuddyToolKind.CUA))
            self.assertTrue(job.busy(progress=0.5, tool_kind=BuddyToolKind.CUA))
            self.assertTrue(job.handoff(BuddyToolKind.CUA, progress=0.75))
            self.assertTrue(job.orav("verify", ok=False))
        events = [f["event"] for f in self.frames()]
        self.assertEqual(
            [(e["type"], e.get("status") or e.get("phase")) for e in events],
            [("session_start", None), ("status", "busy"), ("status", "busy"),
             ("status", "busy"), ("orav", "verify"), ("status", "failed"), ("session_end", None)],
        )
        for event in events[1:-1]:
            self.assertEqual(event["target"], {"pid": 33, "hwnd": 55})

        # Explicit target switch after first operation still fails closed.
        with self.client.session("voice", target=self.delegated) as job:
            self.assertTrue(job.busy(target=other, tool_kind=BuddyToolKind.CUA))
            self.assertTrue(job.busy(target=self.delegated, tool_kind=BuddyToolKind.CUA))
            self.assertFalse(job.orav("verify", ok=True, target=dict(self.delegated)))
            self.assertFalse(job.orav("verify", ok=True, target=dict(other)))
        self.assertNoSuccess()


class TestSessionContextManagerAndDispatch(unittest.TestCase):
    def test_session_normal_lifecycle(self) -> None:
        client, emit_t, _ = _make_mock_client()
        try:
            tgt = TargetRef(pid=77, hwnd=101, app="blender", coord_space="screen_physical",
                            process_start_ns=123456)
            with client.session(
                "s1",
                role="model",
                label="Blender",
                dcc_type="blender",
                target=tgt,
                done_detail="Mesh ready",
            ) as s:
                s.busy("Sculpting chassis", progress=0.5)
                s.orav(OravPhase.VERIFY, ok=True, detail="Watertight",
                       target=TargetRef(pid=77, hwnd=101, app="blender", process_start_ns=123456))

            frames = _drain_frames(client, emit_t, 5)
            events = [f["event"] for f in frames]
            self.assertEqual(
                [e["type"] for e in events],
                ["session_start", "status", "orav", "status", "session_end"],
            )
            self.assertEqual(events[0]["session"], "s1")
            self.assertEqual(events[0]["role"], "model")
            self.assertEqual(events[0]["label"], "Blender")
            self.assertEqual(events[0]["target"]["coord_space"], "screen_physical")

            self.assertEqual(events[1]["status"], "busy")
            self.assertEqual(events[1]["progress"], 0.5)

            self.assertEqual(events[3]["status"], "done")
            self.assertEqual(events[3]["detail"], "Mesh ready")
            self.assertEqual(events[3]["progress"], 1.0)
            self.assertEqual(events[4]["session"], "s1")
        finally:
            client.close()

    def test_session_exception_path_emits_failed_and_reraises(self) -> None:
        client, emit_t, _ = _make_mock_client()
        try:
            with self.assertRaisesRegex(RuntimeError, "mesh export crashed"):
                with client.session("s-err", role=BuddyRole.LOOKDEV, label="Maya") as s:
                    s.busy("Exporting FBX")
                    raise RuntimeError("mesh export crashed")

            frames = _drain_frames(client, emit_t, 4)
            events = [f["event"] for f in frames]
            self.assertEqual(
                [e["type"] for e in events],
                ["session_start", "status", "status", "session_end"],
            )
            self.assertEqual(events[2]["status"], "failed")
            self.assertEqual(events[2]["detail"], "RuntimeError")
            self.assertNotIn("mesh export crashed", str(events))
        finally:
            client.close()

    def test_session_explicit_fail_not_overwritten_by_done(self) -> None:
        client, emit_t, _ = _make_mock_client()
        try:
            with client.session("s-manual", role="rig", label="Rig") as s:
                s.fail("Missing skeleton root")

            frames = _drain_frames(client, emit_t, 3)
            events = [f["event"] for f in frames]
            self.assertEqual([e["type"] for e in events], ["session_start", "status", "session_end"])
            self.assertEqual(events[1]["status"], "failed")
            self.assertEqual(events[1]["detail"], "Missing skeleton root")
        finally:
            client.close()

    def test_dispatch_spawns_workers_with_parent_and_metadata(self) -> None:
        client, emit_t, _ = _make_mock_client()
        try:
            ids = client.dispatch(
                "lead-0",
                workers=[
                    {
                        "session": "w-blender",
                        "role": "model",
                        "label": "Blender",
                        "dcc_type": "blender",
                        "target": TargetRef(hwnd=1, app="blender"),
                    },
                    WorkerSpec(
                        session="w-maya",
                        role=BuddyRole.LOOKDEV,
                        label="Maya",
                        dcc_type="maya",
                        target=TargetRef(hwnd=2, app="maya"),
                        status=BuddyStatus.CONNECTING,
                        detail="Syncing PBR",
                    ),
                ],
                stagger_s=0.0,
            )
            self.assertEqual(ids, ["w-blender", "w-maya"])
            frames = _drain_frames(client, emit_t, 3)
            events = [f["event"] for f in frames]
            self.assertEqual(events[0]["type"], "session_start")
            self.assertEqual(events[0]["parent"], "lead-0")
            self.assertEqual(events[0]["role"], "model")
            self.assertEqual(events[1]["type"], "session_start")
            self.assertEqual(events[1]["parent"], "lead-0")
            self.assertEqual(events[1]["role"], "lookdev")
            self.assertEqual(events[2]["type"], "status")
            self.assertEqual(events[2]["status"], "connecting")
        finally:
            client.close()


class TestHighLevelInteractionApis(unittest.TestCase):
    def test_all_high_level_visual_interactions_wire_payloads(self) -> None:
        client, emit_t, _ = _make_mock_client()
        try:
            tgt = TargetRef(hwnd=0x44, app="blender")

            # 1. select_object -> 2 frames (begin + end)
            self.assertTrue(
                client.select_object(
                    "s1",
                    tgt,
                    (100, 200, 320, 240),
                    label="Mecha Core",
                    coord_space="screen_physical",
                    anchor="mesh_bbox",
                )
            )
            # 2. transform_gizmo -> 2 frames (begin + end)
            self.assertTrue(
                client.transform_gizmo(
                    "s1",
                    tgt,
                    mode="rotate",
                    axis="Y",
                    delta="旋转 Y +180°",
                    rect=ScreenRect(100, 200, 320, 240),
                    hold_s=0.0,
                )
            )
            # 3. wire_nodes (steps=2 -> 3 frames: begin, update, end)
            self.assertTrue(
                client.wire_nodes(
                    "s1",
                    tgt,
                    (10, 20),
                    (110, 220),
                    label="Wire RBD Solver",
                    steps=2,
                    duration_s=0.0,
                )
            )
            # 4. scrub_timeline (steps=2 -> 3 frames: begin, update, end) + on_step callback
            scrub_values: List[float] = []
            self.assertTrue(
                client.scrub_timeline(
                    "s1",
                    tgt,
                    (50, 900, 800, 24),
                    1.0,
                    60.0,
                    label="RBD Fall",
                    steps=2,
                    on_step=scrub_values.append,
                )
            )
            self.assertEqual(scrub_values, [1.0, 30.5, 60.0])

            # 5. orbit_camera (steps=2 -> 3 frames: begin, update, end)
            self.assertTrue(
                client.orbit_camera(
                    "s1",
                    tgt,
                    ScreenPoint(400, 300),
                    ScreenPoint(620, 340),
                    label="Orbit 38deg",
                    steps=2,
                )
            )
            # 6. marquee_select -> 2 frames (begin + end)
            self.assertTrue(
                client.marquee_select(
                    "s1",
                    tgt,
                    (120, 140, 260, 180),
                    shape="box",
                    label="Box Select",
                )
            )
            # 7. type_field -> 1 frame (explicit phase=update)
            self.assertTrue(
                client.type_field(
                    "s1",
                    tgt,
                    (20, 30, 400, 40),
                    16,
                    label="Ctrl+S",
                    phase=InteractionPhase.UPDATE,
                )
            )
            # 8. relay_asset -> 2 frames (begin + end)
            self.assertTrue(
                client.relay_asset(
                    "s1",
                    tgt,
                    from_app="houdini",
                    to_app="unreal",
                    asset_kind="alembic_rbd",
                    label="Houdini -> UE5.7",
                )
            )

            expected_total = 2 + 2 + 3 + 3 + 3 + 2 + 1 + 2
            frames = _drain_frames(client, emit_t, expected_total)
            events = [f["event"] for f in frames]
            self.assertEqual(len(events), expected_total)

            # Verify select_object
            self.assertEqual(events[0]["kind"], {"kind": "click", "button": "left"})
            self.assertEqual(events[0]["phase"], "begin")
            self.assertEqual(events[0]["target"]["coord_space"], "screen_physical")
            self.assertEqual(events[0]["target"]["anchor"], "mesh_bbox")
            self.assertEqual(events[0]["target"]["rect"], {"x": 100.0, "y": 200.0, "width": 320.0, "height": 240.0})
            self.assertEqual(events[1]["phase"], "end")

            # Verify transform_gizmo
            self.assertEqual(
                events[2]["kind"],
                {"kind": "gizmo_transform", "mode": "rotate", "axis": "Y", "delta": "旋转 Y +180°"},
            )
            self.assertEqual(events[2]["phase"], "begin")
            self.assertEqual(events[3]["phase"], "end")

            # Verify wire_nodes
            self.assertEqual(events[4]["kind"]["kind"], "drag")
            self.assertEqual([events[4]["phase"], events[5]["phase"], events[6]["phase"]], ["begin", "update", "end"])
            self.assertEqual(events[6]["kind"]["to"], {"x": 110.0, "y": 220.0})

            # Verify scrub_timeline
            self.assertEqual(events[7]["kind"], {"kind": "scrub", "value": 1.0})
            self.assertEqual(events[8]["kind"], {"kind": "scrub", "value": 30.5})
            self.assertEqual(events[9]["kind"], {"kind": "scrub", "value": 60.0})
            self.assertEqual([events[7]["phase"], events[8]["phase"], events[9]["phase"]], ["begin", "update", "end"])

            # Verify orbit_camera
            self.assertEqual(events[10]["kind"]["kind"], "drag")
            self.assertEqual(events[10]["target"]["label"], "Orbit 38deg")
            self.assertEqual(events[12]["kind"]["to"], {"x": 620.0, "y": 340.0})

            # Verify marquee_select
            self.assertEqual(events[13]["kind"]["kind"], "marquee_select")
            self.assertEqual(events[13]["kind"]["shape"], "box")
            self.assertEqual(events[13]["phase"], "begin")
            self.assertEqual(events[14]["phase"], "end")

            # Verify type_field
            self.assertEqual(events[15]["kind"], {"kind": "type", "text_len": 16})
            self.assertEqual(events[15]["phase"], "update")
            self.assertEqual(events[15]["target"]["label"], "Ctrl+S")

            # Verify relay_asset
            self.assertEqual(
                events[16]["kind"],
                {
                    "kind": "relay",
                    "from_app": "houdini",
                    "to_app": "unreal",
                    "asset_kind": "alembic_rbd",
                },
            )
            self.assertEqual(events[16]["phase"], "begin")
            self.assertEqual(events[17]["phase"], "end")
        finally:
            client.close()


class TestHeadlessNoopBehavior(unittest.TestCase):
    def test_noop_and_disabled_connect_are_instant_and_safe(self) -> None:
        client = BuddyClient.noop()
        self.assertFalse(client.is_connected)
        self.assertEqual(client.dispatch("lead", [{"session": "w1"}], stagger_s=5.0), ["w1"])

        steps_seen: List[float] = []
        with client.session("headless-s1", role="anim", label="Headless") as s:
            self.assertFalse(s.select_object((0, 0, 10, 10)))
            self.assertFalse(s.transform_gizmo(hold_s=0.0))
            self.assertFalse(s.wire_nodes((0, 0), (10, 10)))
            self.assertFalse(
                s.scrub_timeline((0, 0, 100, 10), 0.0, 10.0, steps=2, on_step=steps_seen.append)
            )
            self.assertFalse(s.orbit_camera((0, 0), (10, 10)))
            self.assertFalse(s.marquee_select((0, 0, 10, 10)))
            self.assertFalse(s.type_field((0, 0, 10, 10), 5))
            self.assertFalse(s.relay_asset("blender", "maya"))

        # Even headless, scrub_timeline still drives the DCC on_step callback!
        self.assertEqual(steps_seen, [0.0, 5.0, 10.0])

        saved = os.environ.get(ENV_DISABLE)
        try:
            os.environ[ENV_DISABLE] = "1"
            disabled = BuddyClient.connect()
            self.assertFalse(disabled.is_connected)
            with self.assertRaises(OSError):
                BuddyClient.connect(strict=True)
        finally:
            if saved is None:
                os.environ.pop(ENV_DISABLE, None)
            else:
                os.environ[ENV_DISABLE] = saved

    def test_connect_missing_endpoint_falls_back_to_noop(self) -> None:
        missing = (
            r"\\.\pipe\agent-buddy-definitely-missing-sdk-test"
            if sys.platform == "win32"
            else "/tmp/agent-buddy-definitely-missing-sdk-test.sock"
        )
        client = BuddyClient.connect(missing)
        self.assertFalse(client.is_connected)
        client.close()


if __name__ == "__main__":
    unittest.main()
