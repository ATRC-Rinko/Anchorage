# ADR-0004：Phase 1 GPU 后端策略（关闭 D1）

- 状态：已接受（2026-12-31）
- 关联：设计文档 §8、§9；任务 T1.1、T1.7、T1.8、T1.9、T6.1；待决策项 D1；验收 A1.3、A1.7、A1.9
- 配套：[ADR-0005 2D 渲染色彩与混合语义](0005-render-color-blend-semantics.md)

## 背景

任务图要求 T1.7 开始前关闭 D1：Phase 1 的 GPU 后端是自研多后端，还是先用统一抽象（如 wgpu）验证再按平台替换/扩展。Phase 1 的目标是验证 Frame First 的最小闭环，需要在参考桌面环境上尽快得到可测试的 2D 渲染与像素读回通道，同时保持业务层不依赖具体图形 API。

## 决策

1. **Phase 1 采用 wgpu 作为统一 GPU 抽象与首个桌面实现。** 具体版本锁定在 workspace `Cargo.toml`（当前 `wgpu = 26.0.1`，许可证 `MIT OR Apache-2.0`）。启用特性：`std`、`wgsl`、`dx12`、`vulkan`、`gles`，不启用默认的 `metal`/`webgpu` 等非 Phase 1 目标特性；macOS/Metal 与主机后端的最终矩阵在 Phase 6 根据 D6 处理。
2. **业务层不直接依赖 wgpu。** `framecore-core`、`framecore-runtime`、`framecore-animation`、`framecore-text` 与编辑器逻辑只能消费共享逻辑快照（`RuntimeSnapshot` / `SceneSnapshot` / `TextSample`），不得 `use wgpu::*`。只有 `framecore-render` 实现 `RenderBackend` 并包含 wgpu 类型。
3. **后端边界 `RenderBackend`**（`crates/render`）：
   - `backend_name() -> &str`；
   - `render_snapshot(&mut self, &RuntimeSnapshot) -> Result<RgbaImage, RenderError>`；
   - 输入只有逻辑快照、构造时配置与已注册图像/字体；渲染器不推进时间、不采样动画、不解析工程。
4. **首个实现是无窗口的 headless 离屏渲染器** `WgpuRenderer`：创建无 surface 的逻辑设备，渲染到 `Rgba8UnormSrgb` 纹理，按 256 字节行对齐读回为 sRGB RGBA8 `RgbaImage`。它用于 GPU 单元测试、像素黄金测试与 `framecore render` 截图命令；窗口 surface 与呈现循环在 T1.8 预览壳中接入同一 `RenderBackend` 契约。
5. **v0 批次模型**：每帧把所需图像与字形 shelf-pack 到一个线性预乘 RGBA 图集（最大 4096，按需 64→4096 倍增），生成单一顶点缓冲并一次 draw call 绘制。图集在 v0 每个快照重建（确定性优先，缓存/增量属于后续优化）。
6. **外部组件与许可**：
   - wgpu 26.0.1：`MIT OR Apache-2.0`；
   - `png` 0.18：`MIT OR Apache-2.0`；
   - `fontdue` 0.9：`MIT OR Apache-2.0 OR Zlib`；
   - `pollster` 1.0：`MIT OR Apache-2.0`；
   - 测试/示例字体：`assets/fonts/PressStart2P-Regular.ttf`、`assets/fonts/ZCOOLQingKeHuangYou-Regular.ttf`，均为 SIL Open Font License 1.1，许可文本随字体同目录保存。
   - 这些依赖均为宽松许可，未引入 GPL/商业 SDK；若后续新增后端依赖须按 X3 复核。
7. **可测试性策略**：GPU 测试在本机实际设备上运行；没有可用适配器的 CI 机器通过 `RenderError::NoAdapter` 明确跳过并打印原因，不伪造“通过”。R1 上的 GPU 像素黄金与差异图属于 T1.9 证据。

## 后果

- D1 关闭：T1.7 可以按 wgpu 实现；T1.8 预览壳与 T1.9 像素测试使用同一 `RenderBackend`。
- 跨平台矩阵仍需在 Phase 6 按 D6 开启 Metal 等后端并做一致性测试；当前决策不声称 macOS/主机已支持。
- wgpu 版本升级可能带来 API 变化，升级需运行 `framecore-render` GPU 测试并在记录中更新版本与结果。
- 若未来替换后端，只替换 `framecore-render` 内的实现与依赖，不改动逻辑层或数据模型。
