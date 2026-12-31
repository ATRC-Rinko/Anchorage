# 阶段门：G1（Phase 1 · 帧核心原型）验收记录

- 结论：**未通过（证据未齐）** —— 全部实现与本地验证已完成，但按验收规则第 2 条与第 6 条，远程 CI 首次运行证据（A0.6 待办）缺失，且正式验收需项目负责人复核；不得以本地证据替代。
- 日期：2026-12-31（本地证据包整理；正式判定待补）
- 被测提交：731fd9060503540364e7c1893d6dd30a3c6958fb（Phase 1 主体提交；本记录以单独提交加入，推送后由远程 CI 首跑补证据）
- 所用配置文件：`config/framecore.toml`、`config/editor.toml`（未使用任何环境变量开关）
- 环境与构建：见 [ADR-0007 R1](../adr/0007-reference-hardware-r1.md)；测试使用 test profile，基线使用 Release
- 验收人：待定
- 证据索引：
  - [T1.1/T1.2 记录](phase-1-t11-t12-record.md)（schema v1、迁移）
  - [T1.3–T1.6 记录](phase-1-t13-t16-record.md)（调度器、资源、动画、文本、逻辑快照）
  - [T1.7 记录](phase-1-t17-record.md)（wgpu 渲染、色彩/混合）
  - [T1.8 记录](phase-1-t18-record.md)（预览壳、Editor Bridge、一致性）
  - [T1.9 记录](phase-1-t19-record.md)（验收样本、黄金、R1 基线）

## 逐项结果（本地证据）

| 验收项 | 本地结果 | 证据位置 |
| --- | --- | --- |
| A1.1 时间体系统一 | 实现完成，测试通过 | schema v1 时间测试；[T1.1/T1.2 记录](phase-1-t11-t12-record.md) |
| A1.2 区间半开、按层合成 | 实现完成，测试通过 | `crates/runtime/tests/acceptance_golden.rs`（a12/a13）；[T1.3–T1.6 记录](phase-1-t13-t16-record.md) |
| A1.3 四资源同屏 | 实现完成（背景+2 角色+CG），像素黄金通过 | acceptance_golden a13 + `crates/render/tests/golden/acceptance-850.png` |
| A1.4 独立动画、混合确定 | 实现完成（6 缓动/3 混合/优先级），期望值测试通过 | acceptance_golden a14；animation 单元测试 |
| A1.5 文本按 tick 输出 | 实现完成（CJK/拉丁逐字、五状态），测试通过 | acceptance_golden a15；text 单元测试 |
| A1.6 播放/暂停/逐帧/seek 确定 | 实现完成（状态机+确定性轨迹），测试通过 | runtime 单元测试 a16、CLI `play`、Bridge 测试 |
| A1.7 预览与运行时一致 | 实现完成（Qt 壳共享运行时），7 tick 快照一致、像素级一致 | [T1.8 记录](phase-1-t18-record.md) + `apps/preview/check_preview_consistency.py` |
| A1.8 读写/迁移/错误可靠 | 实现完成（v0→v1 迁移、严格校验、资源诊断），测试通过 | project_tests、migration 测试、asset 测试 |
| A1.9 验收样本可复现播放 | 实现完成（README 命令 + R1 基线）；素材为生成演示图，非最终美术 | [T1.9 记录](phase-1-t19-record.md) + `phase-1-t19-baseline.json` |

## 缺失证据（阻断 G1）

1. **远程 CI 首次运行结果**（A0.6）：仓库推送后归档 fmt/clippy/test/样本校验的 Actions 输出；在两平台（Ubuntu + Windows）均需通过。
2. **正式验收人复核**：按验收记录模板逐项签字，确认“范围表述诚实”。
3. （可选改进）以正式美术素材替换生成演示图并重采像素黄金——不阻断 G1，但需在记录中如实标注素材来源。

## 阻塞解除步骤

```powershell
git add -A ; git commit -m "feat(phase1): frame core, asset, animation, text, render, preview bridge" ; git push origin main
# 在 GitHub Actions 中确认两平台工作流全部通过后，归档运行链接/日志到本记录
```

## 配置门禁检查结果（无环境变量配置）

- `apps/`、`crates/` 的 `*.rs` 与 `apps/preview/` 的 `*.py` 中检索 `std::env::var*`、`env!`、`option_env!`、`dotenv`、`os.environ`：命中 0（2026-12-31 复验）。
- 全部验收命令显式传入 `--config`；调试/预览状态通过 `config/framecore.debug.toml` / `config/editor.toml` 开启。
