---
name: pbr-lighting-materials
title: 物理级 PBR 材质与摄影棚布光美学规范 (Bob @materials + @scene)
description: 涵盖程序化胡桃木/大理石纹理 (shader="wood"/"marble")、青瓷次表面散射 (subsurface/coat)、拉丝金属各向异性 (aniso/brush)、色散玻璃与三点柔光布景。
category: 3d-aesthetics
tags: [pbr, materials, lighting, wood, ceramic, metal, glass, studio]
version: 1.0.0
---

# 物理级 PBR 材质与摄影棚布光规范

## 1. 严守多材质分件与 CSG 辅助体隐藏铁律
- **所有中间布尔辅助体必须以 `_` 开头**（如 `_outer`, `_inner_void`, `_slot_cut`），否则 `bob` 会将其作为 `default` 灰白材质一并导出，导致严重的共面 Z-fighting 闪烁。
- **严禁使用 `+` 合并不同材质的零件**（布尔并集 `+` 会把所有子件强制刷成同一材质）。保持 `base`、`body`、`accent_ring` 为各自独立的顶层变量。

## 2. 高质感 PBR 材质配方速查
- **温润胡桃木底座**：
  `mat("walnut", shader="wood", color="#5c3a21", color2="#3b2313", scale=0.06, roughness=0.52)`
- **龙泉青瓷 / 羊脂白玉（次表面 + 柔和清漆）**：
  `mat("celadon", color="#8fb8a8", roughness=0.18, coat=0.35, coat_roughness=0.16, subsurface=0.35, subsurface_color="#cbe3d8")`
- **拉丝黄铜 / 钛金属（各向异性高光）**：
  `mat("brushed_brass", color="#d4af37", metallic=1.0, roughness=0.22, aniso=0.65)`
- **高透光学玻璃**：
  `mat("crystal", color="#f8fbff", transmission=0.96, ior=1.52, roughness=0.03)`

## 3. 避免过曝的物理布光公式
- 使用 `world(physical=1.4, sun=(-0.55, -0.95, 0.48))` 提供自然天光漫反射；
- 若额外放置摄影棚面光源 `light(...)`，保持适中功率与较大柔光半径（避免近距离超高功率直射顶面造成死白过曝）；
- 相机仰角建议 `20°–34°`、`fov=34..42`，确保主体占画面 55%–75% 且底部接触阴影清晰自然。
