# Phase 1 · T1.3–T1.6 本地实现记录

- 日期：2026-12-31
- 范围：T1.3（调度器/播放状态机）、T1.4（资源索引与加载 v0）、T1.5（绑定求值与动画采样）、T1.6（文本运行时）；附带共享逻辑快照与 CLI `snapshot`（为 T1.9/A1.7 的 headless 一侧做准备）
- 提交：731fd9060503540364e7c1893d6dd30a3c6958fb（Phase 1 主体提交；本记录以单独提交加入）
- 所用配置文件：`config/framecore.toml`（未使用任何环境变量开关）
- 环境：Windows；`x86_64-pc-windows-msvc`；rustc 1.100.0；Cargo 1.100.0
- 构建：默认 test/dev profile（本任务不声明性能指标）

## 交付物

| 任务 | 产物 |
| --- | --- |
| T1.3 | `crates/runtime`：`FrameScheduler`、`PlaybackState`、`ExitTrigger`、`SchedulerEvent`、`SchedulerError`；`FramePresentation`/`FrameSession`/`RuntimeSnapshot` 共享逻辑快照 |
| T1.4 | `crates/asset`：`AssetIndex`、`AssetLoader`、`AssetFormat`、`AssetError`、`LoadedAsset`、`FallbackLoad`、`AssetPreloader`、`PreloadReport`、`AssetCache`、`content_hash` |
| T1.5 | `crates/animation`：`apply_easing`、`sample_keyframes`、`sample_animation`、`evaluate_frame`、`EvaluatedVisual`、`SceneSnapshot` |
| T1.6 | `crates/text`：`TextRuntime`、`TextState`、`TextSample` |
| 集成 | `crates/engine-core` 公开 `is_safe_relative_asset_path`；CLI 新增 `snapshot <project.json> <frame> <tick>` 与 `assets <project.json> [--root <dir>]`；`docs/architecture/runtime-v0.md` |

## 关键契约

- 调度器：初始 Paused@0；`advance_ticks` 仅 Playing 生效；`step_frame` 仅 Paused 生效且按 `timebase.ticks_per_frame()` 推进；`seek` 置 Paused 且 `[0, duration]` 合法；向前跨过 Marker 按 `[from, to)` 触发一次；`ExitTrigger::{Time, WaitForInput, Signal}`；事件日志完全由调用序列决定。
- 资源：安全相对路径 + 唯一 ID；缺失/读取失败/空文件/格式不匹配均为带 ID 与路径的 `AssetError`；Image/Audio/Font 做魔数签名校验；64 位 FNV-1a 内容哈希；后台线程按请求顺序预取并聚合报告；缓存只保存成功结果。
- 动画：半开区间与关键帧边界、Step/Linear/EaseIn/EaseOut/EaseInOut/CubicBezier（64 次二分）；同目标同属性按 `(priority, track index, clip index)` 升序应用 override/additive/weighted；`scale` 为乘数；输出按 `(layer, z_order, track index, clip index)` 排序。
- 文本：`typing_ticks = max(1, ceil(N * TPS / CPS))`；`leaving_ticks = min(ticks_per_frame, duration)`；Hidden→Entering→Typing→Completed→Leaving→Hidden；按 Unicode 标量值计算与切片。
- 共享快照：`RuntimeSnapshot { tick, visuals, texts }`，CLI `snapshot` 无 GPU 输出规范化 JSON。

## 已执行验证

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
cargo run -p framecore-cli --locked -- --config config/framecore.toml snapshot examples/hello/project.json frame.heroine_entrance 651
```

结果：

- `fmt`、`clippy -D warnings` 退出码 0。
- `cargo test` 截至 T1.7 完成后共 79 项通过、0 失败、0 忽略：animation 10、asset 7、CLI 9、config 7、core 单元 7、core 集成 17、render 6、runtime 11、text 5（T1.3–T1.6 完成时为 72 项，随后新增 T1.7 的 6 项 GPU 测试与 1 项 CLI render 测试）。
- 示例快照（tick 651）输出 2 个可视绑定（`clip.bg` layer 0、`clip.heroine` layer 10，opacity 1.0）与 1 个文本样本（`typing`、`visible_chars=1`、`visible_text="你"`、`total_chars=6`）。
- `assets examples/hello/project.json` 在 T1.7 加入生成演示图像后按预期返回非 0，并列出 1 个带 ID 与相对路径的 `Missing` 诊断（`asset.audio.opening`；示例工程仍无音频文件）。

## 与验收项的对应关系

- A1.1：沿用 T1.1/T1.2 的时间基测试。
- A1.2 的区间边界、层级/z 序与多绑定同时可见：`framecore-animation` 测试覆盖 `start-1`/`start`/`end-1`/`end` 与层/z 排序。
- A1.4 的缓动、关键帧边界与冲突规则：`framecore-animation` 测试覆盖公式、边界、override/additive/weighted、优先级/声明顺序与 scale 乘数。
- A1.5 的文本状态与 Unicode 前缀：`framecore-text` 测试覆盖 599/600/601/1150/1151/1489/1490/1499/1500 边界与 CJK/拉丁混排全 tick 前缀检查。
- A1.6 的暂停、逐帧、seek、重复运行确定性：`framecore-runtime` 测试覆盖状态机、三种退出触发器、Marker 与相同脚本事件序列一致。
- A1.8 的资源错误诊断：`framecore-asset` 测试覆盖缺失、空文件、错误格式、未知 ID、危险路径、重复 ID、预取顺序与缓存；解析/迁移测试沿用 T1.2。
- 尚未覆盖：GPU 上传/混合/像素结果（T1.7）、Qt 预览与截图一致性（T1.8）、真实素材与 G1 证据包（T1.9）。

## 已知限制与待办

- D1（GPU 后端选型）与 D2（Qt 6 获取/许可）未关闭，因此未开始 T1.7/T1.8，也没有宣称 G1 通过。
- D5（参考硬件 R1）未关闭；本记录不包含性能阈值或 Release 基准。
- 音频时钟只有 ADR-0003 契约与调度器空实现（无真实音频设备）；真实音频播放属 T2.6/T4.3。
- 资源内容哈希为 FNV-1a（缓存/变更检测用途），不是密码学完整性哈希。
- 示例工程仍不含媒体文件，`AssetLoader::load_all` 会报告 3 个 `Missing` 诊断；这不影响逻辑快照命令。
