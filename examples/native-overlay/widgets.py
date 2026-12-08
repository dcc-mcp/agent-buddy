"""Tiny, independently positioned Qt paint surfaces; no invisible full-window canvas."""
from PySide6.QtCore import QPointF, QRect, QRectF, Qt
from PySide6.QtGui import QColor, QPainter, QPen, QPolygonF
from PySide6.QtWidgets import QWidget

from model import action_layout, progress_layout, safe_label

INK = QColor("#1c1f26")
TEXT = QColor("#e9f6fb")
MUTED = QColor("#bcc8d1")
TRACK = QColor("#455463")
ACCENT = {"cua": QColor("#66d6f2"), "cli": QColor("#d9acee"), "mcp": QColor("#fdb881"),
          "running": QColor("#66d6f2"), "succeeded": QColor("#72deb0"),
          "failed": QColor("#ff9e97"), "cancelled": MUTED}
WINDOW = Qt.WindowType
FLAGS = (WINDOW.Tool | WINDOW.FramelessWindowHint | WINDOW.WindowStaysOnTopHint
         | WINDOW.WindowTransparentForInput | WINDOW.WindowDoesNotAcceptFocus)


class Ink(QWidget):
    def __init__(self, marker=False):
        super().__init__(None, FLAGS)
        self.setAttribute(Qt.WidgetAttribute.WA_TranslucentBackground)
        self.setAttribute(Qt.WidgetAttribute.WA_ShowWithoutActivating)
        self.setAttribute(Qt.WidgetAttribute.WA_TransparentForMouseEvents)
        self.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        self.marker, self.payload = marker, None

    def place(self, rect, payload):
        geometry = QRect(rect.x, rect.y, rect.w, rect.h)
        if self.geometry() != geometry:
            self.setGeometry(geometry)
        if self.payload != payload:
            self.payload = payload
            self.update()
        if not self.isVisible():
            self.show()  # Never activateWindow, raise, grab input or take focus.

    def paintEvent(self, _event):
        if self.payload is None:
            return
        p = QPainter(self)
        try:
            p.setRenderHint(QPainter.RenderHint.Antialiasing)
            tag, header, detail, fraction, above = self.payload
            if self.marker:
                p.setPen(QPen(INK, 1.5))
                p.setBrush(ACCENT[tag])
                if tag == "mcp":
                    pts = [(8, 1), (15, 8), (8, 15), (1, 8)]
                else:
                    pts = [(8, 1), (15, 13), (9, 11), (3, 15)]
                    if above:
                        pts = [(x, 16 - y) for x, y in pts]
                p.drawPolygon(QPolygonF([QPointF(x, y) for x, y in pts]))
                return
            p.setPen(Qt.PenStyle.NoPen)
            p.setBrush(INK)
            p.drawRoundedRect(QRectF(self.rect()), 6, 6)
            w = self.width()
            font = self.font()
            font.setPixelSize(12)
            font.setBold(True)
            p.setFont(font)
            p.setPen(ACCENT[tag])
            # The source remains legible without its color. Unknown totals never get a bar.
            self._text(p, header, 8, 0, w - 16, 21 if tag not in ("cli", "cua", "mcp") else 32)
            if tag in ("cli", "cua", "mcp"):
                offset = 12 + p.fontMetrics().horizontalAdvance(header)
                p.setPen(TEXT)
                font.setBold(False)
                p.setFont(font)
                self._text(p, detail, offset, 0, w - offset - 6, 32)
            else:
                p.setPen(TEXT)
                font.setBold(False)
                p.setFont(font)
                self._text(p, detail, 8, 18, w - 16, 22)
                if fraction is not None:
                    p.fillRect(QRectF(8, 40, w - 16, 2), TRACK)
                    p.fillRect(QRectF(8, 40, (w - 16) * fraction, 2), ACCENT[tag])
        finally:
            p.end()

    @staticmethod
    def _text(p, text, x, y, w, h):
        p.drawText(QRect(x, y, w, h), Qt.AlignmentFlag.AlignLeft | Qt.AlignmentFlag.AlignVCenter,
                   p.fontMetrics().elidedText(text, Qt.TextElideMode.ElideRight, w))


class Overlay:
    def __init__(self, model, surface):
        self.model, self.surface = model, surface
        self.badge, self.marker, self.progress = Ink(), Ink(marker=True), Ink()

    def draw(self, now):
        self.model.advance(now)
        a, step = self.model.action, self.model.progress
        layout = point = None
        if a:
            point = a.position(now)
            layout = action_layout(self.surface, point, 206 if a.label else 136)
            header = {"cua": "CUA", "cli": ">_ CLI", "mcp": "◇ MCP"}[a.source]
            detail = a.kind.replace("_", " ").capitalize()
            if a.label:
                detail += " · " + a.label
            payload = (a.source, header, detail, None, layout.above)
            self.badge.place(layout.badge, payload)
            if layout.marker:
                self.marker.place(layout.marker, payload)
        else:
            self.badge.hide()
        if not layout or not layout.marker:
            self.marker.hide()
        rect = progress_layout(self.surface, layout, 214, point) if step else None
        if step and rect:
            count = str(step.completed) if step.total is None else f"{step.completed} / {step.total}"
            if step.unit:
                count += " " + step.unit
            if step.total is None:
                count += " · total unknown"
            elif step.total == 0:
                count = "0 / 0 · empty task"
            title = step.status.capitalize()
            if self.model.show_labels:
                title += " · " + safe_label(step.task)
            self.progress.place(rect, (step.status, title, count, step.fraction, False))
        else:
            self.progress.hide()

    def hide(self):
        for widget in (self.badge, self.marker, self.progress):
            widget.hide()
