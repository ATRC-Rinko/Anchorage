# Phase 1 · T1.7 本地实现记录（2D GPU 渲染 v0）

- 日期：2026-12-31
- 范围：T1.7（RenderBackend 抽象、wgpu headless 后端、精灵批处理、文本渲染、线性/sRGB 与预乘 alpha 语义、测试截图通道）
- 提交：731fd9060503540364e7c1893d6dd30a3c6958fb（Phase 1 主体提交；本记录以单独提交加入）
- 所用配置文件：`config/framecore.toml`（未使用任何环境变量开关）
- 环境：Windows；`x86_64-pc-windows-msvc`；rustc 1.100.0；Cargo 1.100.0
- GPU：NVIDIA GeForce RTX 5080；wgpu 选择 **Vulkan** 后端；驱动 32.0.16.2124
- 构建：默认 test/dev profile（性能阈值与 Release 基准属 T1.9，不在本记录声明）

## 交付物

| 产物 | 位置 |
| --- | --- |
| D1 决策 ADR | `docs/adr/0004-gpu-backend-wgpu.md`（选择 wgpu 26.0.1，业务层不依赖图形 API） |
| 色彩/混合 ADR | `docs/adr/0005-render-color-blend-semantics.md`（线性工作空间、预乘 alpha、One/OneMinusSrcAlpha、坐标/锚点/旋转、文本字形语义） |
| 渲染架构说明 | `docs/architecture/render-v0.md` |
| 渲染 crate | `crates/render`（`framecore-render`）：`RenderBackend`、`WgpuRenderer`、`RgbaImage`、`RenderConfig`、`TextStyle`、`RenderError`、`decode_png` |
| 着色器 | `crates/render/src/shader.wgsl`（图集纹理 * 预乘顶点色） |
| GPU 测试 | `crates/render/tests/render_tests.rs`（6 项） |
| CLI 截图通道 | `framecore --config <file> render <project.json> <frame> <tick> <output.png> [--root <dir>] [--font <file>]` |
| 示例媒体 | `examples/hello/assets/backgrounds/classroom.png`、`examples/hello/assets/characters/heroine.png`（仓库内生成的演示图像） |
| 字体与许可 | `assets/fonts/PressStart2P-Regular.ttf` + `PressStart2P-OFL.txt`；`assets/fonts/ZCOOLQingKeHuangYou-Regular.ttf` + `ZCOOLQingKeHuangYou-OFL.txt`（SIL OFL 1.1） |

## 实现要点

- `WgpuRenderer::new` 通过 `Instance → Adapter → Device/Queue` 创建无 surface 逻辑设备，离屏目标为 `Rgba8UnormSrgb`，读回为 sRGB RGBA8。
- 图像在 CPU 侧按 sRGB→线性转换并预乘 alpha，进入 `Rgba8Unorm` 图集；混合在线性空间用 `One / OneMinusSrcAlpha`。
- 所有已注册图像按 `AssetId` 排序后与文本字形 shelf-pack 到同一图集；图集从 64 按 2 倍自适应增长到 4096，不足返回 `AtlasFull`。
- 每个快照生成一个顶点缓冲、一次 draw call；顶点格式为位置、UV、预乘 tint（32 字节）。
- 文本使用 fontdue 光栅化 `TextSample::visible_text`，字形预乘白色覆盖度进入同一图集，支持换行与预乘文本颜色。
- 缺失/未注册图像被跳过，不崩溃；`RgbaImage::to_png_bytes()` 输出 PNG。
- 无可用适配器时 `WgpuRenderer::new` 返回 `RenderError::NoAdapter`，GPU 测试明确跳过，不伪造通过。GPU 测试通过进程内 `gpu_lock()` 串行执行（T1.8 期间加入），避免并发创建多个 wgpu 实例在部分驱动上阻塞。

## 已执行验证

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
cargo run -p framecore-cli --locked -- --config config/framecore.toml render `
  examples/hello/project.json frame.heroine_entrance 300 build/render-smoke.png `
  --font assets/fonts/ZCOOLQingKeHuangYou-Regular.ttf
cargo run -p framecore-cli --locked -- --config config/framecore.toml render `
  examples/hello/project.json frame.heroine_entrance 651 build/render-smoke-text.png `
  --font assets/fonts/ZCOOLQingKeHuangYou-Regular.ttf
```

结果：

- `fmt`、`clippy -D warnings` 通过。
- `cargo test --workspace --locked` 共 79 项通过、0 失败、0 忽略（含 GPU 测试 6 项与 CLI render 测试 1 项）。
- render 输出：
  ```text
  OK
    backend : wgpu (NVIDIA GeForce RTX 5080 (Vulkan))
    output  : build/render-smoke.png (1920x1080)
    content : 2 visual(s), 1 text(s)
  ```
- 人工查看 tick 300 截图：背景与学生角色均渲染；角色淡入进度 50% 的 EaseOut 结果约 0.75，透明处可透出地面/背景；层序正确。
- 人工查看 tick 651 截图：角色完全不透明；左上角显示 CJK 文本前缀“你”（ZCOOL QingKe HuangYou OFL 字体），其余文本尚未输出，符合文本运行时状态。
- 6 项 GPU 测试覆盖：清屏、纯色与半透明预乘混合（sRGB 红约 188）、层序覆盖、缩放与缺失图像跳过、文本字形可见像素、PNG 编码往返与注册。

## 尚未覆盖 / 已知限制

- 本记录是 T1.7 任务本地实现证据，不是 G1 验收：T1.8 Qt 6 预览壳（D2 未关闭）、T1.9 真实素材验收、R1 GPU 像素黄金/差异图与 Release 基线均未完成。
- 当前 `WgpuRenderer` 为 headless 离屏实现；窗口 surface 与呈现循环留给 T1.8。
- 图集每个快照重建并上传；性能缓存/异步上传未优化。
- 仅 Windows/Linux 目标特性编译（dx12/vulkan/gles）；macOS Metal 与主机后端属 Phase 6。
- 生成演示图像为仓库自制的几何示意图，不是 T1.9 要求的真实美术素材；音频资源仍缺失。
