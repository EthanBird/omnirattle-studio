//! Default Active Domain Cartridge: `3d-studio` (Powered by Rattle-built `bndrwe/bob` + Formal Kinematics).
//!
//! Capabilities:
//!   - Tier-1 Built-in `bndrwe/bob` (`bob` 1.1 MB proved solid/rig/path-tracer + `bob-gpu` 5.8 MB CUDA/HIP tracer)
//!     for `~1 ms` watertight topology verification (`WT=ok`), `.glb`/`.stl`/`.obj`/`.3mf` CAD export,
//!     `--visibility` camera-ray pixel coverage audit, 4-view (`camera/iso`, `front`, `right`, `top`)
//!     2x2 multimodal contact-sheet generation, and local hardware GPU multi-frame `.gif` / H.264 `.mp4` rendering!
//!   - Formal Swept-AABB proximity / coplanar Z-fighting / multi-frame kinematic collision potential oracle $\Phi_{\mathrm{3D}}(s_t)$.

use async_trait::async_trait;
use omnirattle_cartridge_spi::{
    ArtifactHandle, CapabilityTag, CartridgeDescriptor, CartridgeEvalDiff, DomainCartridge,
    GateVerdict, incentive::StatePotentialComponents,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Instant;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BobPartReport {
    pub name: String,
    pub faces: u64,
    pub watertight: bool,
    pub genus: i64,
    pub pieces: u64,
    pub volume: f64,
    pub bbox_min: [f64; 3],
    pub bbox_max: [f64; 3],
    pub material: String,
    pub visible_pixels: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContactSheetResult {
    pub composite_png_path: Option<PathBuf>,
    pub view_paths: Vec<(String, PathBuf)>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalAnimationRenderResult {
    pub media_path: PathBuf,
    pub format: String,
    pub frames: u32,
    pub fps: u32,
    pub used_gpu: bool,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChoreographyMetadata {
    pub frames: u32,
    pub fps: u32,
    pub duration_sec: f64,
    pub keyframe_times_sec: Vec<f64>,
    pub clip_names: Vec<String>,
    pub uses_skeleton_rig: bool,
    pub uses_jiggle_physics: bool,
    pub uses_camera_motion: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnimationFilmstripResult {
    pub composite_png_path: Option<PathBuf>,
    pub frame_paths: Vec<(f64, PathBuf)>,
    pub sample_count: usize,
    pub metadata: ChoreographyMetadata,
    pub kinematics_audit: Value,
    pub elapsed_ms: u64,
}

pub struct Cartridge3dStudio {
    pub vendor_bob_dir: PathBuf,
}

impl Cartridge3dStudio {
    pub fn new(vendor_bob_dir: impl Into<PathBuf>) -> Self {
        Self {
            vendor_bob_dir: vendor_bob_dir.into(),
        }
    }

    pub fn resolve_bob_binary(&self, prefer_gpu: bool) -> PathBuf {
        let bin_name = if cfg!(target_os = "windows") {
            if prefer_gpu {
                "bob-gpu-windows-x86_64.exe"
            } else {
                "bob-windows-x86_64.exe"
            }
        } else if prefer_gpu {
            "bob-gpu-linux-x86_64"
        } else {
            "bob-linux-x86_64"
        };
        let candidate = self.vendor_bob_dir.join(bin_name);
        if candidate.exists() {
            candidate
        } else {
            self.vendor_bob_dir.join(if cfg!(target_os = "windows") {
                "bob-windows-x86_64.exe"
            } else {
                "bob-linux-x86_64"
            })
        }
    }

    pub fn linux_bob_binary_for_colab(&self, prefer_gpu: bool) -> PathBuf {
        self.vendor_bob_dir.join(if prefer_gpu {
            "bob-gpu-linux-x86_64"
        } else {
            "bob-linux-x86_64"
        })
    }

    /// Queries `bob-gpu devices` to report local CPU thread count and CUDA/HIP GPU accelerators.
    pub async fn query_local_devices(&self) -> Result<String, String> {
        let bob_gpu = self.resolve_bob_binary(true);
        let out = Command::new(&bob_gpu)
            .arg("devices")
            .output()
            .await
            .map_err(|e| format!("Failed querying bob-gpu devices: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if text.is_empty() {
            Ok(String::from_utf8_lossy(&out.stderr).trim().to_string())
        } else {
            Ok(text)
        }
    }

    /// Executes `bob eval` batch variants (`--variant`) in a single process invocation.
    pub async fn evaluate_batch_variants(
        &self,
        pipe_script: &str,
        variants: &[String],
        out_dir: &Path,
    ) -> Result<Vec<Value>, String> {
        tokio::fs::create_dir_all(out_dir)
            .await
            .map_err(|e| format!("Failed creating batch dir: {e}"))?;
        let normalized_script = normalize_bob_pipe_precedence(pipe_script);

        let bob = self.resolve_bob_binary(false);
        let mut cmd = Command::new(&bob);
        cmd.arg("eval").arg("--json").arg("--out-dir").arg(out_dir);
        for v in variants {
            cmd.arg("--variant").arg(v);
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed spawning bob batch: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(normalized_script.as_bytes())
                .await
                .map_err(|e| format!("Failed writing pipe script to bob stdin: {e}"))?;
        }
        let out = child
            .wait_with_output()
            .await
            .map_err(|e| format!("Failed awaiting bob batch: {e}"))?;

        let mut rows = Vec::new();
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                rows.push(v);
            }
        }
        Ok(rows)
    }

    /// Evaluates per-part camera ray visibility (`bob eval --json --visibility`) and detailed part reports.
    pub async fn inspect_parts_and_visibility(
        &self,
        pipe_script: &str,
    ) -> Result<(Vec<BobPartReport>, Value), String> {
        let normalized_script = normalize_bob_pipe_precedence(pipe_script);
        let bob = self.resolve_bob_binary(false);
        let mut cmd = Command::new(&bob);
        cmd.arg("eval")
            .arg("--json")
            .arg("--visibility")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed spawning bob visibility audit: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(normalized_script.as_bytes()).await;
        }
        let out = child
            .wait_with_output()
            .await
            .map_err(|e| format!("Failed awaiting bob visibility audit: {e}"))?;
        let stdout_str = String::from_utf8_lossy(&out.stdout);
        let parsed: Value = serde_json::from_str(stdout_str.trim())
            .map_err(|e| format!("Invalid bob --visibility JSON: {e}"))?;
        if !parsed.get("ok").and_then(Value::as_bool).unwrap_or(false) {
            let raw_err = parsed
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("bob eval failed");
            return Err(format_bob_error_with_context(&normalized_script, raw_err));
        }

        let vis_parts = parsed
            .get("visibility")
            .and_then(|v| v.get("parts"))
            .and_then(Value::as_object);

        let mut reports = Vec::new();
        if let Some(parts_obj) = parsed.get("parts").and_then(Value::as_object) {
            let sorted: BTreeMap<_, _> = parts_obj.iter().collect();
            for (name, pval) in sorted {
                let vis_px = vis_parts
                    .and_then(|vp| vp.get(name))
                    .and_then(|entry| entry.get("visible_pixels"))
                    .and_then(Value::as_u64);
                reports.push(BobPartReport {
                    name: name.clone(),
                    faces: pval.get("faces").and_then(Value::as_u64).unwrap_or(0),
                    watertight: pval.get("watertight").and_then(Value::as_bool).unwrap_or(false),
                    genus: pval.get("genus").and_then(Value::as_i64).unwrap_or(0),
                    pieces: pval.get("pieces").and_then(Value::as_u64).unwrap_or(1),
                    volume: pval.get("volume").and_then(Value::as_f64).unwrap_or(0.0),
                    bbox_min: parse_f64_triple(pval.get("bbox_min")),
                    bbox_max: parse_f64_triple(pval.get("bbox_max")),
                    material: pval
                        .get("material")
                        .and_then(Value::as_str)
                        .unwrap_or("default")
                        .to_string(),
                    visible_pixels: vis_px,
                });
            }
        }

        Ok((reports, parsed))
    }

    /// Exports a CAD/3D mesh container (`.glb`, `.stl`, `.obj`, or `.3mf`) for manufacturing or DCC import.
    pub async fn export_cad_mesh(
        &self,
        pipe_script: &str,
        format: &str,
        output_path: &Path,
        whole_scene: bool,
    ) -> Result<u64, String> {
        if let Some(parent) = output_path.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        let fmt = match format.trim_start_matches('.').to_lowercase().as_str() {
            "stl" => "stl",
            "obj" => "obj",
            "3mf" => "3mf",
            _ => "glb",
        };
        let normalized_script = normalize_bob_pipe_precedence(pipe_script);
        // 3MF requires units() in mm if not already set
        let effective_script = if fmt == "3mf" && !normalized_script.contains("units(") {
            format!("units(\"mm\")\n{normalized_script}")
        } else {
            normalized_script
        };

        let bob = self.resolve_bob_binary(false);
        let mut cmd = Command::new(&bob);
        cmd.arg("eval").arg("-q").arg("--format").arg(fmt);
        if whole_scene && fmt == "glb" {
            cmd.arg("--scene");
        }
        cmd.arg("--out")
            .arg(output_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed spawning bob CAD export: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(effective_script.as_bytes()).await;
        }
        let out = child
            .wait_with_output()
            .await
            .map_err(|e| format!("Failed awaiting bob CAD export: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "Bob {fmt} export failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        let meta = tokio::fs::metadata(output_path)
            .await
            .map_err(|e| format!("Missing exported {fmt}: {e}"))?;
        Ok(meta.len())
    }

    /// Renders a local preview or full HD/2K/4K still frame using `bob-gpu` (or `bob` CPU fallback).
    /// When `preview_fast` is `true`, uses adaptive HD (`1024x768` / `1280x720` @ `20 spp` on GPU, `720x540` @ `12 spp` on CPU)
    /// rather than Bob's legacy `400px @ 8spp` `--preview` thumbnail!
    pub async fn render_local(
        &self,
        pipe_script: &str,
        output_media_path: &Path,
        preview_fast: bool,
        prefer_gpu: bool,
    ) -> Result<u64, String> {
        if let Some(parent) = output_media_path.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        let normalized_script = normalize_bob_pipe_precedence(pipe_script);
        let t0 = Instant::now();
        let bob = self.resolve_bob_binary(prefer_gpu);
        let has_gpu_bin = prefer_gpu
            && bob
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.contains("gpu"));
        let (pw, ph, pspp) = resolve_adaptive_render_budget(&normalized_script, preview_fast, has_gpu_bin);
        let mut cmd = Command::new(&bob);
        cmd.arg("eval")
            .arg("-q")
            .arg("--frames")
            .arg("1")
            .arg("--size")
            .arg(format!("{pw}x{ph}"))
            .arg("--spp")
            .arg(pspp.to_string())
            .arg("--render")
            .arg(output_media_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed spawning bob render: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(normalized_script.as_bytes()).await;
        }
        let out = child
            .wait_with_output()
            .await
            .map_err(|e| format!("Failed awaiting bob render: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "Bob render failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(t0.elapsed().as_millis() as u64)
    }

    /// Renders a 4-angle (`camera`, `front`, `right`, `top`) HD diagnostic contact sheet for zero-trust
    /// multimodal visual inspection by `AdversarialVerifierAgent`, `DirectorBunnyAgent`, and the Web Studio IDE!
    /// Automatically excludes giant backdrop parts (`skyline*`, `ground*`, `terrain*`) and neutralizes distant
    /// `fog=` in orthographic/diagnostic panels so large multi-scale scenes (like a 187m metro train inside a
    /// 620m city skyline) are framed tightly and crisply instead of rendering distant grey fog!
    pub async fn render_4view_contact_sheet(
        &self,
        space_id: u64,
        pipe_script: &str,
        output_dir: &Path,
        panel_px: u32,
        spp: u32,
        prefer_gpu: bool,
    ) -> Result<ContactSheetResult, String> {
        tokio::fs::create_dir_all(output_dir)
            .await
            .map_err(|e| format!("Failed creating contact sheet dir: {e}"))?;
        let t0 = Instant::now();
        let px = panel_px.clamp(220, 1024);
        let samples = spp.clamp(6, 96);

        let normalized_script = normalize_bob_pipe_precedence(pipe_script);
        let pipe_script = normalized_script.as_str();

        // Inspect parts once (~25ms) so we can frame the Primary Subject tightly (ignoring 600m skylines/grounds!)
        let part_reports = self
            .inspect_parts_and_visibility(pipe_script)
            .await
            .map(|(p, _)| p)
            .unwrap_or_default();
        let (subj_min, subj_max, _excluded_backdrops) = compute_primary_subject_bounds(&part_reports);
        let diag_base = strip_fog_and_camera_for_diagnostic_view(pipe_script);

        let sx = (subj_max[0] - subj_min[0]).max(0.04);
        let sy = (subj_max[1] - subj_min[1]).max(0.04);
        let sz = (subj_max[2] - subj_min[2]).max(0.04);
        let cross_span = sy.max(sz);
        // If subject is a long train / bridge / corridor (sx > 4.5 * cross_span), focus the front/lead section
        // so details (windows, bogies, doors, nose) occupy >40% of the frame instead of a 10px horizon line!
        let (focus_cx, eff_sx) = if sx > cross_span * 4.5 {
            let window_x = (cross_span * 3.8).min(sx);
            (subj_max[0] - window_x * 0.48, window_x)
        } else {
            (0.5 * (subj_min[0] + subj_max[0]), sx)
        };
        let focus_cy = 0.5 * (subj_min[1] + subj_max[1]);
        let focus_cz = 0.5 * (subj_min[2] + subj_max[2]);

        let front_span = eff_sx.max(sz);
        let front_dist = (front_span * 1.65).max(0.18);
        let right_span = sy.max(sz);
        let right_dist = (right_span * 1.75).max(0.18);
        let right_x = if sx > cross_span * 4.5 {
            subj_max[0] + right_dist
        } else {
            focus_cx + eff_sx * 0.5 + right_dist
        };
        let top_span = eff_sx.max(sy);
        let top_dist = (top_span * 1.65).max(0.22);

        let use_explicit_subject_cams = !part_reports.is_empty();
        let views = if use_explicit_subject_cams {
            [
                (
                    "camera",
                    format!(
                        "{pipe_script}\nrender(frames=1, size=({px}, {px}), spp={samples}, bounces=4, denoise=true)"
                    ),
                ),
                (
                    "front",
                    format!(
                        "{diag_base}\ncamera(({:.4}, {:.4}, {:.4}), ({focus_cx:.4}, {focus_cy:.4}, {focus_cz:.4}), fov=36)\nrender(frames=1, size=({px}, {px}), spp={samples}, bounces=4, denoise=true)",
                        focus_cx,
                        subj_min[1] - front_dist,
                        focus_cz + sz * 0.12
                    ),
                ),
                (
                    "right",
                    format!(
                        "{diag_base}\ncamera(({right_x:.4}, {focus_cy:.4}, {:.4}), ({:.4}, {focus_cy:.4}, {focus_cz:.4}), fov=36)\nrender(frames=1, size=({px}, {px}), spp={samples}, bounces=4, denoise=true)",
                        focus_cz + sz * 0.10,
                        if sx > cross_span * 4.5 { subj_max[0] - cross_span * 0.6 } else { focus_cx }
                    ),
                ),
                (
                    "top",
                    format!(
                        "{diag_base}\ncamera(({focus_cx:.4}, {:.4}, {:.4}), ({focus_cx:.4}, {focus_cy:.4}, {focus_cz:.4}), fov=38)\nrender(frames=1, size=({px}, {px}), spp={samples}, bounces=4, denoise=true)",
                        focus_cy - 0.001,
                        subj_max[2] + top_dist
                    ),
                ),
            ]
        } else {
            [
                (
                    "camera",
                    format!("{pipe_script}\nrender(frames=1, size=({px}, {px}), spp={samples}, denoise=true)"),
                ),
                (
                    "front",
                    format!("{diag_base}\nrender(frames=1, size=({px}, {px}), spp={samples}, view=front, denoise=true)"),
                ),
                (
                    "right",
                    format!("{diag_base}\nrender(frames=1, size=({px}, {px}), spp={samples}, view=right, denoise=true)"),
                ),
                (
                    "top",
                    format!("{diag_base}\nrender(frames=1, size=({px}, {px}), spp={samples}, view=top, denoise=true)"),
                ),
            ]
        };

        let bob = self.resolve_bob_binary(prefer_gpu);
        let mut view_paths = Vec::with_capacity(4);

        for (label, v_script) in &views {
            let v_path = output_dir.join(format!("space_{space_id}_view_{label}.png"));
            let mut cmd = Command::new(&bob);
            cmd.arg("eval")
                .arg("-q")
                .arg("--frames")
                .arg("1")
                .arg("--size")
                .arg(format!("{px}x{px}"))
                .arg("--spp")
                .arg(samples.to_string())
                .arg("--render")
                .arg(&v_path)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut child = cmd
                .spawn()
                .map_err(|e| format!("Failed spawning bob view {label}: {e}"))?;
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(v_script.as_bytes()).await;
            }
            let out = child
                .wait_with_output()
                .await
                .map_err(|e| format!("Failed awaiting bob view {label}: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "Contact sheet view '{label}' failed: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
            view_paths.push(((*label).to_string(), v_path));
        }

        // Stitch 2x2 contact sheet via `ffmpeg` xstack if available
        let composite_path = output_dir.join(format!("space_{space_id}_contact_sheet.png"));
        let mut ff = Command::new("ffmpeg");
        ff.arg("-y")
            .arg("-loglevel")
            .arg("error")
            .arg("-i")
            .arg(&view_paths[0].1)
            .arg("-i")
            .arg(&view_paths[1].1)
            .arg("-i")
            .arg(&view_paths[2].1)
            .arg("-i")
            .arg(&view_paths[3].1)
            .arg("-filter_complex")
            .arg("xstack=inputs=4:layout=0_0|w0_0|0_h0|w0_h0")
            .arg("-frames:v")
            .arg("1")
            .arg(&composite_path);

        let composite_png_path = match ff.output().await {
            Ok(o) if o.status.success() && composite_path.exists() => Some(composite_path),
            _ => Some(view_paths[0].1.clone()),
        };

        Ok(ContactSheetResult {
            composite_png_path,
            view_paths,
            elapsed_ms: t0.elapsed().as_millis() as u64,
        })
    }

    /// Renders a multi-frame animation locally on `bob-gpu` (NVIDIA CUDA / HIP or multi-core CPU)
    /// and masters H.264 `.mp4` (via lossless `.y4m` -> `ffmpeg`) or looping `.gif` at 0 Colab CU!
    pub async fn render_local_animation(
        &self,
        space_id: u64,
        pipe_script: &str,
        output_dir: &Path,
        frames: u32,
        fps: u32,
        spp: u32,
        size_wh: (u32, u32),
        want_mp4: bool,
        prefer_gpu: bool,
    ) -> Result<LocalAnimationRenderResult, String> {
        tokio::fs::create_dir_all(output_dir)
            .await
            .map_err(|e| format!("Failed creating animation dir: {e}"))?;
        let t0 = Instant::now();
        let n_frames = frames.clamp(2, 360);
        let rate = fps.clamp(6, 60);
        let samples = spp.clamp(4, 256);
        let w = (size_wh.0.clamp(160, 1920) / 2) * 2;
        let h = (size_wh.1.clamp(160, 1920) / 2) * 2;

        let normalized_script = normalize_bob_pipe_precedence(pipe_script);
        let pipe_script = normalized_script.as_str();
        let bob = self.resolve_bob_binary(prefer_gpu);
        let used_gpu = prefer_gpu
            && bob
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.contains("gpu"));

        let y4m_path = output_dir.join(format!("space_{space_id}_anim.y4m"));
        let gif_path = output_dir.join(format!("space_{space_id}_anim.gif"));
        let mp4_path = output_dir.join(format!("space_{space_id}_anim.mp4"));

        let bob_target = if want_mp4 { &y4m_path } else { &gif_path };

        let mut cmd = Command::new(&bob);
        cmd.arg("eval")
            .arg("-q")
            .arg("--frames")
            .arg(n_frames.to_string())
            .arg("--fps")
            .arg(rate.to_string())
            .arg("--spp")
            .arg(samples.to_string())
            .arg("--size")
            .arg(format!("{w}x{h}"))
            .arg("--render")
            .arg(bob_target)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed spawning bob-gpu animation render: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(pipe_script.as_bytes()).await;
        }
        let out = child
            .wait_with_output()
            .await
            .map_err(|e| format!("Failed awaiting bob-gpu animation render: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "Bob animation render failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }

        if want_mp4 {
            let ff_out = Command::new("ffmpeg")
                .arg("-y")
                .arg("-loglevel")
                .arg("error")
                .arg("-i")
                .arg(&y4m_path)
                .arg("-c:v")
                .arg("libx264")
                .arg("-preset")
                .arg("fast")
                .arg("-crf")
                .arg("18")
                .arg("-pix_fmt")
                .arg("yuv420p")
                .arg("-movflags")
                .arg("+faststart")
                .arg(&mp4_path)
                .output()
                .await;
            let _ = tokio::fs::remove_file(&y4m_path).await;

            match ff_out {
                Ok(o) if o.status.success() && mp4_path.exists() => {
                    return Ok(LocalAnimationRenderResult {
                        media_path: mp4_path,
                        format: "mp4".into(),
                        frames: n_frames,
                        fps: rate,
                        used_gpu,
                        elapsed_ms: t0.elapsed().as_millis() as u64,
                    });
                }
                _ => {
                    // Fallback to direct GIF via Bob if ffmpeg is unavailable
                    let mut fallback = Command::new(&bob);
                    fallback
                        .arg("eval")
                        .arg("-q")
                        .arg("--frames")
                        .arg(n_frames.to_string())
                        .arg("--fps")
                        .arg(rate.to_string())
                        .arg("--spp")
                        .arg(samples.to_string())
                        .arg("--size")
                        .arg(format!("{w}x{h}"))
                        .arg("--render")
                        .arg(&gif_path)
                        .stdin(Stdio::piped());
                    if let Ok(mut c) = fallback.spawn() {
                        if let Some(mut st) = c.stdin.take() {
                            let _ = st.write_all(pipe_script.as_bytes()).await;
                        }
                        let _ = c.wait().await;
                    }
                }
            }
        }

        Ok(LocalAnimationRenderResult {
            media_path: gif_path,
            format: "gif".into(),
            frames: n_frames,
            fps: rate,
            used_gpu,
            elapsed_ms: t0.elapsed().as_millis() as u64,
        })
    }

    /// Multi-frame Swept-AABB Continuous Collision / Kinematic Penetration Audit across `sample_count` time steps.
    pub async fn audit_swept_kinematics(
        &self,
        pipe_script: &str,
        duration_sec: f64,
        sample_count: usize,
    ) -> Result<Value, String> {
        let samples = sample_count.clamp(2, 16);
        let mut step_reports = Vec::new();
        let mut total_collisions = 0usize;

        for idx in 0..samples {
            let t_sec = if samples <= 1 {
                0.0
            } else {
                duration_sec * (idx as f64) / ((samples - 1) as f64)
            };
            // Inject explicit `t` binding ahead of script body (after any leading `render(...)` or `clips(...)`)
            let mut injected = String::new();
            let mut inserted = false;
            for line in pipe_script.lines() {
                let tr = line.trim_start();
                if !inserted && !tr.starts_with("render(") && !tr.starts_with("clips(") && !tr.starts_with('#') && !tr.is_empty() {
                    injected.push_str(&format!("t = {t_sec:.4}\n"));
                    inserted = true;
                }
                injected.push_str(line);
                injected.push('\n');
            }
            if !inserted {
                injected.push_str(&format!("\nt = {t_sec:.4}\n"));
            }

            let (parts, _) = self.inspect_parts_and_visibility(&injected).await?;
            let (z_fight, gaps, diags) = audit_pairwise_parts(&parts);

            // Check deep AABB volumetric overlap between distinct rigid parts of different materials
            let mut overlaps = Vec::new();
            for i in 0..parts.len() {
                for j in (i + 1)..parts.len() {
                    let a = &parts[i];
                    let b = &parts[j];
                    let ox = a.bbox_max[0].min(b.bbox_max[0]) - a.bbox_min[0].max(b.bbox_min[0]);
                    let oy = a.bbox_max[1].min(b.bbox_max[1]) - a.bbox_min[1].max(b.bbox_min[1]);
                    let oz = a.bbox_max[2].min(b.bbox_max[2]) - a.bbox_min[2].max(b.bbox_min[2]);
                    if ox > 0.008 && oy > 0.008 && oz > 0.008 && a.material != b.material {
                        // Exclude ground/table/floor containers
                        let is_env = a.name.contains("table")
                            || a.name.contains("floor")
                            || b.name.contains("table")
                            || b.name.contains("floor");
                        if !is_env {
                            total_collisions += 1;
                            overlaps.push(format!(
                                "t={t_sec:.2}s: AABB penetration between '{}' and '{}' ({:.3}x{:.3}x{:.3}m)",
                                a.name, b.name, ox, oy, oz
                            ));
                        }
                    }
                }
            }

            step_reports.push(json!({
                "t_sec": (t_sec * 1000.0).round() / 1000.0,
                "part_count": parts.len(),
                "z_fight_score": z_fight,
                "gap_warnings": gaps,
                "diagnostics": diags,
                "penetrations": overlaps,
            }));
        }

        Ok(json!({
            "ok": total_collisions == 0,
            "samples_checked": samples,
            "duration_sec": duration_sec,
            "penetration_events": total_collisions,
            "frames": step_reports,
        }))
    }

    /// Renders an N-frame (`4..=8`, default `6` as a `3x2` storyboard grid) **Animation Choreography Filmstrip**
    /// (`space_{space_id}_filmstrip.png`) across key timestamps `0..duration_sec`, paired with a full
    /// Swept-AABB continuous collision & per-frame camera visibility audit!
    #[allow(clippy::too_many_arguments)]
    pub async fn render_animation_filmstrip(
        &self,
        space_id: u64,
        pipe_script: &str,
        output_dir: &Path,
        sample_count: usize,
        duration_override_sec: Option<f64>,
        panel_px: u32,
        spp: u32,
        prefer_gpu: bool,
    ) -> Result<AnimationFilmstripResult, String> {
        tokio::fs::create_dir_all(output_dir)
            .await
            .map_err(|e| format!("Failed creating filmstrip dir: {e}"))?;
        let t0 = Instant::now();
        let normalized_script = normalize_bob_pipe_precedence(pipe_script);
        let pipe_script = normalized_script.as_str();
        let mut meta = parse_choreography_metadata(pipe_script);
        if let Some(d_ovr) = duration_override_sec.filter(|d| *d > 0.05) {
            meta.duration_sec = d_ovr;
        }
        let samples = sample_count.clamp(4, 8);
        let px = panel_px.clamp(180, 800);
        let ray_spp = spp.clamp(4, 64);

        // Choose sample timestamps across [0 .. duration_sec]
        let timestamps: Vec<f64> = (0..samples)
            .map(|idx| {
                if samples <= 1 {
                    0.0
                } else {
                    meta.duration_sec * (idx as f64) / ((samples - 1) as f64)
                }
            })
            .collect();

        let bob = self.resolve_bob_binary(prefer_gpu);
        let mut frame_paths = Vec::with_capacity(samples);

        for (idx, &t_sec) in timestamps.iter().enumerate() {
            let injected = inject_time_binding_for_single_frame(pipe_script, t_sec);
            let f_path = output_dir.join(format!("space_{space_id}_film_{idx}.png"));
            let mut cmd = Command::new(&bob);
            cmd.arg("eval")
                .arg("-q")
                .arg("--frames")
                .arg("1")
                .arg("--size")
                .arg(format!("{px}x{px}"))
                .arg("--spp")
                .arg(ray_spp.to_string())
                .arg("--render")
                .arg(&f_path)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut child = cmd
                .spawn()
                .map_err(|e| format!("Failed spawning bob filmstrip frame {idx}: {e}"))?;
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(injected.as_bytes()).await;
            }
            let out = child
                .wait_with_output()
                .await
                .map_err(|e| format!("Failed awaiting bob filmstrip frame {idx}: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "Filmstrip frame #{idx} (t={t_sec:.2}s) failed: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
            frame_paths.push(((t_sec * 1000.0).round() / 1000.0, f_path));
        }

        let composite_path = output_dir.join(format!("space_{space_id}_filmstrip.png"));
        let mut ff = Command::new("ffmpeg");
        ff.arg("-y").arg("-loglevel").arg("error");
        for (_, p) in &frame_paths {
            ff.arg("-i").arg(p);
        }
        let filter = match samples {
            6 => "xstack=inputs=6:layout=0_0|w0_0|w0+w0_0|0_h0|w0_h0|w0+w0_h0".to_string(),
            4 => "xstack=inputs=4:layout=0_0|w0_0|0_h0|w0_h0".to_string(),
            8 => "xstack=inputs=8:layout=0_0|w0_0|w0+w0_0|w0+w0+w0_0|0_h0|w0_h0|w0+w0_h0|w0+w0+w0_h0".to_string(),
            n => format!("hstack=inputs={n}"),
        };
        ff.arg("-filter_complex")
            .arg(filter)
            .arg("-frames:v")
            .arg("1")
            .arg(&composite_path);

        let composite_png_path = match ff.output().await {
            Ok(o) if o.status.success() && composite_path.exists() => Some(composite_path),
            _ => frame_paths.get(samples / 2).map(|(_, p)| p.clone()),
        };

        let kinematics_audit = self
            .audit_swept_kinematics(pipe_script, meta.duration_sec, samples)
            .await
            .unwrap_or_else(|e| json!({ "ok": false, "error": e }));

        Ok(AnimationFilmstripResult {
            composite_png_path,
            frame_paths,
            sample_count: samples,
            metadata: meta,
            kinematics_audit,
            elapsed_ms: t0.elapsed().as_millis() as u64,
        })
    }
}

fn inject_time_binding_for_single_frame(pipe_script: &str, t_sec: f64) -> String {
    let mut injected = String::with_capacity(pipe_script.len() + 32);
    let mut inserted = false;
    for line in pipe_script.lines() {
        let tr = line.trim_start();
        if !inserted
            && !tr.starts_with("render(")
            && !tr.starts_with("clips(")
            && !tr.starts_with("units(")
            && !tr.starts_with('#')
            && !tr.is_empty()
        {
            injected.push_str(&format!("t = {t_sec:.4}\n"));
            inserted = true;
        }
        injected.push_str(line);
        injected.push('\n');
    }
    if !inserted {
        injected.push_str(&format!("\nt = {t_sec:.4}\n"));
    }
    injected
}

/// Parses `size=(W, H)` and `spp=N` from the last `render(...)` or `photo(...)` directive in `pipe_script`
/// and chooses an adaptive HD resolution & sample budget (eliminating Bob's legacy `400px @ 8spp` `--preview` clamp!).
pub fn resolve_adaptive_render_budget(
    pipe_script: &str,
    preview_fast: bool,
    has_gpu: bool,
) -> (u32, u32, u32) {
    let mut parsed_wh: Option<(u32, u32)> = None;
    let mut parsed_spp: Option<u32> = None;

    for line in pipe_script.lines() {
        let tr = line.trim_start();
        if tr.starts_with('#') {
            continue;
        }
        if let Some(idx) = tr.find("render(").or_else(|| tr.find("photo(")) {
            let tail = &tr[idx..];
            if let Some(s_idx) = tail.find("size=") {
                let after_s = tail[s_idx + 5..].trim_start();
                if let Some(open_p) = after_s.strip_prefix('(')
                    && let Some(close_idx) = open_p.find(')')
                {
                    let nums: Vec<u32> = open_p[..close_idx]
                        .split(',')
                        .filter_map(|t| t.trim().parse::<u32>().ok())
                        .collect();
                    if nums.len() >= 2 && nums[0] >= 64 && nums[1] >= 64 {
                        parsed_wh = Some((nums[0], nums[1]));
                    }
                }
            }
            if let Some(spp_val) = parse_named_uint_arg(tail, "spp") {
                parsed_spp = Some(spp_val);
            }
        }
    }

    if preview_fast {
        if has_gpu {
            let (raw_w, raw_h) = parsed_wh.unwrap_or((1152, 864));
            let long_edge = raw_w.max(raw_h).max(1) as f64;
            let target_long = long_edge.clamp(960.0, 1280.0);
            let scale = target_long / long_edge;
            let w = (((raw_w as f64 * scale).round() as u32).clamp(480, 1440) / 2) * 2;
            let h = (((raw_h as f64 * scale).round() as u32).clamp(360, 1440) / 2) * 2;
            let spp = parsed_spp.unwrap_or(24).clamp(18, 28);
            (w, h, spp)
        } else {
            let (raw_w, raw_h) = parsed_wh.unwrap_or((768, 576));
            let long_edge = raw_w.max(raw_h).max(1) as f64;
            let target_long = long_edge.clamp(640.0, 800.0);
            let scale = target_long / long_edge;
            let w = (((raw_w as f64 * scale).round() as u32).clamp(360, 960) / 2) * 2;
            let h = (((raw_h as f64 * scale).round() as u32).clamp(280, 960) / 2) * 2;
            let spp = parsed_spp.unwrap_or(14).clamp(10, 18);
            (w, h, spp)
        }
    } else if has_gpu {
        let (w, h) = parsed_wh.unwrap_or((1600, 1200));
        let spp = parsed_spp.unwrap_or(48).clamp(24, 256);
        (((w.clamp(640, 3840)) / 2) * 2, ((h.clamp(480, 2160)) / 2) * 2, spp)
    } else {
        let (w, h) = parsed_wh.unwrap_or((1024, 768));
        let spp = parsed_spp.unwrap_or(24).clamp(12, 128);
        (((w.clamp(480, 1920)) / 2) * 2, ((h.clamp(360, 1440)) / 2) * 2, spp)
    }
}

/// Identifies backdrop/environment scenery parts (`skyline*`, `ground*`, `terrain*`, `trees*`, `workbench_top`, etc.)
/// so multi-view cameras frame the actual engineered subject rather than a 600m city horizon!
pub fn is_backdrop_or_environment_part(name: &str, material: &str) -> bool {
    let low = name.to_ascii_lowercase();
    let mat = material.to_ascii_lowercase();
    const BACKDROP_TOKENS: &[&str] = &[
        "skyline",
        "midrise",
        "highrise",
        "cityscape",
        "buildings",
        "ground",
        "terrain",
        "backdrop",
        "horizon",
        "mountain",
        "ocean",
        "river",
        "lake",
        "cloud",
        "forest",
        "trees",
        "tree_row",
        "lawn",
        "grass",
        "city_bg",
        "studio_floor",
        "studio_bg",
        "workbench_top",
        "esd_mat",
        "ballast",
        "embankment",
        "trackside",
        "sleepers",
        "rails",
        "catenary",
        "roadbed",
        "viaduct",
        "sidewalk",
    ];
    if BACKDROP_TOKENS.iter().any(|tok| low.contains(tok)) {
        return true;
    }
    (low == "floor" || low == "table" || low == "road" || low == "plaza")
        && (mat.contains("concrete") || mat.contains("asphalt") || mat.contains("wood") || mat.contains("walnut"))
}

/// Computes the tight 3D bounding box `[min_xyz, max_xyz]` of the primary subject, excluding distant
/// backdrop/environment parts (`skyline*`, `ground*`, `trees*`, etc.) when core subject parts exist.
pub fn compute_primary_subject_bounds(parts: &[BobPartReport]) -> ([f64; 3], [f64; 3], Vec<String>) {
    if parts.is_empty() {
        return ([-0.25, -0.25, 0.0], [0.25, 0.25, 0.35], Vec::new());
    }

    // Compute median XY major & minor spans so we also filter giant city blocks / terrain slabs
    let mut spans: Vec<f64> = parts
        .iter()
        .map(|p| {
            let dx = (p.bbox_max[0] - p.bbox_min[0]).abs();
            let dy = (p.bbox_max[1] - p.bbox_min[1]).abs();
            dx.max(dy).max(1e-4)
        })
        .collect();
    spans.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median_span = spans[spans.len() / 2];

    let mut minor_spans: Vec<f64> = parts
        .iter()
        .map(|p| {
            let dx = (p.bbox_max[0] - p.bbox_min[0]).abs();
            let dy = (p.bbox_max[1] - p.bbox_min[1]).abs();
            dx.min(dy).max(1e-4)
        })
        .collect();
    minor_spans.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median_minor = minor_spans[minor_spans.len() / 2];

    let mut excluded = Vec::new();
    let mut primary: Vec<&BobPartReport> = Vec::new();
    for p in parts {
        let dx = (p.bbox_max[0] - p.bbox_min[0]).abs();
        let dy = (p.bbox_max[1] - p.bbox_min[1]).abs();
        let xy_span = dx.max(dy);
        let xy_minor = dx.min(dy);
        let named_bg = is_backdrop_or_environment_part(&p.name, &p.material);
        let giant_outlier = parts.len() >= 6
            && ((xy_span > median_span * 18.0 && dy > median_span * 8.0)
                || xy_minor > median_minor * 14.0);
        if named_bg || giant_outlier {
            excluded.push(p.name.clone());
        } else {
            primary.push(p);
        }
    }

    let chosen: Vec<&BobPartReport> = if primary.is_empty() {
        excluded.clear();
        parts.iter().collect()
    } else {
        primary
    };

    let mut min_v = [f64::INFINITY; 3];
    let mut max_v = [f64::NEG_INFINITY; 3];
    for p in chosen {
        for k in 0..3 {
            min_v[k] = min_v[k].min(p.bbox_min[k]);
            max_v[k] = max_v[k].max(p.bbox_max[k]);
        }
    }
    (min_v, max_v, excluded)
}

/// Strips `camera(...)`, `photo(...)`, `render(...)`, `fog(...)`, `rain(...)`, `snow(...)`, and inline `fog=`
/// arguments inside `world(...)` so diagnostic views render with crisp zero-haze visibility at any distance!
pub fn strip_fog_and_camera_for_diagnostic_view(pipe_script: &str) -> String {
    let mut out = Vec::new();
    for line in pipe_script.lines() {
        let tr = line.trim_start();
        if tr.starts_with("camera(")
            || tr.starts_with("photo(")
            || tr.starts_with("render(")
            || tr.starts_with("fog(")
            || tr.starts_with("rain(")
            || tr.starts_with("snow(")
        {
            continue;
        }
        if tr.starts_with("world(") && tr.contains("fog") {
            // Strip `fog=...` and `fog_height=...` from `world(...)`
            if let Some(open_idx) = line.find("world(")
                && let Some(close_idx) = line.rfind(')')
                && close_idx > open_idx + 6
            {
                let prefix = &line[..open_idx + 6];
                let args = &line[open_idx + 6..close_idx];
                let mut kept = Vec::new();
                let mut paren_depth = 0i32;
                let mut cur = String::new();
                for ch in args.chars() {
                    match ch {
                        '(' | '[' => {
                            paren_depth += 1;
                            cur.push(ch);
                        }
                        ')' | ']' => {
                            paren_depth -= 1;
                            cur.push(ch);
                        }
                        ',' if paren_depth == 0 => {
                            let tok = cur.trim();
                            if !tok.starts_with("fog=") && !tok.starts_with("fog_height=") && !tok.starts_with("fog_color=") {
                                kept.push(tok.to_string());
                            }
                            cur.clear();
                        }
                        _ => cur.push(ch),
                    }
                }
                let tok = cur.trim();
                if !tok.is_empty()
                    && !tok.starts_with("fog=")
                    && !tok.starts_with("fog_height=")
                    && !tok.starts_with("fog_color=")
                {
                    kept.push(tok.to_string());
                }
                out.push(format!("{prefix}{})", kept.join(", ")));
                continue;
            }
        }
        out.push(line.to_string());
    }
    out.join("\n")
}

/// Extracts `frames`, `fps`, `duration_sec`, explicit `keys(...)` timestamps, and `clips(...)` names from a Bob `.pipe` script.
pub fn parse_choreography_metadata(pipe_script: &str) -> ChoreographyMetadata {
    let mut frames = 72u32;
    let mut fps = 24u32;

    if let Some(r_idx) = pipe_script.find("render(") {
        let after = &pipe_script[r_idx..];
        let header = after.split(')').next().unwrap_or(after);
        if let Some(f_val) = parse_named_uint_arg(header, "frames") {
            frames = f_val.max(1);
        }
        if let Some(fps_val) = parse_named_uint_arg(header, "fps") {
            fps = fps_val.clamp(1, 120);
        }
    }

    let duration_sec = ((frames as f64) / (fps.max(1) as f64)).max(0.5);

    // Extract keyframe timestamps from `keys(..., [(t0, v0), (t1, v1, "spring"), ...])`
    let mut kf_times = Vec::new();
    for seg in pipe_script.split("keys(").skip(1) {
        if let Some(bracket_start) = seg.find('[')
            && let Some(bracket_end) = seg[bracket_start..].find(']')
        {
            let list_body = &seg[bracket_start + 1..bracket_start + bracket_end];
            for tuple_chunk in list_body.split('(').skip(1) {
                if let Some(first_num) = tuple_chunk.split([',', ')']).next()
                    && let Ok(ts) = first_num.trim().parse::<f64>()
                    && ts >= 0.0
                    && ts <= 600.0
                {
                    let rounded = (ts * 1000.0).round() / 1000.0;
                    if !kf_times.iter().any(|x: &f64| (*x - rounded).abs() < 1e-3) {
                        kf_times.push(rounded);
                    }
                }
            }
        }
    }
    kf_times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    // Extract named animation clips from `clips("idle", "walk", spin=1.5)`
    let mut clip_names = Vec::new();
    if let Some(c_idx) = pipe_script.find("clips(") {
        let after = &pipe_script[c_idx + 6..];
        let args_str = after.split(')').next().unwrap_or("");
        for token in args_str.split(',') {
            let t = token.trim();
            if t.is_empty() {
                continue;
            }
            if let Some((kw, _)) = t.split_once('=') {
                let name = kw.trim().trim_matches(['"', '\'']);
                if !name.is_empty() {
                    clip_names.push(name.to_string());
                }
            } else {
                let name = t.trim_matches(['"', '\'']);
                if !name.is_empty() {
                    clip_names.push(name.to_string());
                }
            }
        }
    }

    ChoreographyMetadata {
        frames,
        fps,
        duration_sec,
        keyframe_times_sec: kf_times,
        clip_names,
        uses_skeleton_rig: pipe_script.contains("skeleton(") || pipe_script.contains("cycle("),
        uses_jiggle_physics: pipe_script.contains("jiggle("),
        uses_camera_motion: pipe_script
            .lines()
            .any(|l| l.trim_start().starts_with("camera(") && (l.contains('t') || l.contains("cam_pos"))),
    }
}

fn parse_named_uint_arg(fragment: &str, key: &str) -> Option<u32> {
    for part in fragment.split([',', '(']) {
        if let Some((k, v)) = part.split_once('=')
            && k.trim() == key
            && let Ok(n) = v.trim().parse::<u32>()
        {
            return Some(n);
        }
    }
    None
}

fn parse_f64_triple(v: Option<&Value>) -> [f64; 3] {
    if let Some(arr) = v.and_then(|x| x.as_array()) {
        if arr.len() >= 3 {
            return [
                arr[0].as_f64().unwrap_or(0.0),
                arr[1].as_f64().unwrap_or(0.0),
                arr[2].as_f64().unwrap_or(0.0),
            ];
        }
    }
    [0.0, 0.0, 0.0]
}

/// Pairwise AABB coplanar Z-fighting & sub-millimeter hover-gap check across different-material parts.
pub fn audit_pairwise_parts(parts: &[BobPartReport]) -> (f64, u32, Vec<String>) {
    let mut z_fight_score = 0.0;
    let mut gap_warnings_count = 0u32;
    let mut diagnostics = Vec::new();

    for i in 0..parts.len() {
        for j in (i + 1)..parts.len() {
            let a = &parts[i];
            let b = &parts[j];
            let ox = a.bbox_max[0].min(b.bbox_max[0]) - a.bbox_min[0].max(b.bbox_min[0]);
            let oy = a.bbox_max[1].min(b.bbox_max[1]) - a.bbox_min[1].max(b.bbox_min[1]);
            let oz = a.bbox_max[2].min(b.bbox_max[2]) - a.bbox_min[2].max(b.bbox_min[2]);

            if ox > 1.0e-4 && oy > 1.0e-4 && oz.abs() < 2.0e-4 && a.material != b.material {
                // Touching top-to-bottom (a.max_z == b.min_z or b.max_z == a.min_z) is normal resting contact,
                // whereas sharing identical min_z AND max_z or overlapping faces with same plane causes Z-fighting!
                let top_on_bottom = (a.bbox_max[2] - b.bbox_min[2]).abs() < 2.5e-4
                    || (b.bbox_max[2] - a.bbox_min[2]).abs() < 2.5e-4;
                if !top_on_bottom {
                    z_fight_score += 1.0;
                    diagnostics.push(format!(
                        "z-fighting risk: parts '{}' ({}) and '{}' ({}) share a coplanar Z face (|dz|={:.5}m)",
                        a.name, a.material, b.name, b.material, oz.abs()
                    ));
                }
            } else if ox > 0.004 && oy > 0.004 && oz > 0.004 && a.material != b.material {
                // Volumetric heterogenous-material overlap: catches un-prefixed CSG helpers (`outer`, `inner_cut` with `default` material)
                // AND accidental single-material boolean unions (`assembly = base + saucer + cup` overwriting sub-part materials)!
                let is_env = a.name.contains("table")
                    || a.name.contains("floor")
                    || a.name.contains("room")
                    || b.name.contains("table")
                    || b.name.contains("floor")
                    || b.name.contains("room");
                if !is_env {
                    let is_default_helper = a.material == "default" || b.material == "default";
                    let is_union_duplicate = a.name == "assembly"
                        || b.name == "assembly"
                        || a.name == "scene_union"
                        || b.name == "scene_union";
                    if is_default_helper {
                        z_fight_score += 1.0;
                        let helper_name = if a.material == "default" { &a.name } else { &b.name };
                        diagnostics.push(format!(
                            "un-prefixed CSG helper overlap: '{}' ({}) and '{}' ({}) overlap by {:.3}x{:.3}x{:.3}m; prefix intermediate CSG cutters/blanks with '_' (e.g. '_{helper_name}') so bob does not export them",
                            a.name, a.material, b.name, b.material, ox, oy, oz
                        ));
                    } else if is_union_duplicate {
                        z_fight_score += 1.0;
                        diagnostics.push(format!(
                            "multi-material union duplicate: '{}' ({}) and '{}' ({}) overlap by {:.3}x{:.3}x{:.3}m; do NOT boolean-union ('+') distinct-material parts into one assembly (keep each material part separate)",
                            a.name, a.material, b.name, b.material, ox, oy, oz
                        ));
                    }
                }
            } else if ox <= 0.0 || oy <= 0.0 || oz <= 0.0 {
                let gx = (-ox).max(0.0);
                let gy = (-oy).max(0.0);
                let gz = (-oz).max(0.0);
                let gap = (gx * gx + gy * gy + gz * gz).sqrt();
                if gap > 1.0e-5 && gap < 0.0020 {
                    gap_warnings_count += 1;
                    diagnostics.push(format!(
                        "hover/gap warning: parts '{}' and '{}' almost touch (gap {:.4}m); join with add() or align contact planes",
                        a.name, b.name, gap
                    ));
                }
            }
        }
    }

    (z_fight_score, gap_warnings_count, diagnostics)
}

#[async_trait]
impl DomainCartridge for Cartridge3dStudio {
    fn descriptor(&self) -> CartridgeDescriptor {
        CartridgeDescriptor {
            id: "3d-studio",
            display_name: "3D Modeling, Rigging & Ray-Tracing Studio (Rattle + Bob + Colab OptiX)",
            is_default: true,
            status: "active",
            primary_language: "Bob-Pipe (.pipe) + Rattle (.rt / AnTT)",
            canvas_kind: "threejs_timeline_dual_surface",
        }
    }

    async fn progressive_spec(&self, topic: Option<&str>) -> Result<String, String> {
        let bob = self.resolve_bob_binary(false);
        let mut cmd = Command::new(&bob);
        cmd.arg("spec");
        if let Some(t) = topic {
            if !t.trim().is_empty() && t != "core" {
                cmd.arg(t.trim());
            }
        }
        let out = cmd
            .output()
            .await
            .map_err(|e| format!("Failed invoking `bob spec`: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        let mut text = String::from_utf8_lossy(&out.stdout).to_string();
        if topic.is_none() || topic == Some("core") || topic == Some("") {
            text.push_str(
                "\n[OmniRattle Multi-Material & WebGL Export Rules]\n\
                 1. Prefix EVERY intermediate CSG cutter/blank/sub-feature with `_` (e.g. `_outer`, `_inner_cut`, `_handle`) so it is NOT exported as an overlapping solid.\n\
                 2. NEVER merge distinct-material parts with `+` (`assembly = base + saucer + cup` overwrites materials and causes Z-fighting); keep each distinct-material solid as its own top-level variable (`base`, `saucer`, `cup`).\n\
                 3. For hollow vessels with handles/spouts, union same-material sub-features BEFORE cutting the inner cavity: `cup = (_outer + _handle - _inner_cut) | mat(\"ceramic\", ...)`.\n",
            );
        }
        Ok(text)
    }

    fn orthogonal_subdomains(&self) -> &'static [&'static str] {
        &[
            "topology_csg_mesh",
            "animation_rig_camera_tracks",
            "materials_lighting_optics",
        ]
    }

    async fn evaluate_and_score_potential(
        &self,
        space_id: u64,
        pipe_script: &str,
        generate_preview: bool,
        output_dir: &Path,
    ) -> Result<CartridgeEvalDiff, String> {
        tokio::fs::create_dir_all(output_dir)
            .await
            .map_err(|e| format!("Failed creating output_dir: {e}"))?;

        let normalized_script = normalize_bob_pipe_precedence(pipe_script);
        let pipe_script = normalized_script.as_str();

        let glb_path = output_dir.join(format!("space_{space_id}_live.glb"));
        let preview_path = output_dir.join(format!("space_{space_id}_preview.png"));

        let t0 = Instant::now();
        // Use bob-gpu for preview rendering when available, rendering crisp adaptive HD (1024x768 / 1280x720 @ 20..24 spp)
        // instead of Bob's legacy `400px @ 8spp` `--preview` thumbnail!
        let bob = self.resolve_bob_binary(generate_preview);
        let has_gpu_bin = generate_preview
            && bob
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.contains("gpu"));
        let mut cmd = Command::new(&bob);
        cmd.arg("eval")
            .arg("--json")
            .arg("--visibility")
            .arg("--scene")
            .arg("--out")
            .arg(&glb_path);
        if generate_preview {
            let (pw, ph, pspp) = resolve_adaptive_render_budget(pipe_script, true, has_gpu_bin);
            // Render frame 0 preview at adaptive HD without evaluating 72 frames when previewing an animated script!
            cmd.arg("--frames")
                .arg("1")
                .arg("--size")
                .arg(format!("{pw}x{ph}"))
                .arg("--spp")
                .arg(pspp.to_string())
                .arg("--render")
                .arg(&preview_path);
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed spawning bob eval: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(pipe_script.as_bytes()).await;
        }
        let out = child
            .wait_with_output()
            .await
            .map_err(|e| format!("Failed awaiting bob eval: {e}"))?;
        let elapsed_ms = t0.elapsed().as_millis() as u64;

        // If script has animation (`frames > 1`) and we passed `--frames 1` for fast preview,
        // also export the full multi-frame animated `.glb` via fast CPU `bob eval -q --scene --out` (takes ~3ms, no pixel rendering)!
        if generate_preview && (pipe_script.contains("frames=") || pipe_script.contains("clips(")) {
            let cpu_bob = self.resolve_bob_binary(false);
            let mut anim_glb_cmd = Command::new(&cpu_bob);
            anim_glb_cmd
                .arg("eval")
                .arg("-q")
                .arg("--scene")
                .arg("--out")
                .arg(&glb_path)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            if let Ok(mut c) = anim_glb_cmd.spawn() {
                if let Some(mut st) = c.stdin.take() {
                    let _ = st.write_all(pipe_script.as_bytes()).await;
                }
                let _ = c.wait().await;
            }
        }

        let stdout_str = String::from_utf8_lossy(&out.stdout);
        let stderr_str = String::from_utf8_lossy(&out.stderr);

        let parsed_json: Value = serde_json::from_str(stdout_str.trim()).unwrap_or_else(|_| {
            serde_json::json!({
                "ok": out.status.success(),
                "error": stderr_str.trim()
            })
        });

        let is_ok = parsed_json
            .get("ok")
            .and_then(|v| v.as_bool())
            .unwrap_or(out.status.success());

        if !is_ok {
            let raw_err = parsed_json
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or_else(|| stderr_str.trim())
                .to_string();
            let err_msg = format_bob_error_with_context(pipe_script, &raw_err);
            let potential = StatePotentialComponents {
                type_or_syntax_errors: 1,
                ..Default::default()
            };
            return Ok(CartridgeEvalDiff {
                ok: false,
                elapsed_ms,
                compact_observation: format!("[ERR] Bob syntax/eval error: {err_msg}"),
                semantic_diff: vec![format!("!syntax_error: {err_msg}")],
                warnings: vec![err_msg],
                potential,
                artifact: None,
            });
        }

        let mut part_reports = Vec::new();
        let mut compact_lines = Vec::new();
        let mut leaky_count = 0u32;
        let mut piece_mismatches = 0u32;
        let mut warnings = Vec::new();

        if let Some(w_arr) = parsed_json.get("warnings").and_then(|w| w.as_array()) {
            for w in w_arr {
                if let Some(ws) = w.as_str() {
                    warnings.push(ws.to_string());
                }
            }
        }
        for line in stderr_str.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                warnings.push(trimmed.to_string());
            }
        }

        let vis_parts = parsed_json
            .get("visibility")
            .and_then(|v| v.get("parts"))
            .and_then(Value::as_object);

        let mut total_visible_px = 0u64;
        if let Some(parts_obj) = parsed_json.get("parts").and_then(|p| p.as_object()) {
            let sorted: BTreeMap<_, _> = parts_obj.iter().collect();
            for (name, pval) in sorted {
                let faces = pval.get("faces").and_then(|x| x.as_u64()).unwrap_or(0);
                let wt = pval
                    .get("watertight")
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false);
                let genus = pval.get("genus").and_then(|x| x.as_i64()).unwrap_or(0);
                let pieces = pval.get("pieces").and_then(|x| x.as_u64()).unwrap_or(1);
                let volume = pval.get("volume").and_then(|x| x.as_f64()).unwrap_or(0.0);
                let bbox_min = parse_f64_triple(pval.get("bbox_min"));
                let bbox_max = parse_f64_triple(pval.get("bbox_max"));
                let material = pval
                    .get("material")
                    .and_then(|x| x.as_str())
                    .unwrap_or("default")
                    .to_string();
                let vis_px = vis_parts
                    .and_then(|vp| vp.get(name))
                    .and_then(|e| e.get("visible_pixels"))
                    .and_then(Value::as_u64);
                if let Some(px) = vis_px {
                    total_visible_px += px;
                }

                if !wt {
                    leaky_count += 1;
                }
                if pieces > 1 {
                    piece_mismatches += (pieces - 1) as u32;
                }

                let vis_tag = vis_px
                    .map(|px| format!(" vis={px}px"))
                    .unwrap_or_default();

                compact_lines.push(format!(
                    "[{name}] F={faces} WT={} g={genus} pcs={pieces} vol={volume:.6} bbox=[{:.3},{:.3},{:.3}]..[{:.3},{:.3},{:.3}] mat={material}{vis_tag}",
                    if wt { "ok" } else { "NO" },
                    bbox_min[0],
                    bbox_min[1],
                    bbox_min[2],
                    bbox_max[0],
                    bbox_max[1],
                    bbox_max[2],
                ));

                part_reports.push(BobPartReport {
                    name: name.clone(),
                    faces,
                    watertight: wt,
                    genus,
                    pieces,
                    volume,
                    bbox_min,
                    bbox_max,
                    material,
                    visible_pixels: vis_px,
                });
            }
        }

        if !part_reports.is_empty() && vis_parts.is_some() && total_visible_px == 0 {
            warnings.push(
                "camera framing warning: 0 visible part pixels from active camera; adjust `camera(at, look)` so parts are inside the frustum".into(),
            );
        }

        let (z_fight_score, extra_gap_warns, pair_diags) = audit_pairwise_parts(&part_reports);
        warnings.extend(pair_diags);

        let potential = StatePotentialComponents {
            type_or_syntax_errors: 0,
            missing_loop_invariants: 0,
            open_proof_goal_weight: 0,
            leaky_or_unrouted_count: leaky_count,
            piece_mismatch_count: piece_mismatches,
            proximity_or_missed_cut_warnings: (warnings.len() as u32).max(extra_gap_warns),
            z_fight_or_penetration_score: z_fight_score,
            max_quaternion_norm_drift: 0.0,
        };

        let mut semantic_diff = vec![format!(
            "~evaluated {} solid parts in {}ms (Phi_total={:.2})",
            part_reports.len(),
            elapsed_ms,
            potential.phi_total()
        )];
        if glb_path.exists() {
            semantic_diff.push(format!("+exported_live_glb={}", glb_path.display()));
        }
        if generate_preview && preview_path.exists() {
            semantic_diff.push(format!("+rendered_preview_png={}", preview_path.display()));
        }
        for w in &warnings {
            semantic_diff.push(format!("!warn: {w}"));
        }

        Ok(CartridgeEvalDiff {
            ok: true,
            elapsed_ms,
            compact_observation: compact_lines.join("\n"),
            semantic_diff,
            warnings,
            potential,
            artifact: Some(ArtifactHandle {
                space_id,
                epoch: 1,
                primary_script: pipe_script.to_string(),
                exported_glb_or_artifact: glb_path.exists().then_some(glb_path),
                preview_image_path: (generate_preview && preview_path.exists())
                    .then_some(preview_path),
            }),
        })
    }

    fn required_capability_tags(&self, subtask_kind: &str) -> Vec<CapabilityTag> {
        match subtask_kind {
            "sculpt" | "modeling" | "lighting" | "materials" | "composition" => {
                vec![CapabilityTag::SpatialAesthetics]
            }
            "animation" | "rigging" | "camera" | "cinematography" => {
                vec![
                    CapabilityTag::SpatialAesthetics,
                    CapabilityTag::CinematographyMotion,
                ]
            }
            "rattle_proof" | "antt_lemma" => vec![CapabilityTag::FormalTheoremProving],
            "verify" | "audit" => vec![
                CapabilityTag::AdversarialVerification,
                CapabilityTag::SpatialAesthetics,
            ],
            _ => vec![CapabilityTag::BoundedExploration],
        }
    }

    async fn run_adversarial_final_gate(
        &self,
        raw_goal: &str,
        artifact: &ArtifactHandle,
    ) -> Result<GateVerdict, String> {
        let tmp_audit_dir = std::env::temp_dir().join(format!("omnirattle_gate_{}", artifact.space_id));
        let eval = self
            .evaluate_and_score_potential(
                artifact.space_id,
                &artifact.primary_script,
                false,
                &tmp_audit_dir,
            )
            .await?;

        let mut failed_criteria = Vec::new();
        if !eval.ok {
            failed_criteria.push("Bob `.pipe` script failed deterministic evaluation".to_string());
        }
        if eval.potential.leaky_or_unrouted_count > 0 {
            failed_criteria.push(format!(
                "{} non-watertight (`WT=NO`) solids rejected by Rattle kernel `is_closed` proof",
                eval.potential.leaky_or_unrouted_count
            ));
        }
        if eval.potential.z_fight_or_penetration_score > 0.0 {
            failed_criteria.push("Coplanar heterogenous-material Z-fighting detected".to_string());
        }
        if eval
            .warnings
            .iter()
            .any(|w| w.contains("0 visible part pixels"))
        {
            failed_criteria.push("Camera frustum sees 0 visible pixels of the modeled solids".to_string());
        }
        if let Some(glb) = eval.artifact.as_ref().and_then(|a| a.exported_glb_or_artifact.as_ref()) {
            let meta = tokio::fs::metadata(glb)
                .await
                .map_err(|e| format!("Missing GLB output: {e}"))?;
            if meta.len() < 128 {
                failed_criteria.push("Exported GLB binary container is empty/degenerate".to_string());
            }
        } else {
            failed_criteria.push("No binary GLB container exported".to_string());
        }

        let passed = failed_criteria.is_empty();
        let penalty = (eval.warnings.len() as f64) * 0.04;
        let quality_score = if passed {
            (1.0 - penalty).clamp(0.75, 1.0)
        } else {
            0.0
        };

        let cert_payload = format!(
            "goal={raw_goal}|space={}|epoch={}|script_blake3={}|passed={passed}",
            artifact.space_id,
            artifact.epoch,
            blake3::hash(artifact.primary_script.as_bytes()).to_hex()
        );

        Ok(GateVerdict {
            passed,
            quality_score,
            math_proof_verified: eval.potential.leaky_or_unrouted_count == 0,
            domain_invariants_verified: passed,
            failed_criteria,
            certificate_hash: blake3::hash(cert_payload.as_bytes()).to_hex().to_string(),
        })
    }
}

/// Formats a `bob` syntax or evaluation error with exact offending source line(s), a column caret `^`,
/// and targeted Bob-Pipe grammar hints so LLMs repair syntax defects in a single shot.
pub fn format_bob_error_with_context(pipe_script: &str, raw_err: &str) -> String {
    let trimmed = raw_err.trim();
    if trimmed.is_empty() {
        return "bob evaluation failed with empty diagnostic".to_string();
    }

    // Parse `line <L> col <C>:` or `line <L>:` if present
    let mut line_no: Option<usize> = None;
    let mut col_no: Option<usize> = None;
    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    for i in 0..tokens.len() {
        if tokens[i] == "line"
            && let Some(next) = tokens.get(i + 1)
        {
            let digits: String = next.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<usize>() {
                line_no = Some(n);
            }
        }
        if tokens[i] == "col"
            && let Some(next) = tokens.get(i + 1)
        {
            let digits: String = next.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<usize>() {
                col_no = Some(n);
            }
        }
    }

    let mut out = trimmed.to_string();
    if let Some(ln) = line_no.filter(|&n| n >= 1) {
        let all_lines: Vec<&str> = pipe_script.lines().collect();
        if ln <= all_lines.len() {
            out.push_str("\nContext:");
            if ln >= 2 {
                out.push_str(&format!("\n  {:>4} | {}", ln - 1, all_lines[ln - 2]));
            }
            let target_line = all_lines[ln - 1];
            out.push_str(&format!("\n> {:>4} | {}", ln, target_line));
            if let Some(c) = col_no.filter(|&c| c >= 1) {
                let pad = c.saturating_sub(1).min(target_line.chars().count() + 1);
                out.push_str(&format!("\n         {}^", " ".repeat(pad)));
            }
            if ln < all_lines.len() {
                out.push_str(&format!("\n  {:>4} | {}", ln + 1, all_lines[ln]));
            }
        }
    }

    let low = trimmed.to_ascii_lowercase();
    if low.contains("found '+'") || low.contains("found '-'") {
        out.push_str(
            "\nHint: In Bob-Pipe, `+` and `-` bind tighter than `|`. Wrap piped shapes in parentheses before `+` or `-`: e.g. `((a | bevel(...)) + (b | move(...)))`.",
        );
    } else if low.contains("unknown") || low.contains("unexpected") {
        out.push_str(
            "\nHint: Check function/parameter names against `bob.spec(\"core\")` / `bob.spec(\"materials\")` (Z is UP, units in metres, intermediate helpers prefixed with `_`).",
        );
    }
    out
}

/// Losslessly normalizes Bob-Pipe operator precedence where LLMs write `A | mod(...) + B` or
/// `A | mod(...) - B` expecting `|` to bind tighter than boolean `+` / `-`.
/// Preserves exact line numbers and comments while wrapping piped operands in `(A | mod(...))`.
pub fn normalize_bob_pipe_precedence(src: &str) -> String {
    if !src.contains('|') || (!src.contains('+') && !src.contains('-')) {
        return src.to_string();
    }

    // 1. Mask `# ...` comments (excluding `\n`) into `\x01<idx>\x02` placeholders so comments
    //    cannot swallow inserted closing parentheses `)` on multi-line expressions.
    let mut comments: Vec<String> = Vec::new();
    let mut masked = String::with_capacity(src.len());
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    let mut in_str: Option<char> = None;
    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = in_str {
            masked.push(ch);
            if ch == '\\' && i + 1 < chars.len() {
                masked.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if ch == q {
                in_str = None;
            }
            i += 1;
            continue;
        }
        if ch == '"' || ch == '\'' {
            in_str = Some(ch);
            masked.push(ch);
            i += 1;
            continue;
        }
        if ch == '#' {
            let start = i;
            while i < chars.len() && chars[i] != '\n' && chars[i] != '\r' {
                i += 1;
            }
            let c_str: String = chars[start..i].iter().collect();
            let cid = comments.len();
            comments.push(c_str);
            masked.push('\x01');
            masked.push_str(&cid.to_string());
            masked.push('\x02');
            continue;
        }
        masked.push(ch);
        i += 1;
    }

    let rewritten = rewrite_bob_block(&masked, true);

    // 2. Restore original comments verbatim
    if comments.is_empty() {
        return rewritten;
    }
    let mut restored = String::with_capacity(rewritten.len() + 64);
    let rchars: Vec<char> = rewritten.chars().collect();
    let mut k = 0usize;
    while k < rchars.len() {
        if rchars[k] == '\x01' {
            let mut end = k + 1;
            while end < rchars.len() && rchars[end] != '\x02' {
                end += 1;
            }
            if end < rchars.len() {
                let idx_s: String = rchars[k + 1..end].iter().collect();
                if let Ok(cid) = idx_s.parse::<usize>()
                    && let Some(orig_c) = comments.get(cid)
                {
                    restored.push_str(orig_c);
                    k = end + 1;
                    continue;
                }
            }
        }
        restored.push(rchars[k]);
        k += 1;
    }
    restored
}

fn rewrite_bob_block(code: &str, is_root_level: bool) -> String {
    // First recursively normalize balanced `(...)` and `[...]`
    let chars: Vec<char> = code.chars().collect();
    let mut flat = String::with_capacity(code.len());
    let mut i = 0usize;
    let mut in_str: Option<char> = None;
    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = in_str {
            flat.push(ch);
            if ch == '\\' && i + 1 < chars.len() {
                flat.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if ch == q {
                in_str = None;
            }
            i += 1;
            continue;
        }
        if ch == '"' || ch == '\'' {
            in_str = Some(ch);
            flat.push(ch);
            i += 1;
            continue;
        }
        if ch == '(' || ch == '[' {
            let close_ch = if ch == '(' { ')' } else { ']' };
            let mut depth = 1usize;
            let mut j = i + 1;
            let mut sub_str: Option<char> = None;
            while j < chars.len() && depth > 0 {
                let c2 = chars[j];
                if let Some(sq) = sub_str {
                    if c2 == '\\' && j + 1 < chars.len() {
                        j += 2;
                        continue;
                    }
                    if c2 == sq {
                        sub_str = None;
                    }
                } else if c2 == '"' || c2 == '\'' {
                    sub_str = Some(c2);
                } else if c2 == ch {
                    depth += 1;
                } else if c2 == close_ch {
                    depth -= 1;
                }
                j += 1;
            }
            if depth == 0 {
                let inner: String = chars[i + 1..j - 1].iter().collect();
                let norm_inner = rewrite_bob_block(&inner, false);
                flat.push(ch);
                flat.push_str(&norm_inner);
                flat.push(close_ch);
                i = j;
                continue;
            }
        }
        flat.push(ch);
        i += 1;
    }

    if is_root_level {
        // At root level, split into logical statements across `\n` unless the next line starts with `|` or `+`
        let mut stmts: Vec<String> = Vec::new();
        for raw_line in flat.split('\n') {
            let first_tok = first_meaningful_char(raw_line);
            if let Some(last) = stmts.last_mut()
                && matches!(first_tok, Some('|') | Some('+'))
            {
                last.push('\n');
                last.push_str(raw_line);
            } else {
                stmts.push(raw_line.to_string());
            }
        }
        return stmts
            .into_iter()
            .map(|st| rewrite_semicolon_stmts(&st))
            .collect::<Vec<_>>()
            .join("\n");
    }

    rewrite_semicolon_stmts(&flat)
}

fn first_meaningful_char(s: &str) -> Option<char> {
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == '\x01' {
            while i < chars.len() && chars[i] != '\x02' {
                i += 1;
            }
            i += 1;
            continue;
        }
        return Some(ch);
    }
    None
}

fn rewrite_semicolon_stmts(s: &str) -> String {
    let parts = split_depth_zero(s, ';');
    if parts.len() > 1 {
        return parts
            .into_iter()
            .map(|p| rewrite_comma_or_assign(&p))
            .collect::<Vec<_>>()
            .join(";");
    }
    rewrite_comma_or_assign(s)
}

fn rewrite_comma_or_assign(s: &str) -> String {
    let comma_parts = split_depth_zero(s, ',');
    if comma_parts.len() > 1 {
        return comma_parts
            .into_iter()
            .map(|p| rewrite_single_binding_or_expr(&p))
            .collect::<Vec<_>>()
            .join(",");
    }
    rewrite_single_binding_or_expr(s)
}

fn rewrite_single_binding_or_expr(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut depth = 0usize;
    let mut in_str: Option<char> = None;
    let mut eq_idx: Option<usize> = None;
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = in_str {
            if ch == '\\' && i + 1 < chars.len() {
                i += 2;
                continue;
            }
            if ch == q {
                in_str = None;
            }
            i += 1;
            continue;
        }
        match ch {
            '"' | '\'' => in_str = Some(ch),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            '=' if depth == 0 => {
                let prev = if i > 0 { chars[i - 1] } else { '\0' };
                let next = if i + 1 < chars.len() { chars[i + 1] } else { '\0' };
                if !matches!(prev, '=' | '!' | '<' | '>') && next != '=' {
                    eq_idx = Some(i);
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }

    if let Some(idx) = eq_idx {
        let lhs: String = chars[..=idx].iter().collect();
        let rhs: String = chars[idx + 1..].iter().collect();
        format!("{lhs}{}", wrap_piped_add_sub_operands(&rhs))
    } else {
        wrap_piped_add_sub_operands(s)
    }
}

fn split_depth_zero(s: &str, sep: char) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut in_str: Option<char> = None;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = in_str {
            if ch == '\\' && i + 1 < chars.len() {
                i += 2;
                continue;
            }
            if ch == q {
                in_str = None;
            }
            i += 1;
            continue;
        }
        match ch {
            '"' | '\'' => in_str = Some(ch),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            c if c == sep && depth == 0 => {
                out.push(chars[start..i].iter().collect());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(chars[start..].iter().collect());
    out
}

fn is_unary_operator_context(prev_non_ws: char) -> bool {
    matches!(
        prev_non_ws,
        '\0' | '(' | '[' | '{' | ',' | '=' | '+' | '-' | '*' | '/' | '|' | ':'
    )
}

fn wrap_piped_add_sub_operands(expr: &str) -> String {
    let chars: Vec<char> = expr.chars().collect();
    let mut segments: Vec<(String, Option<char>)> = Vec::new();
    let mut depth = 0usize;
    let mut in_str: Option<char> = None;
    let mut prev_non_ws = '\0';
    let mut seg_start = 0usize;
    let mut i = 0usize;

    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = in_str {
            if ch == '\\' && i + 1 < chars.len() {
                i += 2;
                continue;
            }
            if ch == q {
                in_str = None;
                prev_non_ws = '"';
            }
            i += 1;
            continue;
        }
        if ch == '\x01' {
            while i < chars.len() && chars[i] != '\x02' {
                i += 1;
            }
            i += 1;
            continue;
        }
        match ch {
            '"' | '\'' => {
                in_str = Some(ch);
                i += 1;
                continue;
            }
            '(' | '[' | '{' => {
                depth += 1;
                prev_non_ws = ch;
                i += 1;
                continue;
            }
            ')' | ']' | '}' => {
                depth = depth.saturating_sub(1);
                prev_non_ws = ch;
                i += 1;
                continue;
            }
            '+' | '-' if depth == 0 => {
                let is_sci = i >= 2
                    && matches!(chars[i - 1], 'e' | 'E')
                    && (chars[i - 2].is_ascii_digit() || chars[i - 2] == '.');
                if !is_sci && !is_unary_operator_context(prev_non_ws) {
                    let seg_s: String = chars[seg_start..i].iter().collect();
                    segments.push((seg_s, Some(ch)));
                    seg_start = i + 1;
                    prev_non_ws = ch;
                    i += 1;
                    continue;
                }
            }
            _ => {}
        }
        if !ch.is_whitespace() {
            prev_non_ws = ch;
        }
        i += 1;
    }

    if segments.is_empty() {
        return expr.to_string();
    }
    segments.push((chars[seg_start..].iter().collect(), None));

    let any_piped = segments
        .iter()
        .any(|(seg, _)| split_depth_zero(seg, '|').len() > 1);
    if !any_piped {
        return expr.to_string();
    }

    let mut rebuilt = String::with_capacity(expr.len() + segments.len() * 2);
    for (seg, op) in segments {
        if split_depth_zero(&seg, '|').len() > 1 {
            let (lead, core, trail) = split_trivia_around_expr(&seg);
            rebuilt.push_str(&lead);
            rebuilt.push('(');
            rebuilt.push_str(&core);
            rebuilt.push(')');
            rebuilt.push_str(&trail);
        } else {
            rebuilt.push_str(&seg);
        }
        if let Some(c) = op {
            rebuilt.push(c);
        }
    }
    rebuilt
}

/// Splits leading and trailing whitespace / comment placeholders (`\x01...\x02`) from an operand
/// so inserted parentheses `(...)` tightly wrap the expression without being swallowed by comments.
fn split_trivia_around_expr(seg: &str) -> (String, String, String) {
    let chars: Vec<char> = seg.chars().collect();
    let n = chars.len();
    let mut start = 0usize;
    while start < n {
        if chars[start].is_whitespace() {
            start += 1;
        } else if chars[start] == '\x01' {
            while start < n && chars[start] != '\x02' {
                start += 1;
            }
            if start < n {
                start += 1;
            }
        } else {
            break;
        }
    }
    let mut end = n;
    while end > start {
        if chars[end - 1].is_whitespace() {
            end -= 1;
        } else if chars[end - 1] == '\x02' {
            let mut k = end - 1;
            while k > start && chars[k] != '\x01' {
                k -= 1;
            }
            if chars[k] == '\x01' {
                end = k;
            } else {
                break;
            }
        } else {
            break;
        }
    }
    (
        chars[..start].iter().collect(),
        chars[start..end].iter().collect(),
        chars[end..].iter().collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn bob_engine_evaluates_watertight_scene_contact_sheet_and_exports_glb() {
        let vendor_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("vendor")
            .join("bob");
        let cartridge = Cartridge3dStudio::new(&vendor_dir);

        let spec = cartridge.progressive_spec(None).await.expect("bob spec works");
        assert!(spec.contains("Bob-Pipe"));

        let out_dir = std::env::temp_dir().join("omnirattle_bob_unit_test_v3");
        let script = r##"
vase = revolve(spline([(0,0), (0.05,0), (0.08,0.07), (0.05,0.20)], 8), segs=48)
  | shell(0.003) | mat("ceramic", color="#7ba0cc")
table = box(0.6, 0.6, 0.03, z0=-0.03) | mat("wood", color="#6b4a2b", roughness=0.7)
world(physical=2, sun=(-0.5, -1.0, 0.4))
"##;
        let diff = cartridge
            .evaluate_and_score_potential(101, script, true, &out_dir)
            .await
            .expect("bob eval succeeds");

        assert!(diff.ok);
        assert_eq!(diff.potential.leaky_or_unrouted_count, 0);
        assert!(diff.compact_observation.contains("[vase]"));
        assert!(diff.compact_observation.contains("WT=ok"));
        assert!(diff.compact_observation.contains("vis="));

        let sheet = cartridge
            .render_4view_contact_sheet(101, script, &out_dir, 220, 6, true)
            .await
            .expect("4-view contact sheet renders");
        assert_eq!(sheet.view_paths.len(), 4);
        assert!(sheet.composite_png_path.unwrap().exists());

        let artifact = diff.artifact.expect("artifact generated");
        let gate = cartridge
            .run_adversarial_final_gate("Create a ceramic vase on a wood table", &artifact)
            .await
            .expect("adversarial gate runs");
        assert!(gate.passed);
        assert!(gate.math_proof_verified);
        assert!(gate.quality_score >= 0.9);
    }

    #[tokio::test]
    async fn bob_pipe_precedence_normalizer_repairs_piped_boolean_unions_and_multiline_comments() {
        let vendor_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("vendor")
            .join("bob");
        let cartridge = Cartridge3dStudio::new(&vendor_dir);
        let out_dir = std::env::temp_dir().join("omnirattle_bob_precedence_test");

        let unparenthesized_script = r##"
render(frames=1, size=(320, 320), spp=8)
gear_assy = (gear(teeth=18, module=0.0022, h=0.008, pressure_angle=20, bore=0.006) | move(0, 0, 0.010) + cyl(0.014, 0.006, z0=0.005))
  | mat("brass", color="#d4af37", metallic=1.0, roughness=0.24)
collar = (
  cyl(0.016, 0.020, z0=0.0) | bevel(top_rim, 0.002, segs=2) # top chamfer
  + box(0.016, 0.014, 0.018, at=(-0.014, 0, 0.009)) | bevel(vertical, 0.002, segs=2)
) | mat("aluminum", roughness=0.25)
"##;

        let diff = cartridge
            .evaluate_and_score_potential(102, unparenthesized_script, false, &out_dir)
            .await
            .expect("auto-normalized bob eval succeeds");
        assert!(diff.ok, "Expected ok=true, got: {}", diff.compact_observation);
        assert_eq!(diff.potential.leaky_or_unrouted_count, 0);
        assert!(diff.compact_observation.contains("[gear_assy]"));
        assert!(diff.compact_observation.contains("[collar]"));
    }
}
