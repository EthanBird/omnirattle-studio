---
name: mechanical-cad-printing
title: 精密机械传动与可 3D 打印水密 CAD 规范 (Gears / Threads / 3MF)
description: 涵盖渐开线齿轮精确啮合中心距与齿相位公式、ISO 内外螺纹配合公差、薄壁抽壳倒角及 STL/3MF 水密制造导出。
category: mechanical-cad
tags: [cad, gear, thread, tolerance, 3d-printing, stl, 3mf, watertight]
version: 1.0.0
---

# 精密机械 CAD 与可制造性规范

## 1. 渐开线齿轮精确啮合公式 (`gear`)
- 两外啮合齿轮模数 `m` 必须一致，齿数分别为 `z1`, `z2`：
  - **理论中心距**：`center_dist = m * (z1 + z2) / 2.0`（实际装配可加 `0.05 * m` 侧隙防卡死）。
  - **传动比与反向旋转**：主动轮旋转 `+omega`，从动轮必须旋转 `-omega * (z1 / z2)`。
  - **齿槽啮合初相位对齐**：偶数齿/奇数齿啮合时给从动轮施加 `180.0 / z2` 度相位偏移，并用 `audit_swept_kinematics` 或 `preview_animation_filmstrip` 验证零轮齿干涉。

## 2. 螺纹与装配公差 (`thread`)
- FDM / SLA 3D 打印推荐配合间隙：
  - 滑配销轴孔径 = 轴径 + `0.20 mm`；
  - 压配过盈孔径 = 轴径 + `0.05 mm`；
  - 内螺纹 `thread(d=..., pitch=..., len=..., internal=true)` 建议外径放大 `0.15..0.25 mm`。

## 3. 水密制造检查 (`WT=ok`)
- 导出 `.stl` 或 `.3mf` 前必须确认所有零件 `watertight == true`、`pieces == 1`，需要毫米单位时在脚本顶部声明 `units("mm")`。
