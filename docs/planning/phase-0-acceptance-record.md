# Phase 0（G0）本地验收记录

- 阶段门：G0（本地基线自检；远程 CI 首次运行待补，须在 G1 前完成）
- 日期：2026-12-30
- 被测提交：`e207d4d32709d4a707e63ce26fc765a10526152a`（本记录随后以单独提交加入）
- 所用配置文件：`config/framecore.toml`、`config/framecore.debug.toml`（未使用任何环境变量开关）
- 环境：Microsoft Windows NT 10.0.26300.0；`x86_64-pc-windows-msvc`；rustc 1.100.0；Cargo 1.100.0；Git 2.51.2.windows.1
- 构建：测试使用默认 test profile；Phase 0 不声明性能指标
- 记录生成：初始化会话；复核：待项目负责人

## 逐项结果

| 验收项 | 结果 | 证据摘要 |
| --- | --- | --- |
| A0.1 任务图 | 通过（人工审查） | 60 个任务（T0.1–T6.9）；程序化检查：前置任务引用全部存在、无自依赖、无环、无跨阶段回指；61 个验收项均有任务映射，无重复 ID |
| A0.2 验收基线 | 通过（人工审查） | 覆盖 Phase 0–6；每项含交付物/验收成果、验证方式与阈值、非目标；G6 拆分为 G6a/G6b；外部依赖与配置门禁已单列 |
| A0.3 本地质量门禁 | 通过 | `cargo fmt --all --check` 退出码 0；`cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` 退出码 0；`cargo test --workspace --locked` 退出码 0，27 项通过（核心 17、配置 7、CLI 3）、0 失败、0 忽略 |
| A0.4 配置文件基线 | 通过 | `config show` 读取基线配置得到 logging.level=info、renderer_backend=auto、target_fps=60、vsync=true、debug.enabled=false；调试档案得到 level=debug、debug.enabled=true、show_frame_stats=true、show_safe_areas=true、vsync=false；配置测试覆盖默认值、缺失 schema_version、未知字段、未知枚举、非法 target_fps/日志路径与错误聚合 |
| A0.5 模型/CLI 与范围诚实 | 通过 | `check examples/hello/project.json` 退出码 0：schema v0、600 ticks/s @ 60 fps（10 ticks/frame）、1920x1080、1 node / 1 frame / 5 clips / 3 assets；CLI 与模型测试覆盖非法工程文本、JSON 语法错误、越界 Clip、错误轨道类型、未知资源、重复 ID、危险路径、动画目标/关键帧顺序、schema 版本与 JSON 往返；README 明确列出未实现范围 |
| A0.6 Git 与 CI 基线 | 本地通过；远程首跑待办 | `main` 分支存在基线提交且工作树干净；仓库规范文件与 `.github/workflows/ci.yml` 已提交；工作流尚未在远端执行 |

## 配置门禁检查（无环境变量配置）

- 在 `apps/` 与 `crates/` 中检索 `std::env`、`env!`、`option_env!`、`$env:`、`.env`、`dotenv`、`env::var`：命中数均为 0。
- 仅文档（任务图、验收清单、ADR）中为说明禁止规则而出现相关字样。
- 所有 CLI 验收命令均显式传入 `--config`；调试状态通过另一份配置文件 `config/framecore.debug.toml` 开启。

## 复现命令

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
cargo run -p framecore-cli --locked -- --config config/framecore.toml config show
cargo run -p framecore-cli --locked -- --config config/framecore.debug.toml config show
cargo run -p framecore-cli --locked -- --config config/framecore.toml check examples/hello/project.json
```

## 待办与已知限制（不影响本次本地基线判定）

- 仓库尚无远端：GitHub Actions 在推送后的首次运行结果需补录到证据包（A0.6，G1 前）。
- 本地只执行了 Windows MSVC 主机上的检查；Linux 矩阵需由远程 CI 首次运行验证。
- 初始化环境未检测到 Qt 6；D2（Qt 6 安装/版本/许可/部署方式）需在 T1.8 前关闭。
- D1（渲染后端策略）、D5（参考配置 R1）仍待决策；分别在 T1.7、T1.9 前关闭。
- Phase 0 不包含任何可播放运行时或编辑器功能；`examples/hello/project.json` 只是数据模型/校验样本，未附媒体文件。
