# FrameCore

FrameCore 是面向 Galgame / 视觉小说 / 互动叙事的帧驱动创作与运行引擎。核心设计是 **Frame First**：剧情逻辑由 Story Graph 组织，表现编排由 Frame/Frame Sequence 承担，编辑器预览与游戏运行时共用同一套数据模型与运行时逻辑。

> 当前状态：**Phase 0 本地基线已完成；Phase 1 T1.1–T1.9 已全部在本地完成（schema v1、调度器、资源、动画、文本、wgpu 2D 渲染、Qt 6 预览壳/Editor Bridge、验收样本、R1 基线与像素/逻辑黄金测试；D1/D2/D5 已关闭）。G1 待仓库推送后的远程 CI 首跑证据与正式验收，判定记录见 [G1 证据记录](docs/planning/phase-1-g1-record.md)。** Phase 2 编辑器尚未开始。

## 文档

| 文档 | 用途 |
| --- | --- |
| [总体技术设计](framecore-galgame-engine-design.md) | 原始设计方案（v1.0） |
| [任务图](docs/planning/task-graph.md) | Phase 0–6 的任务依赖、阶段门、待决策项 |
| [各阶段验收成果](docs/planning/acceptance-criteria.md) | 每个阶段的交付物、可验证的验收条目与阈值 |
| [Phase 0 本地验收记录](docs/planning/phase-0-acceptance-record.md) | 已执行命令、结果、配置门禁检查与待办 |
| [Phase 1 T1.1/T1.2 本地实现记录](docs/planning/phase-1-t11-t12-record.md) | schema v1 与 v0→v1 迁移的已执行验证 |
| [Phase 1 T1.3–T1.6 本地实现记录](docs/planning/phase-1-t13-t16-record.md) | 调度器、资源加载、动画求值、文本运行时与逻辑快照的验证 |
| [运行时内核 v0](docs/architecture/runtime-v0.md) | Phase 1 运行时 crate 边界、状态机与共享快照接口 |
| [Phase 1 T1.7 本地实现记录](docs/planning/phase-1-t17-record.md) | wgpu 2D 渲染、色彩/混合语义与 GPU 测试验证 |
| [Phase 1 T1.8 本地实现记录](docs/planning/phase-1-t18-record.md) | Editor Bridge、Qt 6 预览壳与一致性验证 |
| [Phase 1 T1.9 本地实现记录](docs/planning/phase-1-t19-record.md) | 验收样本、黄金测试、R1 基线采集 |
| [G1 证据记录](docs/planning/phase-1-g1-record.md) | G1 逐项证据、阻塞项与解除步骤 |
| [R1 基线报告](docs/planning/phase-1-t19-baseline.json) | Release 硬件基线 JSON（RTX 5080 / Vulkan） |
| [渲染内核 v0](docs/architecture/render-v0.md) | RenderBackend 契约、wgpu 离屏管线与 CLI `render` |
| [预览壳与 Editor Bridge v0](docs/architecture/preview-shell.md) | JSON-lines 协议、Qt 预览交互与调试覆盖层 |
| [ADR-0001](docs/adr/0001-project-foundation.md) | 工作区、时间模型与数据模型基线决策 |
| [ADR-0002](docs/adr/0002-file-based-configuration.md) | 配置只从 TOML 文件读取，不使用环境变量 |
| [ADR-0003](docs/adr/0003-time-keyframes-mixing-and-audio-clock.md) | schema v1 的时间语义、关键帧边界、动画混合与音频时钟契约 |
| [ADR-0004](docs/adr/0004-gpu-backend-wgpu.md) | 关闭 D1：Phase 1 GPU 后端采用 wgpu 统一抽象 |
| [ADR-0005](docs/adr/0005-render-color-blend-semantics.md) | 2D 渲染的线性/sRGB、预乘 alpha、坐标与混合语义 |
| [ADR-0006](docs/adr/0006-qt6-preview-shell.md) | 关闭 D2：PySide6 Qt 6 预览壳、许可与 Editor Bridge v0 |
| [ADR-0007](docs/adr/0007-reference-hardware-r1.md) | 关闭 D5：桌面参考配置 R1 与性能验收口径 |
| [Schema v1](docs/schema/v1.md) | 当前工程 schema 字段、校验规则与 v0→v1 迁移 |

## 快速开始

环境要求：Rust stable（`rust-version = 1.85`，edition 2024）与 Cargo。下文的命令均从仓库根目录执行，不需要设置任何环境变量。

```powershell
# 质量门禁
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked

# 查看实际生效的配置（必须显式传入配置文件）
cargo run -p framecore-cli --locked -- --config config/framecore.toml config show

# 校验示例工程并输出摘要
cargo run -p framecore-cli --locked -- --config config/framecore.toml check examples/hello/project.json

# 将固定的 v0 样例迁移到 v1（输出路径由调用方指定，仓库不写入生成物）
cargo run -p framecore-cli --locked -- --config config/framecore.toml migrate examples/hello/project.v0.json build/hello.v1.json

# 无 GPU 地输出某 Frame 在某 tick 的逻辑快照（视觉绑定 + 文本状态）
cargo run -p framecore-cli --locked -- --config config/framecore.toml snapshot examples/hello/project.json frame.heroine_entrance 651

# 使用 wgpu headless 后端渲染 PNG 截图（需可用 GPU 适配器）
cargo run -p framecore-cli --locked -- --config config/framecore.toml render examples/hello/project.json frame.heroine_entrance 300 build/render-smoke.png --font assets/fonts/ZCOOLQingKeHuangYou-Regular.ttf

# 构建并启动 Qt 6 最小预览壳（需先安装 apps/preview/requirements.txt）
cargo build -p framecore-bridge-bin --locked
.\.venv\Scripts\python.exe apps/preview/framecore_preview.py --config config/editor.toml

# Phase 1 验收样本：校验、确定性播放到结束、渲染截图
cargo run -p framecore-cli --locked -- --config config/framecore.toml check examples/acceptance/project.json
cargo run -p framecore-cli --locked -- --config config/framecore.toml play examples/acceptance/project.json frame.acceptance_main
cargo run -p framecore-cli --locked -- --config config/framecore.toml render examples/acceptance/project.json frame.acceptance_main 850 build/acceptance-850.png --root examples/acceptance --font assets/fonts/ZCOOLQingKeHuangYou-Regular.ttf

# R1 Release 基线（见 docs/planning/phase-1-t19-baseline.json）
cargo build --release -p framecore-render --example render_baseline
.\target\release\examples\render_baseline.exe --project examples/acceptance/project.json --frame frame.acceptance_main --root examples/acceptance --font assets/fonts/ZCOOLQingKeHuangYou-Regular.ttf --iterations 240
```

示例工程校验通过时输出：

```text
OK
  project : Hello FrameCore (0.1.0)
  schema  : v1
  timebase: 600 ticks/s @ 60 fps (10 ticks/frame)
  size    : 1920x1080
  content : 1 node(s), 1 frame(s), 5 clip(s), 3 asset(s)
```

## 仓库结构

```text
Anchorage/
├── Cargo.toml                      # Cargo workspace
├── config/framecore.toml           # 运行与调试配置（唯一配置入口）
├── apps/
│   ├── cli/                        # framecore 命令行工具
│   ├── bridge/                     # framecore-bridge JSON-lines 进程桥
│   └── preview/                    # PySide6 Qt 6 预览壳与一致性检查脚本
├── crates/
│   ├── engine-core/                # 共享数据模型、Timebase/Tick、校验（framecore-core）
│   ├── config/                     # TOML 配置加载与校验（framecore-config）
│   ├── runtime/                    # 调度器、播放状态机、共享逻辑快照（framecore-runtime）
│   ├── asset/                      # 资产索引/加载/哈希/异步预取（framecore-asset）
│   ├── animation/                  # 关键帧采样、混合与绑定求值（framecore-animation）
│   ├── text/                       # 文本运行时与逐字状态机（framecore-text）
│   ├── render/                     # RenderBackend 与 wgpu headless 渲染（framecore-render）
│   └── editor-bridge/              # Editor Bridge 协议与预览会话（framecore-editor-bridge）
├── config/editor.toml              # 编辑器预览配置（debug 覆盖层开启）
├── assets/fonts/                   # OFL 许可字体（PressStart2P、ZCOOL QingKe HuangYou）
├── examples/acceptance/project.json # Phase 1 验收样本（12 clip，全缓动/混合/CJK 文本/3 Marker）
├── examples/hello/project.json     # schema v1 样本（含生成演示图像，音频仍缺失）
├── examples/hello/project.v0.json  # 固定 v0 迁移回归样本
├── docs/
│   ├── adr/                        # 架构决策记录
│   ├── schema/                     # 当前 schema 规范
│   ├── architecture/               # 运行时/渲染/预览壳边界与共享接口
│   └── planning/                   # 任务图与验收成果
├── .github/workflows/ci.yml        # CI（Ubuntu + Windows）；远程首跑待补录
├── framecore-galgame-engine-design.md
└── README.md
```

当前工作区包含 `framecore-core`、`framecore-config`、`framecore-runtime`、`framecore-asset`、`framecore-animation`、`framecore-text`、`framecore-render`、`framecore-editor-bridge`、`framecore-cli`、`framecore-bridge` 与 PySide6 预览壳。音频、剧情、脚本、完整编辑器与构建/打包 crate 会在对应任务真正开始时按任务图加入，不预先创建空占位。

## 配置规则（重要）

- **FrameCore 程序、编辑器、测试与验收脚本不得通过环境变量决定运行/调试行为。** 不支持 `.env`、dotenv 或环境变量覆盖。
- 运行/调试参数一律来自 TOML 配置文件；仓库默认文件是 [config/framecore.toml](config/framecore.toml)，调试档案是 [config/framecore.debug.toml](config/framecore.debug.toml)，编辑器预览配置是 [config/editor.toml](config/editor.toml)。调试时显式传入：`framecore --config config/framecore.debug.toml config show`（本地临时配置可放在被 Git 忽略的 `config/local.toml`，同样通过 `--config` 指定）。
- 命令行参数只用于选择动作、显式路径和 `--config`；**不提供** `--debug`、`--log-level`、`--backend` 等行为覆盖参数。
- 配置含 `schema_version`，未知字段/枚举值会被拒绝，语义校验会列出所有问题。完整规则见 [ADR-0002](docs/adr/0002-file-based-configuration.md)。

当前配置字段：`logging.level`、`logging.file`、`runtime.renderer_backend`、`runtime.target_fps`、`runtime.vsync`、`debug.enabled`、`debug.show_frame_stats`、`debug.show_safe_areas`。其中渲染与调试字段会被后续阶段的实际功能消费；Phase 0 只实现加载、校验与展示。

## 当前已实现与未实现

**已实现（Phase 0，本地验证）**

- 任务图与各阶段验收基线；ADR-0001/0002。
- `framecore-core`：`Tick`/`Timebase`、类型化 ID、Project → StoryGraph → StoryNode → FrameSequence → Frame → Track → Clip 模型、`Asset` 库与校验。
- `framecore-config`：TOML 配置结构、加载、严格解析与校验；`config/framecore.toml`。
- CLI：`config show`、`check`、`migrate`、`snapshot`、`assets`、`render`、`play <project.json> <frame>`（确定性播放到结束）。
- 仓库规范与 CI 工作流（远程 CI 首次运行待推送后验证）。

**已实现（Phase 1，T1.1 / T1.2，本地验证）**

- ADR-0003 与 schema v1 规范：冻结整数 tick 时间语义、左闭右开区间、关键帧边界与缓动公式、动画优先级/叠加/加权混合规则、音频时钟主从契约与渲染边界。
- `framecore-core` schema v1：`AnimationClip` 增加 `priority`/`blend`/`weight`，`Easing` 增加 `cubic_bezier`，校验器覆盖权重、贝塞尔控制点与属性值域。
- v0→v1 迁移：`migrate_project_str` 与 CLI `migrate <input> <output>`；固定 v0 样例保留在 `examples/hello/project.v0.json`。
- 示例工程 `examples/hello/project.json` 升级为 v1，迁移/校验/CLI 测试覆盖幂等性、缺失/非法/更新版本拒绝与迁移后校验失败路径。

**已实现（Phase 1，T1.3–T1.6，本地验证）**

- `framecore-runtime`（T1.3）：`FrameScheduler` 支持 Paused/Playing/WaitingInput/WaitingSignal/Completed 状态机、play/pause/step_frame/advance_ticks/seek、时间/等待输入/信号退出触发器、Marker 跨 tick 触发与确定性事件日志；`FrameSession` 将调度器与逻辑快照绑定。
- `framecore-asset`（T1.4）：`AssetIndex` 安全相对路径解析与重复 ID 诊断；`AssetLoader` 文件读取、PNG/JPEG/GIF/WebP/SVG/OGG/WAV/FLAC/TTF/OTF/WOFF 签名校验、FNV-1a 内容哈希、缺失/空文件/格式不匹配错误定位；`preload_async` 后台预取与 `AssetCache` 缓存；CLI `assets <project.json> [--root <dir>]` 输出资产加载诊断。
- `framecore-animation`（T1.5）：Step/Linear/EaseIn/EaseOut/EaseInOut/CubicBezier 采样；半开区间与关键帧边界；override/additive/weighted 混合及 `(priority, track, clip)` 确定顺序；按 `(layer, z_order)` 排序的 `SceneSnapshot`。
- `framecore-text`（T1.6）：Hidden/Entering/Typing/Completed/Leaving 状态机、按 tick 的 Unicode 标量逐字前缀、CJK/拉丁混排、`TextSample` 渲染输入接口。
- `framecore-runtime::FramePresentation` 与 CLI `snapshot <project.json> <frame> <tick>`：无 GPU 输出 `RuntimeSnapshot { tick, visuals, texts }`，作为 T1.9 逻辑黄金快照与后续预览一致性对比的 headless 一侧。

**已实现（Phase 1，T1.7，本地验证）**

- ADR-0004 关闭 D1：采用 wgpu 26.0.1 统一 GPU 抽象，业务层不依赖图形 API；ADR-0005 冻结线性/sRGB、预乘 alpha、混合、坐标与锚点语义。
- `framecore-render`（T1.7）：`RenderBackend` 契约与 `WgpuRenderer` headless 后端；PNG 解码、线性预乘图集、精灵合批（单顶点缓冲/单 draw call）、fontdue 文本字形、`Rgba8UnormSrgb` 离屏目标与读回、`RgbaImage::to_png_bytes`。
- CLI `render` 测试截图通道；本机 NVIDIA GeForce RTX 5080（Vulkan）验证通过，示例工程已含生成演示图像与 OFL 字体。
- 6 项 GPU 测试覆盖清屏、纯色/半透明混合、层序、缩放与缺图跳过、文本字形、PNG 往返；无适配器 CI 通过 `NoAdapter` 明确跳过。

**已实现（Phase 1，T1.8，本地验证）**

- ADR-0006 关闭 D2：Phase 1 预览壳采用 PySide6 6.8.3（Qt 6.8 LTS，LGPLv3，`apps/preview/requirements.txt` 固定版本，`.venv` 不提交）。
- `framecore-editor-bridge` + `framecore-bridge`（JSON-lines 进程桥）：`info/state/snapshot/render/play/pause/step/seek/advance/confirm_input/signal`，全部状态变化走共享 `FrameSession`/`FrameScheduler`，渲染走共享 `WgpuRenderer`，非法请求返回错误不崩溃。
- `apps/preview/framecore_preview.py` Qt 6 预览壳：Play/Pause、Step、拖动 seek、实时显示 Bridge 返回的 PNG；Debug 覆盖层读取 `config/editor.toml` 的 `debug.enabled`/`show_frame_stats`/`show_safe_areas`；支持无环境变量的离屏捕获模式。
- `apps/preview/check_preview_consistency.py` 自动化验证：7 个采样 tick 的 Bridge/CLI 快照完全一致、GPU PNG 像素级一致、Qt 捕获（tick 300/651）与 headless PNG 一致、共享调度器控制与配置开关验证全部通过。

**已实现（Phase 1，T1.9，本地验证）**

- ADR-0007 关闭 D5：R1 = Windows 11 build 26200 / Ryzen 9 9950X3D / RTX 5080（Vulkan，NVIDIA 32.0.16.2124）/ 32GB / 970 EVO Plus；Release 口径。
- 验收工程 `examples/acceptance/`：背景 + 2 角色 + CG/UI 同屏、Step/Linear/EaseIn/EaseOut/EaseInOut/CubicBezier、override/additive/weighted 混合、优先级覆盖、2 段 CJK 文本、3 Marker。
- 逻辑黄金测试（`acceptance_golden.rs`，8 项）覆盖 A1.2–A1.6 的期望值与重复运行轨迹；GPU 像素黄金（5 tick PNG 入库 + 容差对比测试）在 R1 通过。
- CLI `play`：无墙钟从 0 播放到结束（1200/1200 ticks、3 Marker、126 事件）。
- R1 Release 基线：设备创建 611 ms、资产加载 111 ms、首帧 27 ms、稳态 21.8 ms/帧均值（含逐帧 1080p 读回，仅作对比基线）。

**未实现（后续阶段）**

- 真实素材验收样本、R1 GPU 像素黄金测试/差异图、Release 基线采集与 G1 证据包（Phase 1：T1.9；依赖 D5）。
- 真实美术素材替换与像素黄金重采（素材当前为仓库内生成演示图）；正式 G1 验收判定（待远程 CI 首跑证据 + 验收人复核，见 [G1 证据记录](docs/planning/phase-1-g1-record.md)）。
- 完整时间轴编辑器、音频轨道与波形、曲线编辑器、撤销/重做与崩溃恢复（Phase 2）。
- 剧情图/子包/条件/多段跳转/存档/回放（Phase 3）。
- Live2D、粒子、Shader、镜头、高级文本与完整音频（Phase 4）。
- Lua/Python 与 MOD 系统（Phase 5）；Linux/macOS/主机发布（Phase 6）。

示例工程已包含生成的演示图像 `examples/hello/assets/backgrounds/classroom.png` 与 `characters/heroine.png`，以及 OFL 字体 `assets/fonts/`；音频 `assets/audio/opening.ogg` 仍缺失，CLI `assets` 命令会报告 1 个 `Missing` 诊断。工程校验器不检查资源文件是否存在，运行期由 `framecore-asset` 加载并报告定位诊断。

## 约定

- 时间只使用项目级整数 tick；`Timebase` 要求每秒 tick 数可被项目 FPS 整除。v1 样本为 600 ticks/s @ 60 fps。
- schema v1 已冻结（见 `docs/schema/v1.md` 与 ADR-0003），后续破坏性变更必须提升 `CURRENT_SCHEMA_VERSION` 并提供迁移。
- 资产路径必须是 `/` 分隔的安全相对路径；Story、Frame、资源绑定与资产库分离。
- 修改后至少运行本文“快速开始”中的三条质量门禁命令；涉及 CLI/配置时运行后两条命令。
- 项目代码采用仓库 [LICENSE](LICENSE) 中的 MIT License；外部依赖的许可与获取（Qt 6、Live2D SDK、主机 SDK）是单独的门禁，未关闭前对应任务不做通过声明，引入第三方组件前先完成许可评估。

## 下一步

1. **提交并推送仓库**：远程 CI（Ubuntu + Windows）首次运行结果归档到 G1 证据记录；由验收人正式判定 G1。
2. **G1 通过后进入 Phase 2**：T2.1 编辑器壳与 Editor Bridge 正式化（当前 JSON-lines Bridge 可作为起点）、T2.2 命令总线/撤销重做、T2.3 多轨时间轴等；X 轨道（架构/质量/依赖/安全/配置）按阶段门逐项核对。
