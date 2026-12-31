#!/usr/bin/env python3
"""Automated preview/runtime consistency check (T1.8 / A1.7).

Compares for several sample ticks:
- Editor Bridge snapshots vs CLI headless snapshots (must be identical);
- Editor Bridge rendered PNG vs CLI rendered PNG (pixel-exact);
- Qt preview capture pixels vs headless CLI PNG (pixel-exact);
- preview playback controls go through the shared scheduler;
- debug overlay flags come from the explicit TOML config files.

No environment variables are read or set by this script.
"""

from __future__ import annotations

import base64
import json
import subprocess
import sys
import tempfile
from pathlib import Path

from PySide6.QtGui import QImage

ROOT = Path(__file__).resolve().parents[2]
CONFIG = ROOT / "config" / "framecore.toml"
EDITOR_CONFIG = ROOT / "config" / "editor.toml"
PROJECT = ROOT / "examples" / "hello" / "project.json"
FRAME = "frame.heroine_entrance"
FONT = ROOT / "assets" / "fonts" / "ZCOOLQingKeHuangYou-Regular.ttf"
SAMPLE_TICKS = [0, 120, 300, 480, 600, 651, 1490]


def binary(name: str) -> Path:
    for candidate in (
        ROOT / "target" / "debug" / f"{name}.exe",
        ROOT / "target" / "debug" / name,
        ROOT / "target" / "release" / f"{name}.exe",
        ROOT / "target" / "release" / name,
    ):
        if candidate.exists():
            return candidate
    raise SystemExit(f"binary `{name}` not found under target/")


CLI = binary("framecore")
BRIDGE = binary("framecore-bridge")


class Bridge:
    def __init__(self, config: Path) -> None:
        self.process = subprocess.Popen(
            [
                str(BRIDGE),
                "--config",
                str(config),
                "--project",
                str(PROJECT),
                "--frame",
                FRAME,
                "--font",
                str(FONT),
            ],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            bufsize=1,
        )

    def request(self, op: str, **fields: object) -> dict:
        assert self.process.stdin is not None and self.process.stdout is not None
        payload = {"op": op, **fields}
        self.process.stdin.write(json.dumps(payload) + "\n")
        self.process.stdin.flush()
        line = self.process.stdout.readline()
        if not line:
            raise RuntimeError(f"bridge closed: {self.process.stderr.read() if self.process.stderr else ''}")
        return json.loads(line)

    def close(self) -> None:
        if self.process.stdin is not None:
            self.process.stdin.close()
        self.process.wait(timeout=5)


def cli_snapshot(tick: int) -> dict:
    result = subprocess.run(
        [
            str(CLI),
            "--config",
            str(CONFIG),
            "snapshot",
            str(PROJECT),
            FRAME,
            str(tick),
        ],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=True,
    )
    return json.loads(result.stdout)


def cli_render(tick: int, output: Path) -> None:
    subprocess.run(
        [
            str(CLI),
            "--config",
            str(CONFIG),
            "render",
            str(PROJECT),
            FRAME,
            str(tick),
            str(output),
            "--font",
            str(FONT),
        ],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=True,
    )


def image_bytes_from_path(path: Path) -> tuple[int, int, bytes]:
    image = QImage(str(path))
    if image.isNull():
        raise RuntimeError(f"failed to load image {path}")
    converted = image.convertToFormat(QImage.Format.Format_RGBA8888)
    width, height = converted.width(), converted.height()
    pointer = converted.constBits()
    if hasattr(pointer, "tobytes"):
        data = pointer.tobytes()
    else:  # pragma: no cover - older PySide6
        data = bytes(pointer)
    stride = converted.bytesPerLine()
    if stride == width * 4:
        return width, height, data
    rows = b"".join(data[row * stride : row * stride + width * 4] for row in range(height))
    return width, height, rows


def image_bytes_from_data(png_bytes: bytes) -> tuple[int, int, bytes]:
    image = QImage.fromData(png_bytes, "PNG")
    if image.isNull():
        raise RuntimeError("failed to decode bridge PNG")
    converted = image.convertToFormat(QImage.Format.Format_RGBA8888)
    width, height = converted.width(), converted.height()
    pointer = converted.constBits()
    if hasattr(pointer, "tobytes"):
        data = pointer.tobytes()
    else:  # pragma: no cover
        data = bytes(pointer)
    stride = converted.bytesPerLine()
    if stride == width * 4:
        return width, height, data
    rows = b"".join(data[row * stride : row * stride + width * 4] for row in range(height))
    return width, height, rows


def check_snapshots_and_bridge_render(bridge: Bridge, temp: Path) -> None:
    for tick in SAMPLE_TICKS:
        seek = bridge.request("seek", tick=tick)
        assert seek["ok"], seek
        snapshot = bridge.request("snapshot")
        assert snapshot["ok"], snapshot
        assert snapshot["snapshot"] == cli_snapshot(tick), f"snapshot differs at tick {tick}"

        rendered = bridge.request("render")
        assert rendered["ok"], rendered
        bridge_png = base64.b64decode(rendered["png_base64"])
        output = temp / f"cli-{tick}.png"
        cli_render(tick, output)
        if image_bytes_from_data(bridge_png) != image_bytes_from_path(output):
            raise AssertionError(f"bridge PNG differs from CLI PNG at tick {tick}")
    print(f"OK snapshots identical and GPU PNGs pixel-exact at {len(SAMPLE_TICKS)} ticks")


def check_preview_capture(temp: Path, tick: int) -> None:
    capture = temp / f"preview-{tick}.png"
    subprocess.run(
        [
            sys.executable,
            str(ROOT / "apps" / "preview" / "framecore_preview.py"),
            "--config",
            str(CONFIG),
            "--project",
            str(PROJECT),
            "--frame",
            FRAME,
            "--font",
            str(FONT),
            "--tick",
            str(tick),
            "--capture",
            str(capture),
        ],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=True,
    )
    headless = temp / f"headless-{tick}.png"
    cli_render(tick, headless)
    if image_bytes_from_path(capture) != image_bytes_from_path(headless):
        raise AssertionError(f"Qt preview capture differs from headless PNG at tick {tick}")
    print(f"OK Qt preview capture matches headless PNG at tick {tick}")


def check_controls(bridge: Bridge) -> None:
    bridge.request("seek", tick=0)
    assert bridge.request("play")["state"] == "playing"
    assert bridge.request("advance", ticks=100)["tick"] == 100
    assert bridge.request("pause")["state"] == "paused"
    assert bridge.request("advance", ticks=50)["tick"] == 100
    stepped = bridge.request("step")
    assert stepped["tick"] == 110 and stepped["ok"]
    sought = bridge.request("seek", tick=300)
    assert sought["tick"] == 300
    assert bridge.request("render")["snapshot"] == cli_snapshot(300)
    print("OK preview controls (play/pause/step/seek) use the shared scheduler")


def check_config_flags(temp: Path) -> None:
    normal = Bridge(CONFIG)
    try:
        info = normal.request("info")["config"]
        assert not info["debug_enabled"]
        assert not info["show_frame_stats"]
        assert not info["show_safe_areas"]
    finally:
        normal.close()

    editor = Bridge(EDITOR_CONFIG)
    try:
        info = editor.request("info")["config"]
        assert info["debug_enabled"]
        assert info["show_frame_stats"]
        assert info["show_safe_areas"]
        assert info["target_fps"] == 60
    finally:
        editor.close()

    overlay_editor = temp / "overlay-editor.png"
    overlay_plain = temp / "overlay-plain.png"
    for config, output in ((EDITOR_CONFIG, overlay_editor), (CONFIG, overlay_plain)):
        subprocess.run(
            [
                sys.executable,
                str(ROOT / "apps" / "preview" / "framecore_preview.py"),
                "--config",
                str(config),
                "--project",
                str(PROJECT),
                "--frame",
                FRAME,
                "--font",
                str(FONT),
                "--tick",
                "651",
                "--capture-overlay",
                "--capture",
                str(output),
            ],
            capture_output=True,
            text=True,
            encoding="utf-8",
            check=True,
        )
    assert image_bytes_from_path(overlay_editor) != image_bytes_from_path(overlay_plain), (
        "debug overlays from config/editor.toml should change the Qt widget pixels"
    )
    print("OK debug overlay flags come from explicit TOML config files and change widget pixels")


def main() -> int:
    with tempfile.TemporaryDirectory(prefix="framecore-preview-check-") as temp_dir:
        temp = Path(temp_dir)
        bridge = Bridge(CONFIG)
        try:
            check_controls(bridge)
            check_snapshots_and_bridge_render(bridge, temp)
        finally:
            bridge.close()
        check_preview_capture(temp, 300)
        check_preview_capture(temp, 651)
        check_config_flags(temp)
    print("ALL PREVIEW CONSISTENCY CHECKS PASSED")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
