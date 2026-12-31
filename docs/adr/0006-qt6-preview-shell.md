# ADR-0006：Qt 6 预览壳获取方式、许可与 Editor Bridge v0（关闭 D2）

- 状态：已接受（2026-12-31）
- 关联：设计文档 §7、§9.5、§18；任务 T1.8、T2.1；待决策项 D2；验收 A1.7、A2.1
- 配套：[ADR-0002 文件配置](0002-file-based-configuration.md)、[ADR-0004 GPU 后端](0004-gpu-backend-wgpu.md)、[ADR-0005 渲染语义](0005-render-color-blend-semantics.md)

## 背景

任务图要求 T1.8 开始前关闭 D2：Qt 6 的获取方式、许可、支持版本与部署方式。当前开发机未安装 Qt 6 C++ SDK，也没有 MSVC `cl.exe`；直接在线安装 Qt C++ 套件成本高且会引入未验证的编译链。T1.8 的目标是“最小预览壳 + Editor Bridge v0”，关键是预览与运行时共享同一套逻辑，而不是在 Phase 1 就锁定最终编辑器 UI 技术栈。

## 决策

1. **Phase 1 预览壳使用 Qt 6 官方 Python 绑定 PySide6 6.8.3（Qt 6.8 LTS）。**
   - 获取方式：PyPI wheel，通过 `apps/preview/requirements.txt` 固定版本；本地虚拟环境 `.venv/` 仅用于开发运行，被 `.gitignore` 忽略，不提交二进制。
   - 许可：PySide6 / Qt 6 采用 **LGPLv3**；预览壳以动态链接 wheel 内 Qt 库的方式使用，不修改 Qt 源码、不静态链接；来源与许可说明随 `requirements.txt` 记录。若后续发布闭源二进制，按 LGPL 合规要求提供替换 Qt 库与重新链接能力或改用商业许可（T6.7 再核查）。
   - 支持平台：当前验证 Windows x64（Python 3.12 + PySide6 6.8.3）；Linux/macOS 可在后续环境使用同一 wheel 版本验证。
2. **Qt 壳不实现任何表现算法。** `apps/preview/framecore_preview.py` 只负责：
   - 启动 `framecore-bridge` 子进程并发送 JSON-lines 命令；
   - 显示 Bridge 返回的 PNG 截图（`QImage`）；
   - 提供播放/暂停、逐帧、拖动 seek 控件，并把用户动作翻译为 Bridge 命令；
   - 根据 Bridge `info.config` 中的 `debug.enabled` / `debug.show_frame_stats` / `debug.show_safe_areas` 绘制调试覆盖层。
   Qt 侧没有动画采样、文本逐字、时间推进或渲染资源逻辑；这些全部来自 Rust 共享运行时。
3. **Editor Bridge v0 为受控 JSON-lines stdio 进程桥**（`crates/editor-bridge` + `apps/bridge`）：
   - 启动参数只接受显式路径：`--config <TOML>`、`--project <project.json>`、`--frame <id>`，可选 `--root <dir>`、`--font <file>`；不提供行为开关，不读取环境变量。
   - 请求/响应均为单行 JSON；请求 `op` 取值：`info`、`state`、`snapshot`、`render`、`play`、`pause`、`step`、`seek{tick}`、`advance{ticks}`、`confirm_input`、`signal{name}`。
   - 响应包含 `ok`、`tick`、`state`、完整确定性 `events`；`snapshot`/`render` 附带 `RuntimeSnapshot`；`render` 附带 base64 PNG；`info` 附带配置与调试开关。
   - 非法 JSON/未知操作返回 `ok:false` 错误响应，不崩溃；stdout 只输出协议 JSON，stderr 用于启动错误。
   - 连接信息：`config/editor.toml` 是与 `config/framecore.toml` 同一 `EngineConfig` schema 的显式编辑器预览配置（debug 覆盖层开关为 true）。
4. **C ABI/FFI 与 C++ Qt 编辑器不是 Phase 1 的要求。** T2.1 将建立正式编辑器壳时，可评估继续使用 PySide6 或切换到 Qt 6 C++ + C ABI；无论哪种，Editor Bridge 的协议语义、`FrameSession`/`RenderBackend` 共享边界与确定性快照应保持不变。
5. **验证口径**：`apps/preview/check_preview_consistency.py` 自动验证：
   - 7 个采样 tick（0/120/300/480/600/651/1490）的 Bridge `snapshot` 与 CLI `snapshot` 完全一致；
   - Bridge `render` 与 CLI `render` 的 PNG 像素逐字节一致；
   - Qt 离屏捕获（tick 300、651）与 headless PNG 像素一致；
   - play/pause/advance/step/seek 均反映共享调度器状态；
   - `config/editor.toml` 开启调试覆盖层会改变 Qt 控件像素，而 `config/framecore.toml` 关闭时不会。

## 后果

- D2 对 Phase 1 关闭：T1.8 已可在本机运行与自动化验证；T1.8 不再阻塞。
- Python/PySide6 仅用于预览壳，不进入核心 Rust 依赖图；核心 crate 不依赖 Python。
- 发布与许可合规（Qt LGPLv3 声明、动态库替换能力）必须在 G6a/T6.7 前按发布方式再次复核。
- 如未来改回 C++ Qt SDK，JSON-lines 协议与共享 Rust 运行时不变，仅替换 UI 壳与传输适配层。
