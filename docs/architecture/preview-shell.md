# Phase 1 最小预览壳与 Editor Bridge v0（T1.8）

- 状态：本地实现（2026-12-31）
- 规范依据：[ADR-0002](../adr/0002-file-based-configuration.md)、[ADR-0006](../adr/0006-qt6-preview-shell.md)

## 1. 组成

```text
Qt 6 Preview (PySide6 6.8.3, apps/preview/framecore_preview.py)
        │  JSON-lines over stdin/stdout（受控协议）
        ▼
framecore-bridge (Rust, crates/editor-bridge + apps/bridge)
        │  FrameSession / FrameScheduler / FramePresentation
        │  WgpuRenderer（headless 离屏 + PNG 读回）
        ▼
共享运行时（framecore-runtime / animation / text / render / asset）
```

- Qt 壳不包含动画、文本、时间推进或渲染算法；只显示 Bridge 返回的 PNG 与状态，并把播放/暂停、逐帧、拖动 seek 翻译为 Bridge 请求。
- Bridge 不读取墙钟；播放时由 Qt 宿主定时器把经过时间换算成整数 tick 增量的 `advance` 请求。
- 截图路径与 CLI `render` 完全相同，均为 `WgpuRenderer::render_snapshot(session.snapshot())`。

## 2. 启动预览壳

```powershell
# 一次性准备（不提交 .venv）
python -m venv .venv
.\.venv\Scripts\python.exe -m pip install -r apps\preview\requirements.txt

# 构建 Bridge 与 CLI
cargo build -p framecore-bridge-bin -p framecore-cli --locked

# 启动 GUI（显式传入配置文件；调试覆盖层只由 config/editor.toml 决定）
.\.venv\Scripts\python.exe apps\preview\framecore_preview.py `
  --config config/editor.toml `
  --project examples/hello/project.json `
  --frame frame.heroine_entrance `
  --font assets/fonts/ZCOOLQingKeHuangYou-Regular.ttf
```

GUI 交互：
- **Play/Pause**：调用 Bridge `play`/`pause`；播放时定时器按 `config` 的 `target_fps` 触发，按 `ticks_per_second` 把经过时间换算为 `advance` 请求；
- **Step**：调用 Bridge `step`（按项目时间基 `ticks_per_frame` 前进一帧）；
- **滑块**：调用 Bridge `seek`；
- 窗口底部显示共享调度器状态与 tick；
- Debug 覆盖层：`debug.enabled` 为总开关；`show_safe_areas` 画 90%/80% 安全框；`show_frame_stats` 画帧号、tick/状态、fps/timebase、后端、适配器、可视/文本数量。

## 3. Editor Bridge 协议（v0）

请求（单行 JSON，带 `op`）：

```json
{"op":"info"}
{"op":"state"}
{"op":"snapshot"}
{"op":"render"}
{"op":"play"}
{"op":"pause"}
{"op":"step"}
{"op":"seek","tick":300}
{"op":"advance","ticks":10}
{"op":"confirm_input"}
{"op":"signal","name":"next"}
```

响应字段：
- `ok: bool`，失败时 `error` 为定位信息；
- `tick: u64`、`state: "paused"|"playing"|"waiting_input"|"waiting_signal"|"completed"`、`events: SchedulerEvent[]`；
- `snapshot?: RuntimeSnapshot`（`snapshot`/`render`）；
- `png_base64?: string`（成功 `render` 的 sRGB PNG）；
- `config?: BridgeConfigInfo`（`info`：项目/Frame/时间基/分辨率/target_fps/debug 开关/后端与适配器）。

`framecore-bridge` 启动示例：

```powershell
cargo run -p framecore-bridge-bin --locked -- `
  --config config/editor.toml `
  --project examples/hello/project.json `
  --frame frame.heroine_entrance `
  --font assets/fonts/ZCOOLQingKeHuangYou-Regular.ttf
```

## 4. 离屏捕获与自动化一致性验证

```powershell
# 离屏保存 Qt 预览画面（原生分辨率，与 CLI render 像素对照）
.\.venv\Scripts\python.exe apps\preview\framecore_preview.py `
  --config config/framecore.toml `
  --tick 651 --capture build\preview-651.png

# 带 Debug 覆盖层的窗口截图（验证覆盖层绘制）
.\.venv\Scripts\python.exe apps\preview\framecore_preview.py `
  --config config/editor.toml `
  --tick 651 --capture-overlay --capture build\preview-overlay.png

# 完整一致性检查（7 个样本 tick + 2 个 Qt 捕获 + 交互控制 + 配置开关）
.\.venv\Scripts\python.exe apps\preview\check_preview_consistency.py
```

`--capture` 不依赖系统环境变量：脚本显式传入 `QApplication(["framecore-preview", "-platform", "offscreen"])`；GUI 模式直接启动。

## 5. 配置接入

- `config/framecore.toml`：默认运行配置，debug 开关关闭；
- `config/editor.toml`：编辑器预览配置，`debug.enabled=true`、`show_frame_stats=true`、`show_safe_areas=true`、`target_fps=60`；
- Bridge 用 `EngineConfig::load` 严格加载显式 `--config` 文件；未知字段/枚举、非法值拒绝；不提供 `--debug`、`--backend` 等行为参数；
- Qt 壳不直接解析 TOML，而是消费 Bridge `info.config` 返回的已校验配置字段。

## 6. 测试与已知限制

- Rust 测试：`crates/editor-bridge` 覆盖协议解析、配置字段、播放控制共享调度器、9 个 tick 的快照一致性、render PNG/无适配器、非法请求错误与 base64 向量；`crates/config` 增加 `config/editor.toml` 合法性测试。
- Python 自动化：`apps/preview/check_preview_consistency.py` 全部通过（见 `docs/planning/phase-1-t18-record.md`）。
- 当前 Qt 壳为最小预览（无多面板/时间轴/属性面板），属于 Phase 2 编辑器任务；当前 Bridge 为进程级 JSON-lines，不是 C ABI FFI（T2.1）。
- PySide6 LGPLv3 许可与发布合规在 T6.7 前按发布方式复核。
