# ADR-0005：2D 渲染 v0 的色彩、预乘 Alpha、坐标与混合语义

- 状态：已接受（2026-12-31）
- 关联：设计文档 §3.2、§8.3、§8.5；任务 T1.7、T4.4、T6.1；验收 A1.2、A1.3、A1.7
- 前提：[ADR-0003](0003-time-keyframes-mixing-and-audio-clock.md)、[ADR-0004](0004-gpu-backend-wgpu.md)

## 背景

不同图形后端对 sRGB、alpha 预乘和纹理过滤的处理差异会造成透明边缘发黑、颜色偏移或像素结果不稳定。FrameCore 在 T1.7 就冻结渲染语义，使逻辑快照到 GPU 输出的映射唯一，并为后续 T4.4 后处理与 T6.1 跨后端一致性测试提供基准。

## 决策

### 1. 设计坐标与锚点

- 设计空间：左上角为原点，x 向右，y 向下，单位为设计像素（`settings.resolution`）。
- 图像绑定的自然尺寸为解码后的图像像素尺寸；**锚点固定为图像中心**。
- 最终中心位置：`(resolution.width / 2 + x, resolution.height / 2 + y)`，其中 `x`/`y` 为动画求值后的平移。
- 缩放：`scale_x`、`scale_y` 为围绕中心的轴向倍率（取绝对值用于四边形尺寸；镜像语义留待后续版本）。
- 旋转：`rotation_degrees` 表示屏幕坐标（y 向下）中的**顺时针**角度，正值向右下旋转。
- 坐标到 NDC：`ndc_x = px / width * 2 - 1`，`ndc_y = 1 - py / height * 2`。

### 2. 颜色空间与预乘 Alpha

1. **线性工作空间**：所有混合与插值在线性 RGB 中进行。
2. **图像上传**：PNG 等 8 位 sRGB RGBA 像素在 CPU 侧按 sRGB 传递函数解码为线性 RGB，再与 alpha 相乘得到**线性预乘 RGBA**，存入 `Rgba8Unorm` 图集纹理（不经过硬件 sRGB 采样，避免对已预乘的 sRGB 分量重复解码造成暗边）。
3. **顶点着色**：每顶点颜色是线性空间中的**预乘 tint** `(C.rgb * A, A)`；片段着色器输出 `atlas_sample * tint`，保持预乘形式。
   - 图像透明度通过乘以白色 tint `(opacity, opacity, opacity, opacity)` 实现；
   - 字形图集存储预乘白色覆盖度 `(c, c, c, c)`，乘以文本颜色预乘 tint 得到预乘字形颜色。
4. **混合方程**：渲染目标使用 `Rgba8UnormSrgb`，混合在管线的线性空间进行：
   - Color：`src_factor = One`，`dst_factor = OneMinusSrcAlpha`，`Add`；
   - Alpha：`src_factor = One`，`dst_factor = OneMinusSrcAlpha`，`Add`。
5. **输出编码**：`Rgba8UnormSrgb` 目标在硬件写入时编码为 sRGB；读回字节即 sRGB RGBA8，写 PNG 不再做额外转换。
6. **清屏颜色**：`RenderConfig::clear_color` 为线性预乘 RGBA，默认 `[0, 0, 0, 1]`。
7. **文本颜色**：`TextStyle::color` 为线性 RGB；界面配置传入 sRGB 颜色时须在进入渲染配置前转换。

### 3. 图层顺序、裁剪与缺失资源

- 绘制顺序完全由共享逻辑快照的 `visuals` 顺序决定（`(layer, z_order, track, clip)` 升序，后者在上）。渲染器不重新排序。
- `visible == false` 的绑定不产生顶点；`opacity` 与 scale 的域约束已由动画求值器完成，渲染器仍对 opacity 做 `[0,1]` 防御性裁剪。
- 未注册图像或 `RuntimeSnapshot` 中不存在的资产被跳过，不崩溃；缺失诊断由 `framecore-asset` 的 `AssetError` 负责。
- 文本图集渲染只使用 `TextSample::visible_text`；空字符串不产生字形。文本位置/字号/颜色 v0 使用全局 `TextStyle`，按字素推进字形并支持 `\n` 换行；富文本与逐片段样式留待 Phase 4。

### 4. 纹理过滤与图集

- 图集采用线性过滤与 ClampToEdge；每个矩形之间保留 1 像素透明 padding，避免相邻条目渗色。
- 图集格式 `Rgba8Unorm`，shelf packing，尺寸从 64 按 2 倍增至 4096；超出返回 `RenderError::AtlasFull`。
- v0 每个快照重建 CPU 图集并重新上传；像素结果确定，不依赖 GPU 缓存状态。性能优化不得改变本 ADR 的混合与颜色结果。

### 5. 验证口径

- 默认像素容差（验收基线规则 5）：每通道绝对误差 ≤ 2/255，超差像素比例 ≤ 0.5%。
- 单元测试以纯色/已知 alpha 组合检查：不透明红 `(255,0,0,255)`；半透明红覆盖黑色得到线性 0.5 红，sRGB 约 `188`；蓝层在红层之上时中心像素为蓝。
- 黄金截图与 R1 基准由 T1.9 采集；本 ADR 定义的语义不因后端或显示帧率改变。
