"""No display, desktop capture, compositor or input events. Always force Qt's offscreen plugin."""
import importlib.util
import os
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer


@unittest.skipUnless(importlib.util.find_spec("PySide6"), "PySide6-Essentials not installed")
class OffscreenTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        os.environ["QT_QPA_PLATFORM"] = "offscreen"
        from PySide6.QtWidgets import QApplication
        cls.app = QApplication(["test", "-platform", "offscreen"])
        assert cls.app.platformName() == "offscreen"
        cls.app.setQuitOnLastWindowClosed(False)

    def test_flags_visibility_and_expiry(self):
        from PySide6.QtCore import Qt
        from model import Model, surface
        from widgets import Overlay
        from test_model import action, progress
        m = Model("rig")
        view = Overlay(m, surface(0, 0, 600, 360))
        self.addCleanup(view.hide)
        for widget in [view.marker, view.badge, view.progress]:
            for flag in [Qt.WindowType.WindowTransparentForInput, Qt.WindowType.WindowDoesNotAcceptFocus]:
                self.assertTrue(widget.windowFlags() & flag)
            self.assertTrue(widget.testAttribute(Qt.WidgetAttribute.WA_ShowWithoutActivating))
            self.assertEqual(widget.focusPolicy(), Qt.FocusPolicy.NoFocus)
            self.assertFalse(widget.isVisible())
        m.accept(action(target={"x": .3, "y": .5}), 0)
        m.accept(progress(1, total=3), 0)
        view.draw(0)
        self.app.processEvents()
        self.assertTrue(all(w.isVisible() for w in [view.marker, view.badge, view.progress]))
        self.assertEqual(view.marker.size().width(), 16)
        m.accept(action("cli", "command"), .4)
        view.draw(.4)
        self.assertFalse(view.marker.isVisible())
        view.draw(20)
        self.assertFalse(any(w.isVisible() for w in [view.marker, view.badge, view.progress]))

    def test_read_only_stream(self):
        from PySide6.QtCore import QEventLoop, QTimer
        from model import Model
        from stream import Subscription
        # A private ephemeral test fixture: no actual daemon, real windows or user events.
        stop = threading.Event()
        paths = []

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                paths.append(self.path)
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.end_headers()
                self.wfile.write(b': connected\n\ndata: {"type":"progress","agent_id":"rig",'
                                 b'"task_id":"bake","completed":7,"status":"running"}\n\n')
                self.wfile.flush()
                stop.wait(2)

            def log_message(self, *_):
                pass

        server = HTTPServer(("127.0.0.1", 0), Handler)
        server.timeout = 2
        worker = threading.Thread(target=server.handle_request, daemon=True)
        worker.start()
        self.addCleanup(server.server_close)
        self.addCleanup(worker.join, 2)
        self.addCleanup(stop.set)
        m = Model("rig")
        errors = []
        sub = Subscription(server.server_port, m, errors.append)
        self.addCleanup(sub.close)
        loop = QEventLoop()
        poll = QTimer()
        def tick():
            sub.consume(time.monotonic())
            if m.progress or errors:
                loop.quit()
        poll.timeout.connect(tick)
        poll.start(10)
        QTimer.singleShot(1500, loop.quit)
        loop.exec()
        poll.stop()
        self.assertEqual(errors, [])
        self.assertEqual(paths, ["/v1/events"])
        self.assertIsNotNone(m.progress)
        self.assertEqual(m.progress.completed, 7)
