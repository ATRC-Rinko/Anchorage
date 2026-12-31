# Phase 1 · T1.8 本地实现记录（Qt 6 最小预览壳 + Editor Bridge）

- 日期：2026-12-31
- 范围：T1.8（Editor Bridge v0、Qt 6 最小预览壳、播放/暂停/逐帧/seek、Debug 覆盖层读取配置、交互与一致性验证）
- 提交：731fd9060503540364e7c1893d6dd30a3c6958fb（Phase 1 主体提交；本记录以单独提交加入）
- 所用配置文件：`config/framecore.toml`、`config/editor.toml`（均显式传入；未使用任何环境变量开关）
- 环境：Windows；`x86_64-pc-windows-msvc`；rustc 1.100.0；Cargo 1.100.0；Python 3.12；PySide6 6.8.3（Qt 6.8 LTS，LGPLv3，`apps/preview/requirements.txt`）
- GPU：NVIDIA GeForce RTX 5080（Vulkan，wgpu 26.0.1）
- 构建：默认 test/dev profile（性能阈值与 Release 基准仍属 T1.9）

## 交付物

| 产物 | 位置 |
| --- | --- |
| D2 决策 ADR | `docs/adr/0006-qt6-preview-shell.md`（PySide6 6.8.3 wheel、LGPLv3、JSON-lines Bridge） |
| 预览壳架构说明 | `docs/architecture/preview-shell.md` |
| Editor Bridge 库 | `crates/editor-bridge`（`framecore-editor-bridge`）：`EditorBridge`、`BridgeRequest`、`BridgeResponse`、`BridgeConfigInfo`、`read_font_file` |
| Bridge 进程 | `apps/bridge`（`framecore-bridge`）：显式 `--config/--project/--frame/--root/--font`，stdio JSON-lines |
| Qt 6 预览壳 | `apps/preview/framecore_preview.py`（PySide6 6.8.3） |
| Python 依赖锁定 | `apps/preview/requirements.txt`（`PySide6==6.8.3`） |
| 编辑器预览配置 | `config/editor.toml`（EngineConfig schema v1；debug 覆盖层开启） |
| 自动化一致性检查 | `apps/preview/check_preview_consistency.py` |

## 实现要点

- Bridge 协议操作：`info`、`state`、`snapshot`、`render`、`play`、`pause`、`step`、`seek`、`advance`、`confirm_input`、`signal`。
- 响应包含 `ok`、`tick`、`state`、完整确定性 `events`；`snapshot` 使用共享 `FramePresentation`；`render` 使用共享 `WgpuRenderer` 并返回 base64 PNG；`info` 返回 `BridgeConfigInfo`（含 `debug_enabled`/`show_frame_stats`/`show_safe_areas`/`target_fps`/时间基/分辨率/后端与适配器）。
- Qt 预览壳不实现动画、文本、时间推进或渲染算法：
  - Play/Pause 调用 Bridge `play`/`pause`；Qt 定时器把经过时间按 `ticks_per_second` 换算成整数 tick 的 `advance` 请求；
  - Step 调用 Bridge `step`；滑块调用 Bridge `seek`；
  - 画面直接来自 Bridge `render` 返回的 PNG；
  - Debug 覆盖层由 `config/editor.toml` 的 `debug.enabled` 总开关 + `show_frame_stats` / `show_safe_areas` 控制；`show_safe_areas` 绘制 90%/80% 安全框，`show_frame_stats` 绘制 frame/tick/state/fps/timebase/backend/adapter/visuals/texts 信息。
- 无环境变量依赖：离屏捕获模式显式使用 `QApplication(["framecore-preview", "-platform", "offscreen"])`；GUI 模式直接启动；Rust 与 Python 均不读取配置类环境变量。
- PySide6 LGPLv3 以动态库 wheel 方式使用；`.venv/` 被 `.gitignore` 忽略，不提交二进制。
- GPU 测试串行化：`crates/render/tests/render_tests.rs` 增加 `gpu_lock()`（进程内 Mutex），避免多个测试并发创建 wgpu 实例时在部分驱动上长时间阻塞；这是测试基础设施修正，不改变被测语义。

## 已执行验证

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
cargo build -p framecore-bridge-bin --locked
.\.venv\Scripts\python.exe apps\preview\check_preview_consistency.py
.\.venv\Scripts\python.exe apps\preview\framecore_preview.py `
  --config config/editor.toml --tick 651 --capture-overlay --capture build\preview-overlay.png
```

结果：

- `cargo fmt --all --check`、`cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` 退出码 0。
- `cargo test --workspace --locked` 共 86 项通过、0 失败、0 忽略（animation 10、asset 7、CLI 9、config 8、core 单元 7、core 集成 17、editor-bridge 6、render 6、runtime 11、text 5；新增 config/editor.toml 合法性 1 项与 editor-bridge 6 项）。
- `apps/preview/check_preview_consistency.py` 输出：
  ```text
  OK preview controls (play/pause/step/seek) use the shared scheduler
  OK snapshots identical and GPU PNGs pixel-exact at 7 ticks
  OK Qt preview capture matches headless PNG at tick 300
  OK Qt preview capture matches headless PNG at tick 651
  OK debug overlay flags come from explicit TOML config files and change widget pixels
  ALL PREVIEW CONSISTENCY CHECKS PASSED
  ```
- 样本 tick：0 / 120 / 300 / 480 / 600（Marker tick）/ 651（文本逐字中点）/ 1490（Leaving 起点）。
- Qt 离屏捕获（tick 300/651）与 CLI `render` 的 PNG 像素逐字节一致；Bridge `render` 与 CLI `render` 像素逐字节一致。
- 人工查看 `build/preview-overlay.png`：画面、90%/80% 安全框与统计覆盖层（frame/tick/state/fps/timebase/backend/adapter/visuals/texts）均正确显示；使用 `config/editor.toml` 时覆盖层改变控件像素，使用 `config/framecore.toml` 时不改变。
- Bridge 单元测试覆盖：配置字段、播放控制共享调度器、9 个 tick 的 Bridge/直接 headless 快照一致、render PNG/code 前缀或 NoAdapter、非法 JSON/未知操作错误、base64 已知向量。
- 最终复验（2026-12-31）：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`、`cargo build -p framecore-bridge-bin -p framecore-cli --locked` 退出码 0；`check_preview_consistency.py` 全部通过；`apps/`、`crates/` 中 `std::env::var*`、`env!`、`option_env!`、`dotenv`、`os.environ` 检索命中 0。

## 与验收项的对应关系

- A1.7 的编辑器预览与运行时一致性（Phase 1 本地口径）：预览壳只通过共享运行时获取场景状态；5+ 采样 tick（本记录为 7 个）逻辑快照一致、截图在默认容差内（实际像素级一致）；播放/暂停/逐帧/拖动位置均走同一调度器。
- A1.6 的播放控制仍由 `framecore-runtime` 单元测试与 Bridge 单元测试覆盖。
- 未覆盖：G1 证据包的 R1/Release 基准、完整真实美术/音频素材与最终 G1 阶段门；这些属于 T1.9。

## 已知限制

- Qt 壳为最小预览（无多面板、时间轴、属性检查器；这些在 Phase 2 任务 T2.1+）。
- Editor Bridge 为 JSON-lines 进程桥，不是 C ABI/受控 FFI（T2.1 再评估）；协议与共享运行时边界已固定。
- PySide6/Qt LGPLv3 发布合规需在 T6.7 前按实际发布方式复核。
- 非 Windows 平台上的 PySide6 预览壳未在本轮环境验证。
- 预览播放使用宿主定时器推进 `advance`，不承诺实时性能帧率；R1 性能验收在 T1.9/G2 测量。
