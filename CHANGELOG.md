# Changelog

All notable changes to **OmniRattle Studio** are documented truthfully in this file.

## [0.6.0] - 2026-12-27

### Added
- **Non-Destructive 3D Spatial Probe & Interior Endoscope Engine (`spatial_probe.rs`)**:
  - Added `diagnose_3d_spatial_structure` (360° exterior occlusion ratio, raycast interior cavity detection, pairwise clearance queries, and 2D cross-section slice auditing) and `spatial_probe_3d` supporting 6 non-destructive render modes: `orbit_6view`, `interior_endoscope`, `section_cutaway`, `zoom_macro`, `xray_peel`, and `hd_hero`.
  - Added active raycast cavity autolocation (`autolocate_best_interior_camera`) to position first-person wide-angle `2×2` panorama cameras inside enclosed cabins/carriages/rooms without cutting outer walls or roofs.
  - Added universal world-space `bisect(normal, offset)` script rewriting (`apply_world_bisect_to_bob_script`) supporting regular solids, `array()`, and rotated `inst()` instances with 8-corner AABB half-space pre-culling (`del(...)`) on temporary scripts.
  - Added retinal pixel bounding-box telemetry (`visible_pixels` + `[u_min, v_min, u_max, v_max]`), optional automatic VLM critique, `/api/studio/spatial-diagnose` & `/api/studio/spatial-probe` endpoints, `空间探针·多维视察` UI gallery, and built-in skill `skills/spatial-inspection-and-cutaway/SKILL.md`.
- **Multi-Part Assembly BOM, 60 FPS 3-Stage Exploded View & Bambu Lab P2S 3D Printing (`assembly_print.rs`, `bambu_printer.rs`, `Print3dStudioPane.tsx`)**:
  - Added `decompose_assembly_and_plan_3d_print`, `export_bambu_3mf_plates`, `slice_3mf_with_external_slicer`, and `bambu_p2s_printer_action` agent tools + REST endpoints.
  - Added automatic `printable` / `hardware_cots` / `environment` part classification, DFM printability checks, Shelf-FFD `256 × 256 × 256 mm` multi-plate auto-packing, pure-Rust `.3mf` project packaging (`miniz_oxide`), and auto-discovery of local **Bambu Studio** / **OrcaSlicer** CLI binaries for support/G-code slicing.
  - Added direct **Bambu Lab P2S** LAN Developer Mode hardware driver over implicit `FTPS (:990)` (with TLS session reuse) and `MQTT/TLS (:8883)` live telemetry + human-confirmed print control, plus built-in skill `skills/bambu-p2s-3d-printing/SKILL.md`.
  - Added real-time 60 FPS 3-stage exploded view (`爆炸图`), interactive `零件树` BOM filter/solo/visibility popover, 60 FPS GPU `剖切` clipping plane, 1-click `内窥` first-person cabin camera, and `P2S 热床摆盘` 3D build-plate visualizer in `ThreeViewport.tsx`.
- **In-Process Pure-Rust TypeScript + `math3d` Compute Sandbox & Scoped Workspace Files (`workspace_sandbox.rs`, `WorkspaceFilesPane.tsx`)**:
  - Embedded `swc_ts_fast_strip` + `boa_engine` (`v0.22`) for zero-Python/zero-Node in-process TypeScript/JavaScript execution with built-in `math3d` CAD/kinematics stdlib and `bob.*` / `fs.*` host bridges.
  - Added `workspace_list_files`, `workspace_read_file`, `workspace_write_file`, `workspace_edit_file`, `workspace_analyze_file`, and `execute_typescript_code` tools confined to `storage/workspaces/space_<id>/`, plus the `项目文件` IDE pane.
- **Crash-Resilient Durable Agent Checkpointing & Multi-Epoch Continuation (`store.rs`, `agents.rs`, `runtime_bus.rs`)**:
  - Added SQLite WAL `agent_run_checkpoints` table, cold-boot interrupted run/subagent reconciliation (`reconcile_interrupted_runs_on_startup`), and automatic boot recovery (`spawn_boot_auto_recovery`).
  - Removed rigid single-turn step cutoffs via multi-epoch loop continuation, added a Thinking-Stall Watchdog, and added exponential-backoff mid-stream SSE/HTTP retry across providers.

### Changed & Fixed
- **Adaptive `bob-gpu` HD Resolution & Primary-Subject Framing (`cartridge-3d-studio`)**:
  - Upgraded `evaluate_and_score_potential` and `render_single_frame` from legacy `400px @ 8 spp` `--preview` thumbnails to hardware-accelerated adaptive HD (`1280×720` / `1152×864 @ 24 spp` on `bob-gpu`; up to `4K @ 512 spp` full renders).
  - Added `compute_primary_subject_bounds` (excluding `ground*`, `skyline*`, `midrise*`, `highrise*`, `rails`, `ballast`, `catenary*`, `trees*` and extreme XY minor-axis environment slabs) and `strip_fog_and_camera_for_diagnostic_view` for sharp 4-view & 6-view framing on large multi-scale scenes.
- **Three.js ↔ Bob-GPU Visual Parity & Frustum Safety (`ThreeViewport.tsx`)**:
  - Added `GTAOPass` ambient occlusion, studio softbox `PMREM` HDR environment, procedural brushed-metal & matte micro-grain maps, see-through transmissive glass window shading (`depthWrite = false`, `castShadow = false`), `实时 3D / 双屏对比 / 光追大图 / P2S 热床摆盘` modes, and `Bob-Pipe` boolean-pipe precedence auto-normalization.
  - Fixed WebGL near-clipping plane inflation on large terrain scenes by decoupling primary subject bounds (`cam.near <= 0.10m`; `0.02m` in interior endoscope mode).
  - Added Strict Physical Shell Integrity Guardrail in `agents.rs` preventing models from carving permanent showcase holes into `scene.pipe`.

## [0.5.0] - 2026-12-26
- Added protocol-level **Google Antigravity (`antigravity-oauth`)** OAuth 2.0 PKCE + `Cloud Code v1internal` SSE client and **Google AI Plan (`google-ai-plan`)** RFC 9449 ES256 DPoP + PKCE `/v1beta/interactions:createPerUserQuota` client.
- Added 100% pure-Rust zero-Python Google Colab control plane & persistent TLS Jupyter WebSocket executor (`native_colab.rs`) with automatic idle-TTL GPU reaper.
- Added tag-driven multimodal media inspector (`inspect_media`), workspace file downloader (`download_file`), 5-layer self-healing SSE stream continuation, and live Harness Progress Narratives (`report_progress`).

## [0.4.0] - 2026-12-25
- Added live web intelligence (`web_search`, `docs_lookup`, and embedded `taehnkim/webxtract` v0.0.7 `web_extract`), 3D animation choreography filmstrips (`preview_animation_filmstrip`), `SKILL.md` & GitHub Plugin installer hub, chronologically segmented thinking blocks, and deterministic per-conversation run state machines.

## [0.3.3] - 2026-12-25
- Bundled React + Three.js Web UI, `bndrwe/bob` CPU/GPU 3D runtime, and `fastcolab` into a single standalone `omnirattle-studio.exe` executable with automatic LAN URL detection and browser launch.

## [0.3.2] - 2026-12-25
- Initial open-source release of OmniRattle Studio on Laravel Rust 0.5 (`laravel::ai`) + Rattle/Bob watertight 3D kernel + decoupled React/Three.js PBR Studio.
