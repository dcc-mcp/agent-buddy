"""Unit tests for the zero-dependency Python agent_buddy thin client (v2)."""

from __future__ import annotations

import json
import os
import sys
import time
import unittest
from pathlib import Path
from typing import List, Optional

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import agent_buddy  # noqa: E402
from agent_buddy import (  # noqa: E402
    BuddyClient,
    BuddyRole,
    BuddyStatus,
    DEFAULT_ENDPOINT,
    DaemonSnapshot,
    ENV_DISABLE,
    InteractionPhase,
    OravPhase,
    PROTOCOL_VERSION,
    PongAck,
    QuerySnapshotAck,
    ScreenPoint,
    ScreenRect,
    TargetRef,
    YieldOverlayAck,
    _BaseTransport,
    make_interaction_click,
    make_interaction_drag,
    make_interaction_long_press,
    make_interaction_scrub,
    make_interaction_type,
)


class _MockTransport(_BaseTransport):
    def __init__(self, replies: Optional[List[str]] = None) -> None:
        self.frames: List[str] = []
        self._replies = list(replies or [])

    def write_frame(self, jsonl: str) -> None:
        self.frames.append(jsonl)

    def read_line_timeout(self, timeout_s: float) -> Optional[str]:
        if not self._replies:
            return None
        return self._replies.pop(0)


class TestBuddyClientV2(unittest.TestCase):
    def test_dispatched_children_keep_distinct_stable_identities(self):
        parent = BuddyClient.noop().session("director", target=TargetRef(pid=123, hwnd=42))
        material = parent.child(BuddyRole.LOOKDEV, label="Lookdev")
        other = parent.child(BuddyRole.LOOKDEV)
        camera = parent.child("anim", session_id="camera-worker", label="Camera")
        self.assertNotEqual(material.session_id, other.session_id)
        self.assertEqual(material.mcp_metadata()["agent_context"]["session_id"], material.session_id)
        self.assertEqual(material.worker_environment({})["DCC_MCP_AGENT_SESSION_ID"], material.session_id)
        self.assertEqual(camera.mcp_metadata(), {"agent_context": {
            "session_id": "camera-worker", "parent_session_id": "director",
            "role": "anim", "label": "Camera",
        }})
        self.assertEqual(camera.child("param").parent, "camera-worker")
        self.assertIsNone(camera.target)
        for invalid in ("", "director"):
            with self.assertRaises(ValueError):
                parent.child("anim", session_id=invalid)

    def test_worker_environment_rebinds_only_the_dispatched_agent(self):
        parent = BuddyClient.noop().session("director")
        base = {"PATH": "tools", "DCC_MCP_AGENT_PARENT_SESSION_ID": "previous"}
        root_env = parent.worker_environment(base)
        self.assertEqual(base["DCC_MCP_AGENT_PARENT_SESSION_ID"], "previous")
        self.assertNotIn("DCC_MCP_AGENT_PARENT_SESSION_ID", root_env)
        child = parent.child("model", session_id="cabinet", label="Model")
        handed_off = child.worker_environment(root_env)
        self.assertEqual(handed_off, {
            "PATH": "tools", "DCC_MCP_AGENT_SESSION_ID": "cabinet",
            "DCC_MCP_AGENT_PARENT_SESSION_ID": "director",
            "DCC_MCP_AGENT_ROLE": "model", "DCC_MCP_AGENT_LABEL": "Model",
        })
        self.assertEqual(root_env["DCC_MCP_AGENT_SESSION_ID"], "director")

    def tearDown(self) -> None:
        agent_buddy.reset_client()

    def test_protocol_version_and_default_endpoint(self) -> None:
        self.assertEqual(PROTOCOL_VERSION, 2)
        if sys.platform == "win32":
            self.assertEqual(DEFAULT_ENDPOINT, r"\\.\pipe\agent-buddy-v1")
        else:
            self.assertEqual(DEFAULT_ENDPOINT, "~/.dcc-mcp/buddy.sock")

    def test_seven_core_statuses_and_eight_roles(self) -> None:
        self.assertEqual(
            [s.value for s in BuddyStatus],
            ["idle", "capture", "search", "busy", "connecting", "done", "failed"],
        )
        self.assertEqual(
            [r.value for r in BuddyRole],
            ["lead", "model", "rig", "skin", "anim", "param", "lookdev", "code"],
        )
        self.assertEqual(
            [p.value for p in OravPhase],
            ["observe", "reflect", "act", "verify"],
        )
        self.assertEqual(
            [p.value for p in InteractionPhase],
            ["begin", "update", "end", "cancel"],
        )

    def test_noop_client_is_headless_safe(self) -> None:
        client = BuddyClient.noop()
        self.assertFalse(client.is_connected)
        self.assertIsNone(client.endpoint)
        self.assertFalse(client.session_start("s1", label="Lead"))
        self.assertFalse(client.emit_status("s1", BuddyStatus.BUSY, detail="work"))
        self.assertFalse(
            client.emit_interaction(
                "s1",
                make_interaction_click("left"),
                TargetRef(app="maya"),
                InteractionPhase.BEGIN,
            )
        )
        self.assertFalse(client.emit_orav("s1", OravPhase.OBSERVE))
        self.assertFalse(client.focus("s1", TargetRef(hwnd=123)))
        self.assertFalse(client.session_end("s1"))
        self.assertIsNone(client.query())
        self.assertIsNone(client.ping())

        ack = client.yield_overlay(hwnd=0x1234)
        self.assertEqual(ack, YieldOverlayAck(token=1, yielded=True, elapsed_ms=0))

    def test_try_connect_falls_back_to_noop_when_missing(self) -> None:
        client = BuddyClient.try_connect(r"\\.\pipe\agent-buddy-missing-test-9999")
        self.assertFalse(client.is_connected)
        self.assertTrue(client.yield_overlay().yielded)

    def test_env_disable_forces_noop(self) -> None:
        prev = os.environ.get(ENV_DISABLE)
        try:
            os.environ[ENV_DISABLE] = "1"
            client = BuddyClient.try_connect()
            self.assertFalse(client.is_connected)
            agent_buddy.reset_client()
            self.assertFalse(agent_buddy.emit_status("lead", BuddyStatus.SEARCH))
        finally:
            if prev is None:
                os.environ.pop(ENV_DISABLE, None)
            else:
                os.environ[ENV_DISABLE] = prev

    def test_target_ref_alias_and_optional_app(self) -> None:
        t = TargetRef.from_dict({"pid": 12, "window_id": 999, "label": "Viewport"})
        self.assertEqual(t.pid, 12)
        self.assertEqual(t.hwnd, 999)
        self.assertIsNone(t.app)
        self.assertEqual(t.label, "Viewport")

    def test_tool_metadata_is_optional_and_limited_to_real_work(self) -> None:
        emit_t = _MockTransport()
        kind = agent_buddy.BuddyToolKind
        with BuddyClient(endpoint="mock://buddy", emit_transport=emit_t, sync_transport=_MockTransport()) as client:
            self.assertTrue(client.emit_status("job", "busy", detail="mcp__tool__run"))
            self.assertTrue(client.emit_status("job", "busy", tool_kind=kind.MCP))
            self.assertTrue(client.session("job").search(tool_kind=kind.CUA))
            self.assertFalse(client.emit_status("job", "failed", tool_kind=kind.CUA))
            self.assertFalse(client.emit_status("job", "busy", tool_kind="unknown"))
            self.assertFalse(client.emit_status("  ", "busy", tool_kind=kind.MCP))
            self.assertTrue(client.flush())
        frames = [json.loads(line) for line in emit_t.frames]
        self.assertEqual([frame.get("tool_kind") for frame in frames], [None, "mcp", "cua"])
        self.assertTrue(all(frame["protocol_version"] == 2 and "tool_kind" not in frame["event"]
                            for frame in frames))

    def test_connected_v2_events_query_ping_and_yield_roundtrip(self) -> None:
        emit_t = _MockTransport()
        yield_ack = json.dumps({"token": 1, "yielded": True, "elapsed_ms": 3}) + "\n"
        snapshot_payload = {
            "token": 2,
            "snapshot": {
                "protocol_version": 2,
                "seq": 4,
                "timestamp_ms": 1700000000,
                "yielded": False,
                "active_focus": {"hwnd": 99, "app": "maya"},
                "sessions": [
                    {
                        "session": "rig-1",
                        "role": "rig",
                        "parent": "lead",
                        "label": "Rigging Agent",
                        "dcc_type": "maya",
                        "status": "busy",
                        "detail": "Binding skin",
                        "progress": 0.65,
                        "orav_phase": "act",
                        "orav_ok": True,
                        "active_interaction": {
                            "kind": {"kind": "click", "button": "left"},
                            "target": {"hwnd": 99, "app": "maya"},
                            "phase": "begin",
                            "started_at_ms": 100,
                            "updated_at_ms": 120,
                        },
                        "target": {"hwnd": 99, "app": "maya"},
                        "spawned_at_ms": 50,
                        "updated_at_ms": 120,
                    }
                ],
                "recent_events": [
                    {
                        "seq": 4,
                        "timestamp_ms": 1700000000,
                        "event": {
                            "type": "status",
                            "session": "rig-1",
                            "status": "busy",
                        },
                    }
                ],
            },
        }
        pong_payload = {
            "pong": 3,
            "version": "0.2.0",
            "protocol_version": 2,
            "pid": 4321,
            "http_addr": "127.0.0.1:9770",
        }
        sync_t = _MockTransport(
            replies=[
                yield_ack,
                json.dumps(snapshot_payload) + "\n",
                json.dumps(pong_payload) + "\n",
            ]
        )

        client = BuddyClient(
            endpoint="mock://buddy",
            emit_transport=emit_t,
            sync_transport=sync_t,
        )
        self.assertTrue(client.is_connected)

        tgt = TargetRef(
            pid=77,
            hwnd=99,
            app="maya",
            rect=ScreenRect(10.0, 20.0, 800.0, 600.0),
            element_ref="viewport",
            label="Persp",
        )
        self.assertTrue(
            client.session_start(
                "rig-1",
                role=BuddyRole.RIG,
                parent="lead",
                label="Rigging Agent",
                dcc_type="maya",
                target=tgt,
            )
        )
        for status in BuddyStatus:
            self.assertTrue(
                client.emit_status(
                    "rig-1", status, detail="step", progress=0.5, target=tgt
                )
            )
        for kind in [
            make_interaction_type(8),
            make_interaction_click("right"),
            make_interaction_long_press(500),
            make_interaction_drag(ScreenPoint(1.0, 2.0), ScreenPoint(3.0, 4.0)),
            make_interaction_scrub(12.5),
        ]:
            self.assertTrue(
                client.emit_interaction("rig-1", kind, tgt, InteractionPhase.BEGIN)
            )
        self.assertTrue(
            client.emit_orav("rig-1", OravPhase.VERIFY, ok=True, detail="ok", target=tgt)
        )
        self.assertTrue(client.focus("rig-1", tgt))
        self.assertTrue(client.session_end("rig-1"))

        ack = client.yield_overlay(hwnd=99, timeout_ms=15)
        self.assertEqual(ack, YieldOverlayAck(token=1, yielded=True, elapsed_ms=3))
        self.assertTrue(client.restore_overlay(ack.token))

        snap = client.query()
        self.assertIsInstance(snap, DaemonSnapshot)
        assert snap is not None
        self.assertEqual(snap.seq, 4)
        self.assertEqual(len(snap.sessions), 1)
        self.assertEqual(snap.sessions[0].role, BuddyRole.RIG)
        self.assertEqual(snap.sessions[0].status, BuddyStatus.BUSY)
        self.assertEqual(snap.sessions[0].orav_phase, OravPhase.ACT)
        self.assertIsNotNone(snap.sessions[0].active_interaction)

        pong = client.ping()
        self.assertEqual(
            pong,
            PongAck(
                pong=3,
                version="0.2.0",
                protocol_version=2,
                pid=4321,
                http_addr="127.0.0.1:9770",
            ),
        )

        # Wait for emit worker to flush all 17 frames (1 + 7 + 5 + 1 + 1 + 1 + 1 restore)
        deadline = time.monotonic() + 2.0
        while len(emit_t.frames) < 17 and time.monotonic() < deadline:
            time.sleep(0.01)

        self.assertEqual(len(emit_t.frames), 17)
        first = json.loads(emit_t.frames[0])
        self.assertEqual(first["cmd"], "emit")
        self.assertEqual(first["protocol_version"], 2)
        self.assertEqual(first["event"]["type"], "session_start")
        self.assertEqual(first["event"]["role"], "rig")

    def test_non_finite_progress_is_omitted_and_invalid_nan_emit_is_rejected(self) -> None:
        emit_t = _MockTransport()
        sync_t = _MockTransport()
        client = BuddyClient(
            endpoint="mock://buddy",
            emit_transport=emit_t,
            sync_transport=sync_t,
        )

        for bad_val in (float("nan"), float("inf"), float("-inf")):
            self.assertTrue(
                client.emit_status(
                    "s1",
                    BuddyStatus.BUSY,
                    detail="cooking",
                    progress=bad_val,
                )
            )
        # Raw emit with NaN must never serialize invalid JSON or raise
        self.assertFalse(
            client.emit(
                {"type": "status", "session": "s1", "status": "busy", "progress": float("nan")}
            )
        )

        deadline = time.monotonic() + 2.0
        while len(emit_t.frames) < 3 and time.monotonic() < deadline:
            time.sleep(0.01)

        self.assertEqual(len(emit_t.frames), 3)
        for frame in emit_t.frames:
            parsed = json.loads(frame)
            self.assertEqual(parsed["event"]["status"], "busy")
            self.assertNotIn("progress", parsed["event"])

    @unittest.skipUnless(sys.platform == "win32", "Windows named pipe test")
    def test_windows_overlapped_pipe_respects_timeout_on_silent_server(self) -> None:
        import ctypes
        from ctypes import wintypes

        kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
        pipe_name = r"\\.\pipe\agent-buddy-py-timeout-%d" % os.getpid()

        PIPE_ACCESS_DUPLEX = 0x00000003
        FILE_FLAG_OVERLAPPED = 0x40000000
        PIPE_TYPE_BYTE = 0x00000000
        PIPE_READMODE_BYTE = 0x00000000
        PIPE_WAIT = 0x00000000
        PIPE_UNLIMITED_INSTANCES = 255

        kernel32.CreateNamedPipeW.argtypes = [
            wintypes.LPCWSTR,
            wintypes.DWORD,
            wintypes.DWORD,
            wintypes.DWORD,
            wintypes.DWORD,
            wintypes.DWORD,
            wintypes.DWORD,
            ctypes.c_void_p,
        ]
        kernel32.CreateNamedPipeW.restype = wintypes.HANDLE
        kernel32.ConnectNamedPipe.argtypes = [wintypes.HANDLE, ctypes.c_void_p]
        kernel32.ConnectNamedPipe.restype = wintypes.BOOL
        kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
        kernel32.CloseHandle.restype = wintypes.BOOL

        handles = [
            kernel32.CreateNamedPipeW(
                pipe_name,
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                PIPE_UNLIMITED_INSTANCES,
                4096,
                4096,
                0,
                None,
            )
            for _ in range(2)
        ]
        try:
            import threading

            def accept_all() -> None:
                for h in handles:
                    kernel32.ConnectNamedPipe(h, None)

            t = threading.Thread(target=accept_all, daemon=True)
            t.start()

            client = BuddyClient.try_connect(pipe_name)
            self.assertTrue(client.is_connected)

            start = time.monotonic()
            ack = client.yield_overlay(hwnd=1234, timeout_ms=15)
            elapsed = time.monotonic() - start
            self.assertFalse(ack.yielded)
            self.assertLess(elapsed, 0.15)
            t.join(timeout=1.0)
        finally:
            for h in handles:
                kernel32.CloseHandle(h)

    def test_rootless_docker_missing_home_and_expanduser_error_never_crashes(self) -> None:
        from unittest import mock

        saved_env = {
            k: os.environ.get(k)
            for k in ("HOME", "USERPROFILE", "XDG_RUNTIME_DIR", "AGENT_BUDDY_ENDPOINT")
        }
        try:
            for k in saved_env:
                os.environ.pop(k, None)
            os.environ["AGENT_BUDDY_ENDPOINT"] = "~/.dcc-mcp/buddy.sock"
            with mock.patch("os.path.expanduser", side_effect=RuntimeError("no passwd entry")):
                resolved = agent_buddy.resolve_endpoint()
                self.assertFalse(resolved.startswith("~"))
                client = BuddyClient.try_connect()
                self.assertFalse(client.is_connected)
                self.assertFalse(client.emit_status("cloud-agent", BuddyStatus.BUSY))
                self.assertTrue(client.yield_overlay().yielded)
        finally:
            for k, v in saved_env.items():
                if v is None:
                    os.environ.pop(k, None)
                else:
                    os.environ[k] = v

    def test_thread_spawn_failure_under_container_pids_limit_degrades_to_noop(self) -> None:
        from unittest import mock

        emit_t = _MockTransport()
        sync_t = _MockTransport()
        with mock.patch(
            "threading.Thread.start",
            side_effect=RuntimeError("can't start new thread"),
        ):
            client = BuddyClient(
                endpoint="mock://pids-limit",
                emit_transport=emit_t,
                sync_transport=sync_t,
            )
        self.assertFalse(client.is_connected)
        self.assertIsNone(client.endpoint)
        self.assertFalse(client.emit_status("cloud-agent", BuddyStatus.BUSY))
        self.assertTrue(client.yield_overlay().yielded)

    def test_stale_timed_out_reply_is_drained_and_context_manager_closes(self) -> None:
        emit_t = _MockTransport()
        # Simulate a late token=1 yield_overlay reply buffered ahead of token=2 ping!
        sync_t = _MockTransport(
            replies=[
                None,  # First yield_overlay(token=1) times out
                json.dumps({"token": 1, "yielded": True, "elapsed_ms": 18}) + "\n",
                json.dumps(
                    {
                        "pong": 2,
                        "version": "0.2.1",
                        "protocol_version": 2,
                        "pid": 777,
                    }
                )
                + "\n",
            ]
        )
        with BuddyClient(
            endpoint="mock://drain",
            emit_transport=emit_t,
            sync_transport=sync_t,
        ) as client:
            first_ack = client.yield_overlay(timeout_ms=5)
            self.assertEqual(first_ack.token, 1)
            self.assertFalse(first_ack.yielded)

            # Next call (ping token=2) must drain stale yield token=1 and succeed without desync!
            pong = client.ping(timeout_ms=50)
            self.assertIsNotNone(pong)
            assert pong is not None
            self.assertEqual(pong.pong, 2)
        self.assertFalse(client.is_connected)

        emit_t2 = _MockTransport()
        sync_t2 = _MockTransport(
            replies=[
                None,
                json.dumps({"token": 1, "yielded": True, "elapsed_ms": 18}) + "\n",
                json.dumps({"token": 2, "yielded": True, "elapsed_ms": 1}) + "\n",
            ]
        )
        with BuddyClient(
            endpoint="mock://drain2",
            emit_transport=emit_t2,
            sync_transport=sync_t2,
        ) as client2:
            self.assertFalse(client2.yield_overlay(timeout_ms=5).yielded)
            second_ack = client2.yield_overlay(timeout_ms=50)
            self.assertEqual(second_ack.token, 2)
            self.assertTrue(second_ack.yielded)
        self.assertFalse(client2.is_connected)


if __name__ == "__main__":
    unittest.main()
