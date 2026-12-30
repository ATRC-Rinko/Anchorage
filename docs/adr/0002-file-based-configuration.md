# ADR-0002：运行与调试配置只来自配置文件

- 状态：已接受（2026-12-30）
- 关联：任务 T0.4、X5；阶段验收规则第 3 条与第 7 条

## 背景

项目要求：**不允许使用任何环境变量进行调试或者运行，要从配置文件中读取。** 环境变量作为隐式配置会让同一份工程在不同机器/CI/终端上表现不同，破坏“同工程、同状态、同输入下可复现播放”和基于证据的阶段验收，也容易把调试开关漏进发布环境。

## 决策

1. **FrameCore 的引擎、运行时、编辑器、CLI、测试与验收工具不得读取环境变量来决定行为或调试。** 不调用 `std::env::var` / `var_os`，不使用 `env!` / `option_env!` 读取配置，不支持 `.env`/dotenv，不接受环境变量覆盖。测试也不得以环境变量切换行为。
2. **所有运行/调试参数来自 TOML 配置文件。** 当前基线文件为 `config/framecore.toml`，调试档案为 `config/framecore.debug.toml`，包含：日志级别与日志文件、渲染后端偏好、目标 FPS、垂直同步、调试总开关、帧统计覆盖层、安全区域参考线。后续的编辑器、基准与调试覆盖层同样使用 `config/` 下的 TOML 文件；本地私有配置使用如 `config/local.toml` 的被忽略文件，并显式传给工具。
3. **CLI 参数只选择动作与显式路径。** 允许：子命令、输入/输出路径、`--config <FILE>`、`--help`、`--version`。不允许增加 `--debug`、`--log-level`、`--backend`、`--target-fps` 等行为开关覆盖配置文件；需要切换调试状态时，传入另一份配置文件：`framecore --config config/framecore.debug.toml ...`。
4. **配置文件有版本、严格 schema 与校验。** `schema_version` 必须显式存在并与当前版本一致；未知字段、未知枚举值、缺失必填字段都是错误；语义校验收集所有问题（如 `target_fps` 必须在 1..=1000、日志文件不能为空）。省略的可选字段使用代码内默认值。配置结构变化时递增 `CURRENT_CONFIG_SCHEMA_VERSION` 并记录迁移方式。
5. **显式、可审计。** CLI 的每个动作都会先加载配置文件；验收命令必须写清 `--config` 路径并把该文件纳入证据包。CI/脚本不得为 FrameCore 设置或读取行为类环境变量；工具链自身需要的系统环境（如 PATH、Cargo 自身的缓存路径）不属于 FrameCore 配置，但项目代码不得将其用于行为开关。
6. **新增开关的流程**：更新配置结构与默认值 → 更新 `config/` 示例 → 添加解析/校验测试 → 在文档说明 → 代码评审确认没有环境变量或行为 flag 旁路。调试代码读取配置对象中的开关，不直接读外部状态。

## 当前实现（Phase 0）

- `crates/config`（`framecore-config`）：`EngineConfig`、`LoggingConfig`、`RuntimeConfig`、`DebugConfig`、`RendererBackend`、`LogLevel`，`load`/`parse_str`/`validate`。
- `config/framecore.toml`：仓库基线配置；`config/framecore.debug.toml`：显式传入的调试档案（`debug.enabled = true` 等）。
- `framecore --config <FILE> config show`：显示实际生效的配置；`framecore --config <FILE> check <project.json>`：先加载配置，再校验工程。
- 测试覆盖：基线与调试配置合法性、省略字段默认值、缺失 `schema_version`、未知字段、未知枚举值、非法 `target_fps`/空日志路径，以及错误消息聚合。
- 代码检索确认 `apps/` 与 `crates/` 没有环境变量读取。

## 后果

- 调试/复现问题时，先保存并提交（或附加）触发问题的配置文件；只描述“我本地是这样设置的”不足以复现。
- 工具链调用本身仍运行在操作系统环境中（例如 Cargo 查找编译器）；这是工具链内部行为，不是 FrameCore 的配置来源。若要在 CI 或发布中改变 FrameCore 行为，只能修改传入的配置文件。
- 需要“临时调参数”时，复制一份配置文件（如 `config/experiment.toml`）并显式传入，而不是新增环境变量。
