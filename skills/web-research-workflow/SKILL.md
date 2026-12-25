---
name: web-research-workflow
title: 联网搜索、技术文档查询与 WebXtract 网页提取工作流
description: 指导主智能体与子智能体协同调用 web_search、docs_lookup 与内置 taehnkim/webxtract 机器学习提取器获取真实工程尺寸、API 文档与参考网页。
category: research
tags: [web-search, docs-lookup, webxtract, datasheet, reference]
version: 1.0.0
---

# 联网检索与 `taehnkim/webxtract` 网页提取标准工作流

当用户请求涉及**真实世界产品尺寸/比例、芯片封装 Datasheet、外部开源库/框架文档、最新行业规范或指定 URL 网页内容**时，切勿凭记忆臆造参数，按以下三步执行：

1. **广度发现 (`web_search`)**：
   - 使用精炼关键词调用 `web_search(query, max_results=6)` 获取权威来源 URL 与摘要（如实物长宽高 mm、标准号、GitHub 仓库）。
2. **官方文档检索 (`docs_lookup`)**：
   - 查询编程语言、3D/图形库（Three.js / WebGL / glTF / Rust / Rattle / Bob / KiCad）或 SDK 用法时，直接调用 `docs_lookup(library_or_topic, query)` 获取结构化 Markdown 技术文档与代码示例。
3. **深度正文提取 (`web_extract` · 内置 `taehnkim/webxtract`)**：
   - 对选中的高价值 URL 调用 `web_extract(url, focus_query)`。系统内置零外部服务依赖的 **`taehnkim/webxtract` 轻量级机器学习 DOM 提取模型**，可在毫秒级剔除导航栏/广告噪声，精准提取干净的 Markdown 正文、代码块（`code_blocks`）、数学公式与元数据。
   - 若需要同时调研多个网页，可使用 `spawn_parallel_subagents` 派出多个 `explorer` 子智能体并行提取，保持主会话上下文精简。
