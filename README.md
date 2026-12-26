# OmniRattle Studio

<p align="center">
  <strong>Verifiable 3D Modeling, Rigging, Path-Tracing, 3D Printing & Multi-Domain Autonomous AI Agent Platform</strong><br/>
  Built with <strong>Laravel Rust 0.5</strong> (<code>laravel::ai</code>) · <strong>Rattle / Bob-GPU</strong> Watertight Kernel · <strong>In-Process TypeScript + math3d</strong> Sandbox · <strong>Bambu P2S</strong> LAN Fabrication · <strong>Pure-Rust Colab</strong> Multi-GPU Fabric · Decoupled <strong>React 19 + Three.js</strong> PBR Studio
</p>

<p align="center">
  <a href="./LICENSE"><img src="https://img.shields.io/badge/License-Apache_2.0-blue.svg" alt="License: Apache-2.0"/></a>
  <img src="https://img.shields.io/badge/Release-v0.6.0-2563eb" alt="Release v0.6.0"/>
  <img src="https://img.shields.io/badge/Backend-Rust_2024_%2B_Laravel_Rust_0.5-orange" alt="Rust + Laravel Rust 0.5"/>
  <img src="https://img.shields.io/badge/Frontend-React_19_%2B_Three.js_AgX_%2B_GTAO-10b981" alt="React + Three.js"/>
  <img src="https://img.shields.io/badge/3D_Kernel-Rattle_AnTT_%2B_Bob--GPU_WT%3Dok-8b5cf6" alt="Rattle + Bob-GPU"/>
  <img src="https://img.shields.io/badge/Fabrication-3MF_%2B_Bambu_P2S_LAN_(MQTT%2FFTPS)-14b8a6" alt="Bambu P2S LAN"/>
</p>

---

## Showcase — 100% Agent-Synthesized & Formally Verified (`WT=ok`)

| Longquan Celadon Teacup, Brushed Gold Saucer & Walnut Plinth | Bauhaus Walnut & Spun-Brass Desk Lamp (Autonomous Subagents) |
| :---: | :---: |
| <img src="./docs/assets/celadon_teacup_raytraced.png" width="410" alt="Celadon Teacup Ray-Traced Preview"/> | <img src="./docs/assets/bauhaus_lamp_4view_deepseek.png" width="410" alt="Bauhaus Lamp 4-View Contact Sheet"/> |
| `WT=ok` · Genus-1 hollow manifold · 3 parts · 3,844 tris | `WT=ok` · 2×2 Four-View Verifier Contact Sheet · 5 parts · 4,750 tris |

| 8-Car Shenzhen Metro Line 11 EMU (100% Intact Closed Shell + See-Through Glass) | Non-Destructive Interior Endoscope (`spatial_probe_3d`: `interior_endoscope`) |
| :---: | :---: |
| <img src="./docs/assets/shenzhen_metro_line11_exterior.jpg" width="410" alt="Shenzhen Metro Line 11 Intact 8-Car Exterior"/> | <img src="./docs/assets/shenzhen_metro_line11_endoscope.jpg" width="410" alt="Shenzhen Metro Line 11 Non-Destructive Interior Endoscope"/> |
| `WT=ok` · 122 parts · 563,490 tris · Intact closed body & roof AC (`deepseek-v4.1-flash`) | `2×2` Wide-Angle Saloon Endoscope inside enclosed Car #5 (zero shell cutting) |

---

## Overview / 项目简介

**OmniRattle Studio** is a **frontend–backend decoupled**, verifiable multi-domain engineering AI agent platform built on **Laravel Rust 0.5** (`laravel::ai`) and the Rattle-verified **`bndrwe/bob`** (`CPU` + `bob-gpu`) solid/rigging/path-tracing kernel, packaged both as a **single zero-config executable (`omnirattle-studio.exe`)** and as modular microservices:

- **Default Instantiation (`3d-studio`)**:
  - **Mathematical Watertightness (`WT=ok`) & Coplanar Z-Fighting Oracle**: Fast manifold verification, un-prefixed CSG helper & boolean-union overlap auditing, automatic `Bob-Pipe` operator-precedence normalization, and line/column caret (`^`) syntax diagnostics.
  - **Adaptive HD/2K/4K `bob-gpu` Rendering & 6-Mode Non-Destructive 3D Spatial Probe (`spatial_probe.rs`)**: Hardware-accelerated HD live previews (`1280×720` / `1152×864 @ 24 spp` on `bob-gpu`, up to `4K @ 512 spp` master renders), backdrop-decoupled subject framing, and human-like multi-angle external + internal inspection (`orbit_6view`, `interior_endoscope`, `section_cutaway`, `zoom_macro`, `xray_peel`, `hd_hero`) with retinal pixel bounding-box telemetry — allowing agents and users to inspect enclosed interiors **without cutting holes in the model's outer shell**.
  - **Assembly BOM Decomposition, 60 FPS 3-Stage Exploded View & Bambu Lab P2S 3D Printing (`assembly_print.rs`, `bambu_printer.rs`)**: Automatic part classification (`printable` / `hardware_cots` / `environment`), interactive 60 FPS exploded view (`爆炸图` + `零件树`), `256 × 256 × 256 mm` Shelf-FFD multi-plate auto-packing, pure-Rust `.3mf` export, optional Bambu Studio / OrcaSlicer CLI slicing bridge, and direct LAN Developer Mode **`FTPS (:990)` + `MQTT/TLS (:8883)`** integration for **Bambu Lab P2S** printers.
  - **Multi-Act 3D Animation & Zero-Mount Colab Multi-GPU Fabric (`native_colab.rs`)**: `@rig` / `@anim` keyframe choreography, `3×2` storyboard filmstrip + Swept-AABB CCD collision auditing, local `0-CU` `.mp4` / `.gif` rendering, and 100% pure-Rust Google Colab cloud GPU execution (`T4` / `L4` / `G4` 96GB / `A100` 80GB / `H100` 80GB) for Rattle `.rt` / `.antt` proofs and OptiX master renders.
- **In-Process Pure-Rust TypeScript + `math3d` Compute Sandbox & Scoped Workspace Files (`workspace_sandbox.rs`)**: Embedded `swc_ts_fast_strip` + `boa_engine` (`ES2024` + TypeScript) executing parametric geometry generators, kinematics, gear/spline math, and `bob.*` / `fs.*` workspace scripts directly in Rust with zero Python/Node environment bloat, paired with scoped `workspace_read_file` / `write_file` / `edit_file` / `analyze_file` tools and an interactive **项目文件** IDE tab.
- **Crash-Resilient Durable Agent Loop & Autonomous Subagents**: SQLite WAL run checkpointing (`agent_run_checkpoints`), cold-boot power-loss reconciliation & automatic background resume, multi-epoch execution without artificial single-turn step ceilings, thinking-stall watchdog, exponential-backoff mid-stream SSE retry, autonomous specialist subagents (`spawn_subagent`, `spawn_parallel_subagents`, `send_subagent_input`, `wait_subagents`), and live Harness Progress Narratives (`report_progress`).
- **Pluggable `DomainCartridge` SPI**: Ships alongside active reference cartridges for **PCB EDA** (`pcb-eda`, DRC/ERC clearance verification & SVG layout) and **Blood Vibe Coding** (`vibe-blood`, inspired by `anomalyco/blood`).

---

## System Architecture / 系统架构

```mermaid
flowchart LR
    subgraph Frontend["Decoupled React 19 + Three.js Studio (:5173 or Embedded :8787)"]
        UI["Project -> Multi-Conversation Tree\n0ms Optimistic Chat, Subagents & Progress Cards"]
        VP["Calibrated Three.js PBR + GTAO Viewport\n3-Stage Exploded View, 60fps Section & Endoscope"]
        WK["Dual-Surface .pipe Co-Editor, Workspace Files IDE\nSpatial Probe Gallery & Bambu P2S Print Studio"]
    end

    subgraph Backend["Rust Agent Server (0.0.0.0:8787 · Laravel Rust 0.5)"]
        GW["Axum REST + SSE Gateway\nBLAKE3 Eval Cache & WAL Crash Checkpoints"]
        DIR["DirectorBunny Coordinator\nMulti-Epoch Loop + Stall Watchdog + Auto-Retry"]
        SUB["Autonomous Subagent Pool\nspawn_subagent / parallel / send_input / wait"]
        TS["In-Process Pure-Rust TS/JS Sandbox\nswc_ts_fast_strip + boa_engine + math3d"]
        PRB["Non-Destructive 3D Spatial Probe\n6-View / Interior Endoscope / World Bisect"]
        FAB["Assembly BOM, 3MF Multi-Plate Packer\n& Bambu P2S LAN Driver (MQTT:8883 + FTPS:990)"]
        VLT["AES-256-GCM Credential Vault\n16 Providers + Protocol Google OAuth"]
    end

    subgraph Domain["DomainCartridge SPI & Compute Fabric"]
        BOB["bndrwe/bob + bob-gpu (Rattle AnTT Kernel)\nWT=ok Solids, Rigging & Adaptive HD/4K Raytracer"]
        PCB["pcb-eda & vibe-blood Cartridges"]
        COL["Pure-Rust Native Colab Engine (Zero-Python)\nPersistent TLS Jupyter WS (L4 / G4 / A100 / H100)"]
    end

    UI <-->|"CORS REST + Self-Healing SSE"| GW
    VP <-->|"mtime-Cached .glb / .png / .3mf"| GW
    WK <--> GW
    GW --> DIR
    DIR --> SUB
    DIR --> TS
    DIR --> PRB
    DIR --> FAB
    DIR --> VLT
    SUB --> BOB
    TS --> BOB
    PRB --> BOB
    DIR --> BOB
    DIR --> PCB
    DIR -->|"Human CU Approval Gate"| COL
```

---

## Key Features / 核心能力

### 1. Non-Destructive 3D Spatial Probe, Interior Endoscope & Adaptive `bob-gpu` Rendering (`v0.6.0`)
- **Adaptive Hardware-Accelerated Render Budget**: Replaces fixed low-res thumbnails with `resolve_adaptive_render_budget` (`1280×720` / `1152×864 @ 24 spp` live previews on `bob-gpu`; `1080p` / `2K` / `4K @ up to 512 spp` master renders) and automatic primary-subject bounding-box decoupling (`compute_primary_subject_bounds` excludes `ground*`, `skyline*`, `midrise*`, `rails`, `catenary*`, `trees*` and strips distant `fog=` in diagnostic panels).
- **`diagnose_3d_spatial_structure` & `spatial_probe_3d` (6 Non-Destructive Modes)**:
  - `orbit_6view`: `3×2` 360° surround elevation & roof/underbody contact sheet.
  - `interior_endoscope`: Active raycast cavity autolocation places a `FOV 74°` `2×2` 4-way panorama camera *inside* enclosed carriages, rooms, or housings without modifying outer geometry.
  - `section_cutaway`: Temporary world-space `bisect(normal, offset)` cross-section (handles regular solids, `array()`, and rotated `inst()` with AABB half-space pre-culling) evaluated on an ephemeral copy — never mutating `scene.pipe`.
  - `zoom_macro`: Narrow-FOV (`12°–22°`) optical macro inspection of fine joints, fillets, bogies, or text engravings.
  - `xray_peel`: Temporarily hides outer shell parts to inspect internal mechanisms in situ.
  - `hd_hero`: High-sample hero framing with exact **Retinal Pixel Bounding-Box Telemetry** (`visible_pixels` + `[u_min, v_min, u_max, v_max]`) and optional VLM visual critique.
- **Strict Physical Shell Integrity Guardrail & Interactive WebGL Inspection**: System-level enforcement keeping committed models 100% physically closed while offering real-time see-through transmissive glass windows, a 1-click **`零件树 -> 内窥`** first-person interior camera (`cam.near = 0.02m`), and an optional 60 FPS GPU **`剖切`** clipping-plane slider.

### 2. Multi-Part BOM, 60 FPS Exploded View & Bambu Lab P2S 3D Printing (`v0.6.0`)
- **Decoupled Part Hierarchy & Real-Time 3-Stage Exploded View**:
  - `decompose_assembly_and_plan_3d_print` classifies parts into `printable`, `hardware_cots` (NEMA motors, fasteners, bearings, rails), and `environment`, auditing watertightness, wall thickness, and overhang risk.
  - Interactive 60 FPS **`爆炸图`** slider (staged radial/axial explosion + dashed assembly guide lines) and **`零件树` (BOM)** drawer supporting per-part hide/show, 1-click `Solo`, `仅看打印件` filter, part focus, and interior endoscope entry.
- **Multi-Plate `256 × 256 × 256 mm` Auto-Layout, Native `.3mf` & Slicer CLI Bridge**:
  - Shelf-FFD 2D bin-packing onto **Bambu Lab P2S** build plates with configurable spacing, infill `%` & pattern (`gyroid`, `grid`, `honeycomb`, `cubic`), wall loops, layer height, brim, and tree/normal support delegation.
  - Pure-Rust `.3mf` Open Packaging Conventions project generator (`export_bambu_3mf_plates`) + live **`P2S 热床摆盘`** 3D bed visualizer, with optional headless CLI delegation (`slice_3mf_with_external_slicer`) when **Bambu Studio** or **OrcaSlicer** is installed locally.
- **Direct Bambu Lab P2S LAN Hardware Integration (`bambu_printer.rs`)**:
  - AES-256-GCM encrypted printer profile storage (`IP`, `Serial Number`, `LAN Access Code`), implicit **`FTPS (:990)`** `.3mf` upload (with TLS session reuse on the data channel), and **`MQTT/TLS (:8883)`** real-time status telemetry (temperatures, progress `%`, layer count, AMS trays) plus explicit human-confirmed print start / pause / resume / stop (`bambu_p2s_printer_action`).

### 3. In-Process Pure-Rust TypeScript + `math3d` Compute Sandbox & Workspace Files (`v0.6.0`)
- **Zero-Bloat Embedded TypeScript Runtime (`workspace_sandbox.rs`)**:
  - Uses `swc_ts_fast_strip` + `boa_engine` (`v0.22`) inside the Rust binary — no Python virtualenvs, no `pip`/`npm` disk bloat, and no host shell access required.
  - Ships a built-in **`math3d`** CAD/engineering standard library (3D vectors, `Mat4`, quaternions, involute gear tooth coordinates, NACA 4-digit airfoils, catenary curves, cubic splines, ISO metric clearance tables) and synchronous `bob.eval` / `bob.writeScene` / `bob.diagnoseSpatial` / `bob.probe` + scoped `fs.*` bridges.
- **Scoped Workspace File Suite & IDE Tab (`WorkspaceFilesPane.tsx`)**:
  - First-class tools (`workspace_list_files`, `workspace_read_file`, `workspace_write_file`, `workspace_edit_file`, `workspace_analyze_file`, `execute_typescript_code`) confined to `storage/workspaces/space_<id>/` with canonical path-traversal guards.

### 4. Crash-Resilient Multi-Epoch Agent Runtime & Autonomous Subagents (`arXiv:2612.13801`)
- **Power-Loss & Network-Drop Resilience**:
  - Step-level SQLite WAL checkpointing (`agent_run_checkpoints`), startup orphan reconciliation (`reconcile_interrupted_runs_on_startup`), and automatic background resume (`spawn_boot_auto_recovery`) after unexpected process termination or power loss.
  - Multi-epoch continuation (no artificial 16/32-step cutoff on large multi-car or multi-joint assemblies), **Thinking-Stall Watchdog** against infinite pure-reasoning loops, and multi-attempt exponential-backoff SSE stream/tool retry.
- **Autonomous Subagent Orchestration & Live Harness Narratives**:
  - `spawn_subagent`, `spawn_parallel_subagents`, `send_subagent_input`, and `wait_subagents` with dedicated subagent context windows, live **Step Checklists (`Plan`)**, **Status Narratives (`report_progress`)**, **Tool Micro-Digests**, chronologically interleaved segmented thought blocks, and `2.5s` `RunHeartbeat` keep-alive ticks.
- **Dense Potential Process Rewards & Speculative `SceneArena` Tournaments**:
  - Step reward shaping $r_t = \beta(\gamma \Phi(s_t) - \Phi(s_{t-1})) - \psi_{\text{cost}} - \psi_{\text{hack}}$ with Rattle AST anti-cheat scanning and Best-of-$M$ speculative `SceneArena` forks.

### 5. 16 Multi-Vendor Model Channels, Multimodal Inspector & Web Intelligence
- **16 Encrypted Provider Channels**:
  - **Google Antigravity (AGY) OAuth (`antigravity-oauth`)**: Native Rust OAuth 2.0 PKCE + direct `Cloud Code v1internal` SSE protocol (`loadCodeAssist`, live model quota `%`, `thoughtSignature` carry-forward).
  - **Google AI Plan · OpenCode Independent Quota (`google-ai-plan`)**: Native **RFC 9449 ES256 DPoP + PKCE** sign-in and `/v1beta/interactions:createPerUserQuota` streaming.
  - **OpenCode Go (`opencode-go`)**: Dual `/responses` + `/chat/completions` routing with `previous_response_id` incremental continuation and 5-layer self-healing SSE recovery.
  - **MiniMax (`minimax`)**, **OpenAI Codex / ChatGPT OAuth PKCE (`chatgpt-oauth`)**, **DeepSeek**, **Anthropic Claude**, **OpenAI Platform**, **OpenCode Zen**, **Kimi Code**, **Z.AI (GLM)**, **OpenRouter**, **Google Gemini API**, **xAI Grok**, **Alibaba Bailian**, and local **Ollama / LM Studio**.
- **Multimodal Media Understanding & Web Intelligence**:
  - Capability-tagged `inspect_media` (`image`, `video`, `audio`, `pdf` + deterministic histogram/exposure telemetry) and `download_file`.
  - `web_search`, `docs_lookup`, and `web_extract` embedding **[`taehnkim/webxtract`](https://github.com/taehnkim/webxtract) v0.0.7**, plus **9 built-in `SKILL.md` playbooks** and live GitHub Skill/Plugin installation.
- **100% Pure-Rust Google Colab Multi-GPU Engine (`native_colab.rs`)**:
  - Zero host `python.exe` subprocesses — persistent TLS Jupyter WebSockets, automatic idle-TTL GPU reaper (strictly preserving resident CPU sessions), [`EthanBird/fastcolab`](https://github.com/EthanBird/fastcolab) OAuth compatibility, CU burn-rate telemetry, human CU approval gates, and zero-`drive.mount()` Google Drive v3 REST streaming into `/dev/shm`.

---

## Quick Start / 快速启动

### Option A: Single-Binary Zero-Config Launch (Recommended / 单文件开箱即用)

Download **`omnirattle-studio.exe`** from **[GitHub Releases](https://github.com/EthanBird/omnirattle-studio/releases)**. The compiled React 19 + Three.js Web Studio, Rust Multi-Agent Runtime, `bndrwe/bob` (`CPU` + `bob-gpu`) 3D kernel, pure-Rust TypeScript + `math3d` engine, 9 built-in `SKILL.md` playbooks, and `fastcolab` runtime are all bundled inside **one standalone executable**:

1. **Double-click `omnirattle-studio.exe`** (or run `.\omnirattle-studio.exe`):
   - Binds `0.0.0.0:8787` by default (accessible locally at `http://localhost:8787` and on your LAN at `http://<YOUR-LAN-IP>:8787`).
   - Transparently unpacks the embedded `bob` / `bob-gpu` 3D kernel and built-in skills into `./storage/.runtime/` on first launch.
   - Automatically opens `http://localhost:8787` in your default browser.

```powershell
# Custom port or headless server mode (without opening browser):
.\omnirattle-studio.exe --port 9000
.\omnirattle-studio.exe --no-open
```

#### Optional Host Tools (Graceful Fallback When Absent)
- **`ffmpeg`** *(optional, on `PATH`)*: Stitches multi-panel `2×2` / `3×2` contact sheets (`contact-sheet`, `orbit_6view`, `interior_endoscope`, `filmstrip`) into single composite PNGs and encodes local `.y4m` renders to H.264 `.mp4` (falls back to individual panel PNGs / `.gif` if absent).
- **`Bambu Studio` or `OrcaSlicer`** *(optional desktop install)*: Auto-discovered for local headless G-code & tree-support slicing (`.gcode.3mf`); without it, OmniRattle still generates standard multi-plate `.3mf` project files ready to open in any slicer.

### Option B: Build from Source & Decoupled Frontend/Backend Dev Mode

#### Build Prerequisites
- **Rust** `1.85+` (`cargo`, Rust 2024 edition)
- **Node.js** `20+` & **pnpm** `9+` *(required at build time to bundle `frontend/dist`, or for hot-reload frontend development)*

#### Build All-in-One Single Executable (`omnirattle-studio.exe`)
```bash
cd frontend && pnpm install && pnpm run build && cd ..
cargo build --release --ignore-rust-version --bin omnirattle-studio
```

#### Run Decoupled Frontend (`:5173`) + Backend (`:8787`) for Hot-Reload Development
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
│   ├── cartridge-3d-studio/       # Rattle/Bob-GPU 3D driver, adaptive HD/4K render, precedence normalizer & Colab OptiX worker
│   ├── cartridge-pcb-eda/         # PCB EDA DRC/ERC clearance verification & SVG layout cartridge
│   └── cartridge-vibe-blood/      # Blood rapid synthesis & property-testing cartridge
├── web-gateway/                   # Rust Agent Server (Laravel Rust 0.5, 16 Providers, Subagents, TS Sandbox, Spatial Probe & Bambu P2S)
│   └── src/
│       ├── agents.rs              # Multi-epoch DirectorBunny coordinator, subagents, stall watchdog & anti-mutilation guardrails
│       ├── spatial_probe.rs       # 6-mode non-destructive 3D spatial probe, raycast interior endoscope & world-space bisect
│       ├── assembly_print.rs      # Multi-part BOM classifier, 3-stage explosion solver, Shelf-FFD packer & pure-Rust .3mf builder
│       ├── bambu_printer.rs       # Bambu Lab P2S LAN Developer Mode FTPS (:990) uploader & MQTT/TLS (:8883) controller
│       ├── workspace_sandbox.rs   # Pure-Rust swc_ts_fast_strip + boa_engine TypeScript/math3d compute & scoped workspace file tools
│       ├── native_colab.rs        # Pure-Rust zero-Python Google Colab Tunnel & persistent TLS Jupyter WebSocket engine
│       └── google_oauth_protocols.rs # Native AGY Cloud Code v1internal PKCE & OpenCode RFC 9449 ES256 DPoP protocols
├── frontend/                      # Standalone React 19 + TypeScript + Three.js AgX/GTAO PBR Studio (Vite 6)
│   └── src/components/
│       ├── ThreeViewport.tsx      # Calibrated PBR/GTAO canvas, see-through glass, 60fps exploded view, section plane & cabin endoscope
│       ├── Print3dStudioPane.tsx  # Bambu Lab P2S multi-plate layout, slicing parameters, 3MF export & live LAN printer console
│       ├── WorkspaceFilesPane.tsx # Scoped per-project workspace file explorer, code editor & TypeScript runner
│       └── ArtifactStudioDrawer.tsx # Co-editor, Spatial Probe gallery, 4-view inspector, Skills/Plugins hub & Routing Matrix
├── vendor/
│   ├── bob/                       # Prebuilt cross-platform Rattle/Bob CPU & GPU binaries (Linux + Windows)
│   ├── fastcolab/                 # EthanBird/fastcolab native Rust Colab companion
│   └── webxtract/                 # Embedded taehnkim/webxtract v0.0.7 zero-dependency ML DOM extractor
├── skills/                        # 9 built-in SKILL.md playbooks (bob, rattle, antt, spatial-inspection-and-cutaway, bambu-p2s-3d-printing, ...)
├── docs/assets/                   # Verified ray-traced, 4-view & interior endoscope showcase renders
├── CHANGELOG.md                   # Truthful version-by-version engineering changelog
└── THIRD_PARTY_NOTICES.md         # Upstream open-source attributions & interoperability notices
```

---

## License

Licensed under the **[Apache License, Version 2.0](./LICENSE)**. See **[THIRD_PARTY_NOTICES.md](./THIRD_PARTY_NOTICES.md)** for upstream attributions.
