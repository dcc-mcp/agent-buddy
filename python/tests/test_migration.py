"""0.3 package, configuration and best-effort lifecycle compatibility."""
from __future__ import annotations

import os
from pathlib import Path
import sys
import threading
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import agent_body
import agent_buddy
from agent_body import BodyClient, BodyStatus
from agent_body import client as implementation
from agent_buddy.client import BuddyClient


class Transport(implementation._BaseTransport):
    def __init__(self):
        self.frames = []
        self.closed = threading.Event()

    def write_frame(self, frame):
        self.frames.append(frame)

    def close(self):
        self.closed.set()


class TestMigration(unittest.TestCase):
    def test_old_imports_share_exactly_one_public_api(self):
        self.assertIs(BuddyClient, BodyClient)
        self.assertIs(agent_buddy.BuddyRole, agent_body.BodyRole)
        self.assertIs(agent_buddy.BuddyStatus, BodyStatus)
        self.assertIs(agent_buddy.BuddySession, agent_body.BodySession)
        self.assertIs(agent_buddy.get_client, agent_body.get_client)
        for name in agent_body.__all__:
            self.assertIs(getattr(agent_buddy, name), getattr(agent_body, name))

    def test_endpoint_and_disable_precedence(self):
        with mock.patch.dict(os.environ, {}, clear=True):
            for prefix, path in (("DCC_BUDDY_", "third"), ("AGENT_BUDDY_", "second"), ("AGENT_BODY_", "first")):
                os.environ[prefix + "ENDPOINT"] = " " + path + " "
                self.assertEqual(agent_body.resolve_endpoint(), path)
            os.environ["AGENT_BODY_ENDPOINT"] = "  "
            self.assertEqual(agent_body.resolve_endpoint(), "second")
            os.environ["DCC_BUDDY_DISABLE"] = "ON"
            self.assertTrue(implementation._is_disabled_by_env())
            os.environ["AGENT_BUDDY_DISABLE"] = "0"
            self.assertFalse(implementation._is_disabled_by_env())
            os.environ["AGENT_BODY_DISABLE"] = "1"
            with mock.patch.object(implementation, "_open_pair") as connect:
                self.assertFalse(BodyClient.try_connect("explicit").is_connected)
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
            os.environ["AGENT_BODY_AUTO_ENSURE"] = "0"
            self.assertFalse(implementation._should_auto_ensure_daemon())
            os.environ["AGENT_BODY_AUTO_ENSURE"] = "1"
            os.environ["AGENT_BODY_HEADLESS"] = "1"
            self.assertFalse(implementation._should_auto_ensure_daemon())
            del os.environ["AGENT_BODY_HEADLESS"], os.environ["DISPLAY"]
            self.assertFalse(implementation._should_auto_ensure_daemon())

    def test_reconnect_starts_writer_and_flush_waits_for_inflight_frame(self):
        body = BodyClient(endpoint="mock", auto_reconnect=True)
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
                self.assertFalse(body.session_start("new"))  # Never replay missed events.
                # Wait for the reconnect call to publish a writable connection.
                created[0].join(timeout=2)
            self.assertTrue(body.is_connected)
            self.assertTrue(body.emit_status("new", BodyStatus.BUSY))
            self.assertTrue(entered.wait(2))
            self.assertFalse(body.flush(0))
            release.set()
            self.assertTrue(body.flush())
            self.assertEqual(len(writer.frames), 1)
        finally:
            release.set()
            body.close()
        self.assertTrue(writer.closed.wait(2))
        self.assertTrue(sync.closed.is_set())
