# ADR-0003：schema v1 的时间语义、关键帧、动画混合与音频时钟契约

- 状态：已接受（2026-12-31）
- 关联：设计文档 §2.2、§3.4–§3.5、§4、§10；任务 T1.1、T1.2、T1.3、T1.5；验收 A1.1、A1.2、A1.4、A1.6
- 配套规范：[schema v1](../schema/v1.md)

## 背景

Phase 0 的 schema v0 只是数据模型骨架，只规定了整数 tick 与基本区间校验；关键帧边界、缓动公式、同一属性被多个动画写入时的优先级，以及音频与逻辑时钟的关系尚未冻结。若这些语义不先确定，调度器、动画求值器和渲染器会各自实现一套近似规则，破坏“同工程、同 tick、同结果”的确定性要求。

## 决策

### 1. 时间单位与换算

1. 持久化文档中**所有时间偏移、时长、关键帧位置与标记位置只使用项目级整数 tick**（`Tick(u64)`），不出现毫秒、秒或帧号字段。帧号、秒、音频采样位置、渲染帧都是派生的运行/显示概念。
2. 项目时间基 `Timebase { ticks_per_second, frames_per_second }` 要求两者为正整数，且 `ticks_per_second % frames_per_second == 0`。非法时间基在构造与反序列化时拒绝并给出原因。
3. 固定换算（全部为整数运算，不引入浮点累计误差）：
   - `ticks_per_frame = ticks_per_second / frames_per_second`
   - `tick_of_frame(n) = n * ticks_per_frame`（溢出返回 `None`）
   - `frame_of_tick(t) = t / ticks_per_frame`（向下取整，即该 tick 所属的项目帧）
4. 24 / 30 / 60 / 120 FPS 均可用整数 tick 精确表示；v1 样本使用 `600 ticks/s @ 60 fps`（10 ticks/帧）。秒只用于外部集成与显示：`seconds = ticks / ticks_per_second`。

### 2. 区间与关键帧边界

1. 所有 Clip 与资源绑定使用**左闭右开** `[start, end)`（Frame 相对 tick）：
   - 在 tick `t` 生效当且仅当 `start <= t < end`；
   - `end` 必须大于 `start`，且 `end <= frame.duration`；
   - `start - 1` 不生效，`start` 生效，`end - 1` 生效，`end` 不生效。
2. Frame 的局部时间线为 `[0, duration)`；Marker 位于 `[0, duration)`。
3. 关键帧的 `at` 相对**所属动画 Clip 的起点**，范围 `[0, clip_duration]`：
   - 至少 1 个关键帧，第一个必须 `at == 0`，之后严格递增；
   - 动画 Clip 只在自身区间 `[start, end)` 生效；局部时间 `t_local = frame_tick - clip.start`；
   - `t_local >= last.at` 时保持最后一个关键帧的值（不要求最后一个关键帧位于 Clip 终点）；
   - 对相邻关键帧 `k_i(at=a, value=v_i, easing=e)` 与 `k_{i+1}(at=b, value=v_{i+1})`，在 `a <= t_local < b` 时取该段的 `e`，`p = (t_local - a) / (b - a)`；
   - 恰好在 `t_local == b` 时进入下一段（即取 `v_{i+1}` 或后续段在 `p=0` 的值）。因此关键帧时刻的值没有歧义。

### 3. 缓动函数

设段内归一化进度 `p ∈ [0, 1)`（最后一个关键帧之后不采样进度，直接取末值），插值结果为 `v_i + (v_{i+1} - v_i) * eased(p)`：

| 类型 | `eased(p)` |
| --- | --- |
| `step` | `0`（保持 `v_i`，直到到达 `b` 进入下一关键帧） |
| `linear` | `p` |
| `ease_in` | `p²` |
| `ease_out` | `1 - (1 - p)²` |
| `ease_in_out` | `p < 0.5` 时 `2p²`，否则 `1 - (-2p + 2)² / 2` |
| `cubic_bezier` | 见下 |

`cubic_bezier` 持久化四个控制点 `(x1, y1, x2, y2)`，曲线固定经过 `P0=(0,0)` 与 `P3=(1,1)`：

- `x1, x2` 必须有限且位于 `[0, 1]`，保证 `x(s)` 在 `[0, 1]` 单调不减、每个 `p` 有唯一时间解；`y1, y2` 只要求有限，允许过冲；
- 用二分法求唯一的 `s ∈ [0, 1]` 使 `x(s) = p`，固定迭代 64 次（精度优于 `1e-9`，结果可复现）；再返回 `y(s)`；
- 三次贝塞尔求值：`B(s) = 3(1-s)²s·C1 + 3(1-s)s²·C2 + s³`，`x` 使用 `x1,x2`，`y` 使用 `y1,y2`。
- `cubic_bezier` 在 JSON 中写作 `{"cubic_bezier":{"x1":...,"y1":...,"x2":...,"y2":...}}`；其余缓动为字符串（如 `"ease_out"`）。

采样只依赖 tick 与关键帧数据，不依赖渲染帧率、墙钟或调用次数。

### 4. 动画通道、属性基准值与混合规则

1. v1 的可动画属性与通道语义：
   - `x`、`y`：绝对像素偏移，通道初值取 Visual Clip 的 `transform.x` / `transform.y`；
   - `rotation_degrees`：绝对角度（度），初值取 `transform.rotation_degrees`；
   - `opacity`：绝对透明度 `[0, 1]`，初值取 Visual Clip 的 `opacity`；
   - `scale`：**统一缩放倍率（乘数）**，通道初值为 `1.0`，最终 `scale_x = transform.scale_x * sampled_scale`、`scale_y = transform.scale_y * sampled_scale`；关键帧值必须非负。
2. 动画只影响与其处于同一 Frame 的 Visual Clip（由 `target` 引用），且仅当该动画 Clip 与目标 Visual Clip 在采样 tick 都处于 `[start, end)` 时贡献值。
3. 同一目标、同一属性在同一 tick 可能被多个动画 Clip 写入。v1 冻结如下确定性规则：
   - 收集所有在该 tick 生效且目标/属性匹配的动画 Clip；
   - 按 `(priority 升序, 所在 Track 的声明顺序, Clip 在 Track 中的声明顺序)` 排序；
   - 从 Visual Clip 的基准通道值（`scale` 为 1.0）开始，依次应用每个动画的采样值 `v` 与 `weight`：
     - `override`：`current = v`（`weight` 被忽略）；
     - `additive`：`current = current + v * weight`；
     - `weighted`：`current = current * (1 - weight) + v * weight`；
   - `priority` 越大应用越晚；默认 `priority = 0`、`blend = override`、`weight = 1.0`；`weight` 必须有限且在 `[0, 1]`；
   - 所有动画应用完成后做最终域约束：`opacity` 夹到 `[0, 1]`，`scale` 夹到 `>= 0`，其余通道保持有限值。
4. 该顺序只依赖持久化数据，不依赖运行时注册顺序、哈希遍历顺序或线程调度。更高优先级（或同优先级下声明更靠后）的 `override` 即“优先级覆盖”。加权/叠加的预设库与属性级更复杂混合属于 T4.1，将在不改变上述 v1 规则的前提下以 schema 演进方式扩展。

### 5. 音频时钟与逻辑时钟契约

1. **逻辑时间轴是权威时钟**：调度器持有整数 tick（`Tick`）；逻辑状态（当前 Clip、动画采样、文本进度、事件触发）只由 tick 决定。运行逻辑不读取墙钟；实时播放时由宿主平台按时间基把经过的单调时间换算为 tick 推进（换算误差不进入存储状态）。
2. 音频与逻辑时钟是“主从同步”：
   - 逻辑 tick 为主时钟；音频时钟为从时钟，负责报告实际播放位置并接受 `play`、`pause`、`seek`；
   - 音频位置的统一表示是由已消耗采样数换算的 tick：`audio_tick = samples_consumed * ticks_per_second / sample_rate`（整数除法向下取整，避免超前报时）；状态同时可暴露采样位置与采样率；
   - 从 tick `T` 开始播放音频时，起始偏移取 `sample_offset = T * sample_rate / ticks_per_second`（有理数换算，禁止经由毫秒中转）；
   - 暂停时逻辑 tick 与音频位置都冻结；seek 时两者同时定位到目标 tick；恢复播放时从对应采样位置继续；
   - 实时播放的偏差修正由音频实现负责：当 `|audio_tick - logical_tick|` 超过 1 个逻辑 tick 时做平滑补偿，超过 1 个输出帧（`ticks_per_second / runtime.target_fps`，向上取整）时在安全点硬同步到目标采样位置。Phase 1 不实现音频播放；T1.3 提供确定性调度接口，T2.6/T4.3 实现真实音频时钟并用同步探针验证。
3. 接口概念（由后续运行时 crate 具体化为 Rust trait，不改变语义）：

   ```text
   LogicalClock: now() -> Tick, play(), pause(), step_ticks(n), seek(Tick)
   AudioClock:   state() -> Stopped | Playing | Paused
                 position_ticks() -> Tick
                 play_from(Tick), pause(), seek(Tick)
                 resync_to(Tick)
   ```

   音频线程与渲染帧率解耦；无音频设备/无头模式下，音频适配器是空实现（接受调用、位置跟随逻辑 tick），保证测试与 CI 的确定性。

### 6. 渲染边界（D1 的接口部分）

- 业务层、剧情层与动画求值只产出与图形 API 无关的场景快照（包含按层/z 序排序后的绘制项及已求值属性）。
- 渲染后端只消费该快照，不参与时间推进或动画混合；具体 GPU 后端选型（D1）保留到 T1.7 前，由单独 ADR 关闭。线性/sRGB 与预乘 alpha 的像素语义也在 T1.7 的色彩/混合 ADR 中冻结，不改变本 ADR 的逻辑采样结果。

## 后果

- schema v0 → v1 迁移只需把 `schema_version` 提升为 1：v1 新增的动画混合字段均有默认值，旧数据语义保持不变；固定 v0 样例保留为迁移回归输入。
- T1.3 调度器必须只以整数 tick 推进；T1.5 必须按本 ADR 的边界、缓动公式与混合顺序实现求值器，并用关键帧边界/中点/冲突样例测试。
- 后续新增属性、混合方式或音频同步参数若改变持久化语义，必须提升 schema 版本并提供迁移；不得通过环境变量或命令行行为开关改变这些规则。
