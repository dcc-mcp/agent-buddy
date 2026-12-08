"""Comprehensive unit tests for agent_buddy.client (RFC-0002 v2+ Python SDK)."""

from __future__ import annotations

import json
import os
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


class TestSessionContextManagerAndDispatch(unittest.TestCase):
    def test_session_normal_lifecycle(self) -> None:
        client, emit_t, _ = _make_mock_client()
        try:
            tgt = TargetRef(hwnd=101, app="blender", coord_space="screen_physical")
            with client.session(
                "s1",
                role="model",
                label="Blender",
                dcc_type="blender",
                target=tgt,
                done_detail="Mesh ready",
            ) as s:
                s.busy("Sculpting chassis", progress=0.5)
                s.orav(OravPhase.VERIFY, ok=True, detail="Watertight")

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
