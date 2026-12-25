---
name: animation-choreography
title: 3D 多幕关键帧与骨骼物理动画编排规范 (Bob @anim + @rig)
description: 涵盖多幕戏剧节奏曲线 (keys/ease/spring/bounce)、双足/四足/飞鸟骨骼绑定 (skeleton/cycle/clips)、IK 零滑步落脚 (reach)、次级弹簧物理跟随 (jiggle)、样条运镜 (follow) 与多帧分镜条 (Filmstrip) 穿模校验。
category: 3d-animation
tags: [animation, choreography, keyframes, rigging, ik, jiggle, camera, filmstrip]
version: 1.0.0
---

# 3D 动画编排与角色运动学大师指南 (`@anim` + `@rig`)

在 OmniRattle Studio 中编排高质量 3D 动画时，严禁只写单调的匀速旋转 `rot(0, 0, 90*t)`。必须结合**戏剧时间曲线（预备 → 主动作 → 缓冲回弹 → 呼吸停顿）**、**层级运动或骨骼绑定**、**电影级样条运镜**以及**多帧分镜条（Filmstrip）连续碰撞校验**。

---

## 1. 时间全局声明与多幕关键帧编排 (`keys` / `ease`)

1. **首行声明帧数、帧率与运动模糊快门**：
   ```python
   render(frames=96, fps=24, shutter=0.5, size=(640, 640), spp=24)
   # 总时长 T = frames / fps = 4.0 秒；脚本每帧自动注入 t (秒), frame, frames, fps
   ```
2. **分段缓动关键帧 `keys(t, [...], ease=..., loop=...)`**：
   - 支持缓动曲线：`"smooth"`（S 型缓入缓出）、`"linear"`、`"hold"`（阶跃保持）、`"in"`（加速）、`"out"`（减速）、`"bounce"`（落地弹跳）、`"spring"`（过冲弹性回弹）。
   - 每个关键点可单独覆盖下一段缓动：`(时刻秒, 目标值, "缓动名")`。
   - 示例（机械臂预备下压 → 弹性抬升 → 精准悬停 → 循环闭合）：
     ```python
     lift_z = keys(t, [
         (0.0, 0.04, "in"),       # 蓄力启动
         (0.45, 0.015, "spring"), # 预备微沉后弹性爆发抬升
         (1.60, 0.18, "hold"),    # 到达高位并保持展示
         (2.60, 0.18, "smooth"),  # 平滑回落
         (4.00, 0.04)             # 首尾数值一致实现无缝循环
     ], loop=true)
     ```
3. **相位错位（Overlap & Offset）**：
   - 多关节或多部件切忌在同一帧同时起停！给次级部件施加 `t - 0.18` 的相位滞后，立即产生生动的机械/生物联动感：
     ```python
     shoulder_ang = keys(t, [(0, -20), (1.5, 35, "spring"), (3.0, -20)], ease="smooth", loop=true)
     elbow_ang    = keys(t - 0.16, [(0, 15), (1.5, 68, "spring"), (3.0, 15)], ease="smooth", loop=true)
     ```

---

## 2. 样条路径跟随与电影级运镜 (`follow` + `camera`)

1. **部件沿 3D 样条曲线运动并自动侧倾（Banking）**：
   ```python
   flight_path = spline([(-0.35, -0.20, 0.14), (0.0, 0.25, 0.28), (0.35, -0.15, 0.18), (-0.35, -0.20, 0.14)], 24)
   craft = _hull | mat("titanium", roughness=0.22) | follow(flight_path, (t / 4.0) % 1.0, bank=22)
   ```
2. **相机推拉摇移与焦点追踪**：
   - 严禁相机全程死板静止或穿透模型！结合缓动推轨（Dolly）+ 环绕（Orbit）+ 视线焦点微移：
     ```python
     cam_track = spline([(0.62, -0.68, 0.36), (0.74, -0.15, 0.44), (0.32, 0.66, 0.30)], 16)
     cam_pos = follow(cam_track, ease(min(1.0, t / 4.0), "smooth"))[0]
     look_z  = lerp(0.10, 0.19, ease(min(1.0, t / 4.0), "smooth"))
     camera(cam_pos, (0, 0, look_z), fov=36)
     ```

---

## 3. 骨骼绑定、步态循环、IK 落脚与次级物理 (`@rig`)

当制作角色、机械生物、动物或带飘带/尾巴/耳朵的柔性动画时，启用 `@rig` 原语：

1. **预置或自定义骨架 (`skeleton`)**：
   - 内置拓扑：`"biped"`（双足人形）、`"quadruped"`（四足兽）、`"bird"`（飞鸟），支持 `add=[("新骨骼名", 头坐标, 尾坐标, "父骨骼名")]` 挂载披风、围巾、尾巴、天线：
     ```python
     rig = skeleton("biped", size=1.6, add=[
         ("scarf_a", (0, -0.04, 1.30), (0, -0.24, 1.18), "chest"),
         ("scarf_b", (0, -0.24, 1.18), (0, -0.46, 1.04), "scarf_a")
     ])
     ```
2. **参数化动作循环 (`cycle`) 与多片段导出 (`clips`)**：
   - 内置循环：`"idle"`, `"walk"`, `"run"`, `"jump"`, `"turn"`, `"wave"`, `"attack"`, `"flap"`, `"glide"`。
   - 若声明 `clips("idle", "walk", "jump", wave=1.8)`，导出的 `.glb` 会同时打包多个命名 glTF 动画片段，前端 Three.js 画布可直接下拉切换播放不同动作！
3. **逆运动学精准抓握与零滑步 (`reach`)**：
   ```python
   p = cycle(rig, "walk", t / 1.2, style=1.1, stride=0.65)
   p = reach(p, "hand_r", (0.28, 0.18, 1.05), bend=(0.2, -1.0, 0.0))
   ```
4. **弹簧阻尼次级动力学 (`jiggle`) + 网格蒙皮 (`remesh` + `bind`)**：
   ```python
   p = jiggle(p, ["scarf_a", "scarf_b"], stiffness=3.4, damping=0.22, gravity=9.8, wind=(0.5, -0.3, 0.1), loop=2.4)
   character = _sculpted_body | remesh(0.025) | bind(p) | mat("ceramic", color="#e8ece6")
   ```

---

## 4. 动画交付必检流程（强制规范）

1. **中间布尔切割体一律加 `_` 前缀**（如 `_cutter`、`_arm_blank`），不同材质运动部件保持独立顶层变量（切勿用 `+` 合并不同材质部件）。
2. 调用 `evaluate_workspace_script` 验证首帧拓扑闭合（`WT=ok`）并生成动画 `.glb`。
3. **必须调用 `preview_animation_filmstrip`**（采样 6 帧关键时刻）：
   - 自动渲染横向多帧**动画分镜条（Filmstrip PNG）**；
   - 自动执行跨帧 Swept-AABB 连续运动穿模审计，确保 `penetration_events == 0` 且主体在所有关键帧中未跑出相机画幅（`visible_pixels > 0`）。
4. 若用户要求直接查看渲染短片，调用 `render_animation_video` 输出本机 GPU 加速 `.mp4` / `.gif`。
