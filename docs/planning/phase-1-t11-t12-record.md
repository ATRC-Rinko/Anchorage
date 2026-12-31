# Phase 1 · T1.1 / T1.2 本地实现记录

- 日期：2026-12-31
- 范围：T1.1（契约 ADR + schema v1 文档）、T1.2（v1 模型、校验、v0→v1 迁移、测试与示例）
- 提交：731fd9060503540364e7c1893d6dd30a3c6958fb（Phase 1 主体提交；本记录以单独提交加入）
- 所用配置文件：`config/framecore.toml`（未使用任何环境变量开关）
- 环境：Windows；`x86_64-pc-windows-msvc`；rustc 1.100.0；Cargo 1.100.0
- 构建：默认 test/dev profile（本任务不声明性能指标）

## 交付物

| 任务 | 产物 |
| --- | --- |
| T1.1 | `docs/adr/0003-time-keyframes-mixing-and-audio-clock.md`：整数 tick 时间语义、左闭右开区间、关键帧边界、Step/Linear/Ease*/CubicBezier 公式、动画通道/优先级/叠加/加权混合规则、音频时钟主从契约、渲染边界 |
| T1.1 | `docs/schema/v1.md`：schema v1 字段表、校验规则、v0→v1 迁移说明 |
| T1.2 | `crates/engine-core/src/project.rs`：`CURRENT_SCHEMA_VERSION = 1`；`AnimationBlend`、`priority`/`blend`/`weight`、`CubicBezierParams` 与 `Easing::CubicBezier`；对应校验 |
| T1.2 | `crates/engine-core/src/migration.rs`：`migrate_project_str`，支持 v0→v1、v1 幂等、缺失/非法/更新版本与校验错误分类 |
| T1.2 | `apps/cli/src/main.rs`：新增 `framecore --config <FILE> migrate <input> <output>` |
| T1.2 | `examples/hello/project.json`（v1）与固定迁移输入 `examples/hello/project.v0.json` |
| T1.2 | 测试：`crates/engine-core/tests/project_tests.rs`、`apps/cli/src/main.rs` |

## 已执行验证

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
cargo run -p framecore-cli --locked -- --config config/framecore.toml check examples/hello/project.json
cargo run -p framecore-cli --locked -- --config config/framecore.toml migrate examples/hello/project.v0.json <temp-output>
cargo run -p framecore-cli --locked -- --config config/framecore.toml check <temp-output>
```

结果：

- `fmt`、`clippy -D warnings` 退出码 0。
- `cargo test` 共 35 项通过、0 失败、0 忽略：CLI 4、配置 7、core 单元 7、core 集成 17。
- `check examples/hello/project.json` 输出 `schema : v1`、`600 ticks/s @ 60 fps (10 ticks/frame)`、1 node / 1 frame / 5 clips / 3 assets。
- `migrate examples/hello/project.v0.json` 输出 v1 摘要，迁移结果再次 `check` 通过；集成测试断言迁移结果与 v1 示例相等且重复迁移幂等。
- 配置门禁检索 `apps/` 与 `crates/` 中的 `std::env::var*`、`env!`、`option_env!`、`dotenv`：0 命中。

## 与验收项的对应关系

- A1.1（时间体系统一、24/30/60/120 FPS 换算、非法时间基反序列化拒绝、v0→v1 读写往返）：schema/时间部分已完成并由测试覆盖。
- A1.2/A1.4 的数据契约与校验已冻结；区间采样、缓动求值与混合结果的运行期测试由 T1.5 完成。
- A1.8 的 v0 迁移、未知更新版本拒绝、错误定位与往返稳定：已完成并测试；资源文件诊断属 T1.4。

## 待办

- 后续代码实现必须遵循 ADR-0003：T1.3 调度器、T1.5 求值器、T2.6/T4.3 音频时钟。
- D1 后端选型、D2 Qt 6、D5 参考配置 R1 仍未关闭；远程 CI 首次运行待补录。
