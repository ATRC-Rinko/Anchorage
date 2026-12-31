# Phase 1 运行时内核 v0（T1.3–T1.6）

- 状态：本地实现（2026-12-31）；GPU 渲染（T1.7）、Qt 预览壳（T1.8）与真实素材验收（T1.9）尚未开始
- 规范依据：[ADR-0003](../adr/0003-time-keyframes-mixing-and-audio-clock.md)、[Schema v1](../schema/v1.md)

## 1. Crate 边界

| Crate | 任务 | 职责 | 依赖 |
| --- | --- | --- | --- |
| `framecore-runtime` | T1.3 | 单 Frame 调度器、播放状态机、退出触发器、确定性事件日志；`FramePresentation` 共享逻辑快照 | `framecore-core`、`framecore-animation`、`framecore-text` |
| `framecore-asset` | T1.4 | 逻辑资产索引、安全路径解析、文件读取、签名校验、内容哈希、后台预取、缓存与诊断 | `framecore-core` |
| `framecore-animation` | T1.5 | 关键帧/缓动采样、动画混合、绑定解析、层/z 序排序、`SceneSnapshot` | `framecore-core` |
| `framecore-text` | T1.6 | 文本剪辑状态机、按 tick 逐字输出、Unicode 标量前缀、`TextSample` | `framecore-core` |

所有 crate 使用 `#![forbid(unsafe_code)]`，不读取环境变量，不读取墙钟。编辑器预览、CLI 与未来渲染器都必须复用这些求值结果，不得另写一套动画或文本算法。

## 2. 调度器与播放状态机（T1.3）

`FrameScheduler` 持有一个 `Frame`、项目时间基派生的 `step_ticks = timebase.ticks_per_frame()` 与 `ExitTrigger`：

```text
Paused --play--> Playing --到达 duration--> resolve_end()
  ^                |                              |
  +----pause-------+                              +-- Time: Completed
                                                  +-- WaitForInput: WaitingInput --confirm_input--> Completed
                                                  +-- Signal(name): WaitingSignal --匹配 signal--> Completed
```

规则：

- 初始为 `Paused`、tick 0，事件日志首项为 `FrameEntered { frame, duration }`。
- `advance_ticks(delta)` 只在 `Playing` 推进逻辑时间，delta 会被截断到 `duration`；暂停/等待/完成状态下时间不动。
- `step_frame()` 只在 `Paused` 推进一个 `step_ticks`（末步截断到 `duration`），不改变播放状态（到达终点时按触发器进入等待或完成）。
- `seek(tick)` 允许 `[0, duration]`，把调度器置为 `Paused` 并清除未消费的信号匹配；seek 本身不触发 Marker。
- 向前时间推进（`step_frame`/`advance_ticks`）跨过 Marker 时按 `[from, to)` 触发一次，同 tick 内按 `(at, id)` 排序并写入 `MarkerTriggered`。
- `WaitForInput` 在到达 duration 后等待 `confirm_input()`；`Signal(name)` 在到达 duration 前收到的匹配信号会被记住并在到达时直接完成，未收到则等待 `signal(name)`。
- 事件日志是纯数据枚举，可用于确定性回放对比；同一调用序列在同一构建/平台上产生完全相同的事件序列。

## 3. 动画与绑定求值（T1.5）

`framecore-animation` 实现 ADR-0003 的采样契约：

- `apply_easing(Easing, progress)`：Step/Linear/EaseIn/EaseOut/EaseInOut 按冻结公式；CubicBezier 以固定 64 次二分求解 `x(s)=p`。
- `sample_animation(&AnimationClip, Tick) -> Option<f32>`：区间外返回 `None`；局部 tick 落入 `[k_i.at, k_{i+1}.at)` 时使用 `k_i.easing`；到达末关键帧后保持末值。
- `evaluate_frame(&Frame, Tick) -> SceneSnapshot`：
  - 收集 `[start, end)` 内含当前 tick 的 Visual Clip；
  - 对每个目标从基准通道开始，按 `(priority, track index, clip index)` 升序应用该 tick 生效的动画（`override` / `additive` / `weighted`）；
  - `opacity` 最终夹到 `[0, 1]`，`scale` 为乘数并夹到 `>= 0`；
  - `visuals` 按 `(layer, z_order, track index, clip index)` 升序输出，即从底到顶的绘制顺序；
  - 输出是纯函数，可在无 GPU 的 CI 中序列化为规范化 JSON。

## 4. 资源索引与加载（T1.4）

- `AssetIndex::from_project(root, project)`：校验资产 ID 唯一与路径安全（复用 `framecore_core::is_safe_relative_asset_path`），解析为 `root/相对路径`；错误聚合返回。
- `AssetLoader::load(id)`：
  - `UnknownId` / `Missing` / `Read` / `Empty` / `FormatMismatch` 均带资产 ID 与相对路径；
  - 按声明 `AssetKind` 校验签名：Image 接受 PNG/JPEG/GIF/WebP/SVG，Audio 接受 OGG/WAV/FLAC，Font 接受 TTF/OTF/WOFF/WOFF2；其余类型不做固定签名约束；
  - 计算 64 位 FNV-1a 内容哈希（确定性缓存键，不是密码学完整性哈希）。
- `AssetLoader::preload_async(&Arc<Self>, ids)`：后台线程按请求顺序加载，返回 `AssetPreloader`；`collect()` 按请求顺序给出成功/失败报告，单个失败不中断后续资源。
- `AssetCache::get_or_load(&loader, id)`：缓存成功结果，失败不缓存。
- `AssetLoader::load_with_fallback(id, fallback)`：加载失败时返回调用方提供的回退资产，同时保留原始 `AssetError` 与 `used_fallback` 标记，诊断不会被静默吞掉。
- 加载器不修改工程数据、不崩溃；调用方可通过回退机制用占位资源继续渲染/演出。

## 5. 文本运行时（T1.6）

`TextRuntime::new(TextClip, Timebase)` 预计算 `typing_ticks` 与 `leaving_ticks`，`sample(Tick) -> TextSample`：

- `typing_ticks = max(1, ceil(chars * ticks_per_second / chars_per_second))`；
- `leaving_ticks = min(ticks_per_frame, duration)`，`leaving_start = end - leaving_ticks`；
- 状态优先级：区间外 `Hidden` → 局部 0 `Entering` → `tick >= leaving_start` 时 `Leaving` → 局部 `< 1 + typing_ticks` 时 `Typing` → `Completed`；
- 可见字符数：局部 tick `t > 0` 时 `elapsed = t - 1`，`min(N, floor(N * elapsed / typing_ticks))`；
- 文本按 Unicode 标量值切片，CJK 与拉丁混排时不会出现半个码点；`TextSample` 携带 `visible_text`、`speaker`、计数与状态，供渲染层直接消费。

## 6. 共享逻辑快照与 CLI

`FramePresentation::new(frame, timebase)` 预编译文本运行时，`snapshot_at(tick) -> RuntimeSnapshot { tick, visuals, texts }` 同时输出：

- 动画求值后的可视绑定（按绘制顺序）；
- 该 Frame 全部文本剪辑在该 tick 的 `TextSample`（包括 `hidden`，保持声明顺序）。

`FrameSession` 将 `FrameScheduler` 与 `FramePresentation` 绑定，提供 `play/pause/step_frame/advance_ticks/seek/confirm_input/signal/state/tick/events/snapshot`。未来 Qt 预览壳与 GPU 渲染器只需要读取 `FrameSession::snapshot()`，不再实现另一套时间/动画/文本逻辑。

CLI 无需 GPU 即可输出逻辑快照：

```powershell
cargo run -p framecore-cli --locked -- --config config/framecore.toml snapshot examples/hello/project.json frame.heroine_entrance 651
```

该命令用于 T1.9 的逻辑黄金快照与 A1.7 预览/运行时一致性对比的 headless 一侧；它不生成或替代 GPU 像素截图。
