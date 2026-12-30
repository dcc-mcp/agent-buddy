from __future__ import annotations

import sys
import unittest
from pathlib import Path

_PY_ROOT = str(Path(__file__).resolve().parents[1])
if _PY_ROOT not in sys.path:
    sys.path.insert(0, _PY_ROOT)

from agent_buddy import BuddyGesture, SEMANTIC_ACTIONS, gesture_for_action  # noqa: E402
from agent_buddy import mcp_server  # noqa: E402


class ActionTests(unittest.TestCase):
    def test_every_action_maps_to_a_real_gesture(self):
        self.assertGreater(len(SEMANTIC_ACTIONS), 40)
        for verb, gesture in SEMANTIC_ACTIONS.items():
            self.assertEqual(verb, verb.lower())
            BuddyGesture(gesture)

    def test_lookup_normalises_and_rejects_unknown(self):
        self.assertIs(gesture_for_action("Web-Search"), BuddyGesture.SEARCH)
        self.assertIs(gesture_for_action(" set key "), None if "set_key" not in SEMANTIC_ACTIONS else BuddyGesture.KEYFRAME)
        self.assertIsNone(gesture_for_action("moonwalk"))

    def test_gesture_names_are_valid_verbs(self):
        for g in BuddyGesture:
            self.assertIs(gesture_for_action(g.value), g)

    def test_core_work_verbs_are_covered(self):
        for verb in ("search", "click", "delete", "clean", "keyframe", "tweak", "run", "build", "rest", "takeover", "queue", "capture", "verify", "pause"):
            self.assertIsNotNone(gesture_for_action(verb), verb)

    def test_mcp_lists_tools_and_degrades_without_daemon(self):
        from unittest import mock
        from agent_buddy import BuddyClient
        # Patch the singleton so a reachable developer daemon cannot receive session_start.
        with mock.patch.object(mcp_server, "_get", return_value=BuddyClient.noop()), \
             mock.patch.object(mcp_server, "_started", set()):
            self._check_mcp_without_daemon()

    def _check_mcp_without_daemon(self):
        listed = mcp_server.handle({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})
        names = {t["name"] for t in listed["result"]["tools"]}
        self.assertEqual(names, {"buddy_act", "buddy_status", "buddy_say", "buddy_actions"})
        bad = mcp_server.handle({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                                 "params": {"name": "buddy_act", "arguments": {"session": "t", "verb": "nope"}}})
        self.assertTrue(bad["result"]["isError"])
        self.assertIsNone(mcp_server.handle({"jsonrpc": "2.0", "method": "notifications/initialized"}))


if __name__ == "__main__":
    unittest.main()
