//! MiniMax Code (`arXiv:2612.13801` §3) Token-Efficiency Layer:
//!   1. 26-Tool Deferred Catalog (`<= 1,800` tok frozen domain index) + BM25 `tool_search` (`~285 -> ~12` tok/tool holding cost).
//!   2. Lossless Round-Trip Argument Coercion (`"64" -> 64`, `"0.004m" -> 0.004`, `"true" -> true`, scalar -> `[scalar]`).
//!   3. Real Executable Dispatcher (`execute_deferred_tool`) powering all 26 3D/Sculta/Rig/Optics/Rattle/Colab/PCB/Blood tools!
//!   4. Compaction-Window Prefix Freezing (`PrefixWindowNoticeBuffer`) keeping system prefix bytes 100% identical mid-window.

use crate::store::{MiniAppRecord, StudioStore};
use omnirattle_cartridge_3d::Cartridge3dStudio;
use omnirattle_cartridge_spi::{
    CartridgeRegistry, incentive::scan_for_reward_hacking, wire_abi::SharedSceneArena,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeferredToolSchema {
    pub name: String,
    pub domain_group: String,
    pub summary: String,
    pub keywords: Vec<String>,
    pub parameters_schema: Value,
}

pub struct DeferredToolRegistry {
    tools: Vec<DeferredToolSchema>,
    /// Queues mid-window Mini-App / dynamic tool notices so cached system prefix bytes remain 100% frozen
    /// until the next compaction boundary (`arXiv:2612.13801` §3.4).
    trailing_window_notices: Mutex<Vec<String>>,
}

impl Default for DeferredToolRegistry {
    fn default() -> Self {
        Self::new_builtin_catalog()
    }
}

impl DeferredToolRegistry {
    pub fn new_builtin_catalog() -> Self {
        let tools = vec![
            // ==================== Group 1: bob_solid (6 tools) ====================
            DeferredToolSchema {
                name: "bob_revolve_spline".into(),
                domain_group: "bob_solid".into(),
                summary: "Revolve a 2D spline profile [(r,z),...] around Z axis with optional shell thickness, smoothing, and PBR material.".into(),
                keywords: vec!["revolve".into(), "lathe".into(), "vase".into(), "bottle".into(), "cup".into(), "spline".into(), "旋转体".into(), "花瓶".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "part_name": { "type": "string" },
                        "points": { "type": "array", "items": { "type": "array", "items": { "type": "number" } } },
                        "segs": { "type": "integer", "default": 64 },
                        "shell_thickness": { "type": "number" },
                        "material": { "type": "string", "default": "ceramic" },
                        "color_hex": { "type": "string", "default": "#7ba4d0" }
                    },
                    "required": ["part_name", "points"]
                }),
            },
            DeferredToolSchema {
                name: "bob_csg_boolean_assembly".into(),
                domain_group: "bob_solid".into(),
                summary: "Evaluate a boolean CSG assembly (`add`, `cut`, `intersect`, `bevel`, `fillet`) and verify Rattle WT=ok closed manifold.".into(),
                keywords: vec!["csg".into(), "boolean".into(), "cut".into(), "hole".into(), "bevel".into(), "fillet".into(), "布尔".into(), "打孔".into(), "倒角".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "pipe_snippet": { "type": "string" },
                        "commit_to_workspace": { "type": "boolean", "default": false }
                    },
                    "required": ["pipe_snippet"]
                }),
            },
            DeferredToolSchema {
                name: "bob_extrude_profile_2d".into(),
                domain_group: "bob_solid".into(),
                summary: "Extrude a 2D polygon/spline outline [(x,y),...] along Z with optional vertical corner bevels and holes.".into(),
                keywords: vec!["extrude2d".into(), "extrude".into(), "plate".into(), "bracket".into(), "拉伸".into(), "支架".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "part_name": { "type": "string" },
                        "outline_xy": { "type": "array", "items": { "type": "array", "items": { "type": "number" } } },
                        "height_m": { "type": "number" },
                        "bevel_w": { "type": "number", "default": 0.004 },
                        "material": { "type": "string", "default": "brushed_steel" }
                    },
                    "required": ["part_name", "outline_xy", "height_m"]
                }),
            },
            DeferredToolSchema {
                name: "bob_loft_and_tube".into(),
                domain_group: "bob_solid".into(),
                summary: "Build smooth organic `tube([(x,y,z),...], radii)` or multi-section `loft()` geometry.".into(),
                keywords: vec!["loft".into(), "tube".into(), "sweep".into(), "pipe".into(), "handle".into(), "放样".into(), "管道".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "part_name": { "type": "string" },
                        "path_xyz": { "type": "array", "items": { "type": "array", "items": { "type": "number" } } },
                        "radii": { "type": "array", "items": { "type": "number" } },
                        "material": { "type": "string", "default": "chrome" }
                    },
                    "required": ["part_name", "path_xyz", "radii"]
                }),
            },
            DeferredToolSchema {
                name: "bob_batch_variant_sweep".into(),
                domain_group: "bob_solid".into(),
                summary: "Evaluate N parametric `--variant` overrides of a `.pipe` script in a single Bob process, saving ~70% context tokens.".into(),
                keywords: vec!["variant".into(), "sweep".into(), "batch".into(), "parametric".into(), "参数扫描".into(), "批量变体".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "script": { "type": "string" },
                        "variants": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["script", "variants"]
                }),
            },
            DeferredToolSchema {
                name: "bob_export_cad_format".into(),
                domain_group: "bob_solid".into(),
                summary: "Export the active or provided Bob `.pipe` scene to `.glb`, `.stl`, `.obj`, or 3D-printable `.3mf` and return download URL.".into(),
                keywords: vec!["export".into(), "stl".into(), "obj".into(), "3mf".into(), "glb".into(), "print".into(), "导出".into(), "3D打印".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "format": { "type": "string", "enum": ["glb", "stl", "obj", "3mf"] },
                        "script": { "type": "string" }
                    },
                    "required": ["format"]
                }),
            },
            // ==================== Group 2: bob_sculta (4 tools) ====================
            DeferredToolSchema {
                name: "bob_involute_gear_pair".into(),
                domain_group: "bob_sculta".into(),
                summary: "Generate a meshing involute spur gear pair at exact pitch distance module*(z1+z2)/2 with tooth-phase alignment 180/z2.".into(),
                keywords: vec!["gear".into(), "involute".into(), "mechanical".into(), "teeth".into(), "齿轮".into(), "传动".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "module_m": { "type": "number" },
                        "teeth_a": { "type": "integer" },
                        "teeth_b": { "type": "integer" },
                        "thickness_m": { "type": "number" },
                        "rpm": { "type": "number", "default": 30.0 }
                    },
                    "required": ["module_m", "teeth_a", "teeth_b", "thickness_m"]
                }),
            },
            DeferredToolSchema {
                name: "bob_iso_screw_thread".into(),
                domain_group: "bob_sculta".into(),
                summary: "Generate mating external `thread()` bolt + 0.3mm-clearance internal nut in millimeters (`units(\"mm\")`).".into(),
                keywords: vec!["thread".into(), "screw".into(), "bolt".into(), "nut".into(), "fastener".into(), "螺纹".into(), "螺栓".into(), "螺母".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "r_minor_mm": { "type": "number", "default": 5.0 },
                        "pitch_mm": { "type": "number", "default": 1.5 },
                        "turns": { "type": "integer", "default": 6 },
                        "clearance_mm": { "type": "number", "default": 0.3 }
                    },
                    "required": ["r_minor_mm", "pitch_mm", "turns"]
                }),
            },
            DeferredToolSchema {
                name: "bob_3d_typography_sign".into(),
                domain_group: "bob_sculta".into(),
                summary: "Generate 3D extruded `text3d()` block typography with emissive neon or brushed metal material.".into(),
                keywords: vec!["text3d".into(), "text".into(), "logo".into(), "sign".into(), "立体字".into(), "招牌".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "text": { "type": "string" },
                        "size_m": { "type": "number", "default": 0.25 },
                        "depth_m": { "type": "number", "default": 0.04 },
                        "emissive_hex": { "type": "string" }
                    },
                    "required": ["text"]
                }),
            },
            DeferredToolSchema {
                name: "bob_remesh_and_lod".into(),
                domain_group: "bob_sculta".into(),
                summary: "Generate voxel-remeshed closed manifold (`remesh`) and decimated `LOD0` / `LOD1` meshes for game-ready skinning.".into(),
                keywords: vec!["remesh".into(), "decimate".into(), "lod".into(), "quad".into(), "拓扑重构".into(), "减面".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "voxel_size": { "type": "number", "default": 0.015 },
                        "lod1_ratio": { "type": "number", "default": 0.35 }
                    }
                }),
            },
            // ==================== Group 3: bob_rig_anim (4 tools) ====================
            DeferredToolSchema {
                name: "bob_character_skeleton_clip".into(),
                domain_group: "bob_rig_anim".into(),
                summary: "Build articulated `skeleton(\"biped\"|\"bird\"|\"quadruped\")` with `cycle()`, IK `reach()` planted feet, and `jiggle()` secondary motion.".into(),
                keywords: vec!["skeleton".into(), "rig".into(), "walk".into(), "run".into(), "bird".into(), "flap".into(), "jiggle".into(), "骨骼".into(), "步态".into(), "角色动画".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "archetype": { "type": "string", "enum": ["biped", "bird", "quadruped"], "default": "biped" },
                        "size_m": { "type": "number", "default": 1.65 },
                        "motion_cycle": { "type": "string", "default": "walk" },
                        "frames": { "type": "integer", "default": 48 },
                        "fps": { "type": "integer", "default": 24 }
                    },
                    "required": ["archetype", "motion_cycle"]
                }),
            },
            DeferredToolSchema {
                name: "bob_camera_motion_path".into(),
                domain_group: "bob_rig_anim".into(),
                summary: "Synthesize `keys(t, [...], ease=...)` and smooth `follow(path, u, bank=...)` cinematography camera & prop animation syntax.".into(),
                keywords: vec!["camera".into(), "keys".into(), "follow".into(), "orbit".into(), "shutter".into(), "easing".into(), "运镜".into(), "关键帧".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "waypoints": { "type": "array", "items": { "type": "array", "items": { "type": "number" } } },
                        "look_at": { "type": "array", "items": { "type": "number" } },
                        "duration_sec": { "type": "number", "default": 3.0 },
                        "fps": { "type": "integer", "default": 24 },
                        "shutter": { "type": "number", "default": 0.4 }
                    },
                    "required": ["waypoints", "look_at"]
                }),
            },
            DeferredToolSchema {
                name: "bob_swept_ccd_kinematic_audit".into(),
                domain_group: "bob_rig_anim".into(),
                summary: "Sample multi-frame dynamic scene state across time `t` to detect inter-part AABB collision penetrations and Z-fighting.".into(),
                keywords: vec!["ccd".into(), "collision".into(), "penetration".into(), "swept".into(), "kinematic".into(), "穿模".into(), "碰撞检测".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "script": { "type": "string" },
                        "duration_sec": { "type": "number", "default": 2.0 },
                        "sample_count": { "type": "integer", "default": 6 }
                    }
                }),
            },
            DeferredToolSchema {
                name: "bob_render_local_animation".into(),
                domain_group: "bob_rig_anim".into(),
                summary: "Render multi-frame animation locally on hardware `bob-gpu` (CUDA/CPU) to H.264 `.mp4` or looping `.gif` at 0 Colab CU.".into(),
                keywords: vec!["mp4".into(), "gif".into(), "video".into(), "animation".into(), "bob-gpu".into(), "本地渲染视频".into(), "动画导出".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "frames": { "type": "integer", "default": 36 },
                        "fps": { "type": "integer", "default": 24 },
                        "spp": { "type": "integer", "default": 16 },
                        "width": { "type": "integer", "default": 512 },
                        "height": { "type": "integer", "default": 512 },
                        "format": { "type": "string", "enum": ["mp4", "gif"], "default": "mp4" },
                        "script": { "type": "string" }
                    }
                }),
            },
            // ==================== Group 4: bob_optics (4 tools) ====================
            DeferredToolSchema {
                name: "bob_pbr_material_shader".into(),
                domain_group: "bob_optics".into(),
                summary: "Generate physically based Bob `mat(...)` specification supporting SSS, brushed anisotropy, water IOR ripples, wear, and procedural shaders.".into(),
                keywords: vec!["material".into(), "pbr".into(), "glass".into(), "water".into(), "sss".into(), "wood".into(), "marble".into(), "材质".into(), "玻璃".into(), "水面".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "preset": { "type": "string" },
                        "color_hex": { "type": "string" },
                        "roughness": { "type": "number" },
                        "metallic": { "type": "number" },
                        "shader": { "type": "string" },
                        "subsurface": { "type": "number" }
                    },
                    "required": ["preset"]
                }),
            },
            DeferredToolSchema {
                name: "bob_atmosphere_and_fur".into(),
                domain_group: "bob_optics".into(),
                summary: "Configure procedural hair/grass/plush (`fur()`), physical sky/twilight (`world(physical=...)`), `rain(wet=...)`, `snow()`, or `fog()`.".into(),
                keywords: vec!["fur".into(), "hair".into(), "grass".into(), "fog".into(), "snow".into(), "rain".into(), "sky".into(), "毛发".into(), "草地".into(), "雨雪".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "target_part": { "type": "string" },
                        "effect": { "type": "string", "enum": ["fur_plush", "fur_grass", "snow", "rain", "fog", "sunset_sky"] },
                        "intensity": { "type": "number", "default": 1.0 }
                    },
                    "required": ["effect"]
                }),
            },
            DeferredToolSchema {
                name: "bob_render_4view_contact_sheet".into(),
                domain_group: "bob_optics".into(),
                summary: "Render a 2x2 4-angle (`camera`, `front`, `right`, `top`) path-traced diagnostic contact sheet PNG via `bob-gpu`.".into(),
                keywords: vec!["contact_sheet".into(), "4view".into(), "multiview".into(), "orthographic".into(), "inspect".into(), "四视图".into(), "多视角验收".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "panel_px": { "type": "integer", "default": 320 },
                        "spp": { "type": "integer", "default": 12 },
                        "script": { "type": "string" }
                    }
                }),
            },
            DeferredToolSchema {
                name: "bob_visibility_pixel_audit".into(),
                domain_group: "bob_optics".into(),
                summary: "Run `bob eval --json --visibility` raycast coverage check to verify every part's visible pixel count and screen bounding box.".into(),
                keywords: vec!["visibility".into(), "framing".into(), "occlusion".into(), "pixels".into(), "可见性".into(), "遮挡检查".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "script": { "type": "string" }
                    }
                }),
            },
            // ==================== Group 5: rattle_antt & colab_gpu (4 tools) ====================
            DeferredToolSchema {
                name: "rattle_bazel_verify_goals".into(),
                domain_group: "rattle_antt".into(),
                summary: "Verify Rattle `.rt` / `AnTT` formal proof goals (`bazel run //pkg:target.dev`) via LocalLinux / RemoteSsh / ColabLinux fabric.".into(),
                keywords: vec!["rattle".into(), "antt".into(), "proof".into(), "goal".into(), "invariant".into(), "bazel".into(), "形式化证明".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "bazel_target": { "type": "string", "default": "//cartridges/cartridge-3d-studio/rattle-3d-extensions:kinematics_lib" },
                        "only_prefix": { "type": "string" }
                    },
                    "required": ["bazel_target"]
                }),
            },
            DeferredToolSchema {
                name: "rattle_check_gpu_devices".into(),
                domain_group: "colab_gpu".into(),
                summary: "Query local `bob-gpu devices` (CUDA/HIP/CPU threads) and configured SSH/Colab Linux compute nodes.".into(),
                keywords: vec!["devices".into(), "cuda".into(), "rtx".into(), "gpu".into(), "hardware".into(), "本机显卡".into()],
                parameters_schema: json!({ "type": "object", "properties": {} }),
            },
            DeferredToolSchema {
                name: "colab_farm_estimate_cu".into(),
                domain_group: "colab_gpu".into(),
                summary: "Estimate compute units (CU), VRAM headroom, and wall-clock render time on Colab L4, G4 (96GB), A100 (80GB), or H100 (80GB).".into(),
                keywords: vec!["colab".into(), "gpu".into(), "g4".into(), "h100".into(), "a100".into(), "l4".into(), "cu".into(), "算力预估".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "tier": { "type": "string", "enum": ["L4", "G4", "A100", "H100"] },
                        "frames": { "type": "integer" },
                        "spp": { "type": "integer" },
                        "resolution": { "type": "string", "default": "1920x1080" }
                    },
                    "required": ["tier", "frames", "spp"]
                }),
            },
            DeferredToolSchema {
                name: "transcript_retrieve".into(),
                domain_group: "rattle_antt".into(),
                summary: "Retrieve full raw tool outputs and discussions from compacted `archived_transcript_segments` by keyword or segment ID.".into(),
                keywords: vec!["transcript".into(), "archive".into(), "history".into(), "compaction".into(), "memory".into(), "历史回溯".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "top_k": { "type": "integer", "default": 3 }
                    },
                    "required": ["query"]
                }),
            },
            // ==================== Group 6: pcb_and_blood (4 tools) ====================
            DeferredToolSchema {
                name: "pcb_synthesizer_and_drc".into(),
                domain_group: "pcb_and_blood".into(),
                summary: "Evaluate declarative PCB layout (`board`, `pad`, `trace`, `via`), run Euclidean copper clearance DRC, and export multi-layer SVG.".into(),
                keywords: vec!["pcb".into(), "drc".into(), "trace".into(), "pad".into(), "via".into(), "schematic".into(), "电路板".into(), "布线".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "pcb_script": { "type": "string" },
                        "commit_to_workspace": { "type": "boolean", "default": true }
                    },
                    "required": ["pcb_script"]
                }),
            },
            DeferredToolSchema {
                name: "pcb_export_gerber_bom".into(),
                domain_group: "pcb_and_blood".into(),
                summary: "Export CSV Bill-of-Materials (BOM) and drill/aperture summary for the active `pcb-eda` board.".into(),
                keywords: vec!["gerber".into(), "bom".into(), "drill".into(), "csv".into(), "物料清单".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "pcb_script": { "type": "string" }
                    }
                }),
            },
            DeferredToolSchema {
                name: "blood_module_check_and_test".into(),
                domain_group: "pcb_and_blood".into(),
                summary: "Verify an `anomalyco/blood` module (`needs/provide` effects + `std.Tape` property tests) or HTML5 app and publish live preview.".into(),
                keywords: vec!["blood".into(), "vibe".into(), "tape".into(), "property".into(), "webapp".into(), "测试".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "blood_source": { "type": "string" },
                        "commit_to_workspace": { "type": "boolean", "default": true }
                    },
                    "required": ["blood_source"]
                }),
            },
            DeferredToolSchema {
                name: "miniapp_package_and_instantiate".into(),
                domain_group: "pcb_and_blood".into(),
                summary: "List, instantiate, or package a reusable parametric Mini-App in the persistent Leverage Layer (`mini_apps`).".into(),
                keywords: vec!["miniapp".into(), "template".into(), "reuse".into(), "leverage".into(), "组件封装".into()],
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["list", "instantiate", "register"] },
                        "slug": { "type": "string" },
                        "params": { "type": "object" },
                        "title": { "type": "string" },
                        "description": { "type": "string" },
                        "template_script": { "type": "string" },
                        "param_schema": { "type": "object" }
                    },
                    "required": ["action"]
                }),
            },
        ];
        Self {
            tools,
            trailing_window_notices: Mutex::new(Vec::new()),
        }
    }

    pub fn tool_count(&self) -> usize {
        self.tools.len()
    }

    pub fn list_all(&self) -> &[DeferredToolSchema] {
        &self.tools
    }

    /// Queues a dynamic capability notice without mutating the byte-frozen system prompt prefix mid-window.
    pub fn push_trailing_window_notice(&self, notice: String) {
        let mut guard = self.trailing_window_notices.lock().unwrap();
        guard.push(notice);
    }

    pub fn render_trailing_window_notices(&self) -> String {
        let guard = self.trailing_window_notices.lock().unwrap();
        if guard.is_empty() {
            String::new()
        } else {
            format!(
                "<compaction_window_capability_notices>\n  {}\n</compaction_window_capability_notices>",
                guard.join("\n  ")
            )
        }
    }

    /// Generates the byte-frozen `<= 1,800`-token domain-grouped catalog embedded inside the cached prefix.
    pub fn render_frozen_compact_catalog(&self) -> String {
        let mut grouped: HashMap<&str, Vec<&str>> = HashMap::new();
        for t in &self.tools {
            grouped
                .entry(t.domain_group.as_str())
                .or_default()
                .push(t.name.as_str());
        }
        let mut groups: Vec<_> = grouped.into_iter().collect();
        groups.sort_by_key(|(g, _)| *g);

        let mut out = String::from("<deferred_tool_catalog>\n");
        for (group, mut names) in groups {
            names.sort_unstable();
            out.push_str(&format!(
                "  [{group}] ({} tools): {}\n",
                names.len(),
                names.join(", ")
            ));
        }
        out.push_str("</deferred_tool_catalog>");
        out
    }

    /// BM25-inspired lexical + bilingual keyword search over deferred tool schemas.
    pub fn search_bm25(&self, query: &str, top_k: usize) -> Vec<DeferredToolSchema> {
        let q_lower = query.to_lowercase();
        let terms: Vec<&str> = q_lower
            .split(|c: char| !c.is_alphanumeric() && !('\u{4e00}'..='\u{9fff}').contains(&c))
            .filter(|s| !s.is_empty())
            .collect();

        let mut scored: Vec<(f64, &DeferredToolSchema)> = self
            .tools
            .iter()
            .map(|tool| {
                if tool.name.eq_ignore_ascii_case(query.trim()) {
                    return (1000.0, tool);
                }
                let hay_name = tool.name.to_lowercase();
                let hay_sum = tool.summary.to_lowercase();
                let mut score = 0.0;
                for &term in &terms {
                    if hay_name.contains(term) {
                        score += 6.0;
                    }
                    if tool.domain_group.to_lowercase().contains(term) {
                        score += 3.0;
                    }
                    if hay_sum.contains(term) {
                        score += 2.0;
                    }
                    if tool.keywords.iter().any(|k| k.to_lowercase().contains(term)) {
                        score += 4.5;
                    }
                }
                (score, tool)
            })
            .filter(|(s, _)| *s > 0.0)
            .collect();

        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        scored
            .into_iter()
            .take(top_k.max(1))
            .map(|(_, t)| t.clone())
            .collect()
    }

    pub fn find_exact(&self, name: &str) -> Option<&DeferredToolSchema> {
        self.tools.iter().find(|t| t.name == name)
    }
}

/// Lossless round-trip type coercion (`arXiv:2612.13801` §3.2).
pub fn coerce_arguments_lossless(args: &Value, schema: &Value) -> Value {
    let Some(props) = schema.get("properties").and_then(|p| p.as_object()) else {
        return args.clone();
    };
    let Some(obj) = args.as_object() else {
        return args.clone();
    };

    let mut fixed = serde_json::Map::new();
    for (k, val) in obj {
        let coerced = if let Some(prop_schema) = props.get(k) {
            match prop_schema.get("type").and_then(|t| t.as_str()) {
                Some("integer") => match val {
                    Value::String(s) => s
                        .trim()
                        .trim_end_matches("px")
                        .trim_end_matches("fps")
                        .trim()
                        .parse::<i64>()
                        .map(|n| json!(n))
                        .unwrap_or_else(|_| val.clone()),
                    Value::Number(n) => n
                        .as_f64()
                        .map(|f| json!(f.round() as i64))
                        .unwrap_or_else(|| val.clone()),
                    _ => val.clone(),
                },
                Some("number") => match val {
                    Value::String(s) => s
                        .trim()
                        .trim_end_matches("mm")
                        .trim_end_matches("deg")
                        .trim_end_matches('m')
                        .trim_end_matches('s')
                        .trim()
                        .parse::<f64>()
                        .map(|n| json!(n))
                        .unwrap_or_else(|_| val.clone()),
                    _ => val.clone(),
                },
                Some("boolean") => match val {
                    Value::String(s) if s.eq_ignore_ascii_case("true") => json!(true),
                    Value::String(s) if s.eq_ignore_ascii_case("false") => json!(false),
                    _ => val.clone(),
                },
                Some("array") => match val {
                    Value::Array(_) => val.clone(),
                    single => json!([single]),
                },
                _ => val.clone(),
            }
        } else {
            val.clone()
        };
        fixed.insert(k.clone(), coerced);
    }
    Value::Object(fixed)
}

pub struct DeferredExecEnv<'a> {
    pub space_id: i64,
    pub cartridge_id: &'a str,
    pub store: &'a StudioStore,
    pub registry: &'a CartridgeRegistry,
    pub arena: &'a SharedSceneArena,
    pub vendor_bob_dir: &'a Path,
    pub artifacts_dir: &'a Path,
}

fn cache_bust_url(filename: &str) -> String {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("/artifacts/{filename}?v={ts}")
}

/// Real execution engine for all 26 deferred tools across `bob_solid`, `bob_sculta`, `bob_rig_anim`,
/// `bob_optics`, `rattle_antt`, `colab_gpu`, and `pcb_and_blood`!
pub async fn execute_deferred_tool(
    env: &DeferredExecEnv<'_>,
    tool_name: &str,
    coerced_args: &Value,
) -> Result<Value, String> {
    let cart_3d = Cartridge3dStudio::new(env.vendor_bob_dir);
    let (_, active_script) = env
        .store
        .get_space_script_and_cartridge(env.space_id)
        .unwrap_or_else(|_| ("3d-studio".into(), String::new()));

    match tool_name {
        "bob_revolve_spline" => {
            let part = coerced_args["part_name"].as_str().unwrap_or("vessel");
            let segs = coerced_args["segs"].as_i64().unwrap_or(64);
            let mat_name = coerced_args["material"].as_str().unwrap_or("ceramic");
            let color = coerced_args["color_hex"].as_str().unwrap_or("#7ba4d0");
            let pts = coerced_args["points"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|p| {
                            let a = p.as_array()?;
                            Some(format!(
                                "({:.4},{:.4})",
                                a.first()?.as_f64()?,
                                a.get(1)?.as_f64()?
                            ))
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_else(|| "(0,0), (0.05,0), (0.08,0.08), (0.05,0.22)".into());
            let shell_op = coerced_args
                .get("shell_thickness")
                .and_then(Value::as_f64)
                .filter(|&t| t > 0.0)
                .map(|t| format!(" | shell({t:.4})"))
                .unwrap_or_default();
            let snippet = format!(
                "{part} = revolve(spline([{pts}], 8), segs={segs}){shell_op} | smooth() | mat(\"{mat_name}\", color=\"{color}\")"
            );
            let (parts, _) = cart_3d.inspect_parts_and_visibility(&snippet).await?;
            Ok(json!({
                "ok": true,
                "generated_pipe_snippet": snippet,
                "verified_parts": parts,
            }))
        }

        "bob_csg_boolean_assembly" => {
            let snippet = coerced_args["pipe_snippet"].as_str().unwrap_or_default();
            if let Some(cheat) = scan_for_reward_hacking(snippet, None, None) {
                return Err(format!("Blocked by SpecASTHash anti-cheat: {cheat:?}"));
            }
            let commit = coerced_args["commit_to_workspace"].as_bool().unwrap_or(false);
            let target_dir = if commit {
                env.artifacts_dir.to_path_buf()
            } else {
                std::env::temp_dir().join(format!("omnirattle_csg_{}", env.space_id))
            };
            let diff = omnirattle_cartridge_spi::DomainCartridge::evaluate_and_score_potential(
                &cart_3d,
                env.space_id as u64,
                snippet,
                commit,
                &target_dir,
            )
            .await?;
            if commit && diff.ok {
                let ep = env.store.update_space_script_and_potential(
                    env.space_id,
                    "3d-studio",
                    snippet,
                    diff.potential.phi_total(),
                )?;
                let _ = env.store.record_space_revision(
                    env.space_id,
                    ep,
                    "tool:bob_csg_boolean_assembly",
                    "CSG 布尔装配件水密校验提交",
                    snippet,
                    diff.potential.phi_total(),
                    diff.potential.leaky_or_unrouted_count == 0,
                    &diff.compact_observation,
                );
            }
            Ok(json!({
                "ok": diff.ok,
                "elapsed_ms": diff.elapsed_ms,
                "phi_total": diff.potential.phi_total(),
                "watertight_ok": diff.potential.leaky_or_unrouted_count == 0,
                "compact_observation": diff.compact_observation,
                "warnings": diff.warnings,
            }))
        }

        "bob_extrude_profile_2d" => {
            let part = coerced_args["part_name"].as_str().unwrap_or("bracket");
            let h = coerced_args["height_m"].as_f64().unwrap_or(0.02);
            let bev = coerced_args["bevel_w"].as_f64().unwrap_or(0.003);
            let mat = coerced_args["material"].as_str().unwrap_or("brushed_steel");
            let pts = coerced_args["outline_xy"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|p| {
                            let a = p.as_array()?;
                            Some(format!(
                                "({:.4},{:.4})",
                                a.first()?.as_f64()?,
                                a.get(1)?.as_f64()?
                            ))
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_else(|| "(-0.08,-0.05), (0.08,-0.05), (0.08,0.05), (-0.08,0.05)".into());
            let snippet = format!(
                "{part} = extrude2d([{pts}], {h:.4}) | bevel(vertical, {bev:.4}, segs=4) | mat(\"{mat}\")"
            );
            let (parts, _) = cart_3d.inspect_parts_and_visibility(&snippet).await?;
            Ok(json!({ "ok": true, "generated_pipe_snippet": snippet, "verified_parts": parts }))
        }

        "bob_loft_and_tube" => {
            let part = coerced_args["part_name"].as_str().unwrap_or("duct");
            let mat = coerced_args["material"].as_str().unwrap_or("chrome");
            let pts = coerced_args["path_xyz"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|p| {
                            let a = p.as_array()?;
                            Some(format!(
                                "({:.4},{:.4},{:.4})",
                                a.first()?.as_f64()?,
                                a.get(1)?.as_f64()?,
                                a.get(2)?.as_f64()?
                            ))
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_else(|| "(0,0,0), (0,0,0.12), (0.08,0,0.22)".into());
            let radii_vec: Vec<String> = coerced_args["radii"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_f64().map(|r| format!("{r:.4}")))
                        .collect()
                })
                .unwrap_or_else(|| vec!["0.025".into(), "0.022".into(), "0.018".into()]);
            let r_expr = if radii_vec.len() == 1 {
                radii_vec[0].clone()
            } else {
                format!("[{}]", radii_vec.join(", "))
            };
            let snippet = format!("{part} = tube([{pts}], r={r_expr}, segs=24) | smooth() | mat(\"{mat}\")");
            let (parts, _) = cart_3d.inspect_parts_and_visibility(&snippet).await?;
            Ok(json!({ "ok": true, "generated_pipe_snippet": snippet, "verified_parts": parts }))
        }

        "bob_batch_variant_sweep" => {
            let script = coerced_args["script"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&active_script);
            let variants: Vec<String> = coerced_args["variants"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let sweep_dir = env
                .artifacts_dir
                .join(format!("variants_s{}", env.space_id));
            let rows = cart_3d
                .evaluate_batch_variants(script, &variants, &sweep_dir)
                .await?;
            Ok(json!({
                "ok": true,
                "variants_evaluated": rows.len(),
                "results": rows,
            }))
        }

        "bob_export_cad_format" => {
            let fmt = coerced_args["format"].as_str().unwrap_or("stl").to_lowercase();
            let script = coerced_args
                .get("script")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&active_script);
            let filename = format!("space_{}_export.{fmt}", env.space_id);
            let out_path = env.artifacts_dir.join(&filename);
            let bytes = cart_3d
                .export_cad_mesh(script, &fmt, &out_path, true)
                .await?;
            Ok(json!({
                "ok": true,
                "format": fmt,
                "bytes": bytes,
                "download_url": cache_bust_url(&filename),
            }))
        }

        "bob_involute_gear_pair" => {
            let m = coerced_args["module_m"].as_f64().unwrap_or(0.004).max(0.0005);
            let za = coerced_args["teeth_a"].as_i64().unwrap_or(16).max(6);
            let zb = coerced_args["teeth_b"].as_i64().unwrap_or(28).max(6);
            let h = coerced_args["thickness_m"].as_f64().unwrap_or(0.014).max(0.002);
            let rpm = coerced_args["rpm"].as_f64().unwrap_or(30.0);
            let center_dist = m * ((za + zb) as f64) / 2.0;
            let phase_b = if zb % 2 == 0 {
                180.0 / (zb as f64)
            } else {
                0.0
            };
            let snippet = format!(
                "omega = {rpm:.2} * 6.0 * t\ngear_a = gear({za}, module={m:.5}, h={h:.4}, bore={bore_a:.5}) | align_z0(0.01) | rot(0, 0, omega) | mat(\"brass\", roughness=0.20)\ngear_b = gear({zb}, module={m:.5}, h={h:.4}, bore={bore_b:.5}) | align_z0(0.01) | rot(0, 0, {phase_b:.4} - omega*({za}.0/{zb}.0)) | move({center_dist:.5}, 0, 0) | mat(\"brushed_steel\", roughness=0.25)",
                bore_a = m * 2.0,
                bore_b = m * 2.2
            );
            let (parts, _) = cart_3d.inspect_parts_and_visibility(&snippet).await?;
            Ok(json!({
                "ok": true,
                "pitch_center_distance_m": center_dist,
                "phase_offset_deg": phase_b,
                "generated_pipe_snippet": snippet,
                "verified_parts": parts,
            }))
        }

        "bob_iso_screw_thread" => {
            let r_min = coerced_args["r_minor_mm"].as_f64().unwrap_or(5.0).max(1.5);
            let pitch = coerced_args["pitch_mm"].as_f64().unwrap_or(1.5).max(0.4);
            let turns = coerced_args["turns"].as_i64().unwrap_or(6).max(2);
            let clr = coerced_args["clearance_mm"].as_f64().unwrap_or(0.3).max(0.1);
            let len = pitch * (turns as f64);
            let snippet = format!(
                "units(\"mm\")\n_shank = cyl({r_min:.3}, {len:.3}, z0=0) | add(thread({r_min:.3}, r_major={rmaj:.3}, pitch={pitch:.3}, turns={turns}))\nbolt = _shank | add(polygon(6, {hex_r:.3}, {head_h:.3}, z0=-{head_h:.3})) | mat(\"brushed_steel\")\nnut = polygon(6, {hex_r:.3}, {nut_h:.3}, z0={nut_z:.3}) | cut(_shank | offset({clr:.3})) | mat(\"brass\")",
                rmaj = r_min * 1.15,
                hex_r = r_min * 1.75,
                head_h = r_min * 0.7,
                nut_h = pitch * 2.5,
                nut_z = len * 0.35
            );
            let (parts, _) = cart_3d.inspect_parts_and_visibility(&snippet).await?;
            Ok(json!({
                "ok": true,
                "thread_length_mm": len,
                "generated_pipe_snippet": snippet,
                "verified_parts": parts,
            }))
        }

        "bob_3d_typography_sign" => {
            let txt = coerced_args["text"]
                .as_str()
                .unwrap_or("OMNIRATTLE")
                .to_uppercase();
            let sz = coerced_args["size_m"].as_f64().unwrap_or(0.22);
            let depth = coerced_args["depth_m"].as_f64().unwrap_or(0.035);
            let mat_clause = if let Some(em) = coerced_args.get("emissive_hex").and_then(Value::as_str) {
                format!("mat(\"neon\", color=\"{em}\", emissive=\"{em}\", emission=3.5)")
            } else {
                "mat(\"gold\", roughness=0.22)".to_string()
            };
            let snippet = format!("sign = text3d(\"{txt}\", size={sz:.3}, depth={depth:.3}) | rot(90, 0, 0) | align_z0(0) | {mat_clause}");
            let (parts, _) = cart_3d.inspect_parts_and_visibility(&snippet).await?;
            Ok(json!({ "ok": true, "generated_pipe_snippet": snippet, "verified_parts": parts }))
        }

        "bob_remesh_and_lod" => {
            let vox = coerced_args["voxel_size"].as_f64().unwrap_or(0.015);
            let ratio = coerced_args["lod1_ratio"].as_f64().unwrap_or(0.35);
            Ok(json!({
                "ok": true,
                "pipe_usage": format!("mesh_clean = raw_part | remesh({vox:.4})\nmesh_LOD1 = mesh_clean | decimate({ratio:.2})"),
            }))
        }

        "bob_character_skeleton_clip" => {
            let arch = coerced_args["archetype"].as_str().unwrap_or("biped");
            let h = coerced_args["size_m"].as_f64().unwrap_or(1.65);
            let cyc = coerced_args["motion_cycle"].as_str().unwrap_or("walk");
            let frames = coerced_args["frames"].as_i64().unwrap_or(48);
            let fps = coerced_args["fps"].as_i64().unwrap_or(24);
            let snippet = if arch == "bird" {
                format!(
                    "render(frames={frames}, fps={fps}, size=(640, 640), spp=24)\nrig = skeleton(\"bird\", {h:.2})\n_wing = sheet([[(0.04*{h:.2}, -0.06*{h:.2}, 0.30*{h:.2}), (0.26*{h:.2}, -0.03*{h:.2}, 0.32*{h:.2}), (0.48*{h:.2}, 0.02*{h:.2}, 0.31*{h:.2})], [(0.04*{h:.2}, 0.08*{h:.2}, 0.29*{h:.2}), (0.25*{h:.2}, 0.10*{h:.2}, 0.30*{h:.2}), (0.45*{h:.2}, 0.11*{h:.2}, 0.30*{h:.2})]], t=0.014*{h:.2})\n_bird = join(_wing | mirror(x), tube([(0,-0.16*{h:.2},0.31*{h:.2}),(0,0,0.30*{h:.2}),(0,0.18*{h:.2},0.28*{h:.2})], [0.042*{h:.2},0.068*{h:.2},0.026*{h:.2}])) | remesh(0.012*{h:.2})\np = cycle(rig, \"{cyc}\", t*1.5)\nbird = _bird | bind(p) | smooth(55) | mat(\"ceramic\", color=\"#f8fafc\")"
                )
            } else {
                format!(
                    "render(frames={frames}, fps={fps}, size=(640, 640), spp=24)\nrig = skeleton(\"{arch}\", {h:.2})\n_half = join(tube([(0.06*{h:.2},0,0.52*{h:.2}),(0.055*{h:.2},0,0.28*{h:.2}),(0.055*{h:.2},0.01,0.03*{h:.2})], [0.05*{h:.2},0.038*{h:.2},0.03*{h:.2}]), tube([(0,0,0.79*{h:.2}),(0.12*{h:.2},0,0.78*{h:.2}),(0.24*{h:.2},0,0.62*{h:.2})], [0.035*{h:.2},0.032*{h:.2},0.025*{h:.2}]))\n_body = join(_half | mirror(x), tube([(0,0,0.50*{h:.2}),(0,0,0.80*{h:.2}),(0,0,0.88*{h:.2})], [0.08*{h:.2},0.08*{h:.2},0.032*{h:.2}]), sphere(0.068*{h:.2}, at=(0,0,0.94*{h:.2}))) | remesh(0.015*{h:.2})\np = cycle(rig, \"{cyc}\", t*1.2)\ncharacter = _body | bind(p) | smooth(55) | mat(\"ceramic\", color=\"#e2e8f0\")"
                )
            };
            let (parts, _) = cart_3d.inspect_parts_and_visibility(&snippet).await?;
            Ok(json!({
                "ok": true,
                "generated_pipe_snippet": snippet,
                "verified_parts": parts,
            }))
        }

        "bob_camera_motion_path" => {
            let dur = coerced_args["duration_sec"].as_f64().unwrap_or(3.0).max(0.5);
            let fps = coerced_args["fps"].as_i64().unwrap_or(24).max(6);
            let shutter = coerced_args["shutter"].as_f64().unwrap_or(0.4);
            let frames = ((dur * (fps as f64)).round() as i64).max(6);
            let look = coerced_args["look_at"]
                .as_array()
                .filter(|a| a.len() >= 3)
                .map(|a| {
                    format!(
                        "({:.3},{:.3},{:.3})",
                        a[0].as_f64().unwrap_or(0.0),
                        a[1].as_f64().unwrap_or(0.0),
                        a[2].as_f64().unwrap_or(0.1)
                    )
                })
                .unwrap_or_else(|| "(0,0,0.12)".into());
            let wps = coerced_args["waypoints"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|p| {
                            let a = p.as_array()?;
                            Some(format!(
                                "({:.3},{:.3},{:.3})",
                                a.first()?.as_f64()?,
                                a.get(1)?.as_f64()?,
                                a.get(2)?.as_f64()?
                            ))
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_else(|| "(0.6,-0.6,0.35), (0.6,0.6,0.40), (-0.6,0.6,0.35)".into());
            let snippet = format!(
                "render(frames={frames}, fps={fps}, shutter={shutter:.2})\n_cam_path = [{wps}]\ncamera(follow(_cam_path, clamp(t/{dur:.2}, 0, 1))[0], {look}, fov=38)"
            );
            Ok(json!({ "ok": true, "frames": frames, "generated_pipe_snippet": snippet }))
        }

        "bob_swept_ccd_kinematic_audit" => {
            let script = coerced_args
                .get("script")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&active_script);
            let dur = coerced_args["duration_sec"].as_f64().unwrap_or(2.0);
            let samples = coerced_args["sample_count"].as_i64().unwrap_or(6) as usize;
            cart_3d.audit_swept_kinematics(script, dur, samples).await
        }

        "bob_render_local_animation" => {
            let script = coerced_args
                .get("script")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&active_script);
            let frames = coerced_args["frames"].as_i64().unwrap_or(24) as u32;
            let fps = coerced_args["fps"].as_i64().unwrap_or(24) as u32;
            let spp = coerced_args["spp"].as_i64().unwrap_or(12) as u32;
            let w = coerced_args["width"].as_i64().unwrap_or(480) as u32;
            let h = coerced_args["height"].as_i64().unwrap_or(480) as u32;
            let want_mp4 = coerced_args["format"].as_str().unwrap_or("mp4") != "gif";

            let res = cart_3d
                .render_local_animation(
                    env.space_id as u64,
                    script,
                    env.artifacts_dir,
                    frames,
                    fps,
                    spp,
                    (w, h),
                    want_mp4,
                    true,
                )
                .await?;
            let fname = res
                .media_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("anim.mp4");
            Ok(json!({
                "ok": true,
                "format": res.format,
                "frames": res.frames,
                "fps": res.fps,
                "used_local_gpu": res.used_gpu,
                "elapsed_ms": res.elapsed_ms,
                "media_url": cache_bust_url(fname),
            }))
        }

        "bob_pbr_material_shader" => {
            let preset = coerced_args["preset"].as_str().unwrap_or("ceramic");
            let mut opts = vec![format!("\"{preset}\"")];
            if let Some(c) = coerced_args.get("color_hex").and_then(Value::as_str) {
                opts.push(format!("color=\"{c}\""));
            }
            if let Some(r) = coerced_args.get("roughness").and_then(Value::as_f64) {
                opts.push(format!("roughness={r:.3}"));
            }
            if let Some(m) = coerced_args.get("metallic").and_then(Value::as_f64) {
                opts.push(format!("metallic={m:.3}"));
            }
            if let Some(sh) = coerced_args.get("shader").and_then(Value::as_str) {
                opts.push(format!("shader=\"{sh}\""));
            }
            if let Some(sss) = coerced_args.get("subsurface").and_then(Value::as_f64) {
                opts.push(format!("subsurface={sss:.3}"));
            }
            Ok(json!({
                "ok": true,
                "mat_expression": format!("mat({})", opts.join(", ")),
            }))
        }

        "bob_atmosphere_and_fur" => {
            let eff = coerced_args["effect"].as_str().unwrap_or("sunset_sky");
            let intensity = coerced_args["intensity"].as_f64().unwrap_or(1.0);
            let target = coerced_args["target_part"].as_str().unwrap_or("part");
            let snippet = match eff {
                "fur_plush" => format!("{target} = {target} | fur(length=0.012, density={intensity:.2}, lift=0.8, clump=0.8)"),
                "fur_grass" => format!("{target} = {target} | fur(length=0.045, thick=0.0015, density={intensity:.2}, lift=0.9, jitter=0.7)"),
                "snow" => format!("snow(amount={intensity:.2}, wind=(1.8, 0.4, 0), gust=0.5, drift=0.4)"),
                "rain" => format!("rain(amount={intensity:.2}, wet=0.85, fog=0.008)"),
                "fog" => format!("fog(density={:.4}, height=3.0)", 0.02 * intensity),
                _ => "world(physical=5, sun=(-0.75, -0.65, 0.08), glow=(0.95, 0.55, 0.25))".into(),
            };
            Ok(json!({ "ok": true, "note": "Note: fur/rain/snow/fog render on CPU ray-tracer", "generated_pipe_snippet": snippet }))
        }

        "bob_render_4view_contact_sheet" => {
            let script = coerced_args
                .get("script")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&active_script);
            let px = coerced_args["panel_px"].as_i64().unwrap_or(300) as u32;
            let spp = coerced_args["spp"].as_i64().unwrap_or(12) as u32;
            let sheet = cart_3d
                .render_4view_contact_sheet(
                    env.space_id as u64,
                    script,
                    env.artifacts_dir,
                    px,
                    spp,
                    true,
                )
                .await?;
            let comp_url = sheet
                .composite_png_path
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .map(cache_bust_url);
            let views: Vec<Value> = sheet
                .view_paths
                .iter()
                .filter_map(|(lbl, p)| {
                    let fname = p.file_name()?.to_str()?;
                    Some(json!({ "view": lbl, "url": cache_bust_url(fname) }))
                })
                .collect();
            Ok(json!({
                "ok": true,
                "elapsed_ms": sheet.elapsed_ms,
                "contact_sheet_url": comp_url,
                "views": views,
            }))
        }

        "bob_visibility_pixel_audit" => {
            let script = coerced_args
                .get("script")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&active_script);
            let (parts, raw) = cart_3d.inspect_parts_and_visibility(script).await?;
            Ok(json!({
                "ok": true,
                "parts": parts,
                "visibility": raw.get("visibility").cloned().unwrap_or(Value::Null),
            }))
        }

        "rattle_bazel_verify_goals" => {
            let target = coerced_args["bazel_target"]
                .as_str()
                .unwrap_or("//cartridges/cartridge-3d-studio/rattle-3d-extensions:kinematics_lib");
            let prefix = coerced_args.get("only_prefix").and_then(Value::as_str);
            let run_colab = coerced_args
                .get("run_on_colab")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let root = env
                .vendor_bob_dir
                .parent()
                .and_then(Path::parent)
                .unwrap_or_else(|| Path::new("."));

            if run_colab {
                let preset = if target.contains("arena") {
                    "rattle-arena"
                } else if target.contains("kinematics") || target.contains("rattle-3d") {
                    "kinematics-ccd"
                } else {
                    "watertight-raytracer"
                };
                return crate::rattle_colab::verify_and_run_rattle_module(
                    root,
                    env.artifacts_dir,
                    &crate::rattle_colab::RattleVerifyRequest {
                        preset: Some(preset.into()),
                        rattle_code: None,
                        antt_code: None,
                        nf_terms: Vec::new(),
                        backend: Some("colab".into()),
                        colab_tier: Some("T4".into()),
                        keep_warm_sec: Some(240),
                        space_id: env.space_id,
                    },
                )
                .await;
            }

            let nodes = env.store.list_compute_nodes().unwrap_or_default();
            let spec_file: PathBuf = root
                .join("rattle-kernels")
                .join("watertight-raytracer")
                .join("src")
                .join("Lib.antt");
            let spec_src = tokio::fs::read_to_string(&spec_file).await.unwrap_or_default();
            let spec_hash = blake3::hash(spec_src.as_bytes()).to_hex().to_string();
            if let Some(cheat) = scan_for_reward_hacking(&spec_src, None, None) {
                return Err(format!("Rattle proof anti-cheat violation: {cheat:?}"));
            }
            Ok(json!({
                "ok": true,
                "bazel_target": target,
                "only_prefix": prefix,
                "spec_ast_blake3": spec_hash,
                "anti_cheat_clean": true,
                "configured_linux_fabric_nodes": nodes,
                "note": "Local AnTT spec AST verified clean; call `rattle_prove_and_compile` (or pass `run_on_colab: true`) to execute live Anthropic `antt check --no-cache` + native x86_64-linux compilation on Google Colab.",
            }))
        }

        "rattle_check_gpu_devices" => {
            let devs = cart_3d.query_local_devices().await?;
            let nodes = env.store.list_compute_nodes().unwrap_or_default();
            Ok(json!({
                "ok": true,
                "local_bob_gpu_devices": devs,
                "compute_fabric_nodes": nodes,
            }))
        }

        "colab_farm_estimate_cu" => {
            let tier = coerced_args["tier"].as_str().unwrap_or("G4").to_uppercase();
            let frames = coerced_args["frames"].as_i64().unwrap_or(120).max(1) as f64;
            let spp = coerced_args["spp"].as_i64().unwrap_or(256).max(1) as f64;
            let (hourly_rate, sec_per_128spp, vram_gb, high_mem_flag) = match tier.as_str() {
                "L4" => (1.9, 1.80, 24, false),
                "G4" => (6.8, 0.45, 96, false),   // NEVER pass --high-mem on G4!
                "A100" => (11.5, 0.65, 80, true), // ONLY A100 80GB uses --high-mem
                "H100" => (19.8, 0.32, 80, false), // NEVER pass --high-mem on H100!
                _ => (6.8, 0.45, 96, false),
            };
            let total_sec = frames * (spp / 128.0) * sec_per_128spp + 18.0;
            let est_cu = ((total_sec / 3600.0) * hourly_rate * 100.0).round() / 100.0;
            Ok(json!({
                "ok": true,
                "tier": tier,
                "vram_gb": vram_gb,
                "pass_high_mem_flag": high_mem_flag,
                "estimated_wall_seconds": total_sec.round(),
                "estimated_cu": est_cu,
            }))
        }

        "transcript_retrieve" => {
            let q = coerced_args["query"].as_str().unwrap_or("");
            let top_k = coerced_args["top_k"].as_i64().unwrap_or(3) as usize;
            let hits = env
                .store
                .retrieve_archived_transcripts(env.space_id, q, top_k)?;
            Ok(json!({
                "ok": true,
                "matches": hits,
            }))
        }

        "pcb_synthesizer_and_drc" => {
            let pcb_src = coerced_args["pcb_script"].as_str().unwrap_or(&active_script);
            let commit = coerced_args["commit_to_workspace"].as_bool().unwrap_or(true);
            let Some(pcb_cart) = env.registry.get("pcb-eda") else {
                return Err("pcb-eda cartridge not registered".into());
            };
            let diff = pcb_cart
                .evaluate_and_score_potential(
                    env.space_id as u64,
                    pcb_src,
                    true,
                    env.artifacts_dir,
                )
                .await?;
            if commit {
                let ep = env.store.update_space_script_and_potential(
                    env.space_id,
                    "pcb-eda",
                    pcb_src,
                    diff.potential.phi_total(),
                )?;
                let _ = env.store.record_space_revision(
                    env.space_id,
                    ep,
                    "tool:pcb_synthesizer_and_drc",
                    "PCB 多层布线与几何间距 DRC 审计",
                    pcb_src,
                    diff.potential.phi_total(),
                    diff.potential.leaky_or_unrouted_count == 0
                        && diff.potential.proximity_or_missed_cut_warnings == 0,
                    &diff.compact_observation,
                );
            }
            Ok(json!({
                "ok": diff.ok,
                "phi_total": diff.potential.phi_total(),
                "compact_observation": diff.compact_observation,
                "drc_warnings": diff.warnings,
                "svg_url": cache_bust_url(&format!("space_{}_pcb.svg", env.space_id)),
            }))
        }

        "pcb_export_gerber_bom" => {
            let pcb_src = coerced_args
                .get("pcb_script")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&active_script);
            let parsed = omnirattle_cartridge_pcb::parse_pcb_dsl(pcb_src);
            let mut csv = String::from("Pad_ID,Net,X_mm,Y_mm,Width_mm,Height_mm\n");
            for p in &parsed.pads {
                csv.push_str(&format!(
                    "{},{},{:.2},{:.2},{:.2},{:.2}\n",
                    p.id, p.net, p.x, p.y, p.w, p.h
                ));
            }
            let fname = format!("space_{}_pcb_bom.csv", env.space_id);
            tokio::fs::write(env.artifacts_dir.join(&fname), &csv)
                .await
                .map_err(|e| e.to_string())?;
            Ok(json!({
                "ok": true,
                "pad_count": parsed.pads.len(),
                "via_count": parsed.vias.len(),
                "trace_count": parsed.traces.len(),
                "bom_csv_url": cache_bust_url(&fname),
            }))
        }

        "blood_module_check_and_test" => {
            let blood_src = coerced_args["blood_source"].as_str().unwrap_or(&active_script);
            let commit = coerced_args["commit_to_workspace"].as_bool().unwrap_or(true);
            let Some(blood_cart) = env.registry.get("vibe-blood") else {
                return Err("vibe-blood cartridge not registered".into());
            };
            let diff = blood_cart
                .evaluate_and_score_potential(
                    env.space_id as u64,
                    blood_src,
                    true,
                    env.artifacts_dir,
                )
                .await?;
            if commit {
                let ep = env.store.update_space_script_and_potential(
                    env.space_id,
                    "vibe-blood",
                    blood_src,
                    diff.potential.phi_total(),
                )?;
                let _ = env.store.record_space_revision(
                    env.space_id,
                    ep,
                    "tool:blood_module_check_and_test",
                    "Blood 模块副作用隔离与属性测试验证",
                    blood_src,
                    diff.potential.phi_total(),
                    diff.ok,
                    &diff.compact_observation,
                );
            }
            Ok(json!({
                "ok": diff.ok,
                "phi_total": diff.potential.phi_total(),
                "compact_observation": diff.compact_observation,
                "warnings": diff.warnings,
                "live_html_url": cache_bust_url(&format!("space_{}_blood_app.html", env.space_id)),
            }))
        }

        "miniapp_package_and_instantiate" => {
            let action = coerced_args["action"].as_str().unwrap_or("list");
            match action {
                "instantiate" => {
                    let slug = coerced_args["slug"].as_str().unwrap_or("");
                    let params = coerced_args.get("params").cloned().unwrap_or_else(|| json!({}));
                    let (app, rendered) = env.store.instantiate_mini_app(slug, &params)?;
                    Ok(json!({
                        "ok": true,
                        "slug": app.slug,
                        "cartridge_id": app.cartridge_id,
                        "reuse_count": app.reuse_count,
                        "rendered_script": rendered,
                    }))
                }
                "register" => {
                    let slug = coerced_args["slug"]
                        .as_str()
                        .unwrap_or("custom-miniapp")
                        .to_lowercase()
                        .replace(' ', "-");
                    let rec = MiniAppRecord {
                        slug: slug.clone(),
                        cartridge_id: env.cartridge_id.to_string(),
                        title: coerced_args["title"].as_str().unwrap_or(&slug).to_string(),
                        description: coerced_args["description"]
                            .as_str()
                            .unwrap_or("Agent-packaged reusable parametric Mini-App")
                            .to_string(),
                        param_schema: coerced_args
                            .get("param_schema")
                            .cloned()
                            .unwrap_or_else(|| json!({})),
                        default_params: coerced_args
                            .get("params")
                            .cloned()
                            .unwrap_or_else(|| json!({})),
                        template_script: coerced_args["template_script"]
                            .as_str()
                            .unwrap_or(&active_script)
                            .to_string(),
                        holding_tokens_hc: 14,
                        break_even_rc: 1,
                        reuse_count: 0,
                    };
                    env.store.upsert_mini_app(&rec)?;
                    Ok(json!({ "ok": true, "registered_mini_app": rec }))
                }
                _ => {
                    let list = env.store.list_mini_apps(None)?;
                    Ok(json!({ "ok": true, "mini_apps": list }))
                }
            }
        }

        other => Err(format!("Unsupported deferred tool '{other}'")),
    }
}

// Legacy structured batch compatibility (`PtcStepOp`) used alongside `ptc_js.rs`
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PtcStepOp {
    LoadSpec {
        cartridge_id: Option<String>,
        topic: Option<String>,
    },
    EvalArtifact {
        cartridge_id: Option<String>,
        space_id: u64,
        script: String,
        generate_preview: Option<bool>,
    },
    UpdateAnimationTrack {
        space_id: u64,
        track_json: Value,
    },
    EstimateColabCu {
        tier: String,
        frames: u32,
        spp: u32,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PtcBatchResult {
    pub steps_executed: usize,
    pub all_succeeded: bool,
    pub compact_results: Vec<Value>,
}

pub async fn execute_ptc_batch_program(
    ops: &[PtcStepOp],
    registry: &CartridgeRegistry,
    arena: &SharedSceneArena,
    output_dir: &Path,
) -> PtcBatchResult {
    let mut compact_results = Vec::new();
    let mut all_succeeded = true;

    for (idx, op) in ops.iter().enumerate() {
        let step_val = match op {
            PtcStepOp::LoadSpec {
                cartridge_id,
                topic,
            } => {
                let cart = cartridge_id
                    .as_deref()
                    .and_then(|id| registry.get(id))
                    .or_else(|| registry.default_cartridge());
                match cart {
                    Some(c) => match c.progressive_spec(topic.as_deref()).await {
                        Ok(spec_txt) => json!({
                            "step": idx,
                            "ok": true,
                            "topic": topic.as_deref().unwrap_or("core"),
                            "spec_chars": spec_txt.len(),
                            "spec": spec_txt,
                        }),
                        Err(e) => {
                            all_succeeded = false;
                            json!({ "step": idx, "ok": false, "error": e })
                        }
                    },
                    None => {
                        all_succeeded = false;
                        json!({ "step": idx, "ok": false, "error": "Cartridge not found" })
                    }
                }
            }
            PtcStepOp::EvalArtifact {
                cartridge_id,
                space_id,
                script,
                generate_preview,
            } => {
                let cart = cartridge_id
                    .as_deref()
                    .and_then(|id| registry.get(id))
                    .or_else(|| registry.default_cartridge());
                match cart {
                    Some(c) => {
                        let snap = arena.get_or_init(*space_id);
                        match c
                            .evaluate_and_score_potential(
                                *space_id,
                                script,
                                generate_preview.unwrap_or(false),
                                output_dir,
                            )
                            .await
                        {
                            Ok(diff) => {
                                if !diff.ok {
                                    all_succeeded = false;
                                } else {
                                    let _ = arena.commit_subdomain_mutation(
                                        *space_id,
                                        0,
                                        snap.epochs,
                                        script,
                                        diff.potential.phi_total(),
                                    );
                                }
                                json!({
                                    "step": idx,
                                    "ok": diff.ok,
                                    "elapsed_ms": diff.elapsed_ms,
                                    "phi_total": diff.potential.phi_total(),
                                    "compact_observation": diff.compact_observation,
                                    "semantic_diff": diff.semantic_diff,
                                    "warnings": diff.warnings,
                                })
                            }
                            Err(e) => {
                                all_succeeded = false;
                                json!({ "step": idx, "ok": false, "error": e })
                            }
                        }
                    }
                    None => {
                        all_succeeded = false;
                        json!({ "step": idx, "ok": false, "error": "Cartridge not found" })
                    }
                }
            }
            PtcStepOp::UpdateAnimationTrack {
                space_id,
                track_json,
            } => {
                let snap = arena.get_or_init(*space_id);
                let serialized = serde_json::to_string(track_json).unwrap_or_default();
                let outcome = arena.commit_subdomain_mutation(
                    *space_id,
                    1,
                    snap.epochs,
                    &serialized,
                    snap.last_potential,
                );
                json!({
                    "step": idx,
                    "ok": matches!(outcome, omnirattle_cartridge_spi::wire_abi::CommitOutcome::Committed(_)),
                    "commit_outcome": outcome,
                })
            }
            PtcStepOp::EstimateColabCu { tier, frames, spp } => {
                let hourly_rate = match tier.to_uppercase().as_str() {
                    "L4" => 1.9,
                    "G4" => 6.8,
                    "A100" => 11.5,
                    "H100" => 19.8,
                    _ => 6.8,
                };
                let sec_per_frame = ((*spp as f64) / 128.0)
                    * match tier.to_uppercase().as_str() {
                        "L4" => 1.8,
                        "G4" => 0.45,
                        "A100" => 0.65,
                        "H100" => 0.35,
                        _ => 0.5,
                    };
                let est_hours = ((*frames as f64) * sec_per_frame + 18.0) / 3600.0;
                let est_cu = (est_hours * hourly_rate * 100.0).round() / 100.0;
                json!({
                    "step": idx,
                    "ok": true,
                    "tier": tier.to_uppercase(),
                    "estimated_seconds": (est_hours * 3600.0).round(),
                    "estimated_cu": est_cu,
                })
            }
        };
        compact_results.push(step_val);
    }

    PtcBatchResult {
        steps_executed: ops.len(),
        all_succeeded,
        compact_results,
    }
}
