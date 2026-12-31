#!/usr/bin/env python3
"""FrameCore minimal preview shell (Qt 6 via PySide6) over the Editor Bridge v0.

The Qt shell never animates, evaluates or samples anything itself. It sends
JSON-lines commands to ``framecore-bridge`` and displays the PNG screenshots and
logical snapshots returned by the shared Rust runtime.

Configuration (including debug overlay flags) is read from an explicit TOML
file by the bridge; this script never reads environment variables.
"""

from __future__ import annotations

import argparse
import base64
import json
import subprocess
import sys
import time
from pathlib import Path

from PySide6.QtCore import QPointF, QRectF, Qt, QTimer
from PySide6.QtGui import QColor, QFont, QFontDatabase, QImage, QPainter, QPen
from PySide6.QtWidgets import (
    QApplication,
    QHBoxLayout,
    QLabel,
    QMainWindow,
    QPushButton,
    QSlider,
    QVBoxLayout,
    QWidget,
)


def repo_root() -> Path:
    return Path(__file__).resolve().parents[2]


def default_bridge_path() -> Path:
    root = repo_root()
    for candidate in (
        root / "target" / "debug" / "framecore-bridge.exe",
        root / "target" / "debug" / "framecore-bridge",
        root / "target" / "release" / "framecore-bridge.exe",
        root / "target" / "release" / "framecore-bridge",
    ):
        if candidate.exists():
            return candidate
    raise SystemExit(
        "framecore-bridge not found under target/; build it with "
        "`cargo build -p framecore-bridge-bin` or pass --bridge"
    )


class BridgeClient:
    """Line-delimited JSON client for the Rust Editor Bridge."""

    def __init__(
        self,
        bridge: Path,
        config: Path,
        project: Path,
        frame: str,
        root: Path | None,
        font: Path | None,
    ) -> None:
        args = [
            str(bridge),
            "--config",
            str(config),
            "--project",
            str(project),
            "--frame",
            frame,
        ]
        if root is not None:
            args.extend(["--root", str(root)])
        if font is not None:
            args.extend(["--font", str(font)])
        self.process = subprocess.Popen(
            args,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            bufsize=1,
        )

    def request(self, op: str, **fields: object) -> dict:
        if self.process.stdin is None or self.process.stdout is None:
            raise RuntimeError("bridge pipes are not available")
        payload = {"op": op}
        payload.update(fields)
        self.process.stdin.write(json.dumps(payload) + "\n")
        self.process.stdin.flush()
        line = self.process.stdout.readline()
        if not line:
            stderr = ""
            if self.process.stderr is not None:
                stderr = self.process.stderr.read()
            raise RuntimeError(f"bridge closed unexpectedly: {stderr.strip()}")
        return json.loads(line)

    def close(self) -> None:
        if self.process.poll() is None:
            if self.process.stdin is not None:
                self.process.stdin.close()
            try:
                self.process.wait(timeout=2)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait(timeout=2)


class PreviewCanvas(QWidget):
    """Paints the bridge-provided native QImage plus optional debug overlays."""

    def __init__(self) -> None:
        super().__init__()
        self.setMinimumSize(480, 270)
        self.image = QImage()
        self.info: dict = {}
        self.snapshot: dict = {}
        self.state = "paused"
        self.tick = 0
        self.overlay_font_family: str | None = None

    def set_frame(self, png_bytes: bytes, snapshot: dict, state: str, tick: int) -> None:
        self.image = QImage.fromData(png_bytes, "PNG")
        self.snapshot = snapshot
        self.state = state
        self.tick = tick
        self.update()

    def native_image(self) -> QImage:
        return self.image

    def paintEvent(self, event: object) -> None:  # noqa: N802 (Qt naming)
        painter = QPainter(self)
        painter.fillRect(self.rect(), QColor(24, 24, 28))
        if self.image.isNull():
            painter.setPen(QColor(220, 220, 220))
            painter.drawText(self.rect(), Qt.AlignmentFlag.AlignCenter, "No frame rendered")
            painter.end()
            return

        source = QRectF(0, 0, self.image.width(), self.image.height())
        available = QRectF(self.rect())
        scale = min(available.width() / source.width(), available.height() / source.height())
        target_w = source.width() * scale
        target_h = source.height() * scale
        target = QRectF(
            available.left() + (available.width() - target_w) / 2.0,
            available.top() + (available.height() - target_h) / 2.0,
            target_w,
            target_h,
        )
        painter.setRenderHint(QPainter.RenderHint.SmoothPixmapTransform, True)
        painter.drawImage(target, self.image)

        debug_enabled = bool(self.info.get("debug_enabled", False))
        if debug_enabled and self.info.get("show_safe_areas", False):
            self._paint_safe_areas(painter, target)
        if debug_enabled and self.info.get("show_frame_stats", False):
            self._paint_stats(painter, target)
        painter.end()

    def _paint_safe_areas(self, painter: QPainter, target: QRectF) -> None:
        for fraction, color in ((0.9, QColor(255, 220, 80, 220)), (0.8, QColor(80, 220, 255, 220))):
            width = target.width() * fraction
            height = target.height() * fraction
            rect = QRectF(
                target.center().x() - width / 2.0,
                target.center().y() - height / 2.0,
                width,
                height,
            )
            pen = QPen(color)
            pen.setWidthF(2.0)
            painter.setPen(pen)
            painter.drawRect(rect)

    def _paint_stats(self, painter: QPainter, target: QRectF) -> None:
        lines = [
            f"frame: {self.info.get('frame_id', '')}",
            f"tick: {self.tick}/{self.info.get('duration', 0)}  state: {self.state}",
            f"fps target: {self.info.get('target_fps', '')}  timebase: {self.info.get('ticks_per_second', '')} t/s",
            f"backend: {self.info.get('backend') or 'not initialized'}",
            f"adapter: {self.info.get('adapter') or '-'}",
            f"visuals: {len(self.snapshot.get('visuals', []))}  texts: {len(self.snapshot.get('texts', []))}",
        ]
        font = QFont()
        if self.overlay_font_family:
            font = QFont(self.overlay_font_family)
        font.setPixelSize(15)
        painter.setFont(font)
        metrics = painter.fontMetrics()
        line_height = metrics.lineSpacing()
        box_width = max(metrics.horizontalAdvance(line) for line in lines) + 24
        box_height = line_height * len(lines) + 16
        origin = QPointF(target.left() + 12, target.top() + 12)
        box = QRectF(origin.x(), origin.y(), box_width, box_height)
        painter.fillRect(box, QColor(0, 0, 0, 170))
        painter.setPen(QColor(245, 245, 245))
        y = origin.y() + 8 + metrics.ascent()
        for line in lines:
            painter.drawText(QPointF(origin.x() + 12, y), line)
            y += line_height


class PreviewWindow(QMainWindow):
    def __init__(self, client: BridgeClient, overlay_font_family: str | None = None) -> None:
        super().__init__()
        self.client = client
        self.info = client.request("info")["config"]
        self.state = "paused"
        self.tick = 0
        self.timer = QTimer(self)
        self.timer.timeout.connect(self._on_timer)
        self.last_time = time.monotonic()
        self.syncing_slider = False

        self.setWindowTitle(
            f"FrameCore Preview — {self.info['project_name']} / {self.info['frame_id']}"
        )
        central = QWidget()
        layout = QVBoxLayout(central)
        self.canvas = PreviewCanvas()
        self.canvas.info = self.info
        self.canvas.overlay_font_family = overlay_font_family
        layout.addWidget(self.canvas, stretch=1)

        controls = QHBoxLayout()
        self.play_button = QPushButton("Play")
        self.play_button.clicked.connect(self.toggle_play)
        self.step_button = QPushButton("Step")
        self.step_button.clicked.connect(self.step_frame)
        self.slider = QSlider(Qt.Orientation.Horizontal)
        self.slider.setRange(0, int(self.info["duration"]))
        self.slider.sliderMoved.connect(self.seek_to)
        self.tick_label = QLabel("0")
        self.tick_label.setMinimumWidth(80)
        controls.addWidget(self.play_button)
        controls.addWidget(self.step_button)
        controls.addWidget(self.slider, stretch=1)
        controls.addWidget(self.tick_label)
        layout.addLayout(controls)

        self.status_label = QLabel("ready")
        self.status_label.setAlignment(Qt.AlignmentFlag.AlignLeft)
        layout.addWidget(self.status_label)
        self.setCentralWidget(central)
        self.resize(1280, 800)

        self.refresh_render()

    def _apply_state(self, response: dict) -> None:
        if not response.get("ok", False):
            self.status_label.setText(f"error: {response.get('error', 'unknown')}")
            return
        self.state = response.get("state", "paused")
        self.tick = int(response.get("tick", 0))
        self.status_label.setText(
            f"state={self.state} tick={self.tick}/{self.info['duration']}"
        )
        self.play_button.setText("Pause" if self.state == "playing" else "Play")
        self.syncing_slider = True
        self.slider.setValue(self.tick)
        self.syncing_slider = False
        self.tick_label.setText(str(self.tick))

    def refresh_render(self) -> None:
        response = self.client.request("render")
        self._apply_state(response)
        if not response.get("ok", False):
            return
        png_bytes = base64.b64decode(response["png_base64"])
        if self.info.get("backend") is None:
            info_response = self.client.request("info")
            if info_response.get("ok", False) and info_response.get("config"):
                self.info = info_response["config"]
        self.canvas.set_frame(
            png_bytes,
            response.get("snapshot", {}),
            self.state,
            self.tick,
        )
        self.canvas.info = self.info

    def set_tick(self, tick: int) -> None:
        response = self.client.request("seek", tick=tick)
        self._apply_state(response)
        self.refresh_render()

    def seek_to(self, tick: int) -> None:
        response = self.client.request("seek", tick=int(tick))
        self._apply_state(response)
        if response.get("ok", False):
            self.refresh_render()

    def toggle_play(self) -> None:
        if self.state == "playing":
            self.timer.stop()
            self._apply_state(self.client.request("pause"))
            self.refresh_render()
            return
        if self.state == "completed":
            self._apply_state(self.client.request("seek", tick=0))
        response = self.client.request("play")
        self._apply_state(response)
        if response.get("ok", False):
            self.last_time = time.monotonic()
            interval = max(1, int(1000 / max(1, int(self.info["target_fps"]))))
            self.timer.start(interval)
            self.refresh_render()

    def step_frame(self) -> None:
        self.timer.stop()
        self._apply_state(self.client.request("step"))
        self.refresh_render()

    def _on_timer(self) -> None:
        now = time.monotonic()
        elapsed = now - self.last_time
        self.last_time = now
        ticks = int(elapsed * int(self.info["ticks_per_second"]))
        if ticks <= 0:
            return
        response = self.client.request("advance", ticks=ticks)
        self._apply_state(response)
        if self.state == "completed":
            self.timer.stop()
        self.refresh_render()

    def closeEvent(self, event: object) -> None:  # noqa: N802 (Qt naming)
        self.timer.stop()
        self.client.close()
        super().closeEvent(event)  # type: ignore[arg-type]


def parse_args(argv: list[str]) -> argparse.Namespace:
    root = repo_root()
    parser = argparse.ArgumentParser(description="FrameCore minimal Qt 6 preview shell")
    parser.add_argument("--config", type=Path, default=root / "config" / "editor.toml")
    parser.add_argument("--project", type=Path, default=root / "examples" / "hello" / "project.json")
    parser.add_argument("--frame", default="frame.heroine_entrance")
    parser.add_argument("--root", type=Path, default=None)
    parser.add_argument(
        "--font",
        type=Path,
        default=root / "assets" / "fonts" / "ZCOOLQingKeHuangYou-Regular.ttf",
    )
    parser.add_argument("--bridge", type=Path, default=None)
    parser.add_argument(
        "--capture",
        type=Path,
        default=None,
        help="Offscreen capture mode: render tick into PNG and exit",
    )
    parser.add_argument(
        "--capture-overlay",
        action="store_true",
        help="In capture mode, grab the widget with debug overlays instead of the native image",
    )
    parser.add_argument("--tick", type=int, default=0)
    return parser.parse_args(argv)


def load_overlay_font(font_path: Path | None) -> str | None:
    if font_path is None or not font_path.exists():
        return None
    family_id = QFontDatabase.addApplicationFont(str(font_path))
    if family_id < 0:
        return None
    families = QFontDatabase.applicationFontFamilies(family_id)
    return families[0] if families else None


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    bridge_path = args.bridge if args.bridge is not None else default_bridge_path()
    if args.capture is not None:
        app = QApplication(["framecore-preview", "-platform", "offscreen"])
        overlay_font = load_overlay_font(args.font)
        client = BridgeClient(
            bridge_path, args.config, args.project, args.frame, args.root, args.font
        )
        try:
            window = PreviewWindow(client, overlay_font)
            window.set_tick(args.tick)
            app.processEvents()
            if args.capture_overlay:
                window.resize(1280, 800)
                window.show()
                app.processEvents()
                image = window.canvas.grab().toImage()
            else:
                image = window.canvas.native_image()
            if image.isNull():
                raise SystemExit("capture failed: preview has no rendered image")
            args.capture.parent.mkdir(parents=True, exist_ok=True)
            if not image.save(str(args.capture), "PNG"):
                raise SystemExit(f"capture failed: could not write {args.capture}")
            print(f"captured tick={args.tick} to {args.capture} ({image.width()}x{image.height()})")
            window.close()
        finally:
            client.close()
        return 0

    app = QApplication(sys.argv)
    overlay_font = load_overlay_font(args.font)
    client = BridgeClient(
        bridge_path, args.config, args.project, args.frame, args.root, args.font
    )
    window = PreviewWindow(client, overlay_font)
    window.show()
    return app.exec()


if __name__ == "__main__":
    raise SystemExit(main())
