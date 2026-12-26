# OmniRattle Studio

<p align="center">
  <strong>Verifiable 3D Modeling, Rigging, Path-Tracing & Multi-Domain Autonomous AI Agent Platform</strong><br/>
  Built with <strong>Laravel Rust 0.5</strong> (<code>laravel::ai</code>) · <strong>Rattle / Bob</strong> Watertight Kernel · <strong>FastColab</strong> Multi-GPU Render Fabric · Decoupled <strong>React + Three.js</strong> PBR Studio
</p>

<p align="center">
  <a href="./LICENSE"><img src="https://img.shields.io/badge/License-Apache_2.0-blue.svg" alt="License: Apache-2.0"/></a>
  <img src="https://img.shields.io/badge/Backend-Rust_2024_%2B_Laravel_Rust_0.5-orange" alt="Rust + Laravel Rust 0.5"/>
  <img src="https://img.shields.io/badge/Frontend-React_19_%2B_Three.js_AgX_PBR-10b981" alt="React + Three.js"/>
  <img src="https://img.shields.io/badge/3D_Kernel-Rattle_AnTT_%2B_Bob_WT%3Dok-8b5cf6" alt="Rattle + Bob"/>
  <img src="https://img.shields.io/badge/Cloud_GPU-FastColab_(L4%2FG4%2FA100%2FH100)-f59e0b" alt="FastColab"/>
</p>

---

## Showcase — 100% Agent-Synthesized & Formally Verified (`WT=ok`)

| Longquan Celadon Teacup, Brushed Gold Saucer & Walnut Plinth | Bauhaus Walnut & Spun-Brass Desk Lamp (Built Autonomously by `deepseek-v4.1-flash` Subagents) |
| :---: | :---: |
| <img src="./docs/assets/celadon_teacup_raytraced.png" width="410" alt="Celadon Teacup Ray-Traced Preview"/> | <img src="./docs/assets/bauhaus_lamp_4view_deepseek.png" width="410" alt="Bauhaus Lamp 4-View Contact Sheet"/> |
| `WT=ok` · Genus-1 hollow manifold · 3 parts · 3,844 tris | `WT=ok` · 2×2 Four-View Verifier Contact Sheet · 5 parts · 4,750 tris |

---

## Overview / 项目简介

**OmniRattle Studio** is a strictly **frontend–backend decoupled**, verifiable multi-domain engineering AI agent product powered by **Laravel Rust 0.5** (`laravel::ai`) and the Rattle-verified **`bndrwe/bob`** solid/rigging/path-tracing kernel:

- **Default Instantiation (`3d-studio`)**: ~1 ms mathematical watertightness verification (`WT=ok`), volumetric CSG helper & Z-fighting detection, character rigging (`@rig` / `@anim` + multi-frame Swept-AABB CCD collision auditing), live `.glb` / `.stl` / `.obj` / `.3mf` CAD export, local `0-CU` CPU/GPU path-tracing, and zero-mount Google Colab cloud GPU master rendering (`L4` / `G4` 96GB Blackwell / `A100` 80GB / `H100` 80GB) accelerated by **[`EthanBird/fastcolab`](https://github.com/EthanBird/fastcolab)**.
- **Pluggable `DomainCartridge` SPI**: Extensible without touching the core agent runtime — ships with active reference cartridges for **PCB EDA** (`pcb-eda`, DRC/ERC clearance verification & SVG layout) and **Blood Vibe Coding** (`vibe-blood`, inspired by `anomalyco/blood` property-tested rapid synthesis).
- **Autonomous Subagent Orchestration & Live Harness Progress Narratives**: The main coordinator (`DirectorBunnyAgent`) dynamically decides when to act directly versus spawning isolated specialist subagents (`spawn_subagent`, `spawn_parallel_subagents`, `send_subagent_input`, `wait_subagents`) with dedicated context windows, live **Step Checklists (`Plan`)**, **Status Narratives & Interim Commentary (`report_progress`)**, **Tool Result Micro-Digests** (`WT=ok · 3 部件 · Φ=0.96`), chronologically interleaved segmented thinking blocks, deterministic per-conversation run state machines (`2.5s` keep-alive heartbeats + F5/reconnect snapshot rehydration), and 5-layer self-healing SSE transport recovery.
- **Tag-Driven Multimodal Media Inspection (`inspect_media`) & Workspace Downloader (`download_file`)**: Model-capability-tagged (`text`, `image`, `video`, `audio`, `pdf`) media understanding enabling agents to inspect their own ray-traced renders, 4-view sheets, MP4 animations, audio spectrograms, and downloaded references, backed by deterministic exposure/clipping/`ffprobe` signal telemetry.
- **Live Internet Search, Docs Lookup & Built-in [`taehnkim/webxtract`](https://github.com/taehnkim/webxtract) ML Extractor**: First-class `web_search` (zero-key multi-source live search), `docs_lookup` (Context7 / `docs.rs` / GitHub official technical documentation), and `web_extract` powered by an embedded zero-dependency **`taehnkim/webxtract` v0.0.7** local GBDT ML DOM model (`~99 KB` gzipped, ~4 ms extraction into clean Markdown, code blocks, and equations).
- **Extensible Skills (`SKILL.md`) & Hot-Pluggable GitHub Plugin System**: Built-in domain playbooks (`animation-choreography`, `pbr-lighting-materials`, `mechanical-cad-printing`, `web-research-workflow`) plus live GitHub repo / URL / 1-click catalog installation of custom Skills & executable Node/HTTP/Template Plugins (`plugin.json`).
- **LAN-Ready Out of the Box**: Both the headless Rust API (`0.0.0.0:8787`) and standalone React Studio (`0.0.0.0:5173`) bind to all interfaces by default, with automatic browser `window.location.hostname` API discovery across LAN workstations, laptops, and tablets.

---

## System Architecture / 系统架构

```mermaid
flowchart LR
    subgraph Frontend["Standalone Web Studio (0.0.0.0:5173)"]
        UI["Project -> Multi-Conversation Tree\n0ms Optimistic Chat & Subagent Cards"]
        VP["Calibrated Three.js PBR Viewport\nRoomEnvironment IBL + AgX + Wood Shader"]
        CE["Dual-Surface Code & Timeline Co-Editor\nHumanAnchor Compaction-Immune Locks"]
    end

    subgraph Backend["Headless Rust Agent Microservice (0.0.0.0:8787)"]
        GW["Axum REST + SSE Gateway\nBLAKE3 Eval Cache (<1ms Thread Switch)"]
        DIR["DirectorBunny Coordinator\n(Laravel Rust 0.5 laravel::ai)"]
        SUB["Autonomous Subagent Pool\nspawn_subagent / parallel / send_input / wait"]
        PTC["ES2024 JavaScript PTC Sandbox\n(Zero-FS / Zero-Net node:vm)"]
        VER["Zero-Trust 4-View Verifier\n& Dense Potential Step Middleware"]
        VLT["AES-256-GCM Credential Vault\n14 Providers + Live /models Sync"]
    end

    subgraph Domain["DomainCartridge SPI & Compute Fabric"]
        BOB["bndrwe/bob (Rattle AnTT Kernel)\nWT=ok Solids, Rigging & Local Raytracer"]
        PCB["pcb-eda & vibe-blood Cartridges"]
        FC["EthanBird/fastcolab + Colab Multi-GPU\nZero-Mount /dev/shm L4 / G4 / A100 / H100"]
    end

    UI <-->|"CORS REST + SSE"| GW
    VP <-->|"mtime-Cached .glb / .png"| GW
    CE <--> GW
    GW --> DIR
    DIR --> SUB
    DIR --> PTC
    DIR --> VER
    DIR --> VLT
    SUB --> BOB
    DIR --> BOB
    DIR --> PCB
    DIR -->|"Human Approval Gate"| FC
```

---

## Key Features / 核心能力

### 1. Autonomous Subagents & Three-Layer Agent Loop (`arXiv:2612.13801`)
- **First-Class Subagent Lifecycle Tools**:
  - `spawn_subagent(role, title, prompt, background)` — Spawns an isolated `explorer`, `sculptor`, `animator`, `prover`, `reviewer`, or custom specialist subagent with its own context window (`<= 8` steps) and domain tools (`subagent_read_spec`, `subagent_inspect_geometry`, `subagent_commit_script`, `subagent_run_js_ptc`).
  - `spawn_parallel_subagents(tasks)` — Concurrently fans out `2–6` subagents via `tokio::task::JoinSet` and aggregates structured findings.
  - `send_subagent_input(subagent_id, message)` — Sends follow-up instructions into an existing subagent's preserved conversation history.
  - `wait_subagents(subagent_ids)` — Collects asynchronous background subagent reports.
- **Token & Attention Efficiency**:
  - Progressive domain spec disclosure (`bob spec` ~1k tokens on demand), BM25 `tool_search` deferred tool loading, and sandboxed ES2024 `async/await` JavaScript **Programmatic Tool Calling (PTC)**.
  - Byte-frozen prompt prefixes across compaction windows, `0.6 L_max` automatic history compaction, `/btw` concurrent side questions, and a `<= 500`-token compaction-immune SQLite constraint ledger.
- **Formal Dense Process Rewards & Speculative Tournament**:
  - Potential-difference step shaping $r_t = \beta(\gamma \Phi(s_t) - \Phi(s_{t-1})) - \psi_{\text{cost}} - \psi_{\text{hack}}$ with anti-cheat AST scanning (`proved = False`, `unproved`, `axioms` hard-blocked) and **Tier-3 Best-of-$M$ Parallel Speculative `SceneArena` Fork Tournaments**.

### 2. 16 Multi-Vendor Model Channels + Protocol-Level Google OAuth & Incremental Continuation
- **AES-256-GCM Encrypted Credential Vault** supporting **16 first-class channels**:
  - **Google Antigravity (AGY) OAuth (`antigravity-oauth`)**: Native pure-Rust OAuth 2.0 PKCE (`127.0.0.1` auto-loopback + headless paste) and direct `Cloud Code v1internal` SSE protocol (`loadCodeAssist`, `fetchAvailableModels` with live per-model remaining quota `%`, and `streamGenerateContent?alt=sse` across `gemini-4-neon-*`, `gemini-4-carbon-*`, `gemini-4-hydrogen-*`, `gemini-3.1-pro-*`, `gemini-3-flash` with `thoughtSignature` session carry-forward).
  - **Google AI Plan · OpenCode Independent Quota (`google-ai-plan`)**: Native pure-Rust **RFC 9449 ES256 DPoP (`dpop+jwt`) + PKCE** device-bound sign-in and direct `/v1beta/interactions:createPerUserQuota` streaming protocol (`gemini-helium`, `gemini-4-neon`, `gemini-4-carbon`, `gemini-4-hydrogen`, `gemini-3.5-flash-lite`), utilizing Google AI Ultra's separate monthly allowance for third-party coding agents without consuming AGY quota.
  - **OpenCode Go (`opencode-go`)**: Dual-protocol routing (`/responses` + `/chat/completions`) with **Incremental Continuation Mode** (`previous_response_id` delta items + `x-opencode-session` KV-cache affinity) and **5-Layer Self-Healing Mid-Stream SSE Recovery**.
  - **MiniMax (`minimax`)**: Global (`api.minimax.io`) & CN (`api.minimaxi.com`) `MiniMax-M2.7` / Coding Plan endpoints with streaming `reasoning_content` & inline `<think>` splitter.
  - **OpenAI Codex / ChatGPT OAuth 2.0 PKCE (`chatgpt-oauth`)**: Browser PKCE flow (paste-callback compatible for headless remote Linux hosts) + 1-click local CLI credential import.
  - **DeepSeek** (`deepseek`, full `reasoning_content` multi-step tool-call preservation), **Anthropic Claude**, **OpenAI Platform**, **OpenCode Zen**, **Kimi Code**, **Z.AI (GLM)**, **OpenRouter**, **Google Gemini API**, **xAI Grok**, **Alibaba Bailian**, and local zero-key **Ollama / LM Studio**.
- **Live `/models` Catalog Sync & Modality Capability Matrix**: One-click remote model list fetching, live quota badges, per-model modality capability tags (`image` / `video` / `audio` / `pdf`), configurable 6-role routing matrix, and optional 3D Spatial Aesthetics Protection Lock.

### 3. Physically Calibrated Web 3D Viewport & Multi-Conversation Project Studio
- **Calibrated Three.js PBR Pipeline**: `PMREMGenerator` + `RoomEnvironment` Image-Based Lighting (IBL), `AgXToneMapping`, three-point studio soft-shadow rig (`ShadowMaterial` ground contact catcher), ceramic clearcoat clamping, procedural wood-grain `CanvasTexture` + box-projected UV synthesis for `bob_shader: "wood"`, stripping of raw path-tracer `KHR_lights_punctual` blowouts, and 3 live lighting presets (`棚拍 Studio` / `晨光 Morning` / `工程 CAD`).
- **Project $\rightarrow$ Multi-Conversation Management & `< 1 ms` Switching**:
  - Hierarchical project tree with multiple nested conversations per project, inline rename, project cloning, 2-step delete confirmation, and topbar breadcrumb switcher.
  - Backend `BLAKE3` script-hash evaluation cache + dedicated `GET /api/conversations/thread` (`~0.5 ms`) + frontend RAM cache & hover prefetching deliver `0 ms` zero-flicker conversation switching without reloading the 3D WebGL canvas.

### 4. Live Web Intelligence (`webxtract`), 3D Choreography Filmstrips & Plugin Hub
- **Web Intelligence Suite**: `web_search`, `docs_lookup`, and `web_extract` (embedding [`taehnkim/webxtract`](https://github.com/taehnkim/webxtract) v0.0.7) available to both `DirectorBunnyAgent` and every autonomous subagent.
- **Multi-Act 3D Animation Choreography & Storyboard Filmstrip**: Multi-segment `keys(t, [...], ease="spring"|"bounce"|"smooth")`, spline `follow(path, u, bank=...)` camera/part blocking, `@rig` (`skeleton`, `cycle`, `clips`, IK `reach`, `jiggle`), clickable keyframe beat markers & clip switching in `ThreeViewport`, and `preview_animation_filmstrip` (`3×2` 6-frame storyboard PNG + multi-frame Swept-AABB collision audit).
- **Deterministic Run State Machine & Keep-Alive**: `Queued -> Planning -> Reasoning <-> ExecutingTools / DelegatingSubagents -> Verifying -> Completed` with `2.5s` `RunHeartbeat` SSE ticks, non-blocking `async_dispatch`, spinning indicators on running conversation titles, chronologically segmented thought blocks across tool turns, and instant `F5`/reconnect rehydration.

### 5. 100% Pure-Rust Zero-Python Google Colab Rattle/AnTT & Multi-GPU Engine
- **In-Process Rust Colab Control Plane & Persistent WebSocket Kernel Pool (`native_colab.rs`)**: Zero host `python.exe` or `colab.exe` subprocesses — directly negotiates Colab Tunnel assignments (`T4` / `L4` / `G4` 96GB / `A100` 80GB `HIGH_RAM` / `H100` 80GB), reuses persistent `tungstenite` TLS Jupyter WebSockets (`~5.6s` warm Rattle `.rt` / `.antt` formal proof & CUDA execution), and runs an in-process Tokio idle-TTL GPU reaper that strictly protects resident CPU sessions.
- Built-in [`EthanBird/fastcolab`](https://github.com/EthanBird/fastcolab) OAuth token compatibility, structured Compute Unit (CU) balance & hourly burn-rate telemetry, human-in-the-loop CU approval cards (`Agent::resume_approvals`), and zero-`drive.mount()` Google Drive v3 REST API streaming into `/dev/shm`.

---

## Quick Start / 快速启动

### Option A: Single-Binary Zero-Config Launch (Recommended / 单文件开箱即用)

Download **`omnirattle-studio.exe`** from **[GitHub Releases](https://github.com/EthanBird/omnirattle-studio/releases)** — the React + Three.js Web Studio, Rust Multi-Agent Runtime, `bndrwe/bob` CPU & GPU 3D kernel, and `fastcolab` are all compiled into **one single standalone executable**!

- **Double-click `omnirattle-studio.exe`** (or run `.\omnirattle-studio.exe` in a terminal):
  1. Automatically binds `0.0.0.0:8787` (accessible locally at `http://localhost:8787` and across your LAN at `http://<YOUR-LAN-IP>:8787`).
  2. Transparently extracts the embedded `bob` 3D ray-tracing kernel into `./storage/.runtime/` on first boot.
  3. **Automatically opens `http://localhost:8787` in your default browser!**

```powershell
# Custom port or headless server mode (without opening browser):
.\omnirattle-studio.exe --port 9000
.\omnirattle-studio.exe --headless
```

### Option B: Build from Source & Decoupled Frontend/Backend Dev Mode

#### Prerequisites
- **Rust** `1.85+` (`cargo`)
- **Node.js** `20+` & **pnpm** `9+` (for frontend hot-reload dev/build and the JS PTC `node:vm` sandbox)
- *(Optional)* Python `3.10+` with `uv tool install google-colab-cli` for live Google Colab GPU dispatching

#### Build All-in-One Single Executable (`omnirattle-studio.exe`)
```bash
cd frontend && pnpm install && pnpm run build && cd ..
cargo build --release --ignore-rust-version --bin omnirattle-studio
```

#### Or Run Decoupled Frontend (`:5173`) + Backend (`:8787`) for Hot-Reload Development
```powershell
# Terminal 1 — Rust Agent Server (0.0.0.0:8787)
.\start-backend.ps1 --no-open

# Terminal 2 — Vite Hot-Reload Frontend (0.0.0.0:5173 -> talks to :8787 over CORS)
.\start-frontend.ps1
```

### Run Workspace Test Suite

```bash
cargo test --ignore-rust-version --workspace
```

---

## Repository Structure / 目录结构

```text
omnirattle-studio/
├── agent-core/
│   └── cartridge-spi/             # DomainCartridge trait, 64-byte SceneArena ABI & Dense Potential Rewards
├── cartridges/
│   ├── cartridge-3d-studio/       # Rattle/Bob 3D driver, Z-fighting/Swept-CCD oracle & Colab GPU dispatcher
│   ├── cartridge-pcb-eda/         # PCB EDA DRC/ERC verification & SVG layout cartridge
│   └── cartridge-vibe-blood/      # Blood rapid synthesis & property-testing cartridge
├── web-gateway/                   # Headless Rust Agent Server (Laravel Rust 0.5 + Subagents + 14 Providers)
├── frontend/                      # Standalone React 19 + TypeScript + Three.js PBR Web Studio (Vite 6)
├── vendor/
│   ├── bob/                       # Prebuilt cross-platform Rattle/Bob CPU & GPU binaries (Linux + Windows)
│   ├── fastcolab/                 # EthanBird/fastcolab native Rust Colab accelerator
│   └── webxtract/                 # Embedded taehnkim/webxtract v0.0.7 zero-dependency ML DOM extractor
├── skills/                        # Built-in SKILL.md playbooks (3D choreography, PBR lighting, CAD, web research)
└── docs/assets/                   # Verified ray-traced & 4-view showcase renders
```

---

## License

Licensed under the **[Apache License, Version 2.0](./LICENSE)**. See **[THIRD_PARTY_NOTICES.md](./THIRD_PARTY_NOTICES.md)** for upstream attributions.
