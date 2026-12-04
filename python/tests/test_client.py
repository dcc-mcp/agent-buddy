"""Unit tests for the zero-dependency Python dcc_buddy thin client."""

from __future__ import annotations

import json
import os
import sys
import time
import unittest
from pathlib import Path
from typing import Optional

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from dcc_buddy import (  # noqa: E402
    BuddyClient,
    BuddyMood,
    BuddyPhase,
    DEFAULT_ENDPOINT,
    ENV_DISABLE,
    YieldOverlayAck,
    _BaseTransport,
)


class _MockTransport(_BaseTransport):
    def __init__(self, reply: Optional[str] = None) -> None:
        self.frames: list[str] = []
        self._reply = reply

    def write_frame(self, jsonl: str) -> None:
        self.frames.append(jsonl)

    def read_line_timeout(self, timeout_s: float) -> Optional[str]:
        return self._reply


class TestBuddyClient(unittest.TestCase):
    def test_default_endpoint_matches_platform(self) -> None:
        if sys.platform == "win32":
            self.assertEqual(DEFAULT_ENDPOINT, r"\\.\pipe\dcc-buddy-v1")
        else:
            self.assertEqual(DEFAULT_ENDPOINT, "~/.dcc-mcp/buddy.sock")

    def test_noop_client_is_headless_safe(self) -> None:
        client = BuddyClient.noop()
        self.assertFalse(client.is_connected)
        self.assertIsNone(client.endpoint)
        self.assertFalse(
            client.emit_phase(BuddyPhase.OBSERVE, mood=BuddyMood.CURIOUS, summary="test")
        )
        ack = client.yield_overlay(hwnd=0x1234)
        self.assertEqual(ack, YieldOverlayAck(token=1, yielded=True, elapsed_ms=0))

    def test_try_connect_falls_back_to_noop_when_missing(self) -> None:
        client = BuddyClient.try_connect(r"\\.\pipe\dcc-buddy-missing-test-9999")
        self.assertFalse(client.is_connected)
        self.assertTrue(client.yield_overlay().yielded)

    def test_env_disable_forces_noop(self) -> None:
        prev = os.environ.get(ENV_DISABLE)
        try:
            os.environ[ENV_DISABLE] = "1"
            client = BuddyClient.try_connect()
            self.assertFalse(client.is_connected)
        finally:
            if prev is None:
                os.environ.pop(ENV_DISABLE, None)
            else:
                os.environ[ENV_DISABLE] = prev

    def test_connected_emit_and_yield_ack_roundtrip(self) -> None:
        emit_t = _MockTransport()
        ack_json = json.dumps({"token": 1, "yielded": True, "elapsed_ms": 3}) + "\n"
        sync_t = _MockTransport(reply=ack_json)

        client = BuddyClient(
            endpoint="mock://buddy",
            emit_transport=emit_t,
            sync_transport=sync_t,
        )
        self.assertTrue(client.is_connected)
        self.assertEqual(client.endpoint, "mock://buddy")

        queued = client.emit_phase(
            BuddyPhase.ACT,
            mood=BuddyMood.FOCUSED,
            agent_id="agent-1",
            dcc_type="maya",
            hwnd=99,
            tool_name="polySphere",
            summary="Creating sphere",
        )
        self.assertTrue(queued)

        ack = client.yield_overlay(hwnd=99, timeout_ms=15)
        self.assertEqual(ack, YieldOverlayAck(token=1, yielded=True, elapsed_ms=3))
        self.assertTrue(client.restore_overlay(ack.token))

        # Allow background emitter thread to flush queued frames
        deadline = time.monotonic() + 1.0
        while len(emit_t.frames) < 2 and time.monotonic() < deadline:
            time.sleep(0.01)

        self.assertEqual(len(emit_t.frames), 2)
        first = json.loads(emit_t.frames[0])
        self.assertEqual(first["cmd"], "emit")
        self.assertEqual(first["event"]["phase"], "act")
        self.assertEqual(first["event"]["dcc_type"], "maya")

        second = json.loads(emit_t.frames[1])
        self.assertEqual(second["cmd"], "restore_overlay")
        self.assertEqual(second["token"], 1)

        self.assertEqual(len(sync_t.frames), 1)
        yield_req = json.loads(sync_t.frames[0])
        self.assertEqual(yield_req["cmd"], "yield_overlay")
        self.assertEqual(yield_req["hwnd"], 99)


if __name__ == "__main__":
    unittest.main()
