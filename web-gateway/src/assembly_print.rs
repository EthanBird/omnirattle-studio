//! Fine-Grained Multi-Target Project Management, Assembly Part Decomposition,
//! Real-Time Exploded-View Engineering Manifest, DFAM / 3D-Printing Printability Audit,
//! Multi-Plate 256×256×256 mm Bambu Lab P2S Nesting, Pure-Rust `.3mf` Builder/Inspector,
//! and External Professional Slicer CLI Bridge (`Bambu Studio` / `OrcaSlicer`).

use crate::workspace_sandbox::{resolve_jailed_path, space_workspace_dir};
use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec;
use omnirattle_cartridge_3d::{BobPartReport, Cartridge3dStudio, normalize_bob_pipe_precedence};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

// =================================================================================================
// 1. Assembly Manifest, Part Classification & Semantic Exploded-View Vectors
// =================================================================================================

/// Manufacturing classification of a part inside a 3D engineering assembly.
/// Prevents dumping wooden workbenches or bought NEMA17 stepper motors onto the 3D printer bed!
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManufacturingPartRole {
    /// Custom 3D-printed structural/functional part (PETG / PLA / ASA / ABS / PA-CF / TPU).
    Printable,
    /// Commercial Off-The-Shelf bought hardware (NEMA17 motors, M3/M4 bolts, bearings, PCBs, wires, soldering tips).
    CotsHardware,
    /// Scene backdrop / workbench / silicone mat / fixture surface not meant for printing.
    Environment,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssemblyPartEntry {
    pub name: String,
    pub subsystem: String,
    pub role: ManufacturingPartRole,
    pub material: String,
    pub color_hex: String,
    pub recommended_filament: String,
    pub dimensions_mm: [f64; 3],
    pub volume_cm3: f64,
    pub faces: u64,
    pub watertight: bool,
    /// Unit disassembly direction `[dx, dy, dz]` in Bob Z-up coordinates (`[x, y, z]`).
    pub explode_dir: [f64; 3],
    /// Recommended disassembly offset distance in metres at 100% explosion (`explodeFactor = 1.0`).
    pub explode_distance_m: f64,
    /// Staged disassembly order (`0` = anchored base/datum, `1` = core sub-assemblies, `2` = actuators/links, `3` = outer fasteners/covers).
    pub explode_stage: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standalone_pipe_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standalone_stl_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssemblyManifest {
    pub space_id: i64,
    pub active_target: String,
    pub default_explode_scale: f64,
    pub parts: Vec<AssemblyPartEntry>,
    pub deliverables: Vec<WorkspaceDeliverableTarget>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceDeliverableTarget {
    pub path: String,
    pub label: String,
    pub kind: String, // "main_assembly" | "part_pipe" | "part_stl" | "print_plate_3mf" | "sliced_gcode_3mf"
    pub size_bytes: u64,
}

/// Extracts per-part hex colors (`color="#ea580c"`) from `scene.pipe` so `.3mf` build plates
/// and interactive UI part badges reflect actual designed filament colors!
pub fn extract_part_colors_from_pipe(script: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut current_lhs: Option<String> = None;

    for raw_line in script.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        // Detect top-level part assignment `part_name = ...`
        if !raw_line.starts_with(' ') && !raw_line.starts_with('\t') && !line.starts_with('|') {
            if let Some((lhs, _)) = line.split_once('=') {
                let candidate = lhs.trim();
                if !candidate.is_empty()
                    && !candidate.starts_with('_')
                    && !candidate.starts_with("def ")
                    && candidate
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    current_lhs = Some(candidate.to_string());
                }
            }
        }
        if let Some(ref part_name) = current_lhs
            && let Some(c_idx) = line.find("color=")
        {
            let rest = &line[c_idx + 6..].trim_start();
            if let Some(stripped) = rest.strip_prefix('"').or_else(|| rest.strip_prefix('\''))
                && let Some(end_q) = stripped.find(['"', '\''])
            {
                let hex = stripped[..end_q].trim();
                if hex.starts_with('#') && (hex.len() == 7 || hex.len() == 4) {
                    map.insert(part_name.clone(), hex.to_lowercase());
                }
            }
        }
    }
    map
}

pub fn infer_part_role_and_filament(
    part: &BobPartReport,
    dims_mm: [f64; 3],
) -> (ManufacturingPartRole, &'static str) {
    let low = part.name.to_ascii_lowercase();
    let mat = part.material.to_ascii_lowercase();

    // 1. Environment / workbench / silicone mat
    let max_xy = dims_mm[0].max(dims_mm[1]);
    if low.contains("workbench")
        || low.contains("table")
        || low.contains("floor")
        || low.contains("ground")
        || low.contains("room")
        || low.contains("esd_mat")
        || (max_xy > 320.0 && dims_mm[2] < 45.0 && (mat.contains("wood") || mat.contains("walnut") || mat.contains("rubber") || mat.contains("marble")))
    {
        return (ManufacturingPartRole::Environment, "N/A");
    }

    // 2. COTS (Commercial Off-The-Shelf) standard hardware / electronics / fasteners / cables
    let cots_keywords = [
        "nema",
        "stator",
        "motor",
        "bolt",
        "screw",
        "nut",
        "washer",
        "bearing",
        "axle",
        "leadscrew",
        "guide_rod",
        "wrist_pin",
        "pcb_",
        "target_pcb",
        "mcu",
        "usbc",
        "cap_1",
        "cap_2",
        "oled",
        "gx12",
        "heater_barrel",
        "hot_tip",
        "heatsink",
        "collet_nut",
        "solder_active",
        "solder_spool_wire",
        "solder_windings",
        "solder_guide_nozzle",
        "heater_cable",
        "bowden_tube",
        "brass_fittings",
        "brass_pinion",
        "brass_wool",
        "metal_tin",
        "amber_resin",
        "carbon_filter",
        "tweezers",
        "sucker_",
        "led_worklight",
    ];
    if cots_keywords.iter().any(|kw| low.contains(kw)) {
        return (ManufacturingPartRole::CotsHardware, "COTS");
    }

    if matches!(
        mat.as_str(),
        "chrome" | "steel" | "brushed_steel" | "brass" | "gold" | "copper" | "glass"
    ) && !low.contains("gear")
        && !low.contains("bracket")
        && !low.contains("housing")
        && !low.contains("collar")
        && !low.contains("hub")
    {
        return (ManufacturingPartRole::CotsHardware, "COTS");
    }

    // 3. Printable custom 3D parts -> recommend optimal engineering filament for Bambu Lab P2S
    let filament = if mat.contains("rubber") || low.contains("grip") || low.contains("damper") || low.contains("foot") {
        "TPU 95A"
    } else if low.contains("gear")
        || low.contains("arm_")
        || low.contains("yoke")
        || low.contains("link")
        || low.contains("vice_")
        || low.contains("jaw")
        || low.contains("extruder")
        || low.contains("nozzle_bracket")
        || low.contains("collar")
        || low.contains("hub")
    {
        if low.contains("hot") || low.contains("nozzle_bracket") || low.contains("collar") {
            "ASA / ABS" // High heat deflection near soldering end-effector (P2S enclosed chamber!)
        } else {
            "PETG"
        }
    } else {
        "PETG / PLA"
    };

    (ManufacturingPartRole::Printable, filament)
}

pub fn infer_subsystem_group(name: &str, role: ManufacturingPartRole) -> String {
    let low = name.to_ascii_lowercase();
    if role == ManufacturingPartRole::Environment {
        return "00 · 工作台与环境基准".into();
    }
    if low.starts_with("j1_") || low.starts_with("arm_base") || low.starts_with("base_") {
        "01 · J1 底座与回转驱动总成".into()
    } else if low.starts_with("j2_") || low.contains("upper_link") || low.contains("upper_arm") {
        "02 · J2 肩关节与大臂桁架".into()
    } else if low.starts_with("j3_") || low.contains("forearm") || low.starts_with("extruder_") {
        "03 · J3 肘关节、小臂与送锡机".into()
    } else if low.starts_with("j4_")
        || low.starts_with("j5_")
        || low.starts_with("t12_")
        || low.starts_with("solder_")
        || low.starts_with("tool_led")
    {
        "04 · J4/J5 腕部与 T12 焊接头".into()
    } else if low.starts_with("vice_") || low.contains("pcb") {
        "05 · 双轨夹具与目标电路板".into()
    } else if low.starts_with("ctrl_")
        || low.starts_with("spool_")
        || low.starts_with("fume_")
        || low.starts_with("cleaner_")
        || low.starts_with("flux_")
        || low.starts_with("sucker_")
        || low.contains("tweezers")
    {
        "06 · 温控台与外围辅助工装".into()
    } else {
        "01 · 主体结构组件".into()
    }
}

/// Computes smart, collision-free engineering disassembly vectors `[dx, dy, dz]` (Bob Z-up)
/// and staged disassembly order (`0..3`) for real-time exploded-view visualization!
pub fn synthesize_assembly_manifest(
    workspace_root: &Path,
    space_id: i64,
    script: &str,
    parts: &[BobPartReport],
) -> AssemblyManifest {
    let ws_dir = space_workspace_dir(workspace_root, space_id);
    let manifest_path = ws_dir.join("assembly_manifest.json");
    let existing: Option<AssemblyManifest> = std::fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());
    let existing_by_name: HashMap<String, AssemblyPartEntry> = existing
        .as_ref()
        .map(|m| {
            m.parts
                .iter()
                .map(|p| (p.name.clone(), p.clone()))
                .collect()
        })
        .unwrap_or_default();

    let color_map = extract_part_colors_from_pipe(script);

    // Compute core mechanical centroid (excluding large environment slabs)
    let mut core_sum = [0.0f64; 3];
    let mut core_cnt = 0usize;
    let mut max_span = 0.12f64;
    for p in parts {
        let dims_mm = [
            (p.bbox_max[0] - p.bbox_min[0]).abs() * 1000.0,
            (p.bbox_max[1] - p.bbox_min[1]).abs() * 1000.0,
            (p.bbox_max[2] - p.bbox_min[2]).abs() * 1000.0,
        ];
        let (role, _) = infer_part_role_and_filament(p, dims_mm);
        if role != ManufacturingPartRole::Environment {
            for k in 0..3 {
                core_sum[k] += 0.5 * (p.bbox_min[k] + p.bbox_max[k]);
                max_span = max_span.max((p.bbox_max[k] - p.bbox_min[k]).abs());
            }
            core_cnt += 1;
        }
    }
    let core_center = if core_cnt > 0 {
        [
            core_sum[0] / (core_cnt as f64),
            core_sum[1] / (core_cnt as f64),
            core_sum[2] / (core_cnt as f64),
        ]
    } else {
        [0.0, 0.0, 0.08]
    };

    let mut entries = Vec::with_capacity(parts.len());
    for p in parts {
        let dims_mm = [
            ((p.bbox_max[0] - p.bbox_min[0]).abs() * 1000.0 * 100.0).round() / 100.0,
            ((p.bbox_max[1] - p.bbox_min[1]).abs() * 1000.0 * 100.0).round() / 100.0,
            ((p.bbox_max[2] - p.bbox_min[2]).abs() * 1000.0 * 100.0).round() / 100.0,
        ];
        let vol_cm3 = (p.volume * 1_000_000.0 * 1000.0).round() / 1000.0;
        let (default_role, default_fil) = infer_part_role_and_filament(p, dims_mm);
        let default_sub = infer_subsystem_group(&p.name, default_role);
        let color_hex = color_map.get(&p.name).cloned().unwrap_or_else(|| {
            match p.material.as_str() {
                "brass" | "gold" => "#d4af37".into(),
                "chrome" | "brushed_steel" | "aluminum" => "#cbd5e1".into(),
                "walnut" | "wood" => "#6b4423".into(),
                "rubber" => "#1e4d7b".into(),
                _ => "#94a3b8".into(),
            }
        });

        let cx = 0.5 * (p.bbox_min[0] + p.bbox_max[0]);
        let cy = 0.5 * (p.bbox_min[1] + p.bbox_max[1]);
        let cz = 0.5 * (p.bbox_min[2] + p.bbox_max[2]);
        let low = p.name.to_ascii_lowercase();

        let (default_dir, default_dist, default_stage) = if default_role == ManufacturingPartRole::Environment {
            ([0.0, 0.0, -1.0], 0.035, 0u8)
        } else if low.contains("bolt") || low.contains("cap") || low.contains("estop") {
            ([0.0, 0.0, 1.0], (max_span * 0.65).clamp(0.06, 0.22), 3u8)
        } else if low.contains("axle") || low.contains("pin") || low.contains("handwheel") {
            // Pull horizontal pins/axles axially along Y or X
            let axial: [f64; 3] = if dims_mm[1] >= dims_mm[0] && dims_mm[1] >= dims_mm[2] {
                [0.0, if cy >= core_center[1] { 1.0 } else { -1.0 }, 0.15]
            } else if dims_mm[0] >= dims_mm[2] {
                [if cx >= core_center[0] { 1.0 } else { -1.0 }, 0.0, 0.15]
            } else {
                [0.0, 0.0, 1.0]
            };
            let len = (axial[0] * axial[0] + axial[1] * axial[1] + axial[2] * axial[2]).sqrt().max(1e-6);
            (
                [axial[0] / len, axial[1] / len, axial[2] / len],
                (max_span * 0.72).clamp(0.07, 0.24),
                3u8,
            )
        } else {
            let mut vx = cx - core_center[0];
            let mut vy = cy - core_center[1];
            let mut vz = (cz - core_center[2]).max(0.02) + 0.045;
            if vx.abs() < 1e-3 && vy.abs() < 1e-3 {
                vz = 1.0;
            }
            let norm = (vx * vx + vy * vy + vz * vz).sqrt().max(1e-6);
            vx /= norm;
            vy /= norm;
            vz /= norm;
            let stage = if default_role == ManufacturingPartRole::CotsHardware {
                2u8
            } else {
                1u8
            };
            let radial_dist = ((cx - core_center[0]).hypot(cy - core_center[1]) * 0.75 + max_span * 0.55)
                .clamp(0.055, 0.28);
            ([vx, vy, vz], radial_dist, stage)
        };

        let pipe_rel = format!("parts/{}.pipe", p.name);
        let stl_rel = format!("parts/{}.stl", p.name);
        let has_pipe = ws_dir.join(&pipe_rel).exists();
        let has_stl = ws_dir.join(&stl_rel).exists();

        if let Some(prev) = existing_by_name.get(&p.name) {
            entries.push(AssemblyPartEntry {
                name: p.name.clone(),
                subsystem: prev.subsystem.clone(),
                role: prev.role,
                material: p.material.clone(),
                color_hex,
                recommended_filament: prev.recommended_filament.clone(),
                dimensions_mm: dims_mm,
                volume_cm3: vol_cm3,
                faces: p.faces,
                watertight: p.watertight,
                explode_dir: prev.explode_dir,
                explode_distance_m: prev.explode_distance_m,
                explode_stage: prev.explode_stage,
                standalone_pipe_path: has_pipe.then_some(pipe_rel),
                standalone_stl_path: has_stl.then_some(stl_rel),
            });
        } else {
            entries.push(AssemblyPartEntry {
                name: p.name.clone(),
                subsystem: default_sub,
                role: default_role,
                material: p.material.clone(),
                color_hex,
                recommended_filament: default_fil.to_string(),
                dimensions_mm: dims_mm,
                volume_cm3: vol_cm3,
                faces: p.faces,
                watertight: p.watertight,
                explode_dir: [
                    (default_dir[0] * 1000.0).round() / 1000.0,
                    (default_dir[1] * 1000.0).round() / 1000.0,
                    (default_dir[2] * 1000.0).round() / 1000.0,
                ],
                explode_distance_m: (default_dist * 1000.0).round() / 1000.0,
                explode_stage: default_stage,
                standalone_pipe_path: has_pipe.then_some(pipe_rel),
                standalone_stl_path: has_stl.then_some(stl_rel),
            });
        }
    }

    let deliverables = discover_workspace_deliverables(&ws_dir);
    AssemblyManifest {
        space_id,
        active_target: existing
            .map(|e| e.active_target)
            .unwrap_or_else(|| "scene.pipe".into()),
        default_explode_scale: 1.0,
        parts: entries,
        deliverables,
    }
}

pub fn discover_workspace_deliverables(ws_dir: &Path) -> Vec<WorkspaceDeliverableTarget> {
    let mut out = Vec::new();
    let main_pipe = ws_dir.join("scene.pipe");
    if let Ok(m) = std::fs::metadata(&main_pipe) {
        out.push(WorkspaceDeliverableTarget {
            path: "scene.pipe".into(),
            label: "总装主场景 (scene.pipe)".into(),
            kind: "main_assembly".into(),
            size_bytes: m.len(),
        });
    }
    for sub in ["parts", "plates", "subassemblies"] {
        let dir = ws_dir.join(sub);
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut items: Vec<_> = rd.flatten().collect();
        items.sort_by_key(|e| e.file_name());
        for ent in items {
            let Ok(meta) = ent.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let fname = ent.file_name().to_string_lossy().to_string();
            let rel = format!("{sub}/{fname}");
            let low = fname.to_ascii_lowercase();
            let kind = if low.ends_with(".gcode.3mf") {
                "sliced_gcode_3mf"
            } else if low.ends_with(".3mf") {
                "print_plate_3mf"
            } else if low.ends_with(".pipe") {
                "part_pipe"
            } else if low.ends_with(".stl") {
                "part_stl"
            } else {
                continue;
            };
            out.push(WorkspaceDeliverableTarget {
                path: rel,
                label: fname,
                kind: kind.into(),
                size_bytes: meta.len(),
            });
        }
    }
    out
}

// =================================================================================================
// 2. Standalone Per-Part `.pipe` & Oriented Millimetre `.stl` Extraction + Decoupled Target Eval
// =================================================================================================

#[derive(Debug, Clone, Copy)]
pub struct Tri3D {
    pub n: [f32; 3],
    pub v: [[f32; 3]; 3],
}

pub fn parse_binary_or_ascii_stl(bytes: &[u8]) -> Result<Vec<Tri3D>, String> {
    if bytes.len() >= 84 {
        let tri_count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        let expected_len = 84usize.saturating_add(tri_count.saturating_mul(50));
        if tri_count > 0 && expected_len <= bytes.len() && !bytes.starts_with(b"solid ") {
            return parse_binary_stl_body(bytes, tri_count);
        }
        // Note: some binary STLs start with "solid " in their 80-byte header; check exact length match!
        if tri_count > 0 && expected_len == bytes.len() {
            return parse_binary_stl_body(bytes, tri_count);
        }
    }

    // Fallback ASCII STL parser
    let text = std::str::from_utf8(bytes).map_err(|_| "Invalid binary/UTF-8 STL container")?;
    let mut tris = Vec::new();
    let mut cur_verts: Vec<[f32; 3]> = Vec::with_capacity(3);
    let mut cur_n = [0.0f32, 0.0, 1.0];
    for line in text.lines() {
        let tr = line.trim();
        if let Some(rest) = tr.strip_prefix("facet normal ") {
            let mut nums = rest.split_whitespace().filter_map(|s| s.parse::<f32>().ok());
            cur_n = [
                nums.next().unwrap_or(0.0),
                nums.next().unwrap_or(0.0),
                nums.next().unwrap_or(1.0),
            ];
            cur_verts.clear();
        } else if let Some(rest) = tr.strip_prefix("vertex ") {
            let mut nums = rest.split_whitespace().filter_map(|s| s.parse::<f32>().ok());
            if let (Some(x), Some(y), Some(z)) = (nums.next(), nums.next(), nums.next()) {
                cur_verts.push([x, y, z]);
                if cur_verts.len() == 3 {
                    tris.push(Tri3D {
                        n: cur_n,
                        v: [cur_verts[0], cur_verts[1], cur_verts[2]],
                    });
                    cur_verts.clear();
                }
            }
        }
    }
    if tris.is_empty() {
        return Err("STL contains zero triangles".into());
    }
    Ok(tris)
}

fn parse_binary_stl_body(bytes: &[u8], tri_count: usize) -> Result<Vec<Tri3D>, String> {
    let mut tris = Vec::with_capacity(tri_count);
    let mut off = 84usize;
    let rd_f32 = |b: &[u8], o: usize| -> f32 {
        f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
    };
    for _ in 0..tri_count {
        if off + 50 > bytes.len() {
            break;
        }
        let n = [rd_f32(bytes, off), rd_f32(bytes, off + 4), rd_f32(bytes, off + 8)];
        let v0 = [rd_f32(bytes, off + 12), rd_f32(bytes, off + 16), rd_f32(bytes, off + 20)];
        let v1 = [rd_f32(bytes, off + 24), rd_f32(bytes, off + 28), rd_f32(bytes, off + 32)];
        let v2 = [rd_f32(bytes, off + 36), rd_f32(bytes, off + 40), rd_f32(bytes, off + 44)];
        tris.push(Tri3D { n, v: [v0, v1, v2] });
        off += 50;
    }
    Ok(tris)
}

pub fn write_binary_stl(tris: &[Tri3D], header_label: &str) -> Vec<u8> {
    let mut buf = Vec::with_capacity(84 + tris.len() * 50);
    let mut hdr = [0u8; 80];
    let hb = header_label.as_bytes();
    let copy_len = hb.len().min(79);
    hdr[..copy_len].copy_from_slice(&hb[..copy_len]);
    buf.extend_from_slice(&hdr);
    buf.extend_from_slice(&(tris.len() as u32).to_le_bytes());
    for t in tris {
        for &f in &t.n {
            buf.extend_from_slice(&f.to_le_bytes());
        }
        for vert in &t.v {
            for &f in vert {
                buf.extend_from_slice(&f.to_le_bytes());
            }
        }
        buf.extend_from_slice(&0u16.to_le_bytes());
    }
    buf
}

fn compute_tri_normal_and_area(v: &[[f32; 3]; 3]) -> ([f32; 3], f64) {
    let ax = (v[1][0] - v[0][0]) as f64;
    let ay = (v[1][1] - v[0][1]) as f64;
    let az = (v[1][2] - v[0][2]) as f64;
    let bx = (v[2][0] - v[0][0]) as f64;
    let by = (v[2][1] - v[0][1]) as f64;
    let bz = (v[2][2] - v[0][2]) as f64;
    let cx = ay * bz - az * by;
    let cy = az * bx - ax * bz;
    let cz = ax * by - ay * bx;
    let len = (cx * cx + cy * cy + cz * cz).sqrt();
    if len < 1e-12 {
        ([0.0, 0.0, 1.0], 0.0)
    } else {
        ([(cx / len) as f32, (cy / len) as f32, (cz / len) as f32], 0.5 * len)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrientedPartMeshStats {
    pub orientation_label: String,
    pub size_mm: [f64; 3],
    pub total_area_mm2: f64,
    pub bed_contact_area_mm2: f64,
    pub overhang_area_pct: f64,
}

/// Scales a Bob mesh from metres to millimetres (`× 1000.0`), tests the 6 orthogonal axis orientations
/// (`+Z`, `-Z`, `+X`, `-X`, `+Y`, `-Y` pointing up), picks the orientation that maximizes flat bed contact
/// while minimizing steep overhangs (`> 45°` from vertical) and height, centers `(X, Y)` at `(0, 0)`,
/// and seats `min_Z` flush at `Z = 0.0 mm`!
pub fn auto_orient_and_seat_mesh_mm(raw_meters_tris: &[Tri3D], auto_orient: bool) -> (Vec<Tri3D>, OrientedPartMeshStats) {
    type RotFn = fn([f32; 3]) -> [f32; 3];
    let candidates: &[(&str, RotFn)] = if auto_orient {
        &[
            ("Z+ (原始朝向)", |p| [p[0], p[1], p[2]]),
            ("Z- (底面翻转 180°)", |p| [p[0], -p[1], -p[2]]),
            ("X+ (侧躺 +90°Y)", |p| [-p[2], p[1], p[0]]),
            ("X- (侧躺 -90°Y)", |p| [p[2], p[1], -p[0]]),
            ("Y+ (前倾 -90°X)", |p| [p[0], p[2], -p[1]]),
            ("Y- (后仰 +90°X)", |p| [p[0], -p[2], p[1]]),
        ]
    } else {
        &[("Z+ (原始朝向)", |p| [p[0], p[1], p[2]])]
    };

    let mut best_score = f64::INFINITY;
    let mut best_tris = Vec::new();
    let mut best_stats = OrientedPartMeshStats {
        orientation_label: "Z+".into(),
        size_mm: [0.0; 3],
        total_area_mm2: 0.0,
        bed_contact_area_mm2: 0.0,
        overhang_area_pct: 0.0,
    };

    for &(label, rot_fn) in candidates {
        let mut min_v = [f32::INFINITY; 3];
        let mut max_v = [f32::NEG_INFINITY; 3];
        let mut transformed: Vec<[[f32; 3]; 3]> = Vec::with_capacity(raw_meters_tris.len());

        for t in raw_meters_tris {
            let mut tv = [[0.0f32; 3]; 3];
            for k in 0..3 {
                let r = rot_fn([t.v[k][0] * 1000.0, t.v[k][1] * 1000.0, t.v[k][2] * 1000.0]);
                tv[k] = r;
                for a in 0..3 {
                    min_v[a] = min_v[a].min(r[a]);
                    max_v[a] = max_v[a].max(r[a]);
                }
            }
            transformed.push(tv);
        }

        if !min_v[0].is_finite() {
            continue;
        }
        let cx = 0.5 * (min_v[0] + max_v[0]);
        let cy = 0.5 * (min_v[1] + max_v[1]);
        let z0 = min_v[2];
        let sx = (max_v[0] - min_v[0]).max(0.01) as f64;
        let sy = (max_v[1] - min_v[1]).max(0.01) as f64;
        let sz = (max_v[2] - min_v[2]).max(0.01) as f64;

        let mut total_area = 0.0f64;
        let mut contact_area = 0.0f64;
        let mut overhang_area = 0.0f64;
        let mut built_tris = Vec::with_capacity(transformed.len());

        for mut tv in transformed {
            for vert in &mut tv {
                vert[0] -= cx;
                vert[1] -= cy;
                vert[2] -= z0;
            }
            let (n, area) = compute_tri_normal_and_area(&tv);
            total_area += area;
            let max_vert_z = tv[0][2].max(tv[1][2]).max(tv[2][2]);
            if max_vert_z <= 0.18 && n[2] < -0.85 {
                contact_area += area;
            } else if max_vert_z > 0.45 && n[2] < -0.707 {
                // Downward-facing overhang steeper than 45 degrees above bed!
                overhang_area += area;
            }
            built_tris.push(Tri3D { n, v: tv });
        }

        let total_safe = total_area.max(1e-6);
        let overhang_pct = (overhang_area / total_safe) * 100.0;
        let contact_pct = (contact_area / total_safe) * 100.0;
        // Minimize overhangs and tall slender Z-heights, reward broad stable bed contact!
        let cost = overhang_pct * 2.4 - contact_pct * 1.5 + sz * 0.14
            + if label.starts_with("Z+") { -0.5 } else { 0.0 };

        if cost < best_score {
            best_score = cost;
            best_tris = built_tris;
            best_stats = OrientedPartMeshStats {
                orientation_label: label.to_string(),
                size_mm: [
                    (sx * 100.0).round() / 100.0,
                    (sy * 100.0).round() / 100.0,
                    (sz * 100.0).round() / 100.0,
                ],
                total_area_mm2: (total_area * 10.0).round() / 10.0,
                bed_contact_area_mm2: (contact_area * 10.0).round() / 10.0,
                overhang_area_pct: (overhang_pct * 10.0).round() / 10.0,
            };
        }
    }

    (best_tris, best_stats)
}

/// Builds a standalone compilable `.pipe` script for a single part `target_part` by masking all OTHER
/// top-level exported part bindings with a leading `_` while preserving shared constants, `def`s,
/// `world(...)`, and `_` helpers!
pub fn make_isolated_part_pipe_script(full_script: &str, target_part: &str) -> String {
    let mut out = String::with_capacity(full_script.len() + 96);
    for line in full_script.lines() {
        let code_head = line.split('#').next().unwrap_or("");
        let trimmed = code_head.trim_start();
        let is_top_indent = !line.starts_with(' ') && !line.starts_with('\t');

        if is_top_indent && trimmed.starts_with("camera(") {
            // Omit global assembly camera so Bob auto-frames the isolated single part cleanly!
            continue;
        }

        if is_top_indent
            && !trimmed.starts_with('_')
            && !trimmed.starts_with("def ")
            && !trimmed.contains(';')
            && let Some((lhs, rhs)) = code_head.split_once('=')
        {
            let name = lhs.trim();
            let is_cmp = rhs.starts_with('=') || lhs.ends_with(['!', '<', '>']);
            // Only mask lowercase part bindings (preserving uppercase constants like `JX = ...` or `Z2 = ...`
            // and even if a part is masked as `_omni_hide_<name>`, keep an alias if referenced later?
            // Wait: in Bob-Pipe, prefixing `_` to a variable name STILL defines `_name`, so if nobody else references `name`,
            // or even simpler: keep all bindings untouched for `--out` STL, and for `--scene` GLB solo view prefix non-referenced siblings!)
            if !is_cmp
                && !name.is_empty()
                && name != target_part
                && name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !is_identifier_referenced_elsewhere(full_script, name)
            {
                out.push('_');
                out.push_str(line);
                out.push('\n');
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn is_identifier_referenced_elsewhere(script: &str, ident: &str) -> bool {
    let mut occurrences = 0usize;
    for token in script.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        if token == ident {
            occurrences += 1;
            if occurrences >= 2 {
                return true;
            }
        }
    }
    false
}

/// Exports a single part `part_name` from `full_script` into raw Bob binary `.stl` (in metres) using `bob eval -q --format stl --out`.
pub async fn export_single_part_meters_stl(
    vendor_bob_dir: &Path,
    full_script: &str,
    part_name: &str,
) -> Result<Vec<Tri3D>, String> {
    let c3d = Cartridge3dStudio::new(vendor_bob_dir);
    let bob = c3d.resolve_bob_binary(false);
    let norm = normalize_bob_pipe_precedence(full_script);
    let solo_script = format!("{norm}\nomni_solo_part_export = {part_name}\n");
    let tmp_stl = std::env::temp_dir().join(format!(
        "omni_part_{}_{}.stl",
        part_name,
        uuid::Uuid::new_v4().simple()
    ));

    let mut cmd = Command::new(&bob);
    cmd.arg("eval")
        .arg("-q")
        .arg("--format")
        .arg("stl")
        .arg("--out")
        .arg(&tmp_stl)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed spawning bob for part '{part_name}': {e}"))?;
    if let Some(mut st) = child.stdin.take() {
        let _ = st.write_all(solo_script.as_bytes()).await;
    }
    let out = child
        .wait_with_output()
        .await
        .map_err(|e| format!("Failed awaiting bob for part '{part_name}': {e}"))?;
    if !out.status.success() {
        let _ = tokio::fs::remove_file(&tmp_stl).await;
        return Err(format!(
            "Exporting part `{part_name}` failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let bytes = tokio::fs::read(&tmp_stl)
        .await
        .map_err(|e| format!("Missing exported STL for `{part_name}`: {e}"))?;
    let _ = tokio::fs::remove_file(&tmp_stl).await;
    parse_binary_or_ascii_stl(&bytes)
}

/// Decomposes an assembly into standalone `parts/<name>.pipe` + print-oriented millimetre `parts/<name>.stl`
/// deliverables and persists `assembly_manifest.json`!
pub async fn decompose_project_parts(
    workspace_root: &Path,
    vendor_bob_dir: &Path,
    space_id: i64,
    full_script: &str,
    only_printable: bool,
    filter_parts: Option<&[String]>,
) -> Result<Value, String> {
    let c3d = Cartridge3dStudio::new(vendor_bob_dir);
    let (part_reports, _) = c3d.inspect_parts_and_visibility(full_script).await?;
    let mut manifest = synthesize_assembly_manifest(workspace_root, space_id, full_script, &part_reports);

    let ws_dir = space_workspace_dir(workspace_root, space_id);
    let parts_dir = ws_dir.join("parts");
    std::fs::create_dir_all(&parts_dir)
        .map_err(|e| format!("Failed creating workspace parts/ directory: {e}"))?;

    let mut extracted = Vec::new();
    for entry in &mut manifest.parts {
        if let Some(allow) = filter_parts
            && !allow.is_empty()
            && !allow.iter().any(|s| s == &entry.name)
        {
            continue;
        }
        if only_printable && entry.role != ManufacturingPartRole::Printable && filter_parts.is_none() {
            continue;
        }

        let isolated_pipe = make_isolated_part_pipe_script(full_script, &entry.name);
        let pipe_rel = format!("parts/{}.pipe", entry.name);
        let stl_rel = format!("parts/{}.stl", entry.name);
        std::fs::write(ws_dir.join(&pipe_rel), &isolated_pipe)
            .map_err(|e| format!("Failed writing `{pipe_rel}`: {e}"))?;

        let raw_tris = export_single_part_meters_stl(vendor_bob_dir, full_script, &entry.name).await?;
        let (oriented_mm_tris, orient_stats) = auto_orient_and_seat_mesh_mm(&raw_tris, true);
        let stl_bytes = write_binary_stl(
            &oriented_mm_tris,
            &format!("OmniRattle {} (mm)", entry.name),
        );
        std::fs::write(ws_dir.join(&stl_rel), &stl_bytes)
            .map_err(|e| format!("Failed writing `{stl_rel}`: {e}"))?;

        entry.standalone_pipe_path = Some(pipe_rel.clone());
        entry.standalone_stl_path = Some(stl_rel.clone());
        extracted.push(json!({
            "part": entry.name,
            "role": entry.role,
            "subsystem": entry.subsystem,
            "recommended_filament": entry.recommended_filament,
            "pipe_path": pipe_rel,
            "stl_path": stl_rel,
            "stl_bytes": stl_bytes.len(),
            "oriented_size_mm": orient_stats.size_mm,
            "orientation": orient_stats.orientation_label,
            "overhang_area_pct": orient_stats.overhang_area_pct,
        }));
    }

    manifest.deliverables = discover_workspace_deliverables(&ws_dir);
    let manifest_json = serde_json::to_string_pretty(&manifest).unwrap_or_else(|_| "{}".into());
    let _ = std::fs::write(ws_dir.join("assembly_manifest.json"), manifest_json);

    Ok(json!({
        "ok": true,
        "space_id": space_id,
        "extracted_count": extracted.len(),
        "extracted_parts": extracted,
        "manifest": manifest,
    }))
}

/// Evaluates ANY decoupled `.pipe` target inside `storage/workspaces/space_<id>/` (such as `parts/j1_bull_gear.pipe`
/// or `subassemblies/wrist.pipe`) into its own cached `.glb` + `.png` preview so the 3D Canvas can switch
/// freely between the main assembly and individual part/sub-assembly targets without overwriting `scene.pipe`!
pub async fn evaluate_decoupled_workspace_target(
    workspace_root: &Path,
    artifacts_dir: &Path,
    vendor_bob_dir: &Path,
    space_id: i64,
    target_rel_path: &str,
    render_preview: bool,
) -> Result<Value, String> {
    let (full_path, logical_path, _) =
        resolve_jailed_path(workspace_root, artifacts_dir, space_id, target_rel_path, false)?;
    if !full_path.exists() {
        return Err(format!("目标文件 `{logical_path}` 不存在"));
    }

    let hash_short = &blake3::hash(logical_path.as_bytes()).to_hex()[..10];
    let glb_name = format!("space_{space_id}_target_{hash_short}.glb");
    let png_name = format!("space_{space_id}_target_{hash_short}.png");
    let glb_path = artifacts_dir.join(&glb_name);
    let png_path = artifacts_dir.join(&png_name);

    let script = std::fs::read_to_string(&full_path)
        .map_err(|e| format!("读取 `{logical_path}` 失败: {e}"))?;
    let norm = normalize_bob_pipe_precedence(&script);
    let c3d = Cartridge3dStudio::new(vendor_bob_dir);
    let bob = c3d.resolve_bob_binary(render_preview);

    let mut cmd = Command::new(&bob);
    cmd.arg("eval")
        .arg("--json")
        .arg("--visibility")
        .arg("--scene")
        .arg("--out")
        .arg(&glb_path);
    if render_preview {
        cmd.arg("--frames")
            .arg("1")
            .arg("--preview")
            .arg("--render")
            .arg(&png_path);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动 bob 编译目标 `{logical_path}` 失败: {e}"))?;
    if let Some(mut st) = child.stdin.take() {
        let _ = st.write_all(norm.as_bytes()).await;
    }
    let out = child
        .wait_with_output()
        .await
        .map_err(|e| format!("等待 bob 编译目标 `{logical_path}` 失败: {e}"))?;
    let stdout_s = String::from_utf8_lossy(&out.stdout);
    let parsed: Value = serde_json::from_str(stdout_s.trim()).unwrap_or_else(|_| {
        json!({
            "ok": out.status.success(),
            "error": String::from_utf8_lossy(&out.stderr).trim()
        })
    });
    if !parsed.get("ok").and_then(Value::as_bool).unwrap_or(false) {
        let raw_e = parsed
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("target evaluation failed");
        return Err(omnirattle_cartridge_3d::format_bob_error_with_context(&norm, raw_e));
    }

    let (parts, _) = c3d.inspect_parts_and_visibility(&norm).await?;
    let wt_ok = parts.iter().all(|p| p.watertight);
    let ver = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(1);

    Ok(json!({
        "ok": true,
        "target_path": logical_path,
        "script": script,
        "watertight_ok": wt_ok,
        "parts": parts,
        "glb_url": glb_path.exists().then(|| format!("/artifacts/{glb_name}?v={ver}")),
        "preview_url": (render_preview && png_path.exists()).then(|| format!("/artifacts/{png_name}?v={ver}")),
    }))
}

// =================================================================================================
// 3. DFAM / 3D-Printing Engineering Audit, Multi-Plate Bambu P2S Nesting & Pure-Rust `.3mf` Builder
// =================================================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlicingProcessConfig {
    /// Printer model code (`"P2S"` default -> `256 × 256 × 256 mm`, hardened steel `0.4 mm`).
    #[serde(default = "default_printer_model")]
    pub printer_model: String,
    #[serde(default = "default_bed_256")]
    pub bed_x_mm: f64,
    #[serde(default = "default_bed_256")]
    pub bed_y_mm: f64,
    #[serde(default = "default_bed_256")]
    pub bed_z_mm: f64,
    #[serde(default = "default_nozzle_04")]
    pub nozzle_mm: f64,
    #[serde(default = "default_layer_020")]
    pub layer_height_mm: f64,
    #[serde(default = "default_walls_3")]
    pub wall_loops: u32,
    #[serde(default = "default_infill_25")]
    pub infill_density_pct: u32,
    /// `"gyroid"` | `"cubic"` | `"adaptivecubic"` | `"grid"` | `"honeycomb"` | `"lightning"`
    #[serde(default = "default_gyroid")]
    pub infill_pattern: String,
    #[serde(default = "default_true")]
    pub enable_support: bool,
    /// `"tree"` | `"normal"`
    #[serde(default = "default_tree")]
    pub support_type: String,
    /// `"organic"` | `"default"` | `"grid"` | `"snug"`
    #[serde(default = "default_organic")]
    pub support_style: String,
    #[serde(default = "default_angle_30")]
    pub support_threshold_deg: u32,
    #[serde(default)]
    pub support_on_build_plate_only: bool,
    /// `"auto_brim"` | `"outer_only"` | `"no_brim"`
    #[serde(default = "default_auto_brim")]
    pub brim_type: String,
    #[serde(default = "default_spacing_6")]
    pub part_spacing_mm: f64,
    /// Group parts onto separate plates by filament color/type to avoid multi-color purge waste!
    #[serde(default = "default_true")]
    pub group_plates_by_filament: bool,
    #[serde(default = "default_true")]
    pub auto_orient: bool,
    /// Optional explicit subset of part names to place on plates; omit/empty = all `Printable` parts.
    #[serde(default)]
    pub selected_parts: Vec<String>,
}

fn default_printer_model() -> String { "P2S".into() }
fn default_bed_256() -> f64 { 256.0 }
fn default_nozzle_04() -> f64 { 0.4 }
fn default_layer_020() -> f64 { 0.20 }
fn default_walls_3() -> u32 { 3 }
fn default_infill_25() -> u32 { 25 }
fn default_gyroid() -> String { "gyroid".into() }
fn default_true() -> bool { true }
fn default_tree() -> String { "tree".into() }
fn default_organic() -> String { "organic".into() }
fn default_angle_30() -> u32 { 30 }
fn default_auto_brim() -> String { "auto_brim".into() }
fn default_spacing_6() -> f64 { 6.0 }

impl Default for SlicingProcessConfig {
    fn default() -> Self {
        Self {
            printer_model: default_printer_model(),
            bed_x_mm: 256.0,
            bed_y_mm: 256.0,
            bed_z_mm: 256.0,
            nozzle_mm: 0.4,
            layer_height_mm: 0.20,
            wall_loops: 3,
            infill_density_pct: 25,
            infill_pattern: default_gyroid(),
            enable_support: true,
            support_type: default_tree(),
            support_style: default_organic(),
            support_threshold_deg: 30,
            support_on_build_plate_only: false,
            brim_type: default_auto_brim(),
            part_spacing_mm: 6.0,
            group_plates_by_filament: true,
            auto_orient: true,
            selected_parts: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackedPlatePartPlacement {
    pub part_name: String,
    pub plate_index: usize, // 1-indexed
    pub extruder_slot: usize, // 1-indexed AMS slot
    pub color_hex: String,
    pub filament: String,
    pub orientation: String,
    pub center_xy_mm: [f64; 2], // In [0..256, 0..256] plate coordinates
    pub size_mm: [f64; 3],
    pub volume_cm3: f64,
    pub estimated_grams: f64,
    pub overhang_area_pct: f64,
    pub needs_support: bool,
    pub needs_brim: bool,
    pub stl_url: Option<String>,
    pub dfm_notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildPlateSummary {
    pub plate_index: usize,
    pub title: String,
    pub filament_group: String,
    pub color_hex: String,
    pub part_count: usize,
    pub max_height_mm: f64,
    pub estimated_layers: u32,
    pub estimated_filament_grams: f64,
    pub estimated_print_minutes: u32,
    pub requires_support: bool,
    pub placements: Vec<PackedPlatePartPlacement>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrintLayoutAndDfmReport {
    pub ok: bool,
    pub printer_model: String,
    pub bed_size_mm: [f64; 3],
    pub nozzle_mm: f64,
    pub process: SlicingProcessConfig,
    pub total_printable_parts: usize,
    pub excluded_cots_or_env_parts: Vec<String>,
    pub oversized_parts: Vec<String>,
    pub total_plates: usize,
    pub total_estimated_grams: f64,
    pub total_estimated_minutes: u32,
    pub dfm_warnings: Vec<String>,
    pub engineering_recommendations: Vec<String>,
    pub plates: Vec<BuildPlateSummary>,
    pub workspace_3mf_path: String,
    pub download_3mf_url: Option<String>,
}

struct PreparedPrintableMesh {
    entry: AssemblyPartEntry,
    oriented_tris: Vec<Tri3D>,
    stats: OrientedPartMeshStats,
    extruder_slot: usize,
    stl_url: Option<String>,
}

/// Runs full DFAM / 3D-Printing Engineering Audit, auto-orients every printable part onto `Z = 0`,
/// packs them across `1..K` `256×256×256 mm` Bambu Lab P2S build plates using 2D shelf bin-packing,
/// exports per-part oriented `.stl` previews + a standards-compliant multi-plate Bambu `.3mf` bundle!
pub async fn layout_and_audit_print_plates(
    workspace_root: &Path,
    artifacts_dir: &Path,
    vendor_bob_dir: &Path,
    space_id: i64,
    full_script: &str,
    cfg: &SlicingProcessConfig,
) -> Result<PrintLayoutAndDfmReport, String> {
    let c3d = Cartridge3dStudio::new(vendor_bob_dir);
    let (part_reports, _) = c3d.inspect_parts_and_visibility(full_script).await?;
    let manifest = synthesize_assembly_manifest(workspace_root, space_id, full_script, &part_reports);

    let ws_dir = space_workspace_dir(workspace_root, space_id);
    let parts_dir = ws_dir.join("parts");
    let plates_dir = ws_dir.join("plates");
    let _ = std::fs::create_dir_all(&parts_dir);
    let _ = std::fs::create_dir_all(&plates_dir);

    let bed_x = cfg.bed_x_mm.clamp(100.0, 1000.0);
    let bed_y = cfg.bed_y_mm.clamp(100.0, 1000.0);
    let bed_z = cfg.bed_z_mm.clamp(100.0, 1000.0);
    let edge_margin = 10.0f64; // Keep clear of Bambu P2S front purge/calibration zone & clips
    let usable_w = (bed_x - 2.0 * edge_margin).max(40.0);
    let usable_h = (bed_y - 2.0 * edge_margin).max(40.0);
    let spacing = cfg.part_spacing_mm.clamp(2.0, 30.0);

    let mut excluded = Vec::new();
    let mut oversized = Vec::new();
    let mut dfm_warnings = Vec::new();
    let mut prepared: Vec<PreparedPrintableMesh> = Vec::new();
    let mut color_slots: Vec<String> = Vec::new();

    let ver = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(1);

    for entry in &manifest.parts {
        let explicitly_selected = !cfg.selected_parts.is_empty()
            && cfg.selected_parts.iter().any(|s| s == &entry.name);
        if !cfg.selected_parts.is_empty() && !explicitly_selected {
            continue;
        }
        if cfg.selected_parts.is_empty() && entry.role != ManufacturingPartRole::Printable {
            excluded.push(format!("{} ({:?})", entry.name, entry.role));
            continue;
        }

        if !entry.watertight {
            dfm_warnings.push(format!(
                "⚠️ 零件 `{}` 非水密流形 (WT=NO)：切片器可能出现丢层或空洞，请检查布尔求差切穿余量。",
                entry.name
            ));
        }

        let raw_tris = export_single_part_meters_stl(vendor_bob_dir, full_script, &entry.name).await?;
        let (oriented_tris, stats) = auto_orient_and_seat_mesh_mm(&raw_tris, cfg.auto_orient);

        // Save oriented mm STL both into workspace `parts/<name>.stl` AND `artifacts/space_<id>_platepart_<name>.stl`
        // so `ThreeViewport.tsx` can render the true 3D oriented geometry right on the virtual 256×256 P2S PEI bed!
        let stl_bytes = write_binary_stl(&oriented_tris, &format!("OmniRattle {} mm", entry.name));
        let _ = std::fs::write(parts_dir.join(format!("{}.stl", entry.name)), &stl_bytes);
        let art_stl_name = format!("space_{space_id}_platepart_{}.stl", entry.name);
        let art_stl_path = artifacts_dir.join(&art_stl_name);
        let stl_url = std::fs::write(&art_stl_path, &stl_bytes)
            .ok()
            .map(|_| format!("/artifacts/{art_stl_name}?v={ver}"));

        if stats.size_mm[0] > usable_w || stats.size_mm[1] > usable_h || stats.size_mm[2] > bed_z {
            oversized.push(format!(
                "{} ({:.1}×{:.1}×{:.1} mm > P2S 有效行程 {:.0}×{:.0}×{:.0} mm)",
                entry.name, stats.size_mm[0], stats.size_mm[1], stats.size_mm[2], usable_w, usable_h, bed_z
            ));
            dfm_warnings.push(format!(
                "⚠️ 零件 `{}` 尺寸 ({:.1}×{:.1}×{:.1} mm) 超出单盘有效行程，建议让 Agent 沿燕尾榫/定位销平面拆件分体打印。",
                entry.name, stats.size_mm[0], stats.size_mm[1], stats.size_mm[2]
            ));
            continue;
        }

        let slot_idx = match color_slots.iter().position(|c| c == &entry.color_hex) {
            Some(i) => i + 1,
            None => {
                color_slots.push(entry.color_hex.clone());
                color_slots.len().min(4) // AMS 4-slot cap per unit
            }
        };

        prepared.push(PreparedPrintableMesh {
            entry: entry.clone(),
            oriented_tris,
            stats,
            extruder_slot: slot_idx,
            stl_url,
        });
    }

    // Group into filament/color buckets if `group_plates_by_filament == true`, otherwise single bucket
    let mut buckets: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (idx, item) in prepared.iter().enumerate() {
        let key = if cfg.group_plates_by_filament {
            format!("{}|{}", item.entry.recommended_filament, item.entry.color_hex)
        } else {
            "AMS 多色混打总盘".to_string()
        };
        buckets.entry(key).or_default().push(idx);
    }

    // Sort each bucket largest-footprint-first for high-density 2D shelf bin-packing
    for indices in buckets.values_mut() {
        indices.sort_by(|&a, &b| {
            let area_a = prepared[a].stats.size_mm[0] * prepared[a].stats.size_mm[1];
            let area_b = prepared[b].stats.size_mm[0] * prepared[b].stats.size_mm[1];
            area_b
                .partial_cmp(&area_a)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }

    let density_g_cm3 = 1.27f64; // PETG / PLA average ~1.25-1.27 g/cm³
    let wall_thickness_mm = (cfg.wall_loops as f64) * cfg.nozzle_mm;
    let infill_frac = (cfg.infill_density_pct.clamp(0, 100) as f64) / 100.0;

    let mut plates: Vec<BuildPlateSummary> = Vec::new();
    let mut all_3mf_objects: Vec<ThreeMfObjectSpec> = Vec::new();

    for (bucket_key, indices) in buckets {
        let mut cur_x = 0.0f64;
        let mut cur_y = 0.0f64;
        let mut row_h = 0.0f64;
        let mut cur_placements: Vec<PackedPlatePartPlacement> = Vec::new();
        let mut plate_idx = plates.len() + 1;

        let sample_color = indices
            .first()
            .map(|&i| prepared[i].entry.color_hex.clone())
            .unwrap_or_else(|| "#ea580c".into());
        let sample_fil = indices
            .first()
            .map(|&i| prepared[i].entry.recommended_filament.clone())
            .unwrap_or_else(|| "PETG".into());

        let flush_plate = |p_idx: usize,
                           fil_grp: &str,
                           col: &str,
                           items: Vec<PackedPlatePartPlacement>,
                           layer_h: f64|
         -> BuildPlateSummary {
            let max_z = items
                .iter()
                .map(|p| p.size_mm[2])
                .fold(0.0f64, f64::max);
            let total_g: f64 = items.iter().map(|p| p.estimated_grams).sum();
            let layers = ((max_z / layer_h.max(0.05)).ceil() as u32).max(1);
            let req_sup = items.iter().any(|p| p.needs_support);
            // Bambu Lab P2S CoreXY volumetric throughput ~16-22 mm³/s practical average including travel & outer walls (~0.95-1.25 g/min)
            let est_min = ((total_g / 1.05) + (layers as f64) * 0.045 + 6.0).ceil() as u32;
            BuildPlateSummary {
                plate_index: p_idx,
                title: format!("第 {p_idx} 盘 · {fil_grp}"),
                filament_group: fil_grp.to_string(),
                color_hex: col.to_string(),
                part_count: items.len(),
                max_height_mm: (max_z * 100.0).round() / 100.0,
                estimated_layers: layers,
                estimated_filament_grams: (total_g * 10.0).round() / 10.0,
                estimated_print_minutes: est_min,
                requires_support: req_sup,
                placements: items,
            }
        };

        for &item_idx in &indices {
            let pm = &prepared[item_idx];
            let mut pw = pm.stats.size_mm[0];
            let mut ph = pm.stats.size_mm[1];
            let pz = pm.stats.size_mm[2];
            if pw > usable_w && ph <= usable_w && pw <= usable_h {
                std::mem::swap(&mut pw, &mut ph);
            }

            if cur_x > 0.0 && cur_x + pw > usable_w {
                cur_x = 0.0;
                cur_y += row_h + spacing;
                row_h = 0.0;
            }
            if cur_y > 0.0 && cur_y + ph > usable_h && !cur_placements.is_empty() {
                let label = if cfg.group_plates_by_filament {
                    format!("{sample_fil} ({sample_color})")
                } else {
                    bucket_key.clone()
                };
                plates.push(flush_plate(
                    plate_idx,
                    &label,
                    &sample_color,
                    std::mem::take(&mut cur_placements),
                    cfg.layer_height_mm,
                ));
                plate_idx = plates.len() + 1;
                cur_x = 0.0;
                cur_y = 0.0;
                row_h = 0.0;
            }

            let cx_plate = edge_margin + cur_x + 0.5 * pw;
            let cy_plate = edge_margin + cur_y + 0.5 * ph;
            cur_x += pw + spacing;
            row_h = row_h.max(ph);

            // Effective shell + sparse infill mass model
            let shell_vol_cm3 = (pm.stats.total_area_mm2 * wall_thickness_mm * 0.85) / 1000.0;
            let solid_vol_cm3 = pm.entry.volume_cm3.max(0.05);
            let eff_vol_cm3 = if shell_vol_cm3 >= solid_vol_cm3 {
                solid_vol_cm3
            } else {
                shell_vol_cm3 + (solid_vol_cm3 - shell_vol_cm3) * infill_frac
            };
            let needs_support = cfg.enable_support && pm.stats.overhang_area_pct > 7.5;
            let sup_factor = if needs_support { 1.14 } else { 1.0 };
            let grams = ((eff_vol_cm3 * density_g_cm3 * sup_factor) * 10.0).round() / 10.0;

            let min_xy = pw.min(ph).max(0.5);
            let slenderness = pz / min_xy;
            let needs_brim = slenderness > 3.2 || pm.stats.bed_contact_area_mm2 < 65.0;

            let mut notes = Vec::new();
            let min_dim = pw.min(ph).min(pz);
            if min_dim < cfg.nozzle_mm * 2.0 {
                let msg = format!(
                    "`{}` 最小厚度 {:.2}mm < 2×喷嘴直径 ({:.2}mm)，建议在 Bambu Studio 开启 Arachne 变线宽引擎",
                    pm.entry.name,
                    min_dim,
                    cfg.nozzle_mm * 2.0
                );
                notes.push(msg.clone());
                dfm_warnings.push(msg);
            }
            if needs_support {
                notes.push(format!(
                    "悬挑面积占比 {:.1}% > 7.5%：已标记启用 `{}` ({}) 支撑",
                    pm.stats.overhang_area_pct, cfg.support_type, cfg.support_style
                ));
            }
            if needs_brim {
                notes.push(format!(
                    "高宽比 {:.1} 或底面接触较小 ({:.0} mm²)：建议开启 5mm 外侧裙边 (Brim) 防翘边",
                    slenderness, pm.stats.bed_contact_area_mm2
                ));
            }
            let low_name = pm.entry.name.to_ascii_lowercase();
            if low_name.contains("gear")
                || low_name.contains("collar")
                || low_name.contains("yoke")
                || low_name.contains("jaw")
            {
                notes.push(
                    "精密配合件：轴孔建议预留 0.20mm 径向公差（或在 Bambu Studio 设置 XY 内孔补偿 +0.06~0.08mm）"
                        .into(),
                );
            }

            all_3mf_objects.push(ThreeMfObjectSpec {
                object_id: all_3mf_objects.len() + 1,
                name: pm.entry.name.clone(),
                plate_index: plate_idx,
                extruder_slot: pm.extruder_slot,
                color_hex: pm.entry.color_hex.clone(),
                world_tx_mm: cx_plate + ((plate_idx - 1) as f64) * (bed_x + 40.0),
                world_ty_mm: cy_plate,
                world_tz_mm: 0.0,
                tris: pm.oriented_tris.clone(),
            });

            cur_placements.push(PackedPlatePartPlacement {
                part_name: pm.entry.name.clone(),
                plate_index: plate_idx,
                extruder_slot: pm.extruder_slot,
                color_hex: pm.entry.color_hex.clone(),
                filament: pm.entry.recommended_filament.clone(),
                orientation: pm.stats.orientation_label.clone(),
                center_xy_mm: [
                    (cx_plate * 100.0).round() / 100.0,
                    (cy_plate * 100.0).round() / 100.0,
                ],
                size_mm: pm.stats.size_mm,
                volume_cm3: pm.entry.volume_cm3,
                estimated_grams: grams,
                overhang_area_pct: pm.stats.overhang_area_pct,
                needs_support,
                needs_brim,
                stl_url: pm.stl_url.clone(),
                dfm_notes: notes,
            });
        }

        if !cur_placements.is_empty() {
            let label = if cfg.group_plates_by_filament {
                format!("{sample_fil} ({sample_color})")
            } else {
                bucket_key
            };
            plates.push(flush_plate(
                plate_idx,
                &label,
                &sample_color,
                cur_placements,
                cfg.layer_height_mm,
            ));
        }
    }

    // Write multi-plate Bambu Studio `.3mf` project archive
    let bytes_3mf = build_bambu_multiplate_3mf(&all_3mf_objects, plates.len(), cfg);
    let ws_3mf_rel = "plates/bambu_p2s_plates.3mf".to_string();
    std::fs::write(ws_dir.join(&ws_3mf_rel), &bytes_3mf)
        .map_err(|e| format!("Failed saving `{ws_3mf_rel}`: {e}"))?;

    let art_3mf_name = format!("space_{space_id}_bambu_plates.3mf");
    let download_3mf_url = std::fs::write(artifacts_dir.join(&art_3mf_name), &bytes_3mf)
        .ok()
        .map(|_| format!("/artifacts/{art_3mf_name}?v={ver}"));

    let total_grams: f64 = plates.iter().map(|p| p.estimated_filament_grams).sum();
    let total_mins: u32 = plates.iter().map(|p| p.estimated_print_minutes).sum();

    let recs = vec![
        format!(
            "拓竹 {} ({:.0}×{:.0}×{:.0}mm · {:.1}mm 硬化钢喷嘴)：结构承力件推荐 {} 层壁厚 + {}% `{}` 填充（抗各向剪切最优）。",
            cfg.printer_model, bed_x, bed_y, bed_z, cfg.nozzle_mm, cfg.wall_loops, cfg.infill_density_pct, cfg.infill_pattern
        ),
        if cfg.group_plates_by_filament {
            format!(
                "已启用「按耗材颜色分盘」共 {} 盘：避免 AMS 同盘频繁换色冲刷塔损耗，节省耗材与约 35% 打印时间。",
                plates.len()
            )
        } else {
            "当前为「同盘多色 AMS 混打」模式：请确认 AMS 2 Pro 对应槽位已装入匹配材质（禁止 PLA 与 PETG 混用支撑界面以外的同体融合）。".into()
        },
        "打印 PETG / ASA 前请保持纹理 PEI 热床清洁（PETG 热床 70°C / 喷嘴 245°C；ASA 热床 100°C 关箱保温）。".into(),
    ];

    let report = PrintLayoutAndDfmReport {
        ok: oversized.is_empty(),
        printer_model: cfg.printer_model.clone(),
        bed_size_mm: [bed_x, bed_y, bed_z],
        nozzle_mm: cfg.nozzle_mm,
        process: cfg.clone(),
        total_printable_parts: prepared.len(),
        excluded_cots_or_env_parts: excluded,
        oversized_parts: oversized,
        total_plates: plates.len(),
        total_estimated_grams: (total_grams * 10.0).round() / 10.0,
        total_estimated_minutes: total_mins,
        dfm_warnings,
        engineering_recommendations: recs,
        plates,
        workspace_3mf_path: ws_3mf_rel,
        download_3mf_url,
    };

    if let Ok(rep_json) = serde_json::to_string_pretty(&report) {
        let _ = std::fs::write(plates_dir.join("last_print_layout.json"), rep_json);
    }

    Ok(report)
}

// =================================================================================================
// 4. Pure-Rust Standards-Compliant `.3mf` PKZIP Writer & `.gcode.3mf` Inspector
// =================================================================================================

struct ThreeMfObjectSpec {
    object_id: usize,
    name: String,
    plate_index: usize,
    extruder_slot: usize,
    color_hex: String,
    world_tx_mm: f64,
    world_ty_mm: f64,
    world_tz_mm: f64,
    tris: Vec<Tri3D>,
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn build_bambu_multiplate_3mf(
    objects: &[ThreeMfObjectSpec],
    plate_count: usize,
    cfg: &SlicingProcessConfig,
) -> Vec<u8> {
    let content_types = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
  <Default Extension="config" ContentType="text/xml"/>
</Types>"#;

    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Target="/3D/3dmodel.model" Id="rel-1" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>"#;

    let mut model_xml = String::with_capacity(objects.len() * 4096 + 1024);
    model_xml.push_str(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" xmlns:BambuStudio="http://schemas.bambulab.com/package/2021">
  <metadata name="Application">OmniRattle-Studio-v0.5 (Bambu P2S Profile)</metadata>
  <metadata name="BambuStudio:3mfVersion">1</metadata>
  <resources>
"#,
    );

    for obj in objects {
        // Deduplicate vertices on a 1-micron quantized grid so 3MF topology is 100% indexed manifold!
        let mut vert_map: HashMap<(i64, i64, i64), usize> = HashMap::new();
        let mut unique_verts: Vec<[f32; 3]> = Vec::new();
        let mut indexed_tris: Vec<[usize; 3]> = Vec::with_capacity(obj.tris.len());

        for t in &obj.tris {
            let mut idx_tri = [0usize; 3];
            for k in 0..3 {
                let p = t.v[k];
                let qkey = (
                    (p[0] as f64 * 1000.0).round() as i64,
                    (p[1] as f64 * 1000.0).round() as i64,
                    (p[2] as f64 * 1000.0).round() as i64,
                );
                let vidx = *vert_map.entry(qkey).or_insert_with(|| {
                    let id = unique_verts.len();
                    unique_verts.push(p);
                    id
                });
                idx_tri[k] = vidx;
            }
            if idx_tri[0] != idx_tri[1] && idx_tri[1] != idx_tri[2] && idx_tri[0] != idx_tri[2] {
                indexed_tris.push(idx_tri);
            }
        }

        model_xml.push_str(&format!(
            "    <object id=\"{}\" name=\"{}\" type=\"model\">\n      <mesh>\n        <vertices>\n",
            obj.object_id,
            xml_escape(&obj.name)
        ));
        for v in &unique_verts {
            model_xml.push_str(&format!(
                "          <vertex x=\"{:.4}\" y=\"{:.4}\" z=\"{:.4}\"/>\n",
                v[0], v[1], v[2]
            ));
        }
        model_xml.push_str("        </vertices>\n        <triangles>\n");
        for tri in &indexed_tris {
            model_xml.push_str(&format!(
                "          <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>\n",
                tri[0], tri[1], tri[2]
            ));
        }
        model_xml.push_str("        </triangles>\n      </mesh>\n    </object>\n");
    }

    model_xml.push_str("  </resources>\n  <build>\n");
    for obj in objects {
        model_xml.push_str(&format!(
            "    <item objectid=\"{}\" transform=\"1 0 0 0 1 0 0 0 1 {:.4} {:.4} {:.4}\" printable=\"1\"/>\n",
            obj.object_id, obj.world_tx_mm, obj.world_ty_mm, obj.world_tz_mm
        ));
    }
    model_xml.push_str("  </build>\n</model>\n");

    let mut settings_xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<config>\n");
    for obj in objects {
        settings_xml.push_str(&format!(
            "  <object id=\"{}\">\n    <metadata key=\"name\" value=\"{}\"/>\n    <metadata key=\"extruder\" value=\"{}\"/>\n    <metadata key=\"color\" value=\"{}\"/>\n  </object>\n",
            obj.object_id,
            xml_escape(&obj.name),
            obj.extruder_slot,
            xml_escape(&obj.color_hex)
        ));
    }
    for p in 1..=plate_count.max(1) {
        settings_xml.push_str(&format!(
            "  <plate>\n    <metadata key=\"plater_id\" value=\"{p}\"/>\n    <metadata key=\"plater_name\" value=\"Bambu {} Plate {p}\"/>\n",
            xml_escape(&cfg.printer_model)
        ));
        for obj in objects.iter().filter(|o| o.plate_index == p) {
            settings_xml.push_str(&format!(
                "    <model_instance>\n      <metadata key=\"object_id\" value=\"{}\"/>\n      <metadata key=\"instance_id\" value=\"0\"/>\n    </model_instance>\n",
                obj.object_id
            ));
        }
        settings_xml.push_str("  </plate>\n");
    }
    settings_xml.push_str("</config>\n");

    let omni_recipe = serde_json::to_string_pretty(cfg).unwrap_or_else(|_| "{}".into());

    write_pkzip_archive(&[
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", rels.as_bytes()),
        ("3D/3dmodel.model", model_xml.as_bytes()),
        ("Metadata/model_settings.config", settings_xml.as_bytes()),
        ("Metadata/omnirattle_process.json", omni_recipe.as_bytes()),
    ])
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

pub fn write_pkzip_archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();

    for &(name, raw) in files {
        let name_bytes = name.as_bytes();
        let crc = crc32_ieee(raw);
        let compressed = compress_to_vec(raw, 6);
        let (method, payload): (u16, &[u8]) = if compressed.len() < raw.len() {
            (8, &compressed)
        } else {
            (0, raw)
        };
        let local_offset = out.len() as u32;

        // Local File Header (0x04034b50)
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed 2.0
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 filename flag
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // mtime
        out.extend_from_slice(&0u16.to_le_bytes()); // mdate
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(payload);

        // Central Directory Header (0x02014b50)
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        central.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attr
        central.extend_from_slice(&0u32.to_le_bytes()); // external attr
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);

    // End of Central Directory (0x06054b50)
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Pure-Rust ZIP archive inspector for `.3mf` and `.gcode.3mf` files: lists all packaged paths
/// (`Metadata/plate_1.gcode`, `Metadata/slice_info.config`) and extracts text metadata!
pub fn inspect_3mf_zip_entries(bytes: &[u8]) -> Result<(Vec<String>, HashMap<String, String>), String> {
    // Locate End of Central Directory record from the tail
    let min_eocd = 22usize;
    if bytes.len() < min_eocd {
        return Err("Invalid 3MF/ZIP file (too small)".into());
    }
    let search_start = bytes.len().saturating_sub(65_557);
    let mut eocd_pos = None;
    for pos in (search_start..=bytes.len() - min_eocd).rev() {
        if bytes[pos..pos + 4] == [0x50, 0x4b, 0x05, 0x06] {
            eocd_pos = Some(pos);
            break;
        }
    }
    let eocd = eocd_pos.ok_or_else(|| "Missing ZIP End-of-Central-Directory signature in 3MF".to_string())?;
    let total_entries = u16::from_le_bytes([bytes[eocd + 10], bytes[eocd + 11]]) as usize;
    let cd_offset = u32::from_le_bytes([
        bytes[eocd + 16],
        bytes[eocd + 17],
        bytes[eocd + 18],
        bytes[eocd + 19],
    ]) as usize;

    let mut names = Vec::with_capacity(total_entries);
    let mut text_extracts = HashMap::new();
    let mut cur = cd_offset;

    for _ in 0..total_entries {
        if cur + 46 > bytes.len() || bytes[cur..cur + 4] != [0x50, 0x4b, 0x01, 0x02] {
            break;
        }
        let method = u16::from_le_bytes([bytes[cur + 10], bytes[cur + 11]]);
        let comp_sz = u32::from_le_bytes([bytes[cur + 20], bytes[cur + 21], bytes[cur + 22], bytes[cur + 23]]) as usize;
        let name_len = u16::from_le_bytes([bytes[cur + 28], bytes[cur + 29]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[cur + 30], bytes[cur + 31]]) as usize;
        let comment_len = u16::from_le_bytes([bytes[cur + 32], bytes[cur + 33]]) as usize;
        let local_off = u32::from_le_bytes([bytes[cur + 42], bytes[cur + 43], bytes[cur + 44], bytes[cur + 45]]) as usize;

        if cur + 46 + name_len > bytes.len() {
            break;
        }
        let entry_name = String::from_utf8_lossy(&bytes[cur + 46..cur + 46 + name_len]).to_string();
        names.push(entry_name.clone());

        let should_extract = entry_name.ends_with(".config")
            || entry_name.ends_with(".json")
            || (entry_name.starts_with("Metadata/plate_") && entry_name.ends_with(".gcode"));
        if should_extract && local_off + 30 <= bytes.len() && bytes[local_off..local_off + 4] == [0x50, 0x4b, 0x03, 0x04] {
            let l_name_len = u16::from_le_bytes([bytes[local_off + 26], bytes[local_off + 27]]) as usize;
            let l_extra_len = u16::from_le_bytes([bytes[local_off + 28], bytes[local_off + 29]]) as usize;
            let data_start = local_off + 30 + l_name_len + l_extra_len;
            if data_start + comp_sz <= bytes.len() {
                let slice = &bytes[data_start..data_start + comp_sz];
                let raw_opt = match method {
                    0 => Some(slice.to_vec()),
                    8 => decompress_to_vec(slice).ok(),
                    _ => None,
                };
                if let Some(raw_bytes) = raw_opt {
                    // For `.gcode`, keep first 16 KB + last 8 KB where Bambu header/footer comments reside
                    let snippet = if raw_bytes.len() > 24_576 && entry_name.ends_with(".gcode") {
                        let mut s = String::from_utf8_lossy(&raw_bytes[..16_384]).to_string();
                        s.push('\n');
                        s.push_str(&String::from_utf8_lossy(&raw_bytes[raw_bytes.len() - 8_192..]));
                        s
                    } else {
                        String::from_utf8_lossy(&raw_bytes).to_string()
                    };
                    text_extracts.insert(entry_name, snippet);
                }
            }
        }

        cur += 46 + name_len + extra_len + comment_len;
    }

    Ok((names, text_extracts))
}

// =================================================================================================
// 5. External Professional Slicer CLI Discovery & Headless Execution (`Bambu Studio` / `OrcaSlicer`)
// =================================================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedSlicerEngine {
    pub kind: String, // "bambu-studio" | "orcaslicer" | "prusaslicer"
    pub display_name: String,
    pub binary_path: String,
}

pub fn discover_local_slicer_engines(custom_path: Option<&str>) -> Vec<DetectedSlicerEngine> {
    let mut found = Vec::new();
    let mut push_if_exists = |kind: &str, label: &str, p: PathBuf| {
        if p.is_file() {
            let s = p.to_string_lossy().to_string();
            if !found.iter().any(|x: &DetectedSlicerEngine| x.binary_path.eq_ignore_ascii_case(&s)) {
                found.push(DetectedSlicerEngine {
                    kind: kind.to_string(),
                    display_name: label.to_string(),
                    binary_path: s,
                });
            }
        }
    };

    if let Some(cp) = custom_path.map(str::trim).filter(|s| !s.is_empty()) {
        let low = cp.to_ascii_lowercase();
        let kind = if low.contains("orca") {
            "orcaslicer"
        } else if low.contains("prusa") {
            "prusaslicer"
        } else {
            "bambu-studio"
        };
        push_if_exists(kind, "自定义切片引擎 CLI", PathBuf::from(cp));
    }

    if cfg!(target_os = "windows") {
        for drive in ["C:", "D:", "E:"] {
            push_if_exists(
                "bambu-studio",
                "Bambu Studio (拓竹官方切片引擎)",
                PathBuf::from(format!(r"{drive}\Program Files\Bambu Studio\bambu-studio.exe")),
            );
            push_if_exists(
                "orcaslicer",
                "OrcaSlicer (专业开源切片引擎)",
                PathBuf::from(format!(r"{drive}\Program Files\OrcaSlicer\orca-slicer.exe")),
            );
            push_if_exists(
                "prusaslicer",
                "PrusaSlicer CLI",
                PathBuf::from(format!(r"{drive}\Program Files\Prusa3D\PrusaSlicer\prusa-slicer-console.exe")),
            );
        }
        if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
            push_if_exists(
                "bambu-studio",
                "Bambu Studio (User Install)",
                PathBuf::from(&local_app).join(r"Programs\Bambu Studio\bambu-studio.exe"),
            );
            push_if_exists(
                "orcaslicer",
                "OrcaSlicer (User Install)",
                PathBuf::from(&local_app).join(r"Programs\OrcaSlicer\orca-slicer.exe"),
            );
        }
    } else if cfg!(target_os = "macos") {
        push_if_exists(
            "bambu-studio",
            "Bambu Studio.app",
            PathBuf::from("/Applications/BambuStudio.app/Contents/MacOS/BambuStudio"),
        );
        push_if_exists(
            "orcaslicer",
            "OrcaSlicer.app",
            PathBuf::from("/Applications/OrcaSlicer.app/Contents/MacOS/OrcaSlicer"),
        );
    } else {
        for (k, lbl, bin) in [
            ("bambu-studio", "Bambu Studio CLI", "/usr/bin/bambu-studio"),
            ("bambu-studio", "Bambu Studio Local", "/usr/local/bin/bambu-studio"),
            ("orcaslicer", "OrcaSlicer CLI", "/usr/bin/orca-slicer"),
            ("orcaslicer", "OrcaSlicer Local", "/usr/local/bin/orca-slicer"),
            ("prusaslicer", "PrusaSlicer CLI", "/usr/bin/prusa-slicer"),
        ] {
            push_if_exists(k, lbl, PathBuf::from(bin));
        }
    }

    found
}

/// Builds the exact headless Bambu Studio / OrcaSlicer CLI command arguments for professional
/// support generation (tree/organic or normal), sparse infill (gyroid/cubic), wall loops, brim, and G-code 3MF export!
pub fn build_slicer_cli_args(
    cfg: &SlicingProcessConfig,
    input_3mf: &Path,
    out_dir: &Path,
    output_gcode_3mf_name: &str,
) -> Vec<String> {
    let mut args = vec![
        "--arrange".to_string(),
        "0".to_string(), // Preserve our pre-packed multi-plate coordinates!
        format!("--layer-height={:.2}", cfg.layer_height_mm),
        format!("--wall-loops={}", cfg.wall_loops),
        format!("--sparse-infill-density={}%", cfg.infill_density_pct),
        format!("--sparse-infill-pattern={}", cfg.infill_pattern),
        format!("--enable-support={}", if cfg.enable_support { 1 } else { 0 }),
    ];
    if cfg.enable_support {
        args.push(format!("--support-type={}", cfg.support_type));
        args.push(format!("--support-style={}", cfg.support_style));
        args.push(format!("--support-threshold-angle={}", cfg.support_threshold_deg));
        if cfg.support_on_build_plate_only {
            args.push("--support-on-build-plate-only=1".into());
        }
    }
    args.push(format!("--brim-type={}", cfg.brim_type));
    args.push("--slice".into());
    args.push("0".into());
    args.push("--outputdir".into());
    args.push(out_dir.to_string_lossy().to_string());
    args.push("--export-3mf".into());
    args.push(out_dir.join(output_gcode_3mf_name).to_string_lossy().to_string());
    args.push(input_3mf.to_string_lossy().to_string());
    args
}

pub async fn run_external_slicer_cli(
    workspace_root: &Path,
    artifacts_dir: &Path,
    space_id: i64,
    cfg: &SlicingProcessConfig,
    custom_cli_path: Option<&str>,
) -> Result<Value, String> {
    let ws_dir = space_workspace_dir(workspace_root, space_id);
    let plates_dir = ws_dir.join("plates");
    let _ = std::fs::create_dir_all(&plates_dir);
    let input_3mf = plates_dir.join("bambu_p2s_plates.3mf");
    if !input_3mf.exists() {
        return Err("尚未生成摆盘工程文件 `plates/bambu_p2s_plates.3mf`，请先执行「自动摆盘与 DFM 审查」".into());
    }

    let out_name = "bambu_p2s_sliced.gcode.3mf";
    let cli_args = build_slicer_cli_args(cfg, &input_3mf, &plates_dir, out_name);
    let engines = discover_local_slicer_engines(custom_cli_path);

    let Some(engine) = engines.first() else {
        let preview_cmd = format!("bambu-studio {}", cli_args.join(" "));
        return Ok(json!({
            "ok": false,
            "slicer_installed": false,
            "message": "当前主机未检测到 Bambu Studio 或 OrcaSlicer 可执行文件。已为你生成好完整多盘 `.3mf` 摆盘工程包与标准 CLI 切片参数；可在下方填入本机 `bambu-studio.exe` / `orca-slicer.exe` 路径，或直接下载 `.3mf` 拖入 Bambu Studio 一键生成支撑并打印。",
            "ready_3mf_workspace_path": "plates/bambu_p2s_plates.3mf",
            "cli_command_recipe": preview_cmd,
        }));
    };

    let out = Command::new(&engine.binary_path)
        .args(&cli_args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| format!("调用切片引擎 `{}` 失败: {e}", engine.binary_path))?;

    let sliced_path = plates_dir.join(out_name);
    if !out.status.success() || !sliced_path.exists() {
        return Err(format!(
            "切片引擎 `{}` 返回非零状态 ({}): {}",
            engine.display_name,
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    let bytes = std::fs::read(&sliced_path)
        .map_err(|e| format!("读取切片产物 `{out_name}` 失败: {e}"))?;
    let (entries, texts) = inspect_3mf_zip_entries(&bytes)?;
    let gcode_plates: Vec<String> = entries
        .iter()
        .filter(|e| e.starts_with("Metadata/plate_") && e.ends_with(".gcode"))
        .cloned()
        .collect();

    let art_name = format!("space_{space_id}_bambu_sliced.gcode.3mf");
    let ver = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(1);
    let download_url = std::fs::write(artifacts_dir.join(&art_name), &bytes)
        .ok()
        .map(|_| format!("/artifacts/{art_name}?v={ver}"));

    Ok(json!({
        "ok": true,
        "slicer_installed": true,
        "slicer_used": engine,
        "sliced_workspace_path": format!("plates/{out_name}"),
        "download_gcode_3mf_url": download_url,
        "size_bytes": bytes.len(),
        "gcode_plates": gcode_plates,
        "slice_info_excerpt": texts.get("Metadata/slice_info.config").cloned().unwrap_or_default(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pkzip_3mf_roundtrip_and_auto_orient_seating() {
        // 20mm x 30mm x 10mm plate with outward-pointing bottom (-Z) and top (+Z) normals
        let cube_tris = vec![
            Tri3D {
                n: [0.0, 0.0, -1.0],
                v: [[0.0, 0.0, 0.05], [0.02, 0.03, 0.05], [0.02, 0.0, 0.05]],
            },
            Tri3D {
                n: [0.0, 0.0, -1.0],
                v: [[0.0, 0.0, 0.05], [0.0, 0.03, 0.05], [0.02, 0.03, 0.05]],
            },
            Tri3D {
                n: [0.0, 0.0, 1.0],
                v: [[0.0, 0.0, 0.06], [0.02, 0.0, 0.06], [0.02, 0.03, 0.06]],
            },
        ];
        let (oriented, stats) = auto_orient_and_seat_mesh_mm(&cube_tris, true);
        assert_eq!(oriented.len(), 3);
        let min_z = oriented
            .iter()
            .flat_map(|t| t.v.iter().map(|v| v[2]))
            .fold(f32::INFINITY, f32::min);
        assert!(min_z.abs() < 1e-4, "Mesh must seat flush on Z=0mm build plate");
        assert!((stats.size_mm[0] - 20.0).abs() < 0.1 && (stats.size_mm[1] - 30.0).abs() < 0.1 && (stats.size_mm[2] - 10.0).abs() < 0.1);
        assert!(stats.bed_contact_area_mm2 > 590.0, "Flat bottom must register ~600 mm^2 bed contact");

        let cfg = SlicingProcessConfig::default();
        let archive = build_bambu_multiplate_3mf(
            &[ThreeMfObjectSpec {
                object_id: 1,
                name: "j1_bull_gear".into(),
                plate_index: 1,
                extruder_slot: 1,
                color_hex: "#ea580c".into(),
                world_tx_mm: 128.0,
                world_ty_mm: 128.0,
                world_tz_mm: 0.0,
                tris: oriented,
            }],
            1,
            &cfg,
        );
        let (entries, texts) = inspect_3mf_zip_entries(&archive).expect("valid 3MF ZIP");
        assert!(entries.contains(&"3D/3dmodel.model".to_string()));
        assert!(entries.contains(&"Metadata/model_settings.config".to_string()));
        assert!(
            texts["Metadata/model_settings.config"].contains("j1_bull_gear"),
            "Bambu model_settings.config preserves object name"
        );
    }
}
