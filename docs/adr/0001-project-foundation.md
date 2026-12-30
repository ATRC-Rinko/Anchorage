# ADR-0001：工程初始化与数据模型基线

- 状态：已接受（2026-12-30）
- 关联：设计文档 §2、§9、§15、§16；任务 T0.1–T0.5、T1.1、T1.2

## 背景

设计文档提出以 Frame 为核心、Rust 核心 + Qt 6 编辑器 + 多图形后端 + Lua/Python + MOD 的长期架构，并划分 Phase 1–6。初始化需要在不预先实现全部运行时的情况下，建立一个能承载这些边界、可构建、可测试、可演进的仓库。

## 决策

### D1. 工具链与工作区

- 使用 Rust stable、edition 2024，`rust-version = "1.85"`；工作区采用 Cargo 原生 workspace，`resolver = "3"`。
- 库 crate 放在 `crates/`，可执行程序放在 `apps/`。工作区共用依赖版本与 lint（`missing_docs`、`unreachable_pub`、`clippy::all`）。
- 质量门禁：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`、`cargo test --workspace --locked`。核心 crate 使用 `#![forbid(unsafe_code)]`；需要 FFI 的 crate 将来单独评审。

### D2. 初始化范围

Phase 0 只交付计划、配置基线、数据模型骨架、校验与 CLI：

- `crates/engine-core`：`Tick`/`Timebase`、类型化 ID、Project/Story/Frame/Track/Clip 模型 v0 与校验；
- `crates/config`：TOML 配置模型、加载与校验；
- `apps/cli`：`framecore` 命令行工具（配置查看、工程校验）；
- `examples/hello/project.json`：用于编译、解析与校验的样本工程（**不是可渲染 demo**）。

不创建空的 “占位 crate”。运行时、渲染、音频、编辑器、资源打包等 crate 在对应任务真正开始时按任务图创建，避免空目录和无实现模块让人误以为能力已存在。Qt 6 编辑器与 Preview Shell 归 T1.8/T2.1；当前环境未检测到 Qt 6，先关闭 D2（安装、版本、许可与部署方式）。

### D3. 时间模型

- 持久化时间只使用项目级整数 **tick**（`Tick(u64)`），不把毫秒、秒或帧号与 tick 混存。
- 项目级 `Timebase` 由 `ticks_per_second` 与 `frames_per_second` 组成；两者必须为正整数，且 `ticks_per_second % frames_per_second == 0`，保证每个项目帧边界都落在精确 tick 上，吸附和关键帧采样无需浮点取整。
- 非法时间基在构造和反序列化时都会被拒绝；默认样本使用 `600 ticks/s @ 60 fps`（10 ticks/帧），支持 24/30/60/120 FPS 的整数换算。
- 帧号、秒、渲染帧与音频时间都是派生/同步概念（设计文档 §2.2），不得作为替代时间单位写入工程 schema。音频/渲染/模拟时钟的统一同步策略在 T1.1 继续细化。

### D4. 数据模型与边界

- 严格区分：`StoryGraph` → `StoryNode` → `FrameSequence` → `Frame` → `Track` → `Clip`。Story Node 只组织表现序列，Resource Binding（v0 中由 Clip 变体承载）只描述资源如何进入 Frame，`Asset` 库条目与绑定分离。
- ID 是经过校验的类型化字符串（不可为空、不可含空白/控制字符），例如 `AssetId`、`ClipId`、`FrameId`；序列化为 JSON 字符串，反序列化时同样校验。
- schema v0 是**原型**。T1.1/T1.2 将冻结 schema v1（补全绑定/事件/动画混合/迁移等）；任何破坏性修改都递增 `CURRENT_SCHEMA_VERSION` 并提供迁移。v0 工程样例作为迁移测试的固定输入保留。
- 反序列化默认拒绝未知字段，尽早暴露拼写错误和未迁移的旧/新字段；字段省略遵循显式默认值（例如 opacity 1.0、z_order 0）。
- 校验一次收集全部问题并带定位路径（如 `story.nodes[0].sequence.frames[0].tracks[0].clips[0].end`）；校验检查逻辑引用、区间、轨道/Clip 类型、关键帧顺序与值域等。资源**文件**的存在性/哈希/加载属于 T1.4，不在 v0 校验内。
- 资源路径必须是使用 `/` 的相对路径，拒绝绝对路径、反斜杠、`.` 与 `..` 组件（为后续防路径穿越打基础）。
- Track 与 Clip 类型严格匹配；所有 Clip 为左闭右开 `[start, end)`，且必须落在 Frame 时长内；Marker 位于 `[0, duration)`。

### D5. 配置与运行方式

配置从 TOML 文件读取，禁止环境变量配置（详见 ADR-0002）。CLI 的每个命令都先加载 `--config` 指定的配置文件（默认 `config/framecore.toml`）；行为开关只放在配置文件中。

### D6. CI 与证据

仓库提供 GitHub Actions 工作流（Ubuntu + Windows：fmt、clippy、test、样本校验）。本地质量门禁已通过；仓库尚无远端，**远程 CI 的首次运行证据待推送后补录**，并须在 G1 前完成。每个阶段门按其验收清单归档证据。

## 后果

- 初始化阶段没有任何帧调度、渲染、音频或编辑器功能；README 与任务图必须持续如实说明“已实现/未实现”。
- T1.1/T1.2 在扩展到 v1 时优先保留时间单位与 Story/Frame 分离原则；修改 schema 必须带迁移测试。
- 增加行为开关时，先增加配置字段、校验、文档与测试，而不是命令行 flag 或环境变量。
- Qt 6、Live2D SDK、主机 SDK 的获取与许可属于外部依赖（D2/D3/D6），阻塞对应任务，不用架构占位替代验收。
