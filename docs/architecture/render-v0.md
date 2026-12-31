# Phase 1 渲染内核 v0（T1.7）

- 状态：本地实现（2026-12-31）；headless wgpu 后端已在本机 NVIDIA GeForce RTX 5080（Vulkan）验证
- 规范依据：[ADR-0004](../adr/0004-gpu-backend-wgpu.md)、[ADR-0005](../adr/0005-render-color-blend-semantics.md)

## 1. 模块与依赖

- Crate：`crates/render`（包名 `framecore-render`）。
- 依赖：`wgpu 26.0.1`、`png 0.18`、`fontdue 0.9`、`pollster 1.0`、`framecore-core`、`framecore-runtime`。
- 逻辑层 crate 不依赖 wgpu；只有本 crate 使用 wgpu 类型。
- 继承 workspace lint 与 `#![forbid(unsafe_code)]`，不读取环境变量或墙钟。

## 2. 公共接口

```text
RenderBackend
  backend_name() -> &str
  render_snapshot(&mut self, &RuntimeSnapshot) -> Result<RgbaImage, RenderError>

WgpuRenderer::new(RenderConfig, font_bytes: Option<&[u8]>) -> Result<Self, RenderError>
WgpuRenderer::register_png(AssetId, &[u8]) -> Result<(), RenderError>
WgpuRenderer::register_image_srgb(AssetId, width, height, &[u8]) -> Result<(), RenderError>

RgbaImage { width, height, pixels }  // sRGB RGBA8；to_png_bytes / pixel / decode_png
RenderConfig { width, height, clear_color, text_style }
TextStyle { font_size, color(linear RGB), origin_x, origin_y, line_height }
RenderError { NoAdapter, Device, InvalidImageBuffer, ImageDecode, ImageEncode, Font, AtlasFull, Readback }
```

`RuntimeSnapshot` 直接来自 `framecore-runtime::FramePresentation`，因此 GPU 输出与 headless 逻辑快照共享同一份动画/文本求值结果。

## 3. 渲染流程

1. 遍历已注册图像（按 `AssetId` 排序保证确定性），shelf-pack 到 CPU 线性预乘 RGBA 图集。
2. 遍历 `snapshot.visuals`（保持逻辑快照顺序），对 `visible` 且有已注册图像的绑定生成四边形：
   - 顶点 `[pos.x, pos.y, u, v, tint.r, tint.g, tint.b, tint.a]`；
   - 图像中心位于设计分辨率中心 + `(x, y)`，按 `scale_x/scale_y` 缩放、按 `rotation_degrees` 顺时针旋转；
   - tint 为白色线性预乘 `(opacity, opacity, opacity, opacity)`。
3. 若提供字体且 `TextSample::visible_text` 非空，用 fontdue 光栅化每个非换行字符，写入图集（预乘白色 `(c,c,c,c)`）并生成字形四边形；支持 `\n` 换行与 `TextStyle` 线性颜色。
4. 图集不足时按 64→4096 倍增重建；超过 4096 返回 `AtlasFull`。
5. 上传图集 `Rgba8Unorm` 纹理，绑定单一 sampler/bind group；创建 `Rgba8UnormSrgb` 离屏目标。
6. 单个 render pass：清屏 → 若顶点非空则 `set_pipeline`、`set_bind_group`、`set_vertex_buffer`、一次 `draw(vertex_count, 1)`。
7. 复制目标纹理到行对齐读回 buffer，`map_async` + `device.poll(Wait)` 后收集行数据为 `RgbaImage`。

## 4. CLI `render`

```powershell
cargo run -p framecore-cli --locked -- --config config/framecore.toml render `
  examples/hello/project.json frame.heroine_entrance 300 build/render-smoke.png `
  --font assets/fonts/ZCOOLQingKeHuangYou-Regular.ttf
```

输出示例：

```text
OK
  backend : wgpu (NVIDIA GeForce RTX 5080 (Vulkan))
  output  : build/render-smoke.png (1920x1080)
  content : 2 visual(s), 1 text(s)
```

- `--root` 可覆盖默认资产根目录（默认取 `project.json` 父目录）。
- `--font` 为可选显式路径；未提供时只渲染图像/清屏。
- 只加载并注册 `kind == "image"` 的资产；缺失图像打印 warning 并跳过，不中断渲染；非图像资产不参与当前渲染。
- 该命令是 T1.7 的测试截图通道，也为 T1.8 预览壳与 T1.9 GPU 像素黄金测试提供同一后端的输出。

## 5. 本地测试与限制

- `crates/render/tests/render_tests.rs` 共 6 项 GPU 测试：清屏、纯色精灵/半透明混合、层序覆盖、缩放与缺图跳过、文本字形、PNG 往返；无适配器环境通过 `NoAdapter` 明确跳过。
- 示例素材：`examples/hello/assets/backgrounds/classroom.png`、`examples/hello/assets/characters/heroine.png` 为仓库内生成的演示图像（非侵权素材）；`assets/fonts/` 含 OFL 许可的 PressStart2P（测试）与 ZCOOL QingKe HuangYou（示例 CJK 文本）。
- 尚未实现：窗口 surface/呈现循环与 Qt 6 预览壳（T1.8）；图集缓存、批处理合并优化、异步纹理上传（后续性能任务）；Live2D/粒子/Shader/后处理（Phase 4）；Metal 与主机后端（Phase 6）。
- R1 基准、GPU 像素黄金截图与差异图归档仍属 T1.9，当前记录不宣称 G1 通过。
