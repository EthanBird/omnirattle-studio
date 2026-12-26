---
title: 3D 多维空间探针、车厢/腔体内窥镜与三维剖切精细巡检 (Spatial Probe & Cutaway)
description: 突破传统外围四视图盲区：支持 HD/2K/4K Bob-GPU 高分精渲、360° 抗远景天际线六视图、车厢/建筑/机箱内部四向内窥镜 (Endoscope)、娃娃屋剥壳剖切与全实体工程剖视图 (bisect)、微距特写放大与精确网格间隙测量。
category: 3d-perception
---

# 3D 多维空间探针、内窥镜与三维剖切巡检规范

当构建具有**内部空间与外部外壳**的复杂模型（例如：**地铁列车车厢/驾驶室**、建筑场馆室内外、汽车座舱、封闭式电控箱、空心茶壶滤网）或包含**微小精密啮合特征**的机械总成（例如：多轴机械臂关节齿轮、轴承座、螺纹配合、陀飞轮擒纵机构）时，**传统外围四视图 (`front/right/top/iso`) 存在严重盲区**：
1. 外壳、车顶与反光车窗会 100% 遮挡内部座椅、立柱、吊环、显示屏、轴承与 PCB；
2. 若场景同时包含 600 米城市天际线/地面与 3 米宽的列车主体，传统全局正交视图会被拉远至数百米外甚至淹没在雾气中；
3. 全局视角下，2mm 模数齿轮齿根或车头灯细节仅占几个像素，无法核验啮合与倒角。

因此，**必须按以下三步空间感知工作流把控每一个内外细节**：

> **铁律（严禁破坏外壳完整性）**：**严禁为了从外部相机看到内部结构而在提交的 `scene.pipe` 模型上永久挖洞或削掉一半车壳/屋顶（如 `- _cut_side`、`_body_show`）！** 提交到工作区的 `scene.pipe` 必须是 **100% 物理完整闭合的外观壳体 + 真实高透玻璃门窗 + 100% 完整的内部结构**；所有进入内部观察或剖切检查一律通过下方非破坏性的 `spatial_probe_3d`（`interior_endoscope` / `section_cutaway`）完成！

---

## 第一步：运行 `diagnose_3d_spatial_structure`（或 TS 沙箱 `bob.diagnoseSpatial()`）扫描内外遮挡与精确间隙
在完成初步建模后，调用 `diagnose_3d_spatial_structure`：
- 自动从 6 个外部方位投射可见性光线，找出所有 **`interior_occluded`（被外壳遮挡、外部可见像素为 0 的内部零件）** 与 **`underside_only`（仅底部可见的转向架/底盘件）**，并识别包裹它们的外壳集合 `detected_enclosing_shells`；
- 自动剔除 `skyline*`、`ground*` 等超大背景件，计算真实主体包围盒 `primary_subject_bbox_m`；
- 支持传入 `clearance_pairs: [{ part_a, part_b }]` 与 `section_slices: [{ part, z_m }]`，调用 Bob 原生精确三角网格 `clearance(a, b)` 与 `section(part, z)` 测量亚毫米级真实间隙与横截面积（零穿模猜测）；
- 返回针对当前模型量身定制的 `recommended_probes` 探针配方！

---

## 第二步：调用非破坏性虚拟相机与剖切探针 `spatial_probe_3d`（绝不篡改 `scene.pipe`！）
`spatial_probe_3d` 在内存中创建临时探针副本并使用本地 `bob-gpu` 渲染 **HD (`1280×720` / `1280×960` @ 32spp)**、**2K (`1920×1080` @ 56spp)** 或 **4K (`2560×1440` @ 88spp)** 高清图像，同时返回当前探针镜头下的**视网膜像素覆盖表 (`retinal_visibility`：每个零件的可见像素占比与屏幕坐标框 `[left, top, right, bottom]`)**。

### 六大核心探针模式 (`mode`)
1. **`"orbit_6view"`（360° 抗天际线干扰全向六视图）**：
   - 自动过滤远景天际线/地面与雾气，围绕核心主体（长列车自动聚焦车头代表段）渲染 `3×2` 高清六视图（含**背面 Rear** 与**底盘仰视 Bottom Underside** 补光视图）。
2. **`"interior_endoscope"`（腔体/车厢第一人称内窥镜漫游相机）**：
   - 专为地铁客室走廊、驾驶室、建筑室内、机箱内部设计！
   - 具备**主动光线投射腔体自动定位**：即使是 `array(6, ...)` 阵列排布的多节地铁车厢（`X=0` 处于两车连接风挡处），也能自动定位到单节车厢客室中央走廊，并自动注入柔和的室内顶棚补光点光源（防止光追封闭腔体全黑）。
   - 默认 `panorama_4way: true` 一次生成 `2×2` 高清室内四向全景图（**前视走廊纵深 / 后视端门 / 侧视座椅车窗立柱 / 仰视顶棚灯带吊环与 LCD**）；也可显式指定 `camera_at: [x,y,z]`、`camera_look: [lx,ly,lz]`、`fov_deg: 70` 走到任意指定座位或驾驶台前观察！
3. **`"section_cutaway"`（基于 `bisect` 的三维立体剖切图）**：
   - **`cut_shells_only: true`（默认 · 娃娃屋剥壳斜剖透视）**：仅沿 `cut_axis: "diagonal" | "y" | "x" | "z"` 剖开外层车体、车顶、玻璃与吊顶外壳，**100% 完整保留内部的座椅、扶手立柱、吊环、齿轮、轴系与 PCB**，从外部斜上方一眼看清内外空间装配关系！
   - **`cut_shells_only: false`（工程全实体真横断面剖视）**：将外壳与内部零件在同一剖切平面一并切开，直接检查空心铝型材壁厚、轴孔配合深度、螺纹啮合与地板离轨高度。
4. **`"zoom_macro"`（局部微距特写放大镜）**：
   - 传入 `target_parts: ["car_cab_front", "car_cab_bogies"]` 或 `["j1_bull_gear", "j1_brass_pinion"]`，以及可选球坐标 `azimuth_deg`、`elevation_deg`、`fov_deg: 20`，自动以长焦微距填满整个高清画幅检查倒角、轮轨接触或齿轮啮合。
5. **`"xray_peel"`（非破坏性剥壳透视与内部件独显）**：
   - 传入 `hide_parts: ["car_mid_body", "int_mid_ceiling"]` 或 `solo_parts: ["int_mid_seats", "int_mid_poles", "int_mid_straps"]`，临时剥离遮挡外壳单独审视内部子系统。
6. **`"hd_hero"`（高清 720p / 1080p / 2K / 4K 主视角出图）**：
   - 用于最终交付前的高清无噪点光追定妆照渲染。

---

## 第三步：纯文本模型（如 DeepSeek）与多模态模型的协同视觉把控
- 在调用 `spatial_probe_3d` 时设置 **`auto_vlm_critique: true`** 并附上具体 `critique_question`（例如：`"检查地铁客室内座椅、立柱、车顶吊环与吊挂 LCD 屏幕是否存在悬空或穿模，灯光与配色是否自然"`）：
  - 若当前主模型具备 `image` 多模态标签（如 `Gemini` / `GPT` / `Claude`），将直接审视该高清探针图；
  - 若当前主模型为纯文本推理编码模型（如 `DeepSeek`），网关会自动将该高清探针图路由委派给凭据保险箱中已连接的多模态视觉模型完成逐项细节审视，并将结构化视觉诊断连同 `retinal_visibility` 精确屏幕像素表一并返回！
