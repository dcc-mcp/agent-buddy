"""0.3 package, configuration and best-effort lifecycle compatibility."""
from __future__ import annotations

import os
from pathlib import Path
import sys
import threading
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import agent_buddy
from agent_buddy import BuddyClient, BuddyStatus
from agent_buddy import client as implementation


class Transport(implementation._BaseTransport):
    def __init__(self):
        self.frames = []
        self.closed = threading.Event()

    def write_frame(self, frame):
        self.frames.append(frame)

    def close(self):
        self.closed.set()


class TestMigration(unittest.TestCase):
    def test_public_api_exports(self):
        self.assertIs(agent_buddy.BuddyClient, implementation.BuddyClient)
        self.assertIs(agent_buddy.BuddyStatus, implementation.BuddyStatus)
        self.assertEqual(len(agent_buddy.__all__), len(set(agent_buddy.__all__)))
        for name in agent_buddy.__all__:
            self.assertIsNotNone(getattr(agent_buddy, name))

    def test_endpoint_and_disable_precedence(self):
        with mock.patch.dict(os.environ, {}, clear=True):
            for prefix, path in (("DCC_BUDDY_", "legacy"), ("AGENT_BUDDY_", "canonical")):
                os.environ[prefix + "ENDPOINT"] = " " + path + " "
                self.assertEqual(agent_buddy.resolve_endpoint(), path)
            os.environ["AGENT_BUDDY_ENDPOINT"] = "  "
            self.assertEqual(agent_buddy.resolve_endpoint(), "legacy")
            os.environ["DCC_BUDDY_DISABLE"] = "ON"
            self.assertTrue(implementation._is_disabled_by_env())
            os.environ["AGENT_BUDDY_DISABLE"] = "0"
            self.assertFalse(implementation._is_disabled_by_env())
            os.environ["AGENT_BUDDY_DISABLE"] = "1"
            with mock.patch.object(implementation, "_open_pair") as connect:
                self.assertFalse(BuddyClient.try_connect("explicit").is_connected)
                connect.assert_not_called()

    def test_unicode_path_shortening_agrees_with_native_clients(self):
        with mock.patch.object(sys, "platform", "linux"), mock.patch.object(implementation.tempfile, "gettempdir", return_value="/tmp"):
            self.assertEqual(implementation._expand_endpoint("/" + "é" * 60), "/tmp/agent-buddy-1bef39510dfc16ee.sock")
            with mock.patch.dict(os.environ, {"XDG_RUNTIME_DIR": "/run/user"}, clear=True):
                self.assertEqual(implementation._expand_endpoint("~/.dcc-mcp/buddy.sock"), "/run/user/.dcc-mcp/buddy.sock")

    def test_guardian_requires_opt_in_and_display(self):
        with mock.patch.object(sys, "platform", "linux"), mock.patch.dict(os.environ, {}, clear=True):
            os.environ["DISPLAY"] = ":1"
            self.assertFalse(implementation._should_auto_ensure_daemon())
            os.environ["DCC_BUDDY_AUTO_ENSURE"] = "yes"
            self.assertTrue(implementation._should_auto_ensure_daemon())
            os.environ["AGENT_BUDDY_AUTO_ENSURE"] = "0"
            self.assertFalse(implementation._should_auto_ensure_daemon())
            os.environ["AGENT_BUDDY_AUTO_ENSURE"] = "1"
            os.environ["AGENT_BUDDY_HEADLESS"] = "1"
            self.assertFalse(implementation._should_auto_ensure_daemon())
            del os.environ["AGENT_BUDDY_HEADLESS"], os.environ["DISPLAY"]
            self.assertFalse(implementation._should_auto_ensure_daemon())

    def test_reconnect_starts_writer_and_flush_waits_for_inflight_frame(self):
        buddy = BuddyClient(endpoint="mock", auto_reconnect=True)
        writer, sync = Transport(), Transport()
        entered, release = threading.Event(), threading.Event()
        write = writer.write_frame

        def delayed(frame):
            entered.set()
            if release.wait(3):
                write(frame)

        writer.write_frame = delayed
        try:
            real_thread = threading.Thread
            created = []

            def track_thread(*args, **kwargs):
                worker = real_thread(*args, **kwargs)
                created.append(worker)
                return worker

            with mock.patch.object(implementation, "_open_pair", return_value=(writer, sync)), mock.patch.object(threading, "Thread", side_effect=track_thread):
                self.assertFalse(buddy.session_start("new"))  # Never replay missed events.
                # Wait for the reconnect call to publish a writable connection.
                created[0].join(timeout=2)
            self.assertTrue(buddy.is_connected)
            self.assertTrue(buddy.emit_status("new", BuddyStatus.BUSY))
            self.assertTrue(entered.wait(2))
            self.assertFalse(buddy.flush(0))
            release.set()
            self.assertTrue(buddy.flush())
            self.assertEqual(len(writer.frames), 1)
        finally:
            release.set()
            buddy.close()
        self.assertTrue(writer.closed.wait(2))
        self.assertTrue(sync.closed.is_set())
