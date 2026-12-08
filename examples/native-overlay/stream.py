"""Read-only subscription to the explicitly started daemon. Do not follow redirects."""
import sys

from PySide6.QtCore import QTimer, QUrl
from PySide6.QtNetwork import QNetworkAccessManager, QNetworkRequest

from sse import Frames


class Subscription:
    def __init__(self, port, model, exit_app):
        self.model, self.exit_app = model, exit_app
        self.frames = Frames()
        self.closed = self.ready = False
        self.network = QNetworkAccessManager()
        request = QNetworkRequest(QUrl(f"http://127.0.0.1:{port}/v1/events"))
        request.setRawHeader(b"Accept", b"text/event-stream")
        request.setAttribute(QNetworkRequest.Attribute.RedirectPolicyAttribute,
                             QNetworkRequest.RedirectPolicy.ManualRedirectPolicy)
        self.reply = self.network.get(request)
        self.reply.setReadBufferSize(64 * 1024)
        self.reply.metaDataChanged.connect(self._headers)
        self.reply.finished.connect(lambda: self._stop("SSE stream ended; restart after the daemon is ready."))
        QTimer.singleShot(5000, self._check_ready)

    def _check_ready(self):
        if not self.ready:
            self._stop("No SSE headers after five seconds; no overlay shown.")

    def _headers(self):
        code = self.reply.attribute(QNetworkRequest.Attribute.HttpStatusCodeAttribute)
        mime = str(self.reply.header(QNetworkRequest.KnownHeaders.ContentTypeHeader)).lower().split(";", 1)[0].strip()
        if code == 200 and mime == "text/event-stream":
            self.ready = True
            print("Connected to the local event stream; ready for observations.", flush=True)
        else:
            self._stop("Expected a local 200 text/event-stream response; no overlay shown.")

    def _stop(self, reason):
        if not self.closed:
            print(reason, file=sys.stderr)
            self.close()
            self.exit_app(1)

    def consume(self, now):
        # Limit work on each paint tick. SSE has no replay; this viewer is not an audit log.
        if self.ready and not self.closed and self.reply.bytesAvailable():
            try:
                for event in self.frames.feed(bytes(self.reply.read(16 * 1024))):
                    self.model.accept(event, now)
            except ValueError:
                self._stop("SSE size limit exceeded; overlay stopped.")

    def close(self):
        self.closed = True
        self.reply.abort()
