//! Non-Destructive 3D Spatial Perception, Multi-Resolution Bob-GPU Probe, Interior Endoscope,
//! 3D Section Cutaway (`bisect`), Macro Zoom, X-Ray Shell Peeling & Exact Clearance Engine.
//!
//! Solves the fundamental "4-View Exterior Blindness" problem for 3D Modeling AI Agents:
//!   1. **Adaptive HD / 2K / 4K Rendering Tiers**: Eliminates blurry 400px previews in favor of
//!      `HD (1280×720 / 1280×960 @ 32spp)`, `2K (1920×1080 @ 64spp)`, and `4K (2560×1440 @ 96spp)`.
//!   2. **360° Occlusion & Interior Cavity Scanner (`diagnose_spatial_hierarchy_and_occlusion`)**:
//!      Casts multi-angle exterior visibility rays (`hero`, `front`, `back`, `left`, `right`, `top`, `bottom`)
//!      to discover every **completely hidden internal part** (e.g. metro saloon seats, grab poles, straps,
//!      LCD monitors, internal gears, bearings, PCBs), identifies which outer housing encloses them,
//!      executes exact Bob triangle-mesh `clearance(a, b)` & `section(part, z)` measurements, and synthesizes
//!      ready-to-execute `spatial_probe_3d` camera & cutaway recipes.
//!   3. **6 Non-Destructive Virtual Camera & Cutaway Probe Modes (`execute_spatial_probe_render`)**:
//!      - `"hd_hero"`: High-resolution HD / 2K / 4K still render of active or custom camera.
//!      - `"orbit_6view"`: Subject-focused (skyline/fog-immune!) `3×2` 6-angle 360° inspection sheet
//!        (`Hero Front-3/4`, `Rear Back-3/4`, `Front`, `Right Profile`, `Top Plan`, `Bottom Underside`).
//!      - `"zoom_macro"`: Telephoto close-up auto-framed onto specific `target_parts` or 3D `[x, y, z]` coordinates.
//!      - `"interior_endoscope"`: First-person wide-angle (`fov=68°..76°`) interior walkthrough camera
//!        with active raycast cavity autolocation (handles arrayed multi-car trains!), automatic soft
//!        interior fill lighting, and optional `2×2` 4-direction Interior Panorama (`Forward`, `Backward`, `Side`, `Ceiling`).
//!      - `"section_cutaway"`: Mathematically exact Bob `bisect(normal, offset)` 3D cutaway supporting
//!        both **Dollhouse Shell Cutaway (`cut_shells_only=true`)** and **True Engineering Cross-Section (`cut_shells_only=false`)**.
//!      - `"xray_peel"`: Non-destructively strips away `hide_parts` (`del("...")`) or isolates `solo_parts`.
//!   4. **Retinal Screen-Space Telemetry + Automatic Modality-Routed VLM Visual Critique**:
//!      Returns exact per-part pixel counts & `[left, top, right, bottom]` screen bounding boxes from the probe
//!      camera (giving even text-only models like DeepSeek exact retinal feedback), plus optional automatic
//!      delegation to a connected Vision VLM (`Gemini` / `GPT` / `Claude`) for human-eye visual inspection!

use crate::modality;
use crate::store::{DecryptedProviderAuth, StudioStore};
use crate::workspace_sandbox::space_workspace_dir;
use omnirattle_cartridge_3d::{
    BobPartReport, Cartridge3dStudio, compute_primary_subject_bounds,
    is_backdrop_or_environment_part, normalize_bob_pipe_precedence,
    strip_fog_and_camera_for_diagnostic_view,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

// =================================================================================================
// 1. Data Structures & Schemas
// =================================================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClearancePairQuery {
    pub part_a: String,
    pub part_b: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectionSliceQuery {
    pub part: String,
    pub z_m: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpatialDiagnoseRequest {
    #[serde(default)]
    pub clearance_pairs: Vec<ClearancePairQuery>,
    #[serde(default)]
    pub section_slices: Vec<SectionSliceQuery>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartSpatialClassification {
    pub name: String,
    pub material: String,
    pub faces: u64,
    pub watertight: bool,
    pub bbox_min_m: [f64; 3],
    pub bbox_max_m: [f64; 3],
    pub center_m: [f64; 3],
    pub size_m: [f64; 3],
    /// `"exterior_subject"` | `"interior_occluded"` | `"underside_only"` | `"backdrop_environment"`
    pub spatial_role: String,
    pub hero_visible_px: u64,
    pub omni_exterior_visible_px: u64,
    pub bottom_visible_px: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub enclosed_by_shells: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpatialProbeRequest {
    /// `"hd_hero"` | `"orbit_6view"` | `"zoom_macro"` | `"interior_endoscope"` | `"section_cutaway"` | `"xray_peel"`
    pub mode: String,
    /// `"draft"` (`800x600 @ 16spp`) | `"hd"` (`1280x720 / 1280x960 @ 32spp`, default) | `"2k"` (`1920x1080 @ 64spp`) | `"4k"` (`2560x1440 @ 96spp`)
    #[serde(default = "default_hd_tier")]
    pub quality_tier: String,
    /// Target parts to zoom onto (`zoom_macro`), step inside (`interior_endoscope`), center a cutaway on (`section_cutaway`), or solo (`xray_peel`).
    #[serde(default)]
    pub target_parts: Vec<String>,
    /// Outer shells/obstacles to hide via `del("...")` in `xray_peel` (or additional parts to hide in any mode).
    #[serde(default)]
    pub hide_parts: Vec<String>,
    /// When non-empty in `xray_peel`, hides every part NOT in `solo_parts`.
    #[serde(default)]
    pub solo_parts: Vec<String>,
    /// Optional explicit camera eye `[x, y, z]` in metres (Bob Z-up).
    pub camera_at: Option<[f64; 3]>,
    /// Optional explicit camera look-at target `[x, y, z]` in metres.
    pub camera_look: Option<[f64; 3]>,
    /// Optional vertical field-of-view in degrees (`14..95`).
    pub fov_deg: Option<f64>,
    /// Azimuth angle in degrees around target (`0` = front `-Y`, `90` = right `+X`, `180` = back `+Y`, `-90` = left `-X`).
    pub azimuth_deg: Option<f64>,
    /// Elevation angle in degrees above horizon (`-85..+85`, default `24`).
    pub elevation_deg: Option<f64>,
    /// Distance multiplier relative to auto-fitted bounding sphere (`0.3..4.0`, default `1.0`).
    pub distance_scale: Option<f64>,
    /// For `interior_endoscope`: render a `2x2` 4-direction cabin panorama (`Forward`, `Backward`, `Side`, `Ceiling`) in one composite sheet!
    pub panorama_4way: Option<bool>,
    /// For `section_cutaway`: `"diagonal"` (default 3D Dollhouse wall+roof cutaway) | `"y"` (side longitudinal) | `"x"` (transverse cross-section) | `"z"` (horizontal floor-plan).
    pub cut_axis: Option<String>,
    /// Optional custom unit cutting normal `[nx, ny, nz]` (Bob `bisect` removes the `+normal` half-space and keeps `-normal`).
    pub cut_normal: Option<[f64; 3]>,
    /// Optional signed cutting plane offset in metres along `cut_normal` (if omitted, auto-computed through target center!).
    pub cut_offset_m: Option<f64>,
    /// For `section_cutaway`: if `true` (default), slices ONLY outer enclosing shells/roofs/walls/glass so internal seats, gears, poles, and PCBs remain 100% intact! Set `false` to slice ALL parts for a true engineering cross-section.
    pub cut_shells_only: Option<bool>,
    /// Optional exact Bob `clearance(part_a, part_b)` checks to evaluate alongside this probe.
    #[serde(default)]
    pub clearance_pairs: Vec<ClearancePairQuery>,
    /// Optional human-readable label for the Web Studio Spatial Probe Gallery.
    pub label: Option<String>,
    /// Optional visual inspection question; when set (or when `auto_vlm_critique == Some(true)`), automatically inspects the rendered HD probe PNG via modality-tag VLM routing!
    pub critique_question: Option<String>,
    pub auto_vlm_critique: Option<bool>,
}

fn default_hd_tier() -> String {
    "hd".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedProbeGalleryItem {
    pub probe_id: String,
    pub mode: String,
    pub label: String,
    pub quality_tier: String,
    pub width: u32,
    pub height: u32,
    pub spp: u32,
    pub image_url: String,
    pub camera_at: [f64; 3],
    pub camera_look: [f64; 3],
    pub fov_deg: f64,
    pub elapsed_ms: u64,
    pub visible_part_count: usize,
    pub created_at_ms: u128,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetinalPartHit {
    pub part: String,
    pub visible_pixels: u64,
    pub frame_coverage_pct: f64,
    pub screen_bbox_px: Option<[i64; 4]>,
}

// =================================================================================================
// 2. Helper Geometry, Shell Detection & Low-Overhead Bob Raycast Functions
// =================================================================================================

fn part_center_and_size(p: &BobPartReport) -> ([f64; 3], [f64; 3]) {
    let cx = 0.5 * (p.bbox_min[0] + p.bbox_max[0]);
    let cy = 0.5 * (p.bbox_min[1] + p.bbox_max[1]);
    let cz = 0.5 * (p.bbox_min[2] + p.bbox_max[2]);
    let sx = (p.bbox_max[0] - p.bbox_min[0]).abs().max(1e-4);
    let sy = (p.bbox_max[1] - p.bbox_min[1]).abs().max(1e-4);
    let sz = (p.bbox_max[2] - p.bbox_min[2]).abs().max(1e-4);
    ([cx, cy, cz], [sx, sy, sz])
}

/// Checks whether outer shell `shell` spatially encloses `inner` (with slight boundary tolerance).
fn aabb_encloses_part(shell: &BobPartReport, inner: &BobPartReport) -> bool {
    if shell.name == inner.name {
        return false;
    }
    let (_, s_size) = part_center_and_size(shell);
    let (i_ctr, i_size) = part_center_and_size(inner);
    let s_vol_box = s_size[0] * s_size[1] * s_size[2];
    let i_vol_box = i_size[0] * i_size[1] * i_size[2];
    if s_vol_box <= i_vol_box * 1.12 {
        return false;
    }
    let margin_x = s_size[0] * 0.08 + 0.02;
    let margin_y = s_size[1] * 0.08 + 0.02;
    let margin_z = s_size[2] * 0.08 + 0.02;
    let ctr_inside = i_ctr[0] >= shell.bbox_min[0] - 0.01
        && i_ctr[0] <= shell.bbox_max[0] + 0.01
        && i_ctr[1] >= shell.bbox_min[1] - 0.01
        && i_ctr[1] <= shell.bbox_max[1] + 0.01
        && i_ctr[2] >= shell.bbox_min[2] - 0.01
        && i_ctr[2] <= shell.bbox_max[2] + 0.01;
    let box_mostly_inside = inner.bbox_min[0] >= shell.bbox_min[0] - margin_x
        && inner.bbox_max[0] <= shell.bbox_max[0] + margin_x
        && inner.bbox_min[1] >= shell.bbox_min[1] - margin_y
        && inner.bbox_max[1] <= shell.bbox_max[1] + margin_y
        && inner.bbox_min[2] >= shell.bbox_min[2] - margin_z
        && inner.bbox_max[2] <= shell.bbox_max[2] + margin_z;
    ctr_inside && box_mostly_inside
}

/// Identifies enclosing housing / car-body / architectural shell parts suitable for Dollhouse Cutaway
/// (`cut_shells_only = true`) so inner seats, poles, gears, bearings, and PCBs remain intact!
pub fn detect_enclosing_shell_parts(parts: &[BobPartReport]) -> HashSet<String> {
    let mut shells = HashSet::new();
    const SHELL_KEYWORDS: &[&str] = &[
        "body",
        "shell",
        "housing",
        "case",
        "casing",
        "enclosure",
        "cover",
        "lid",
        "roof",
        "ceiling",
        "wall",
        "facade",
        "dome",
        "vault",
        "glass",
        "glazing",
        "window",
        "windscreen",
        "door",
        "livery",
        "skirt",
        "shroud",
        "hood",
        "duct",
        "ac_grille",
        "roof_ac",
        "fuselage",
        "hull",
        "cabin_ext",
    ];
    const NEVER_SHELL_KEYWORDS: &[&str] = &[
        "seat",
        "pole",
        "strap",
        "lcd",
        "pis",
        "console",
        "gear",
        "pinion",
        "bearing",
        "axle",
        "shaft",
        "bolt",
        "screw",
        "pcb",
        "motor",
        "stator",
        "rotor",
        "wheel",
        "bogie",
        "rail",
        "floor",
        "ground",
        "skyline",
        "workbench",
        "esd_mat",
    ];

    for p in parts {
        if is_backdrop_or_environment_part(&p.name, &p.material) {
            continue;
        }
        let low = p.name.to_ascii_lowercase();
        if NEVER_SHELL_KEYWORDS.iter().any(|k| low.contains(k)) && !low.contains("enddoor") {
            continue;
        }
        let keyword_match = SHELL_KEYWORDS.iter().any(|k| low.contains(k));
        let encloses_count = parts
            .iter()
            .filter(|other| {
                !is_backdrop_or_environment_part(&other.name, &other.material)
                    && aabb_encloses_part(p, other)
            })
            .count();
        if keyword_match || encloses_count >= 2 {
            shells.insert(p.name.clone());
        }
    }
    shells
}

/// Runs a super-fast (`~25-60ms`) raycast-only `bob eval --json --visibility --size WxH` without path tracing!
async fn run_fast_visibility_and_log_eval(
    vendor_bob_dir: &Path,
    normalized_script: &str,
    vis_w: u32,
    vis_h: u32,
) -> Result<Value, String> {
    let c3d = Cartridge3dStudio::new(vendor_bob_dir);
    let bob = c3d.resolve_bob_binary(false);
    let mut cmd = Command::new(&bob);
    cmd.arg("eval")
        .arg("--json")
        .arg("--visibility")
        .arg("--frames")
        .arg("1")
        .arg("--size")
        .arg(format!("{vis_w}x{vis_h}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed spawning bob visibility probe: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(normalized_script.as_bytes()).await;
    }
    let out = child
        .wait_with_output()
        .await
        .map_err(|e| format!("Failed awaiting bob visibility probe: {e}"))?;
    let stdout_str = String::from_utf8_lossy(&out.stdout);
    let parsed: Value = serde_json::from_str(stdout_str.trim())
        .map_err(|e| format!("Invalid bob visibility JSON: {e}"))?;
    if !parsed.get("ok").and_then(Value::as_bool).unwrap_or(false) {
        let err = parsed
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("bob visibility eval failed");
        return Err(omnirattle_cartridge_3d::format_bob_error_with_context(
            normalized_script,
            err,
        ));
    }
    Ok(parsed)
}

fn extract_retinal_hits(vis_json: &Value, total_px: u64) -> Vec<RetinalPartHit> {
    let mut hits = Vec::new();
    let denom = (total_px.max(1)) as f64;
    if let Some(parts_map) = vis_json
        .get("visibility")
        .and_then(|v| v.get("parts"))
        .and_then(Value::as_object)
    {
        for (name, entry) in parts_map {
            let px = entry
                .get("visible_pixels")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if px == 0 {
                continue;
            }
            let bbox = entry
                .get("visible_bbox_px")
                .and_then(Value::as_array)
                .and_then(|arr| {
                    if arr.len() >= 4 {
                        Some([
                            arr[0].as_i64().unwrap_or(0),
                            arr[1].as_i64().unwrap_or(0),
                            arr[2].as_i64().unwrap_or(0),
                            arr[3].as_i64().unwrap_or(0),
                        ])
                    } else {
                        None
                    }
                });
            hits.push(RetinalPartHit {
                part: name.clone(),
                visible_pixels: px,
                frame_coverage_pct: ((px as f64 / denom) * 10000.0).round() / 100.0,
                screen_bbox_px: bbox,
            });
        }
    }
    hits.sort_by(|a, b| b.visible_pixels.cmp(&a.visible_pixels));
    hits
}

fn resolve_quality_tier_dimensions(tier: &str, aspect_16_9: bool, has_gpu: bool) -> (u32, u32, u32) {
    match tier.trim().to_ascii_lowercase().as_str() {
        "draft" | "fast" => {
            if aspect_16_9 {
                (896, 504, if has_gpu { 16 } else { 10 })
            } else {
                (800, 600, if has_gpu { 16 } else { 10 })
            }
        }
        "2k" | "qhd" | "high" => {
            if has_gpu {
                if aspect_16_9 {
                    (1920, 1080, 56)
                } else {
                    (1600, 1200, 56)
                }
            } else if aspect_16_9 {
                (1280, 720, 24)
            } else {
                (1152, 864, 24)
            }
        }
        "4k" | "ultra" | "master" => {
            if has_gpu {
                if aspect_16_9 {
                    (2560, 1440, 88)
                } else {
                    (2048, 1536, 88)
                }
            } else if aspect_16_9 {
                (1600, 900, 32)
            } else {
                (1440, 1080, 32)
            }
        }
        _ => {
            // Default `"hd"` tier: crisp 1280x720 (16:9) or 1280x960 (4:3) @ 32 spp on GPU!
            if has_gpu {
                if aspect_16_9 {
                    (1280, 720, 32)
                } else {
                    (1280, 960, 32)
                }
            } else if aspect_16_9 {
                (960, 540, 16)
            } else {
                (896, 672, 16)
            }
        }
    }
}

fn compute_target_bounds(
    parts: &[BobPartReport],
    target_names: &[String],
) -> ([f64; 3], [f64; 3], bool) {
    if !target_names.is_empty() {
        let wanted: HashSet<String> = target_names
            .iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .collect();
        let matched: Vec<&BobPartReport> = parts
            .iter()
            .filter(|p| {
                let low = p.name.to_ascii_lowercase();
                wanted.contains(&low) || wanted.iter().any(|w| !w.is_empty() && low.contains(w))
            })
            .collect();
        if !matched.is_empty() {
            let mut min_v = [f64::INFINITY; 3];
            let mut max_v = [f64::NEG_INFINITY; 3];
            for p in matched {
                for k in 0..3 {
                    min_v[k] = min_v[k].min(p.bbox_min[k]);
                    max_v[k] = max_v[k].max(p.bbox_max[k]);
                }
            }
            return (min_v, max_v, true);
        }
    }
    let (min_v, max_v, _) = compute_primary_subject_bounds(parts);
    (min_v, max_v, false)
}

/// Active Raycast Cavity Autolocator:
/// For interior models (especially arrayed multi-car trains like Shenzhen Metro where `X=0` is an inter-car
/// gangway door rather than the middle of a passenger saloon!), tests 4 candidate interior camera poses
/// via ultra-fast `120x90` Bob raycast and picks the pose that sees the richest diversity of interior parts!
async fn autolocate_best_interior_camera(
    vendor_bob_dir: &Path,
    diag_base_script: &str,
    parts: &[BobPartReport],
    target_names: &[String],
) -> ([f64; 3], [f64; 3], [f64; 3]) {
    let shells = detect_enclosing_shell_parts(parts);

    // Collect candidate cavity boxes `[min, max]`:
    // If `target_names` is empty and enclosing shells exist (like `mid_body_4`, `cab_body_f_0`, `arm_base_housing`),
    // generate candidate poses directly INSIDE the primary habitable shell boxes so we NEVER place an interior
    // camera out on empty railway tracks or background plazas!
    let mut cavity_boxes: Vec<([f64; 3], [f64; 3])> = Vec::new();
    if !target_names.is_empty() {
        let (mn, mx, _) = compute_target_bounds(parts, target_names);
        cavity_boxes.push((mn, mx));
    } else {
        let mut shell_parts: Vec<&BobPartReport> = parts
            .iter()
            .filter(|p| {
                if !shells.contains(&p.name) {
                    return false;
                }
                let low = p.name.to_ascii_lowercase();
                // Prefer main structural hulls/bodies/rooms over thin window gaskets or roof AC grilles
                !low.contains("grille")
                    && !low.contains("duct")
                    && !low.contains("gasket")
                    && !low.contains("livery")
                    && !low.contains("headlight")
                    && !low.contains("skirt")
            })
            .collect();
        shell_parts.sort_by(|a, b| {
            let (_, sa) = part_center_and_size(a);
            let (_, sb) = part_center_and_size(b);
            let va = sa[0] * sa[1] * sa[2];
            let vb = sb[0] * sb[1] * sb[2];
            vb.partial_cmp(&va).unwrap_or(std::cmp::Ordering::Equal)
        });
        for sp in shell_parts.into_iter().take(4) {
            cavity_boxes.push((sp.bbox_min, sp.bbox_max));
        }
        if cavity_boxes.is_empty() {
            let (mn, mx, _) = compute_primary_subject_bounds(parts);
            cavity_boxes.push((mn, mx));
        }
    }

    let primary_box = cavity_boxes[0];
    let ref_span = [
        (primary_box.1[0] - primary_box.0[0]).max(0.08),
        (primary_box.1[1] - primary_box.0[1]).max(0.08),
        (primary_box.1[2] - primary_box.0[2]).max(0.08),
    ];

    let mut candidates: Vec<([f64; 3], [f64; 3], [f64; 3])> = Vec::new();
    for (b_min, b_max) in &cavity_boxes {
        let sx = (b_max[0] - b_min[0]).max(0.08);
        let sy = (b_max[1] - b_min[1]).max(0.08);
        let sz = (b_max[2] - b_min[2]).max(0.08);
        let cx = 0.5 * (b_min[0] + b_max[0]);
        let cy = 0.5 * (b_min[1] + b_max[1]);
        let z_eye = b_min[2] + sz * 0.52;
        let z_look = b_min[2] + sz * 0.46;

        if sx >= sy * 2.4 {
            let look_ahead = (sy * 3.4).clamp(0.12, sx * 0.42);
            candidates.push((
                [cx - look_ahead * 0.42, cy + sy * 0.03, z_eye],
                [cx + look_ahead * 0.58, cy - sy * 0.02, z_look],
                [sx, sy, sz],
            ));
            if sx > sy * 12.0 {
                // Multi-car single-mesh array: also probe 1/12th span offset inside a single car bay!
                let x_bay = cx + sx / 12.0;
                candidates.push((
                    [x_bay - look_ahead * 0.42, cy + sy * 0.03, z_eye],
                    [x_bay + look_ahead * 0.58, cy - sy * 0.02, z_look],
                    [sx / 6.0, sy, sz],
                ));
            }
        } else if sy >= sx * 2.4 {
            let look_ahead = (sx * 3.4).clamp(0.12, sy * 0.42);
            candidates.push((
                [cx + sx * 0.03, cy - look_ahead * 0.42, z_eye],
                [cx - sx * 0.02, cy + look_ahead * 0.58, z_look],
                [sx, sy, sz],
            ));
        } else {
            let r_step = (sx.min(sy) * 0.28).max(0.03);
            candidates.push((
                [cx - r_step, cy - r_step * 0.55, z_eye],
                [cx + r_step * 0.9, cy + r_step * 0.45, z_look],
                [sx, sy, sz],
            ));
        }
    }

    let mut best_pose = candidates[0];
    let mut best_score = f64::NEG_INFINITY;

    for &(at, look, spn) in &candidates {
        let probe_s = format!(
            "{diag_base_script}\ncamera(({:.4}, {:.4}, {:.4}), ({:.4}, {:.4}, {:.4}), fov=72)",
            at[0], at[1], at[2], look[0], look[1], look[2]
        );
        if let Ok(vis) = run_fast_visibility_and_log_eval(vendor_bob_dir, &probe_s, 120, 90).await {
            let hits = extract_retinal_hits(&vis, 120 * 90);
            let total_cov_pct: f64 = hits.iter().map(|h| h.frame_coverage_pct).sum();
            let non_bg_hits: Vec<&RetinalPartHit> = hits
                .iter()
                .filter(|h| !is_backdrop_or_environment_part(&h.part, ""))
                .collect();
            let non_bg_cov_pct: f64 = non_bg_hits.iter().map(|h| h.frame_coverage_pct).sum();
            let distinct = non_bg_hits.len() as f64;
            let interior_hits = non_bg_hits
                .iter()
                .filter(|h| !shells.contains(&h.part))
                .count() as f64;
            let max_single_pct = non_bg_hits
                .first()
                .map(|h| h.frame_coverage_pct)
                .unwrap_or(100.0);
            let block_penalty = if max_single_pct > 90.0 { 22.0 } else { 0.0 };
            // Heavy penalty if >40% of the view is open sky or outdoor ground/ballast!
            let sky_or_outdoor_penalty = if non_bg_cov_pct < 55.0 || total_cov_pct < 60.0 {
                30.0
            } else {
                0.0
            };
            let score =
                interior_hits * 5.0 + distinct * 1.6 + non_bg_cov_pct * 0.15 - block_penalty - sky_or_outdoor_penalty;
            if score > best_score {
                best_score = score;
                best_pose = (at, look, spn);
            }
        }
    }

    let _ = ref_span;
    best_pose
}

// =================================================================================================
// 3. 360° Spatial Structure, Occlusion & Exact Clearance Scanner
// =================================================================================================

pub async fn diagnose_spatial_hierarchy_and_occlusion(
    vendor_bob_dir: &Path,
    raw_script: &str,
    req: &SpatialDiagnoseRequest,
) -> Result<Value, String> {
    let t0 = Instant::now();
    let normalized = normalize_bob_pipe_precedence(raw_script);
    let c3d = Cartridge3dStudio::new(vendor_bob_dir);
    let (parts, hero_json) = c3d.inspect_parts_and_visibility(&normalized).await?;

    let (subj_min, subj_max, excluded_backdrops) = compute_primary_subject_bounds(&parts);
    let sx = (subj_max[0] - subj_min[0]).max(0.05);
    let sy = (subj_max[1] - subj_min[1]).max(0.05);
    let sz = (subj_max[2] - subj_min[2]).max(0.05);
    let cross = sy.max(sz);
    let focus_cx = if sx > cross * 4.5 {
        subj_max[0] - (cross * 1.8).min(sx * 0.45)
    } else {
        0.5 * (subj_min[0] + subj_max[0])
    };
    let focus_cy = 0.5 * (subj_min[1] + subj_max[1]);
    let focus_cz = 0.5 * (subj_min[2] + subj_max[2]);
    let dist = (sx.min(cross * 4.0).max(cross) * 1.85).max(0.25);

    let diag_base = strip_fog_and_camera_for_diagnostic_view(&normalized);
    let probe_cams = [
        ("front", [focus_cx, subj_min[1] - dist, focus_cz + sz * 0.15]),
        ("back", [focus_cx, subj_max[1] + dist, focus_cz + sz * 0.15]),
        ("right", [subj_max[0] + cross * 2.2, focus_cy, focus_cz + sz * 0.1]),
        ("left", [subj_min[0] - cross * 2.2, focus_cy, focus_cz + sz * 0.1]),
        ("top", [focus_cx, focus_cy - 0.001, subj_max[2] + dist]),
        ("bottom", [focus_cx, focus_cy - 0.001, subj_min[2] - dist]),
    ];

    let mut omni_vis: HashMap<String, u64> = HashMap::new();
    let mut bottom_vis: HashMap<String, u64> = HashMap::new();
    for p in &parts {
        if let Some(hpx) = p.visible_pixels {
            *omni_vis.entry(p.name.clone()).or_insert(0) += hpx;
        }
    }

    for (tag, eye) in &probe_cams {
        let s = format!(
            "{diag_base}\ncamera(({:.4}, {:.4}, {:.4}), ({focus_cx:.4}, {focus_cy:.4}, {focus_cz:.4}), fov=40)",
            eye[0], eye[1], eye[2]
        );
        if let Ok(vj) = run_fast_visibility_and_log_eval(vendor_bob_dir, &s, 200, 200).await
            && let Some(pm) = vj
                .get("visibility")
                .and_then(|v| v.get("parts"))
                .and_then(Value::as_object)
        {
            for (pname, pentry) in pm {
                let px = pentry
                    .get("visible_pixels")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                if *tag == "bottom" {
                    bottom_vis.insert(pname.clone(), px);
                } else {
                    *omni_vis.entry(pname.clone()).or_insert(0) += px;
                }
            }
        }
    }

    let shells = detect_enclosing_shell_parts(&parts);
    let backdrop_set: HashSet<String> = excluded_backdrops.iter().cloned().collect();

    let mut classified = Vec::with_capacity(parts.len());
    let mut interior_occluded_names = Vec::new();
    let mut underside_only_names = Vec::new();

    for p in &parts {
        let (ctr, sz_m) = part_center_and_size(p);
        let hero_px = p.visible_pixels.unwrap_or(0);
        let non_bottom_px = *omni_vis.get(&p.name).unwrap_or(&0);
        let bot_px = *bottom_vis.get(&p.name).unwrap_or(&0);

        let enclosed_by: Vec<String> = parts
            .iter()
            .filter(|cand| shells.contains(&cand.name) && aabb_encloses_part(cand, p))
            .map(|c| c.name.clone())
            .collect();

        let role = if backdrop_set.contains(&p.name) {
            "backdrop_environment"
        } else if non_bottom_px <= 12 && bot_px > 20 && enclosed_by.is_empty() {
            underside_only_names.push(p.name.clone());
            "underside_only"
        } else if non_bottom_px <= 18 || (!enclosed_by.is_empty() && hero_px < 25 && !shells.contains(&p.name)) {
            interior_occluded_names.push(p.name.clone());
            "interior_occluded"
        } else {
            "exterior_subject"
        };

        classified.push(PartSpatialClassification {
            name: p.name.clone(),
            material: p.material.clone(),
            faces: p.faces,
            watertight: p.watertight,
            bbox_min_m: p.bbox_min,
            bbox_max_m: p.bbox_max,
            center_m: [
                (ctr[0] * 10000.0).round() / 10000.0,
                (ctr[1] * 10000.0).round() / 10000.0,
                (ctr[2] * 10000.0).round() / 10000.0,
            ],
            size_m: [
                (sz_m[0] * 10000.0).round() / 10000.0,
                (sz_m[1] * 10000.0).round() / 10000.0,
                (sz_m[2] * 10000.0).round() / 10000.0,
            ],
            spatial_role: role.to_string(),
            hero_visible_px: hero_px,
            omni_exterior_visible_px: non_bottom_px + bot_px,
            bottom_visible_px: bot_px,
            enclosed_by_shells: enclosed_by,
        });
    }

    // Optional exact Bob `clearance(a, b)` & `section(part, z)` geometric log queries
    let mut measurement_logs = Vec::new();
    if !req.clearance_pairs.is_empty() || !req.section_slices.is_empty() {
        let valid_names: HashSet<&str> = parts.iter().map(|p| p.name.as_str()).collect();
        let mut query_lines = Vec::new();
        for cp in &req.clearance_pairs {
            if valid_names.contains(cp.part_a.as_str()) && valid_names.contains(cp.part_b.as_str()) {
                query_lines.push(format!(
                    "print(\"CLEARANCE {} <-> {}:\")\nclearance({}, {})",
                    cp.part_a, cp.part_b, cp.part_a, cp.part_b
                ));
            }
        }
        for sl in &req.section_slices {
            if valid_names.contains(sl.part.as_str()) {
                query_lines.push(format!(
                    "print(\"SECTION {} @ z={:.4}:\")\nsection({}, {:.4})",
                    sl.part, sl.z_m, sl.part, sl.z_m
                ));
            }
        }
        if !query_lines.is_empty() {
            let q_script = format!("{normalized}\n{}", query_lines.join("\n"));
            if let Ok(qj) = run_fast_visibility_and_log_eval(vendor_bob_dir, &q_script, 64, 64).await
                && let Some(arr) = qj.get("log").and_then(Value::as_array)
            {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        measurement_logs.push(s.to_string());
                    }
                }
            }
        }
    }

    // Synthesize ready-to-call `spatial_probe_3d` recipes tailored to THIS model's occluded interior & scale!
    let mut recommended_probes = vec![json!({
        "purpose": "360° 全向六视图巡检（自动过滤远景天际线/地面与雾气，含底盘仰视图）",
        "tool": "spatial_probe_3d",
        "args": {
            "mode": "orbit_6view",
            "quality_tier": "hd"
        }
    })];

    if !interior_occluded_names.is_empty() {
        let (auto_at, auto_look, _) =
            autolocate_best_interior_camera(vendor_bob_dir, &diag_base, &parts, &[]).await;
        recommended_probes.push(json!({
            "purpose": format!("进入腔体/车厢内部第一人称四向全景内窥（检视 {} 个外部不可见的内部构件）", interior_occluded_names.len()),
            "tool": "spatial_probe_3d",
            "args": {
                "mode": "interior_endoscope",
                "quality_tier": "hd",
                "panorama_4way": true,
                "camera_at": [
                    (auto_at[0] * 1000.0).round() / 1000.0,
                    (auto_at[1] * 1000.0).round() / 1000.0,
                    (auto_at[2] * 1000.0).round() / 1000.0
                ],
                "camera_look": [
                    (auto_look[0] * 1000.0).round() / 1000.0,
                    (auto_look[1] * 1000.0).round() / 1000.0,
                    (auto_look[2] * 1000.0).round() / 1000.0
                ]
            }
        }));
        recommended_probes.push(json!({
            "purpose": "三维娃娃屋斜剖透视图（仅剖开外壳/车顶/玻璃，完整保留并照亮内部座椅/立柱/齿轮/电路）",
            "tool": "spatial_probe_3d",
            "args": {
                "mode": "section_cutaway",
                "cut_axis": "diagonal",
                "cut_shells_only": true,
                "quality_tier": "hd"
            }
        }));
    }

    if !underside_only_names.is_empty() {
        recommended_probes.push(json!({
            "purpose": format!("底盘/转向架/底部结构微距特写（检视 {} 个底部构件）", underside_only_names.len()),
            "tool": "spatial_probe_3d",
            "args": {
                "mode": "zoom_macro",
                "target_parts": underside_only_names.iter().take(4).cloned().collect::<Vec<_>>(),
                "elevation_deg": -18.0,
                "azimuth_deg": 35.0,
                "quality_tier": "hd"
            }
        }));
    }

    let _ = hero_json;
    let shell_list: BTreeMap<_, _> = shells.iter().map(|s| (s.clone(), true)).collect();

    Ok(json!({
        "ok": true,
        "elapsed_ms": t0.elapsed().as_millis() as u64,
        "total_parts": parts.len(),
        "primary_subject_bbox_m": {
            "min": subj_min,
            "max": subj_max,
            "span": [sx, sy, sz],
        },
        "excluded_backdrop_parts": excluded_backdrops,
        "detected_enclosing_shells": shell_list.keys().cloned().collect::<Vec<_>>(),
        "interior_occluded_count": interior_occluded_names.len(),
        "interior_occluded_parts": interior_occluded_names,
        "underside_only_parts": underside_only_names,
        "exact_geometric_measurements": measurement_logs,
        "parts": classified,
        "recommended_probes": recommended_probes,
    }))
}

// =================================================================================================
// 4. Non-Destructive Multi-Mode Spatial Probe Renderer (`execute_spatial_probe_render`)
// =================================================================================================

async fn render_single_bob_png(
    vendor_bob_dir: &Path,
    script: &str,
    out_png: &Path,
    width: u32,
    height: u32,
    spp: u32,
    prefer_gpu: bool,
) -> Result<(), String> {
    if let Some(parent) = out_png.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    let c3d = Cartridge3dStudio::new(vendor_bob_dir);
    let bob = c3d.resolve_bob_binary(prefer_gpu);
    let mut cmd = Command::new(&bob);
    cmd.arg("eval")
        .arg("-q")
        .arg("--frames")
        .arg("1")
        .arg("--size")
        .arg(format!("{width}x{height}"))
        .arg("--spp")
        .arg(spp.to_string())
        .arg("--render")
        .arg(out_png)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed spawning bob-gpu spatial probe render: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(script.as_bytes()).await;
    }
    let out = child
        .wait_with_output()
        .await
        .map_err(|e| format!("Failed awaiting bob-gpu spatial probe render: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Spatial probe render failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

async fn stitch_grid_via_ffmpeg(
    inputs: &[PathBuf],
    layout: &str,
    out_png: &Path,
) -> Result<(), String> {
    let mut ff = Command::new("ffmpeg");
    ff.arg("-y").arg("-loglevel").arg("error");
    for p in inputs {
        ff.arg("-i").arg(p);
    }
    ff.arg("-filter_complex")
        .arg(format!("xstack=inputs={}:layout={layout}", inputs.len()))
        .arg("-frames:v")
        .arg("1")
        .arg(out_png);
    let out = ff
        .output()
        .await
        .map_err(|e| format!("Failed invoking ffmpeg grid stitcher: {e}"))?;
    if !out.status.success() || !out_png.exists() {
        return Err(format!(
            "ffmpeg grid stitch failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

pub fn load_saved_probe_gallery(workspace_root: &Path, space_id: i64) -> Vec<SavedProbeGalleryItem> {
    let ws_dir = space_workspace_dir(workspace_root, space_id);
    let manifest_path = ws_dir.join("spatial_probes.json");
    std::fs::read_to_string(manifest_path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<SavedProbeGalleryItem>>(&s).ok())
        .unwrap_or_default()
}

fn append_probe_to_gallery(
    workspace_root: &Path,
    space_id: i64,
    item: SavedProbeGalleryItem,
) -> Vec<SavedProbeGalleryItem> {
    let ws_dir = space_workspace_dir(workspace_root, space_id);
    let _ = std::fs::create_dir_all(&ws_dir);
    let manifest_path = ws_dir.join("spatial_probes.json");
    let mut items = load_saved_probe_gallery(workspace_root, space_id);
    items.retain(|x| x.probe_id != item.probe_id);
    items.insert(0, item);
    items.truncate(24);
    if let Ok(pretty) = serde_json::to_string_pretty(&items) {
        let _ = std::fs::write(manifest_path, pretty);
    }
    items
}

#[allow(clippy::too_many_arguments)]
pub async fn execute_spatial_probe_render(
    workspace_root: &Path,
    vendor_bob_dir: &Path,
    artifacts_dir: &Path,
    store: &Arc<StudioStore>,
    space_id: i64,
    raw_script: &str,
    req: &SpatialProbeRequest,
    active_auth: Option<&DecryptedProviderAuth>,
    active_model_id: Option<&str>,
) -> Result<Value, String> {
    let t0 = Instant::now();
    let normalized = normalize_bob_pipe_precedence(raw_script);
    let c3d = Cartridge3dStudio::new(vendor_bob_dir);
    let has_gpu = c3d
        .resolve_bob_binary(true)
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.contains("gpu"));

    let (parts, _) = c3d.inspect_parts_and_visibility(&normalized).await?;
    if parts.is_empty() {
        return Err("当前场景没有任何可渲染的三维实体零件".into());
    }

    let mode = req.mode.trim().to_ascii_lowercase();
    let diag_base = strip_fog_and_camera_for_diagnostic_view(&normalized);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(1);
    let short_stamp = now_ms % 1_000_000;
    let probe_id = format!("probe_{}_{}", mode.replace('-', "_"), short_stamp);
    let out_filename = format!("space_{space_id}_{probe_id}.png");
    let out_png_path = artifacts_dir.join(&out_filename);

    // Build optional non-destructive `del("...")` exclusions (`hide_parts` or `solo_parts`)
    let mut del_set: HashSet<String> = HashSet::new();
    if !req.solo_parts.is_empty() {
        let keep: HashSet<String> = req
            .solo_parts
            .iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .collect();
        for p in &parts {
            let low = p.name.to_ascii_lowercase();
            if !keep.contains(&low) && !keep.iter().any(|k| !k.is_empty() && low.contains(k)) {
                del_set.insert(p.name.clone());
            }
        }
    }
    for hp in &req.hide_parts {
        let h_low = hp.trim().to_ascii_lowercase();
        for p in &parts {
            if p.name.to_ascii_lowercase() == h_low {
                del_set.insert(p.name.clone());
            }
        }
    }
    let del_lines: String = del_set
        .iter()
        .map(|n| format!("del(\"{n}\")"))
        .collect::<Vec<_>>()
        .join("\n");

    let mut final_w: u32;
    let mut final_h: u32;
    let final_spp: u32;
    let primary_cam_at: [f64; 3];
    let primary_cam_look: [f64; 3];
    let primary_fov: f64;
    let mut visibility_probe_script: String;
    let mode_label: String;

    match mode.as_str() {
        "orbit_6view" | "turntable_6view" | "6view" => {
            let (b_min, b_max, _) = compute_target_bounds(&parts, &req.target_parts);
            let sx = (b_max[0] - b_min[0]).max(0.04);
            let sy = (b_max[1] - b_min[1]).max(0.04);
            let sz = (b_max[2] - b_min[2]).max(0.04);
            let cross = sy.max(sz);
            let (focus_cx, eff_sx) = if req.target_parts.is_empty() && sx > cross * 4.5 {
                let win = (cross * 3.8).min(sx);
                (b_max[0] - win * 0.46, win)
            } else {
                (0.5 * (b_min[0] + b_max[0]), sx)
            };
            let focus_cy = 0.5 * (b_min[1] + b_max[1]);
            let focus_cz = 0.5 * (b_min[2] + b_max[2]);
            let span = eff_sx.max(sy).max(sz);
            let dist = (span * 1.68 * req.distance_scale.unwrap_or(1.0).clamp(0.35, 3.5)).max(0.16);

            let panel_px = match req.quality_tier.to_ascii_lowercase().as_str() {
                "draft" => 440,
                "2k" | "4k" => 800,
                _ => 640,
            };
            final_spp = if has_gpu { 20 } else { 12 };
            final_w = panel_px * 3;
            final_h = panel_px * 2;
            primary_cam_at = [focus_cx + dist * 0.72, focus_cy - dist * 0.85, focus_cz + dist * 0.45];
            primary_cam_look = [focus_cx, focus_cy, focus_cz];
            primary_fov = 36.0;
            mode_label = req.label.clone().unwrap_or_else(|| "360° 全向六视图 (含背面与底盘仰视)".into());

            let angles: [(&str, [f64; 3], [f64; 3], f64); 6] = [
                (
                    "hero_fl",
                    [focus_cx + dist * 0.72, focus_cy - dist * 0.88, focus_cz + dist * 0.44],
                    [focus_cx, focus_cy, focus_cz],
                    36.0,
                ),
                (
                    "rear_br",
                    [focus_cx - dist * 0.72, focus_cy + dist * 0.88, focus_cz + dist * 0.44],
                    [focus_cx, focus_cy, focus_cz],
                    36.0,
                ),
                (
                    "front",
                    [focus_cx, b_min[1] - dist * 1.05, focus_cz + sz * 0.08],
                    [focus_cx, focus_cy, focus_cz],
                    35.0,
                ),
                (
                    "right",
                    [
                        if sx > cross * 4.5 && req.target_parts.is_empty() {
                            b_max[0] + cross * 2.1
                        } else {
                            focus_cx + eff_sx * 0.5 + dist * 0.92
                        },
                        focus_cy,
                        focus_cz + sz * 0.08,
                    ],
                    [
                        if sx > cross * 4.5 && req.target_parts.is_empty() {
                            b_max[0] - cross * 0.6
                        } else {
                            focus_cx
                        },
                        focus_cy,
                        focus_cz,
                    ],
                    35.0,
                ),
                (
                    "top",
                    [focus_cx, focus_cy - 0.001, b_max[2] + dist * 1.08],
                    [focus_cx, focus_cy, focus_cz],
                    38.0,
                ),
                (
                    "bottom_underside",
                    [focus_cx, focus_cy - dist * 0.22, b_min[2] - dist * 0.95],
                    [focus_cx, focus_cy, b_min[2] + sz * 0.25],
                    38.0,
                ),
            ];

            let mut panel_paths = Vec::with_capacity(6);
            for (idx, (tag, eye, lk, fv)) in angles.iter().enumerate() {
                let p_path = artifacts_dir.join(format!("space_{space_id}_{probe_id}_p{idx}_{tag}.png"));
                let under_fill = if *tag == "bottom_underside" {
                    format!(
                        "\nlight(\"point\", at=({:.4}, {:.4}, {:.4}), power={:.1}, color=\"#fffaf0\")",
                        eye[0],
                        eye[1],
                        eye[2],
                        (dist * dist * 18.0).clamp(12.0, 4500.0)
                    )
                } else {
                    String::new()
                };
                let s = format!(
                    "{diag_base}\n{del_lines}{under_fill}\ncamera(({:.4}, {:.4}, {:.4}), ({:.4}, {:.4}, {:.4}), fov={fv:.1})\nrender(frames=1, size=({panel_px}, {panel_px}), spp={final_spp}, bounces=4, denoise=true)",
                    eye[0], eye[1], eye[2], lk[0], lk[1], lk[2]
                );
                render_single_bob_png(vendor_bob_dir, &s, &p_path, panel_px, panel_px, final_spp, has_gpu).await?;
                panel_paths.push(p_path);
            }

            if stitch_grid_via_ffmpeg(
                &panel_paths,
                "0_0|w0_0|w0+w0_0|0_h0|w0_h0|w0+w0_h0",
                &out_png_path,
            )
            .await
            .is_err()
            {
                let _ = tokio::fs::copy(&panel_paths[0], &out_png_path).await;
                final_w = panel_px;
                final_h = panel_px;
            }
            for p in &panel_paths {
                let _ = tokio::fs::remove_file(p).await;
            }
            visibility_probe_script = format!(
                "{diag_base}\n{del_lines}\ncamera(({:.4}, {:.4}, {:.4}), ({:.4}, {:.4}, {:.4}), fov=36)",
                primary_cam_at[0], primary_cam_at[1], primary_cam_at[2],
                primary_cam_look[0], primary_cam_look[1], primary_cam_look[2]
            );
        }

        "interior_endoscope" | "endoscope" | "interior" | "inside" => {
            let (auto_at, auto_look, cav_span) =
                autolocate_best_interior_camera(vendor_bob_dir, &diag_base, &parts, &req.target_parts).await;
            primary_cam_at = req.camera_at.unwrap_or(auto_at);
            primary_cam_look = req.camera_look.unwrap_or(auto_look);
            primary_fov = req.fov_deg.unwrap_or(70.0).clamp(35.0, 95.0);

            let dx = primary_cam_look[0] - primary_cam_at[0];
            let dy = primary_cam_look[1] - primary_cam_at[1];
            let dz = primary_cam_look[2] - primary_cam_at[2];
            let fwd_len = (dx * dx + dy * dy + dz * dz).sqrt().max(0.05);
            let fx = dx / fwd_len;
            let fy = dy / fwd_len;
            let fz = dz / fwd_len;
            // Lateral right vector = forward x Z_up
            let rx_raw = fy;
            let ry_raw = -fx;
            let r_len = (rx_raw * rx_raw + ry_raw * ry_raw).sqrt().max(1e-4);
            let rx = rx_raw / r_len;
            let ry = ry_raw / r_len;

            // Calibrated warm interior fill lights along camera corridor so enclosed cabins are bright & crisp!
            let cross_d = cav_span[1].min(cav_span[2]).clamp(0.08, 12.0);
            let lamp_power = (cross_d * cross_d * 5.2).clamp(2.5, 95.0);
            let step_m = (cross_d * 1.4).clamp(0.06, 6.5);
            let interior_lamps = format!(
                "light(\"point\", at=({:.4}, {:.4}, {:.4}), power={lamp_power:.2}, color=\"#fff9ee\")\n\
                 light(\"point\", at=({:.4}, {:.4}, {:.4}), power={lamp_power:.2}, color=\"#fff9ee\")\n\
                 light(\"point\", at=({:.4}, {:.4}, {:.4}), power={:.2}, color=\"#eef6ff\")",
                primary_cam_at[0] + fx * 0.25 * step_m,
                primary_cam_at[1] + fy * 0.25 * step_m,
                primary_cam_at[2] + cross_d * 0.22,
                primary_cam_at[0] + fx * 1.25 * step_m,
                primary_cam_at[1] + fy * 1.25 * step_m,
                primary_cam_at[2] + cross_d * 0.22,
                primary_cam_at[0] - fx * 0.65 * step_m,
                primary_cam_at[1] - fy * 0.65 * step_m,
                primary_cam_at[2] + cross_d * 0.18,
                lamp_power * 0.75
            );

            let want_pano = req.panorama_4way.unwrap_or(req.camera_look.is_none());
            if want_pano {
                let (pw, ph, spp) = match req.quality_tier.to_ascii_lowercase().as_str() {
                    "draft" => (512, 288, if has_gpu { 12 } else { 8 }),
                    "2k" | "4k" => (960, 540, if has_gpu { 32 } else { 18 }),
                    _ => (768, 432, if has_gpu { 20 } else { 12 }),
                };
                final_spp = spp;
                final_w = pw * 2;
                final_h = ph * 2;
                mode_label = req
                    .label
                    .clone()
                    .unwrap_or_else(|| "腔体/车厢内部四向全景内窥镜 (前视/后视/侧窗座椅/仰视顶棚)".into());

                let dirs: [(&str, [f64; 3]); 4] = [
                    (
                        "fwd",
                        [
                            primary_cam_at[0] + fx * fwd_len,
                            primary_cam_at[1] + fy * fwd_len,
                            primary_cam_at[2] + fz * fwd_len,
                        ],
                    ),
                    (
                        "back",
                        [
                            primary_cam_at[0] - fx * fwd_len,
                            primary_cam_at[1] - fy * fwd_len,
                            primary_cam_at[2] - fz * 0.3 * fwd_len,
                        ],
                    ),
                    (
                        "side",
                        [
                            primary_cam_at[0] + (fx * 0.45 + rx * 0.89) * cross_d * 1.5,
                            primary_cam_at[1] + (fy * 0.45 + ry * 0.89) * cross_d * 1.5,
                            primary_cam_at[2] - cross_d * 0.12,
                        ],
                    ),
                    (
                        "ceiling",
                        [
                            primary_cam_at[0] + fx * cross_d * 1.4,
                            primary_cam_at[1] + fy * cross_d * 1.4,
                            primary_cam_at[2] + cross_d * 0.72,
                        ],
                    ),
                ];

                let mut panel_paths = Vec::with_capacity(4);
                for (idx, (tag, lk)) in dirs.iter().enumerate() {
                    let p_path = artifacts_dir.join(format!("space_{space_id}_{probe_id}_i{idx}_{tag}.png"));
                    let s = format!(
                        "{diag_base}\n{del_lines}\n{interior_lamps}\ncamera(({:.4}, {:.4}, {:.4}), ({:.4}, {:.4}, {:.4}), fov={primary_fov:.1})\nrender(frames=1, size=({pw}, {ph}), spp={final_spp}, bounces=4, denoise=true, exposure=0.08)",
                        primary_cam_at[0], primary_cam_at[1], primary_cam_at[2],
                        lk[0], lk[1], lk[2]
                    );
                    render_single_bob_png(vendor_bob_dir, &s, &p_path, pw, ph, final_spp, has_gpu).await?;
                    panel_paths.push(p_path);
                }

                if stitch_grid_via_ffmpeg(&panel_paths, "0_0|w0_0|0_h0|w0_h0", &out_png_path)
                    .await
                    .is_err()
                {
                    let _ = tokio::fs::copy(&panel_paths[0], &out_png_path).await;
                    final_w = pw;
                    final_h = ph;
                }
                for p in &panel_paths {
                    let _ = tokio::fs::remove_file(p).await;
                }
            } else {
                let (w, h, spp) = resolve_quality_tier_dimensions(&req.quality_tier, true, has_gpu);
                final_w = w;
                final_h = h;
                final_spp = spp;
                mode_label = req
                    .label
                    .clone()
                    .unwrap_or_else(|| "腔体/车厢内部高清第一人称内窥特写".into());
                let s = format!(
                    "{diag_base}\n{del_lines}\n{interior_lamps}\ncamera(({:.4}, {:.4}, {:.4}), ({:.4}, {:.4}, {:.4}), fov={primary_fov:.1})\nrender(frames=1, size=({final_w}, {final_h}), spp={final_spp}, bounces=6, denoise=true, exposure=0.08)",
                    primary_cam_at[0], primary_cam_at[1], primary_cam_at[2],
                    primary_cam_look[0], primary_cam_look[1], primary_cam_look[2]
                );
                render_single_bob_png(vendor_bob_dir, &s, &out_png_path, final_w, final_h, final_spp, has_gpu).await?;
            }

            visibility_probe_script = format!(
                "{diag_base}\n{del_lines}\ncamera(({:.4}, {:.4}, {:.4}), ({:.4}, {:.4}, {:.4}), fov={primary_fov:.1})",
                primary_cam_at[0], primary_cam_at[1], primary_cam_at[2],
                primary_cam_look[0], primary_cam_look[1], primary_cam_look[2]
            );
        }

        "section_cutaway" | "cutaway" | "bisect" | "cross_section" => {
            let (b_min, b_max, explicit_targets) = compute_target_bounds(&parts, &req.target_parts);
            let sx = (b_max[0] - b_min[0]).max(0.04);
            let sy = (b_max[1] - b_min[1]).max(0.04);
            let sz = (b_max[2] - b_min[2]).max(0.04);
            let cross = sy.max(sz);

            // For elongated multi-car trains (`sx > 4.5 * cross`), center the cutaway inspection on one representative car bay!
            let focus_cx = if !explicit_targets && sx > cross * 4.5 {
                let cx_mid = 0.5 * (b_min[0] + b_max[0]);
                cx_mid + sx / 12.0
            } else {
                0.5 * (b_min[0] + b_max[0])
            };
            let focus_cy = 0.5 * (b_min[1] + b_max[1]);
            let focus_cz = 0.5 * (b_min[2] + b_max[2]);

            let axis = req.cut_axis.as_deref().unwrap_or("diagonal").trim().to_ascii_lowercase();
            // Recall Bob `bisect(normal=(nx,ny,nz), offset=d)`: keeps `dot(p, n) <= d` (side opposite `normal`)
            // and cuts away `dot(p, n) > d`! So `normal` points toward the viewer camera!
            let raw_n = if let Some(cn) = req.cut_normal {
                cn
            } else {
                match axis.as_str() {
                    "x" | "transverse" => [1.0, 0.0, 0.0],
                    "y" | "longitudinal" | "side" => [0.0, -1.0, 0.0],
                    "z" | "horizontal" | "plan" => [0.0, 0.0, 1.0],
                    _ => [0.0, -0.68, 0.733], // 3D Dollhouse diagonal peeling near -Y wall & +Z roof!
                }
            };
            let n_len = (raw_n[0] * raw_n[0] + raw_n[1] * raw_n[1] + raw_n[2] * raw_n[2])
                .sqrt()
                .max(1e-6);
            let n = [raw_n[0] / n_len, raw_n[1] / n_len, raw_n[2] / n_len];
            let offset = req.cut_offset_m.unwrap_or_else(|| {
                focus_cx * n[0] + focus_cy * n[1] + focus_cz * n[2]
            });

            let shells_only = req.cut_shells_only.unwrap_or(true);
            let shell_set = detect_enclosing_shell_parts(&parts);
            let mut parts_to_cut = HashSet::new();
            let mut wholly_removed_dels = Vec::new();
            for p in &parts {
                if del_set.contains(&p.name) || is_backdrop_or_environment_part(&p.name, &p.material) {
                    continue;
                }
                let should_cut = if shells_only && !shell_set.is_empty() {
                    shell_set.contains(&p.name)
                } else {
                    true
                };
                if should_cut {
                    // Classify the 8 AABB corners against `dot(x, n) <= offset` (kept) vs `> offset` (removed):
                    // Prevents Bob `"bisect: empty result"` when a roof AC unit or side bolt lies 100% on the removed side!
                    let mut min_dot = f64::INFINITY;
                    let mut max_dot = f64::NEG_INFINITY;
                    for &cx in &[p.bbox_min[0], p.bbox_max[0]] {
                        for &cy in &[p.bbox_min[1], p.bbox_max[1]] {
                            for &cz in &[p.bbox_min[2], p.bbox_max[2]] {
                                let d = cx * n[0] + cy * n[1] + cz * n[2];
                                min_dot = min_dot.min(d);
                                max_dot = max_dot.max(d);
                            }
                        }
                    }
                    let span_diag = ((p.bbox_max[0] - p.bbox_min[0]).powi(2)
                        + (p.bbox_max[1] - p.bbox_min[1]).powi(2)
                        + (p.bbox_max[2] - p.bbox_min[2]).powi(2))
                    .sqrt();
                    let eps = (span_diag * 0.03).clamp(0.002, 0.04);
                    if min_dot >= offset - eps {
                        wholly_removed_dels.push(format!("del(\"{}\")", p.name));
                    } else if max_dot > offset + eps {
                        parts_to_cut.insert(p.name.clone());
                    }
                }
            }
            let cut_base_script = apply_world_bisect_to_bob_script(&diag_base, &parts_to_cut, n, offset);

            let view_span = if !explicit_targets && sx > cross * 4.5 {
                (cross * 3.4).max(0.25)
            } else {
                sx.max(sy).max(sz).max(0.12)
            };
            let cam_dist = (view_span * 1.65 * req.distance_scale.unwrap_or(1.0).clamp(0.35, 3.5)).max(0.14);
            // Position camera along `normal` with slight 3D parallax so cut faces + interior depth both read clearly!
            let default_eye = match axis.as_str() {
                "x" | "transverse" => [
                    focus_cx + cam_dist * 1.05,
                    focus_cy - cam_dist * 0.28,
                    focus_cz + sz * 0.18,
                ],
                "z" | "horizontal" | "plan" => [
                    focus_cx + cam_dist * 0.15,
                    focus_cy - cam_dist * 0.45,
                    focus_cz + cam_dist * 1.15,
                ],
                _ => [
                    focus_cx + cam_dist * 0.52,
                    focus_cy - cam_dist * 0.96,
                    focus_cz + cam_dist * 0.62,
                ],
            };
            primary_cam_at = req.camera_at.unwrap_or(default_eye);
            primary_cam_look = req.camera_look.unwrap_or([focus_cx, focus_cy, focus_cz]);
            primary_fov = req.fov_deg.unwrap_or(34.0).clamp(15.0, 75.0);

            let (w, h, spp) = resolve_quality_tier_dimensions(&req.quality_tier, true, has_gpu);
            final_w = w;
            final_h = h;
            final_spp = spp;
            mode_label = req.label.clone().unwrap_or_else(|| {
                if shells_only {
                    format!("三维剥壳剖切透视图 ({axis} 轴 · 保留内部零件)")
                } else {
                    format!("工程全实体横断面剖视图 ({axis} 轴 · 壁厚与配合间隙)")
                }
            });

            let cut_fill_power = (cam_dist * cam_dist * 8.0).clamp(6.0, 3200.0);
            let extra_dels = wholly_removed_dels.join("\n");
            let mut full_cut_script = format!(
                "{cut_base_script}\n{del_lines}\n{extra_dels}\n\
                 light(\"point\", at=({:.4}, {:.4}, {:.4}), power={cut_fill_power:.1}, color=\"#fff9ef\")\n\
                 camera(({:.4}, {:.4}, {:.4}), ({:.4}, {:.4}, {:.4}), fov={primary_fov:.1})\n\
                 render(frames=1, size=({final_w}, {final_h}), spp={final_spp}, bounces=5, denoise=true)",
                primary_cam_at[0],
                primary_cam_at[1],
                primary_cam_at[2],
                primary_cam_at[0],
                primary_cam_at[1],
                primary_cam_at[2],
                primary_cam_look[0],
                primary_cam_look[1],
                primary_cam_look[2],
            );
            // Hollow-frame safety net: if an L/U-shaped hollow part's AABB straddled the plane across empty air
            // so `bisect` yields an empty mesh on line L, strip that single `bisect(...)` on line L and re-render!
            for _attempt in 0..4 {
                match render_single_bob_png(
                    vendor_bob_dir,
                    &full_cut_script,
                    &out_png_path,
                    final_w,
                    final_h,
                    final_spp,
                    has_gpu,
                )
                .await
                {
                    Ok(()) => break,
                    Err(err_msg) if err_msg.contains("bisect: empty result") => {
                        if let Some(l_pos) = err_msg.find("line ") {
                            let digits: String = err_msg[l_pos + 5..]
                                .chars()
                                .take_while(|c| c.is_ascii_digit())
                                .collect();
                            if let Ok(bad_line_1idx) = digits.parse::<usize>()
                                && bad_line_1idx >= 1
                            {
                                let mut lines_vec: Vec<String> =
                                    full_cut_script.lines().map(ToOwned::to_owned).collect();
                                if bad_line_1idx <= lines_vec.len() {
                                    let bad = &lines_vec[bad_line_1idx - 1];
                                    if bad.contains("= ") && bad.contains("| bisect(") && !bad.contains("inst(") {
                                        if let Some((lhs, _)) = bad.split_once('=') {
                                            lines_vec[bad_line_1idx - 1] =
                                                format!("del(\"{}\")", lhs.trim());
                                            full_cut_script = lines_vec.join("\n");
                                            continue;
                                        }
                                    } else if let Some(b_idx) = bad.find(" | bisect(")
                                        && let Some(after_b) = bad[b_idx + 10..].find(')')
                                    {
                                        // Strip ` | bisect(normal=(...), offset=...)` on `inst(...)`
                                        let rest_after_norm = &bad[b_idx + 10 + after_b + 1..];
                                        if let Some(close_bisect) = rest_after_norm.find(')') {
                                            let mut cleaned = bad[..b_idx].to_string();
                                            cleaned.push_str(&rest_after_norm[close_bisect + 1..]);
                                            lines_vec[bad_line_1idx - 1] = cleaned;
                                            full_cut_script = lines_vec.join("\n");
                                            continue;
                                        }
                                    }
                                }
                            }
                        }
                        return Err(err_msg);
                    }
                    Err(other_e) => return Err(other_e),
                }
            }
            visibility_probe_script = full_cut_script;
        }

        "zoom_macro" | "macro" | "zoom" | "xray_peel" | "xray" | "peel" => {
            let focus_targets = if !req.target_parts.is_empty() {
                &req.target_parts
            } else {
                &req.solo_parts
            };
            let (b_min, b_max, matched) = compute_target_bounds(&parts, focus_targets);
            let sx = (b_max[0] - b_min[0]).max(0.015);
            let sy = (b_max[1] - b_min[1]).max(0.015);
            let sz = (b_max[2] - b_min[2]).max(0.015);
            let cross = sy.max(sz);
            let (cx, eff_sx) = if !matched && sx > cross * 4.5 {
                let win = (cross * 2.8).min(sx);
                (b_max[0] - win * 0.45, win)
            } else {
                (0.5 * (b_min[0] + b_max[0]), sx)
            };
            let cy = 0.5 * (b_min[1] + b_max[1]);
            let cz = 0.5 * (b_min[2] + b_max[2]);

            let az_rad = req.azimuth_deg.unwrap_or(36.0).to_radians();
            let el_rad = req.elevation_deg.unwrap_or(24.0).clamp(-85.0, 85.0).to_radians();
            primary_fov = req.fov_deg.unwrap_or(25.0).clamp(12.0, 65.0);
            let radius = ((eff_sx * eff_sx + sy * sy + sz * sz).sqrt() * 0.5).max(0.012);
            let fit_dist = (radius / (primary_fov.to_radians() * 0.5).tan())
                * 1.18
                * req.distance_scale.unwrap_or(1.0).clamp(0.25, 3.5);

            // Azimuth 0 = looking from -Y toward +Y; +90 = looking from +X toward -X
            let default_eye = [
                cx + fit_dist * el_rad.cos() * az_rad.sin(),
                cy - fit_dist * el_rad.cos() * az_rad.cos(),
                cz + fit_dist * el_rad.sin(),
            ];
            primary_cam_at = req.camera_at.unwrap_or(default_eye);
            primary_cam_look = req.camera_look.unwrap_or([cx, cy, cz]);

            let (w, h, spp) = resolve_quality_tier_dimensions(&req.quality_tier, false, has_gpu);
            final_w = w;
            final_h = h;
            final_spp = spp;
            mode_label = req.label.clone().unwrap_or_else(|| {
                if mode.contains("xray") || mode.contains("peel") {
                    "剥壳透视 / 内部结构独显精渲".into()
                } else if !focus_targets.is_empty() {
                    format!("局部微距放大特写 ({})", focus_targets.join(", "))
                } else {
                    "局部微距放大特写".into()
                }
            });

            let fill_pwr = (fit_dist * fit_dist * 6.5).clamp(1.5, 2500.0);
            let macro_script = format!(
                "{diag_base}\n{del_lines}\n\
                 light(\"point\", at=({:.4}, {:.4}, {:.4}), power={fill_pwr:.2}, color=\"#fff9f0\")\n\
                 camera(({:.4}, {:.4}, {:.4}), ({:.4}, {:.4}, {:.4}), fov={primary_fov:.1})\n\
                 render(frames=1, size=({final_w}, {final_h}), spp={final_spp}, bounces=6, denoise=true)",
                primary_cam_at[0],
                primary_cam_at[1],
                primary_cam_at[2],
                primary_cam_at[0],
                primary_cam_at[1],
                primary_cam_at[2],
                primary_cam_look[0],
                primary_cam_look[1],
                primary_cam_look[2],
            );
            render_single_bob_png(
                vendor_bob_dir,
                &macro_script,
                &out_png_path,
                final_w,
                final_h,
                final_spp,
                has_gpu,
            )
            .await?;
            visibility_probe_script = macro_script;
        }

        _ => {
            // `"hd_hero"` (High-Res 720p / 1080p / 1440p render of active scene camera or explicit camera override!)
            let (w, h, spp) = resolve_quality_tier_dimensions(&req.quality_tier, true, has_gpu);
            final_w = w;
            final_h = h;
            final_spp = spp;
            let (b_min, b_max, _) = compute_primary_subject_bounds(&parts);
            let cx = 0.5 * (b_min[0] + b_max[0]);
            let cy = 0.5 * (b_min[1] + b_max[1]);
            let cz = 0.5 * (b_min[2] + b_max[2]);
            primary_cam_at = req.camera_at.unwrap_or([cx + 1.0, cy - 2.0, cz + 0.8]);
            primary_cam_look = req.camera_look.unwrap_or([cx, cy, cz]);
            primary_fov = req.fov_deg.unwrap_or(38.0);
            mode_label = req
                .label
                .clone()
                .unwrap_or_else(|| format!("Bob-GPU 高清光追主视角 ({final_w}×{final_h} · {final_spp}spp)"));

            let cam_override = if req.camera_at.is_some() || req.camera_look.is_some() || req.fov_deg.is_some() {
                format!(
                    "\ncamera(({:.4}, {:.4}, {:.4}), ({:.4}, {:.4}, {:.4}), fov={primary_fov:.1})",
                    primary_cam_at[0],
                    primary_cam_at[1],
                    primary_cam_at[2],
                    primary_cam_look[0],
                    primary_cam_look[1],
                    primary_cam_look[2]
                )
            } else {
                String::new()
            };
            let hd_script = format!(
                "{normalized}\n{del_lines}{cam_override}\nrender(frames=1, size=({final_w}, {final_h}), spp={final_spp}, denoise=true)"
            );
            render_single_bob_png(
                vendor_bob_dir,
                &hd_script,
                &out_png_path,
                final_w,
                final_h,
                final_spp,
                has_gpu,
            )
            .await?;
            visibility_probe_script = hd_script;
        }
    }

    // Run retinal screen-space visibility + optional clearance queries on the exact probe camera!
    let mut clearance_logs = Vec::new();
    if !req.clearance_pairs.is_empty() {
        let valid: HashSet<&str> = parts.iter().map(|p| p.name.as_str()).collect();
        for cp in &req.clearance_pairs {
            if valid.contains(cp.part_a.as_str()) && valid.contains(cp.part_b.as_str()) {
                visibility_probe_script.push_str(&format!(
                    "\nprint(\"{} <-> {}\")\nclearance({}, {})",
                    cp.part_a, cp.part_b, cp.part_a, cp.part_b
                ));
            }
        }
    }

    let mut retinal_hits = Vec::new();
    if let Ok(vj) = run_fast_visibility_and_log_eval(vendor_bob_dir, &visibility_probe_script, 320, 240).await {
        retinal_hits = extract_retinal_hits(&vj, 320 * 240);
        if let Some(arr) = vj.get("log").and_then(Value::as_array) {
            for l in arr {
                if let Some(s) = l.as_str() {
                    clearance_logs.push(s.to_string());
                }
            }
        }
    }

    let missing_targets: Vec<String> = req
        .target_parts
        .iter()
        .filter(|tp| {
            let low = tp.trim().to_ascii_lowercase();
            !retinal_hits
                .iter()
                .any(|h| h.part.to_ascii_lowercase() == low || h.part.to_ascii_lowercase().contains(&low))
        })
        .cloned()
        .collect();

    let image_url = format!("/artifacts/{out_filename}?v={now_ms}");
    let elapsed_ms = t0.elapsed().as_millis() as u64;

    let gallery_item = SavedProbeGalleryItem {
        probe_id: probe_id.clone(),
        mode: mode.clone(),
        label: mode_label.clone(),
        quality_tier: req.quality_tier.clone(),
        width: final_w,
        height: final_h,
        spp: final_spp,
        image_url: image_url.clone(),
        camera_at: [
            (primary_cam_at[0] * 1000.0).round() / 1000.0,
            (primary_cam_at[1] * 1000.0).round() / 1000.0,
            (primary_cam_at[2] * 1000.0).round() / 1000.0,
        ],
        camera_look: [
            (primary_cam_look[0] * 1000.0).round() / 1000.0,
            (primary_cam_look[1] * 1000.0).round() / 1000.0,
            (primary_cam_look[2] * 1000.0).round() / 1000.0,
        ],
        fov_deg: primary_fov,
        elapsed_ms,
        visible_part_count: retinal_hits.len(),
        created_at_ms: now_ms,
    };
    let gallery = append_probe_to_gallery(workspace_root, space_id, gallery_item);

    // Optional automatic VLM visual inspection (routes to active VLM or auto-delegates from text-only DeepSeek to Vault VLM!)
    let mut vlm_critique: Option<Value> = None;
    let should_critique = req.auto_vlm_critique.unwrap_or(false)
        || req
            .critique_question
            .as_ref()
            .is_some_and(|q| !q.trim().is_empty());
    if should_critique
        && let (Some(auth), Some(mid)) = (active_auth, active_model_id)
    {
        let q = req.critique_question.clone().unwrap_or_else(|| {
            format!(
                "Inspect this 3D `{mode_label}` render ({final_w}x{final_h}). Check geometric fidelity, part proportions, interior/exterior alignment, lighting legibility, and report any clipping, floating parts, or missing details."
            )
        });
        if let Ok(crit) = modality::inspect_workspace_media(
            workspace_root,
            vendor_bob_dir,
            artifacts_dir,
            store,
            space_id,
            auth,
            mid,
            &format!("/artifacts/{out_filename}"),
            Some(&q),
            true,
        )
        .await
        {
            vlm_critique = Some(crit);
        }
    }

    Ok(json!({
        "ok": true,
        "probe_id": probe_id,
        "mode": mode,
        "label": mode_label,
        "image_url": image_url,
        "artifact_filename": out_filename,
        "resolution": [final_w, final_h],
        "spp": final_spp,
        "used_gpu": has_gpu,
        "elapsed_ms": elapsed_ms,
        "camera_used": {
            "at_m": [
                (primary_cam_at[0] * 1000.0).round() / 1000.0,
                (primary_cam_at[1] * 1000.0).round() / 1000.0,
                (primary_cam_at[2] * 1000.0).round() / 1000.0,
            ],
            "look_m": [
                (primary_cam_look[0] * 1000.0).round() / 1000.0,
                (primary_cam_look[1] * 1000.0).round() / 1000.0,
                (primary_cam_look[2] * 1000.0).round() / 1000.0,
            ],
            "fov_deg": primary_fov,
        },
        "retinal_visibility": {
            "visible_parts_count": retinal_hits.len(),
            "top_visible_parts": retinal_hits.into_iter().take(28).collect::<Vec<_>>(),
            "occluded_target_parts": missing_targets,
        },
        "clearance_measurements": clearance_logs,
        "vlm_visual_critique": vlm_critique,
        "probe_gallery_count": gallery.len(),
    }))
}

// =================================================================================================
// 5. Universal World-Space `bisect(...)` Rewriter (Supports Regular Meshes, `array()`, AND `inst()`)
// =================================================================================================

fn parse_tuple_f64_list(raw: &str) -> Vec<f64> {
    raw.split(',')
        .filter_map(|t| {
            t.trim()
                .trim_matches(|c: char| c == '(' || c == ')' || c == '[' || c == ']')
                .parse::<f64>()
                .ok()
        })
        .collect()
}

fn parse_inst_at_points(rest_args: &str) -> Vec<[f64; 3]> {
    let Some(at_idx) = rest_args.find("at=") else {
        return vec![[0.0, 0.0, 0.0]];
    };
    let after = rest_args[at_idx + 3..].trim_start();
    if let Some(list_inner) = after.strip_prefix('[') {
        let mut depth = 1i32;
        let mut end_idx = list_inner.len();
        for (i, ch) in list_inner.char_indices() {
            match ch {
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        end_idx = i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let body = &list_inner[..end_idx];
        let mut pts = Vec::new();
        for seg in body.split('(').skip(1) {
            if let Some(close_p) = seg.find(')') {
                let nums = parse_tuple_f64_list(&seg[..close_p]);
                if nums.len() >= 3 {
                    pts.push([nums[0], nums[1], nums[2]]);
                }
            }
        }
        if !pts.is_empty() {
            return pts;
        }
    } else if let Some(tup_inner) = after.strip_prefix('(')
        && let Some(close_p) = tup_inner.find(')')
    {
        let nums = parse_tuple_f64_list(&tup_inner[..close_p]);
        if nums.len() >= 3 {
            return vec![[nums[0], nums[1], nums[2]]];
        }
    }
    vec![[0.0, 0.0, 0.0]]
}

fn parse_inst_rot_z_deg(rest_args: &str) -> f64 {
    let Some(r_idx) = rest_args.find("rot=") else {
        return 0.0;
    };
    let after = rest_args[r_idx + 4..].trim_start();
    if let Some(tup) = after.strip_prefix('(')
        && let Some(close_p) = tup.find(')')
    {
        let nums = parse_tuple_f64_list(&tup[..close_p]);
        if nums.len() >= 3 {
            return nums[2];
        }
    }
    0.0
}

fn parse_inst_explicit_name(rest_args: &str) -> Option<String> {
    let n_idx = rest_args.find("name=")?;
    let after = rest_args[n_idx + 5..].trim_start();
    let quote = after.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let inner = &after[1..];
    let end_q = inner.find(quote)?;
    Some(inner[..end_q].to_string())
}

fn split_inst_call(line: &str) -> Option<(&str, &str, &str, &str)> {
    // Returns `(prefix_up_to_inst_open_paren, first_arg, rest_args, suffix_from_close_paren)`
    let code_only = line.split('#').next().unwrap_or(line);
    let inst_idx = code_only.find("inst(")?;
    if inst_idx > 0 {
        let prev = code_only[..inst_idx].chars().last().unwrap_or(' ');
        if prev.is_ascii_alphanumeric() || prev == '_' {
            return None;
        }
    }
    let open_paren = inst_idx + 4; // index of '('
    let inside = &line[open_paren + 1..];
    let mut depth = 1i32;
    let mut in_str: Option<char> = None;
    let mut first_comma: Option<usize> = None;
    let mut close_paren: Option<usize> = None;

    for (i, ch) in inside.char_indices() {
        if let Some(q) = in_str {
            if ch == q {
                in_str = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => in_str = Some(ch),
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth == 0 {
                    close_paren = Some(i);
                    break;
                }
            }
            ',' if depth == 1 && first_comma.is_none() => {
                first_comma = Some(i);
            }
            _ => {}
        }
    }

    let c_idx = close_paren?;
    let comma_idx = first_comma?;
    let prefix = &line[..=open_paren];
    let first_arg = inside[..comma_idx].trim();
    let rest_args = inside[comma_idx + 1..c_idx].trim();
    let suffix = &inside[c_idx..];
    Some((prefix, first_arg, rest_args, suffix))
}

pub fn apply_world_bisect_to_bob_script(
    diag_base: &str,
    parts_to_cut: &HashSet<String>,
    n: [f64; 3],
    offset: f64,
) -> String {
    let mut rewritten_lines = Vec::new();
    let mut regular_mesh_vars: Vec<String> = Vec::new();
    let mut post_inst_commands: Vec<String> = Vec::new();
    let mut current_regular_lhs: Option<String> = None;
    let mut uid = 0usize;

    for line in diag_base.lines() {
        let trimmed = line.trim();
        let is_indented_pipe = (line.starts_with(' ') || line.starts_with('\t')) && trimmed.starts_with('|');

        // Detect top-level variable assignment `lhs = ...`
        let mut lhs_on_line: Option<String> = None;
        if !line.starts_with(' ')
            && !line.starts_with('\t')
            && !trimmed.starts_with('#')
            && !trimmed.starts_with('|')
            && let Some((lhs_raw, _)) = trimmed.split_once('=')
        {
            let cand = lhs_raw.trim();
            if !cand.is_empty()
                && !cand.starts_with('_')
                && !cand.starts_with("def ")
                && cand.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                lhs_on_line = Some(cand.to_string());
            }
        }

        if let Some((prefix, first_arg, rest_args, suffix)) = split_inst_call(line) {
            current_regular_lhs = None;
            let base_name = parse_inst_explicit_name(rest_args)
                .or_else(|| lhs_on_line.clone())
                .unwrap_or_default();
            let should_cut_inst = !base_name.is_empty()
                && (parts_to_cut.contains(&base_name)
                    || parts_to_cut.iter().any(|p| {
                        p.strip_prefix(&base_name)
                            .and_then(|s| s.strip_prefix('_'))
                            .is_some_and(|digits| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
                    }));

            if should_cut_inst {
                let at_pts = parse_inst_at_points(rest_args);
                let rz_deg = parse_inst_rot_z_deg(rest_args);
                let rz_rad = rz_deg.to_radians();
                let (c, s) = (rz_rad.cos(), rz_rad.sin());
                let nl = [n[0] * c + n[1] * s, -n[0] * s + n[1] * c, n[2]];

                let dots: Vec<f64> = at_pts
                    .iter()
                    .map(|pt| pt[0] * n[0] + pt[1] * n[1] + pt[2] * n[2])
                    .collect();
                let first_dot = dots.first().copied().unwrap_or(0.0);
                let uniform_dot = dots.iter().all(|d| (d - first_dot).abs() < 1e-3);

                if uniform_dot {
                    let local_off = offset - first_dot;
                    rewritten_lines.push(format!(
                        "{prefix}({first_arg}) | bisect(normal=({:.4}, {:.4}, {:.4}), offset={local_off:.4}), {rest_args}{suffix}",
                        nl[0], nl[1], nl[2]
                    ));
                    continue;
                } else {
                    // Multi-point instance array crossed along its array axis (e.g. X cross-section across 6 metro cars!)
                    rewritten_lines.push(line.to_string());
                    let mut best_k = 0usize;
                    let mut best_dist = f64::INFINITY;
                    for (k, &d_val) in dots.iter().enumerate() {
                        let dist = (d_val - offset).abs();
                        if dist < best_dist {
                            best_dist = dist;
                            best_k = k;
                        }
                    }
                    for (k, &d_val) in dots.iter().enumerate() {
                        if k == best_k || d_val > offset + 1e-3 {
                            post_inst_commands.push(format!("del(\"{base_name}_{k}\")"));
                        }
                    }
                    let pt = at_pts[best_k];
                    let local_off = offset - dots[best_k];
                    uid += 1;
                    post_inst_commands.push(format!(
                        "inst(({first_arg}) | bisect(normal=({:.4}, {:.4}, {:.4}), offset={local_off:.4}), at=[({:.4}, {:.4}, {:.4})], rot=(0, 0, {rz_deg:.3}), name=\"{base_name}_cut{uid}\")",
                        nl[0], nl[1], nl[2], pt[0], pt[1], pt[2]
                    ));
                    continue;
                }
            }
        } else if let Some(lhs) = lhs_on_line {
            current_regular_lhs = Some(lhs.clone());
            if parts_to_cut.contains(&lhs) && !regular_mesh_vars.contains(&lhs) {
                regular_mesh_vars.push(lhs);
            }
        } else if !is_indented_pipe && !trimmed.is_empty() && !trimmed.starts_with('#') {
            let _ = current_regular_lhs.take();
        }

        rewritten_lines.push(line.to_string());
    }

    for var in regular_mesh_vars {
        rewritten_lines.push(format!(
            "{var} = {var} | bisect(normal=({:.4}, {:.4}, {:.4}), offset={offset:.4})",
            n[0], n[1], n[2]
        ));
    }
    rewritten_lines.extend(post_inst_commands);
    rewritten_lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_world_bisect_rewriter_handles_inst_rot180_and_regular_meshes() {
        let src = r#"
arm_base_housing = box(0.2, 0.2, 0.1) | mat("plastic")
cab_body_f = inst(_cab_body | mat("plastic"), at=[(81.9, 0, 0)], name="cab_body_f")
cab_body_r = inst(_cab_body | mat("plastic"), at=[(-81.9, 0, 0)], rot=(0, 0, 180), name="cab_body_r")
"#;
        let mut to_cut = HashSet::new();
        to_cut.insert("arm_base_housing".to_string());
        to_cut.insert("cab_body_f_0".to_string());
        to_cut.insert("cab_body_r_0".to_string());

        let out = apply_world_bisect_to_bob_script(src, &to_cut, [0.0, -1.0, 0.0], 0.25);
        assert!(out.contains("arm_base_housing = arm_base_housing | bisect("));
        assert!(
            !out.contains("cab_body_f_0 ="),
            "Must never emit invalid variable assignment to expanded inst() name"
        );
        assert!(
            out.contains("(_cab_body | mat(\"plastic\")) | bisect(normal=(0.0000, -1.0000, 0.0000)"),
            "Forward inst() receives local -Y bisect"
        );
        assert!(
            out.contains("bisect(normal=(-0.0000, 1.0000, 0.0000)") || out.contains("bisect(normal=(0.0000, 1.0000, 0.0000)"),
            "180-deg rotated rear inst() flips Y normal to +1.0 in local frame! Got:\n{out}"
        );
    }

    #[test]
    fn test_backdrop_filtering_and_enclosing_shell_detection() {
        let parts = vec![
            BobPartReport {
                name: "skyline_n".into(),
                faces: 400,
                watertight: true,
                genus: 0,
                pieces: 1,
                volume: 95000.0,
                bbox_min: [-300.0, 110.0, -0.5],
                bbox_max: [310.0, 185.0, 78.0],
                material: "windows".into(),
                visible_pixels: Some(12000),
            },
            BobPartReport {
                name: "ground_plaza".into(),
                faces: 12,
                watertight: true,
                genus: 0,
                pieces: 1,
                volume: 50000.0,
                bbox_min: [-320.0, -200.0, -0.5],
                bbox_max: [320.0, 200.0, 0.0],
                material: "concrete".into(),
                visible_pixels: Some(30000),
            },
            BobPartReport {
                name: "car_mid_body".into(),
                faces: 2800,
                watertight: true,
                genus: 4,
                pieces: 6,
                volume: 85.0,
                bbox_min: [-69.9, -1.5, 0.8],
                bbox_max: [69.9, 1.5, 3.8],
                material: "plastic".into(),
                visible_pixels: Some(9500),
            },
            BobPartReport {
                name: "int_mid_seats".into(),
                faces: 1800,
                watertight: true,
                genus: 0,
                pieces: 60,
                volume: 14.0,
                bbox_min: [-69.2, -1.38, 1.48],
                bbox_max: [69.2, 1.38, 2.21],
                material: "plastic".into(),
                visible_pixels: Some(0),
            },
            BobPartReport {
                name: "int_mid_poles".into(),
                faces: 960,
                watertight: true,
                genus: 0,
                pieces: 48,
                volume: 1.2,
                bbox_min: [-66.4, -0.92, 1.16],
                bbox_max: [66.4, 0.92, 2.94],
                material: "brushed_steel".into(),
                visible_pixels: Some(0),
            },
        ];

        let (subj_min, subj_max, excluded) = compute_primary_subject_bounds(&parts);
        assert!(excluded.contains(&"skyline_n".to_string()));
        assert!(excluded.contains(&"ground_plaza".to_string()));
        assert!(
            (subj_max[1] - 1.5).abs() < 1e-3,
            "Primary subject Y bound must tightly match 3.0m metro car, not 385m skyline!"
        );
        assert!((subj_min[0] - (-69.9)).abs() < 1e-3);

        let shells = detect_enclosing_shell_parts(&parts);
        assert!(shells.contains("car_mid_body"));
        assert!(!shells.contains("int_mid_seats"));
        assert!(!shells.contains("int_mid_poles"));
        assert!(aabb_encloses_part(&parts[2], &parts[3]));
    }
}
