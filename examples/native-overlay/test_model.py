import unittest

from model import ACTION_TTL, PROGRESS_TTL, TRAVEL, Model, Rect, action_layout, progress_layout, surface
from sse import Frames


def action(source="cua", kind="click", **kwargs):
    return dict(type="action", agent_id="rig", source=source, kind=kind, **kwargs)


def progress(done, status="running", **kwargs):
    return {"type": "progress", "agent_id": "rig", "task_id": "bake", "completed": done,
            "status": status, **kwargs}


class RoutingTests(unittest.TestCase):
    def setUp(self):
        self.m = Model("rig")

    def test_opt_in_and_redaction(self):
        self.m.accept({**action(), "agent_id": "other"}, 0)
        self.m.accept({"type": "cursor_move", "agent_id": "rig", "target": {"x": 50, "y": 240}}, 0)
        self.assertIsNone(self.m.action)
        self.m.accept(action("cli", "command", target={"x": 0, "y": 0}, label="private"), 0)
        self.assertEqual((self.m.action.source, self.m.action.target, self.m.action.label), ("cli", None, ""))
        m = Model("rig", show_labels=True)
        m.accept(action(label="\u202e demo\n" + "x" * 96), 0)
        self.assertTrue(m.action.label.startswith("demo x"))
        self.assertEqual(len(m.action.label), 48)
        self.assertIsNone(m.action.target)  # missing coordinates never imply a mouse hit

    def test_normalized_and_motion(self):
        for value in [float("nan"), -0.1, 300, False]:
            self.m.accept(action(target={"x": value, "y": 1}), 0)
            self.assertIsNone(self.m.action)
        self.m.accept(action(target={"x": 0, "y": 0}), 0)
        self.m.accept(action(kind="scroll", target={"x": 1, "y": 1}), 0)
        self.assertEqual(self.m.action.position(0), (0, 0))
        self.assertEqual(self.m.action.position(TRAVEL / 2), (.5, .5))
        self.m.accept(action(kind="tab_switch", target={"x": 0, "y": 1}), TRAVEL / 2)
        self.assertEqual(self.m.action.position(TRAVEL / 2), (.5, .5))  # re-target mid-flight
        self.assertEqual(self.m.action.position(2 * TRAVEL), (0, 1))
        self.m.accept(action("mcp", "keyframe", target={"x": .3, "y": .5}), 2)
        self.assertEqual(self.m.action.position(2), (.3, .5))
        self.m.advance(2 + ACTION_TTL)
        self.assertIsNone(self.m.action)

    def test_unknown_empty_and_terminal(self):
        self.m.accept(progress(2), 0)
        self.assertEqual((self.m.progress.completed, self.m.progress.fraction), (2, None))
        self.m.accept(progress(3, total=5), 1)
        self.assertEqual(self.m.progress.fraction, .6)
        self.m.accept(progress(2, total=5), 2)
        self.m.accept(progress(4, "succeeded", total=5), 3)
        self.assertEqual(self.m.progress.completed, 3)
        self.m.accept(progress(3, "failed", total=5), 4)
        self.m.accept(progress(5, "succeeded", total=5), 5)
        self.assertEqual((self.m.progress.status, self.m.progress.fraction), ("failed", .6))
        self.m.advance(4 + PROGRESS_TTL)
        self.assertIsNone(self.m.progress)
        self.m.accept(progress(6, total=7), 10)
        self.assertIsNone(self.m.progress)  # late event for finished task
        self.m.accept(progress(0, "succeeded", task_id="empty", total=0), 11)
        self.assertEqual((self.m.progress.total, self.m.progress.fraction), (0, None))

    def test_utf8_id_bound(self):
        from model import valid_id
        self.assertTrue(valid_id("界" * 42 + "ok"))
        for value in ["界" * 43, "  ", "\ud800"]:
            self.assertFalse(valid_id(value))
            self.m.accept(progress(2, task_id=value), 0)
            self.assertIsNone(self.m.progress)

    def test_bad_progress(self):
        for event in [progress(False), progress(-1), progress(1.1), progress(2, total=1),
                      progress(2**64), progress(2, status="maybe"), progress(1, total=True)]:
            self.m.accept(event, 0)
            self.assertIsNone(self.m.progress)

    def test_isolated_lanes_and_reduced_motion(self):
        m = Model("rig", reduced_motion=True)
        m.accept(action(target={"x": 0, "y": 1}), 0)
        m.accept(action(target={"x": 1, "y": 0}), .1)
        m.accept(progress(3, total=3), .2)
        self.assertEqual(m.action.position(.2), (1, 0))
        self.assertEqual(m.progress.status, "running")  # work count isn't verification
        m.advance(2)
        self.assertIsNone(m.action)
        self.assertIsNotNone(m.progress)

    def test_smallest_and_negative_origin(self):
        for s in [surface(-1820, 40, 960, 540), surface(50, -20, 256, 160)]:
            for i in range(21):
                for j in range(21):
                    p = (i / 20, j / 20)
                    target = Rect(s.x + round(p[0] * (s.w - 1)), s.y + round(p[1] * (s.h - 1)), 1, 1)
                    a = action_layout(s, p, 206)
                    dock = progress_layout(s, a, 214, p)
                    for r in [a.badge, a.marker] + ([dock] if dock else []):
                        self.assertTrue(s.x <= r.x <= s.x + s.w - r.w and s.y <= r.y <= s.y + s.h - r.h)
                        self.assertFalse(r.intersects(target))
                    if dock:
                        self.assertFalse(dock.intersects(a.badge) or dock.intersects(a.marker))
        with self.assertRaises(ValueError):
            surface(0, 0, 96, 96)


class SseTests(unittest.TestCase):
    def test_frames_split_anywhere(self):
        stream = b': connected\r\n\r\ndata: {"type":\r\ndata: "progress"}\r\n\r\ndata: invalid\n\ndata: {"type":"action"}\n\n'
        frames = Frames()
        self.assertEqual([e for c in stream for e in frames.feed(bytes([c]))],
                         [{"type": "progress"}, {"type": "action"}])

    def test_overlong_stream_stops(self):
        with self.assertRaises(ValueError):
            list(Frames().feed(b"x" * (Frames.LIMIT + 1)))
        with self.assertRaises(ValueError):
            list(Frames().feed((b"data: " + b"x" * 1024 + b"\n") * 20))


if __name__ == "__main__":
    unittest.main()
