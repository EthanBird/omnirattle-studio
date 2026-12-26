# Third-Party Notices & Acknowledgements

OmniRattle Studio builds upon and integrates the following open-source projects and research:

1. **Laravel Rust (`laravel-rust` v0.5)** — Rust web & AI Agent framework (`laravel::ai`, `axum`, `Middleware`, `Tools`, `resume_approvals`).
2. **Bob (`bndrwe/bob`) & Rattle (`AnTT`)** — Mathematically verified solid modeling, character rigging, and CPU/GPU path-tracing engine built in Rattle with closed-manifold (`WT=ok`) guarantees (`vendor/bob`).
3. **FastColab (`EthanBird/fastcolab`, Apache-2.0)** — Native Rust fast-path companion and OAuth compatibility layer for Google Colab runtimes (`vendor/fastcolab`).
4. **Boa Engine (`boa_engine` v0.22, MIT / Apache-2.0) & SWC (`swc_ts_fast_strip`, Apache-2.0)** — Pure-Rust ECMAScript engine and TypeScript type stripper powering the in-process zero-dependency TypeScript + `math3d` workspace compute sandbox.
5. **jcode (`1jehuang/jcode`)** — Architectural inspiration for multi-provider authentication, OpenCode Go dual-protocol (`/responses` + `/chat/completions`) incremental continuation, and non-chat model filtering.
6. **MiniMax Code Architecture (`arXiv:2612.13801`)** — Research inspiration for Token/Attention efficiency layers, prefix-frozen compaction windows, dense potential-based process rewards, and zero-trust multimodal verification.
7. **Three.js** — WebGL physically-based 3D viewport (`PMREMGenerator` softbox IBL, `GTAOPass` ambient occlusion, `AgXToneMapping`, `GLTFLoader`).
8. **webxtract (`taehnkim/webxtract` v0.0.7, MIT License)** — Zero-dependency local machine-learning (GBDT) DOM article, documentation, code-block, and Markdown extractor (`vendor/webxtract`).
9. **miniz_oxide (MIT / Apache-2.0 / Zlib)** — Pure-Rust DEFLATE/ZIP compression used for generating Open Packaging Conventions (`.3mf`) multi-plate 3D print projects.
10. **3MF & Bambu Lab LAN Interoperability Notice** — OmniRattle Studio generates standard 3MF Consortium (`.3mf`) packages, optionally invokes locally installed **Bambu Studio** or **OrcaSlicer** CLI binaries if present on the user's machine, and communicates with user-owned printers via user-enabled LAN Developer Mode (`MQTT/TLS` & `FTPS`). OmniRattle Studio is an independent open-source project and is neither affiliated with nor endorsed by Bambu Lab.
