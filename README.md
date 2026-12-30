# FrameCore

FrameCore 是面向 Galgame / 视觉小说 / 互动叙事的帧驱动创作与运行引擎。核心设计是 **Frame First**：剧情逻辑由 Story Graph 组织，表现编排由 Frame/Frame Sequence 承担，编辑器预览与游戏运行时共用同一套数据模型与运行时逻辑。

> 当前状态：**Phase 0（工程奠基）本地基线已完成，Phase 1 尚未开始。** 这是可构建的工程骨架与规划基线，还不是可播放的引擎。

## 文档

| 文档 | 用途 |
| --- | --- |
| [总体技术设计](framecore-galgame-engine-design.md) | 原始设计方案（v1.0） |
| [任务图](docs/planning/task-graph.md) | Phase 0–6 的任务依赖、阶段门、待决策项 |
| [各阶段验收成果](docs/planning/acceptance-criteria.md) | 每个阶段的交付物、可验证的验收条目与阈值 |
| [Phase 0 本地验收记录](docs/planning/phase-0-acceptance-record.md) | 已执行命令、结果、配置门禁检查与待办 |
| [ADR-0001](docs/adr/0001-project-foundation.md) | 工作区、时间模型与数据模型基线决策 |
| [ADR-0002](docs/adr/0002-file-based-configuration.md) | 配置只从 TOML 文件读取，不使用环境变量 |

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
```

示例工程校验通过时输出：

```text
OK
  project : Hello FrameCore (0.1.0)
  schema  : v0
  timebase: 600 ticks/s @ 60 fps (10 ticks/frame)
  size    : 1920x1080
  content : 1 node(s), 1 frame(s), 5 clip(s), 3 asset(s)
```

## 仓库结构

```text
Anchorage/
├── Cargo.toml                      # Cargo workspace
├── config/framecore.toml           # 运行与调试配置（唯一配置入口）
├── apps/cli/                       # framecore 命令行工具
├── crates/
│   ├── engine-core/                # 共享数据模型、Timebase/Tick、校验
│   └── config/                     # TOML 配置加载与校验（framecore-config）
├── examples/hello/project.json     # 模型/校验/CLI 用样本（无媒体文件，暂不可播放）
├── docs/
│   ├── adr/                        # 架构决策记录
│   └── planning/                   # 任务图与验收成果
├── .github/workflows/ci.yml        # CI（Ubuntu + Windows）；远程首跑待补录
├── framecore-galgame-engine-design.md
└── README.md
```

工作区暂时只有 `framecore-core`、`framecore-config` 与 CLI。运行时、渲染、音频、资源、剧情、脚本、编辑器与构建/打包 crate 会在对应任务真正开始时按任务图加入，不预先创建空占位。

## 配置规则（重要）

- **FrameCore 程序、编辑器、测试与验收脚本不得通过环境变量决定运行/调试行为。** 不支持 `.env`、dotenv 或环境变量覆盖。
- 运行/调试参数一律来自 TOML 配置文件；仓库默认文件是 [config/framecore.toml](config/framecore.toml)，调试档案是 [config/framecore.debug.toml](config/framecore.debug.toml)。调试时显式传入：`framecore --config config/framecore.debug.toml config show`（本地临时配置可放在被 Git 忽略的 `config/local.toml`，同样通过 `--config` 指定）。
- 命令行参数只用于选择动作、显式路径和 `--config`；**不提供** `--debug`、`--log-level`、`--backend` 等行为覆盖参数。
- 配置含 `schema_version`，未知字段/枚举值会被拒绝，语义校验会列出所有问题。完整规则见 [ADR-0002](docs/adr/0002-file-based-configuration.md)。

当前配置字段：`logging.level`、`logging.file`、`runtime.renderer_backend`、`runtime.target_fps`、`runtime.vsync`、`debug.enabled`、`debug.show_frame_stats`、`debug.show_safe_areas`。其中渲染与调试字段会被后续阶段的实际功能消费；Phase 0 只实现加载、校验与展示。

## 当前已实现与未实现

**已实现（Phase 0，本地验证）**

- 任务图与各阶段验收基线；ADR-0001/0002。
- `framecore-core` schema v0：`Tick`/`Timebase`、类型化 ID、Project → StoryGraph → StoryNode → FrameSequence → Frame → Track → Clip 模型、`Asset` 库与校验。
- `framecore-config`：TOML 配置结构、加载、严格解析与校验；`config/framecore.toml`。
- `framecore` CLI：`config show`、`check <project.json>`。
- 示例工程 `examples/hello/project.json` 与单元/集成测试（核心模型 17 项、配置 7 项、CLI 3 项，共 27 项）。
- 仓库规范与 CI 工作流（远程 CI 首次运行待推送后验证）。

**未实现（后续阶段）**

- 帧调度器、播放/暂停/逐帧运行时、资源加载器、动画采样与文本运行时（Phase 1）。
- 2D GPU 渲染与 Qt 6 最小预览壳（Phase 1）。
- 完整时间轴编辑器、音频轨道与波形、曲线编辑器、撤销/重做与崩溃恢复（Phase 2）。
- 剧情图/子包/条件/多段跳转/存档/回放（Phase 3）。
- Live2D、粒子、Shader、镜头、高级文本与完整音频（Phase 4）。
- Lua/Python 与 MOD 系统（Phase 5）；Linux/macOS/主机发布（Phase 6）。

样本工程中的资源路径只是逻辑引用，仓库当前不包含图片/音频/字体素材；校验器也不检查资源文件是否存在（属于 T1.4）。

## 约定

- 时间只使用项目级整数 tick；`Timebase` 要求每秒 tick 数可被项目 FPS 整除。v0 样本为 600 ticks/s @ 60 fps。
- schema v0 是原型，T1.1/T1.2 会冻结 schema v1 并补齐 v0→v1 迁移；破坏性变更必须提升 `CURRENT_SCHEMA_VERSION`。
- 资产路径必须是 `/` 分隔的安全相对路径；Story、Frame、资源绑定与资产库分离。
- 修改后至少运行本文“快速开始”中的三条质量门禁命令；涉及 CLI/配置时运行后两条命令。
- 项目代码采用仓库 [LICENSE](LICENSE) 中的 MIT License；外部依赖的许可与获取（Qt 6、Live2D SDK、主机 SDK）是单独的门禁，未关闭前对应任务不做通过声明，引入第三方组件前先完成许可评估。

## 下一步

1. **T1.1 / T1.2**：冻结并实现 schema v1（时间/关键帧/混合规则、迁移与校验）。
2. **D2**：安装/确认 Qt 6 与许可，为 T1.8 最小预览壳做准备。
3. **D1 / D5**：确定首个 GPU 后端方案与参考硬件配置 R1。
