# Phase 1 · T1.9 本地实现记录（验收样本、黄金测试与 R1 基线）

- 日期：2026-12-31
- 范围：T1.9（真实素材验收样本、黄金逻辑快照、GPU 像素黄金测试（R1）、基线采集与 G1 验收材料准备）
- 提交：731fd9060503540364e7c1893d6dd30a3c6958fb（Phase 1 主体提交；本记录以单独提交加入）
- 所用配置文件：`config/framecore.toml`（未使用任何环境变量开关）
- 参考配置：[ADR-0007](../adr/0007-reference-hardware-r1.md)（R1 = NVIDIA RTX 5080 + Vulkan + NVIDIA 32.0.16.2124，Windows 11 build 26200，Ryzen 9 9950X3D，32GB）
- 构建：黄金/快照/交互测试使用 test profile；基线使用 Release

## 交付物

| 产物 | 位置 |
| --- | --- |
| D5 决策 ADR | `docs/adr/0007-reference-hardware-r1.md` |
| 验收工程 | `examples/acceptance/project.json`（12 clip：背景 + 2 角色 + CG/UI、6 动画覆盖 Step/Linear/EaseIn/EaseOut/EaseInOut/CubicBezier 与 override/additive/weighted、2 段 CJK 文本、3 Marker） |
| 验收素材 | `examples/acceptance/assets/`（仓库内生成的演示图像；字体复用 `assets/fonts/` OFL 字体） |
| 逻辑黄金测试 | `crates/runtime/tests/acceptance_golden.rs`（8 项，纯数据，无 GPU 依赖） |
| GPU 像素黄金 | `crates/render/tests/golden/acceptance-{250,550,850,950,1075}.png`（R1 采集）+ `crates/render/tests/pixel_golden.rs`（容差 ≤2/255、超差像素 ≤0.5%） |
| 确定性播放命令 | CLI `play <project.json> <frame>`（无墙钟，按 `ticks_per_frame` 推进到 Completed，报告 Marker/事件统计） |
| R1 基线报告 | `docs/planning/phase-1-t19-baseline.json` + `crates/render/examples/render_baseline.rs` |

## 已执行验证

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
cargo run -p framecore-cli --locked -- --config config/framecore.toml check examples/acceptance/project.json
cargo run -p framecore-cli --locked -- --config config/framecore.toml play examples/acceptance/project.json frame.acceptance_main
cargo run -p framecore-cli --locked -- --config config/framecore.toml render examples/acceptance/project.json frame.acceptance_main 850 <golden>.png --root examples/acceptance --font assets/fonts/ZCOOLQingKeHuangYou-Regular.ttf
cargo test -p framecore-render --test pixel_golden
cargo build --release -p framecore-render --example render_baseline
target\release\examples\render_baseline.exe --project examples/acceptance/project.json --frame frame.acceptance_main --root examples/acceptance --font assets/fonts/ZCOOLQingKeHuangYou-Regular.ttf --iterations 240
```

结果：

- `cargo test --workspace --locked` 共 97 项通过、0 失败、0 忽略（新增 acceptance_golden 8 项、pixel_golden 1 项、CLI play 2 项）。
- `play` 输出：`played: 1200/1200 ticks`、`markers: 3 triggered`、`events: 126 total`——从 0 播放到结束的确定性复现（README 命令）。
- 像素黄金：R1 上 5 个采样 tick（250/550/850/950/1075）全部通过容差（≤2/255、≤0.5%）；golden PNG 已入库。
- 逻辑黄金：8 项覆盖 A1.2 半开区间边界、A1.3 四资源同屏按层合成、A1.4 全部缓动/混合/优先级的期望值（0.75、130.0、+3.0px 呼吸、0.594→0.6→0.3 淡出覆盖等）、A1.5 CJK/拉丁逐字与状态机、A1.6 重复运行轨迹一致、schema v1 往返。
- R1 Release 基线（tick 850 场景，240 次渲染、48 次预热）：设备创建 611.4 ms、资产加载 110.9 ms、首帧 27.2 ms、稳态均值 21.80 ms（P50 21.76 / P95 23.33 / min 19.79 / max 28.14），均值 45.9 FPS——**注意稳态计时含每次 1920×1080 的 GPU→CPU 读回**；此数值仅作为后续对比基线，Phase 1 未设性能门禁。
- 人工查看 `acceptance-850.png`：背景、两名角色（左 heroine 已淡入完成、右 classmate 滑入中）、半透明 CG 边框与对白前缀“你好，同学！Hello”同屏合成，层序与透明度符合预期。

## 与验收项的对应关系

- A1.9（部分完成）：验收样本可复现播放（`play`/`render` README 命令 + 黄金测试）；R1 启动/加载/帧时间基线已记录。“真实素材”当前为仓库内生成的演示图像 + OFL 字体——正式美术素材替换后需重采像素黄金。
- A1.1–A1.6、A1.8 的证据分别由 T1.1–T1.6 记录与本记录的逻辑黄金测试覆盖。
- A1.7 由 T1.8 记录的预览一致性验证覆盖（7 tick 快照一致、像素级一致）。

## 已知限制

- **G1 尚未通过**：远程 CI 首次运行仍未补录（A0.6 待办，必须在 G1 前归档）；正式 G1 验收需项目负责人按证据包复核。见 `docs/planning/phase-1-g1-record.md`。
- 像素黄金绑定 R1 的 RTX 5080/Vulkan/驱动组合；其他 GPU 上允许容差内差异，超过容差可能表示非 R1 环境。
- 基线为 headless 离屏 + 读回路径，不等同于最终窗口呈现路径的帧率；Phase 2/4 性能阈值另有门禁。
- 音频资源仍缺失（A1.9 的验收样本不含音频轨道属 Phase 1 范围；完整音频在 Phase 2+）。
