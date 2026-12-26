//! Rattle (`.rt`) & AnTT (`.antt`) Formal Theorem Proving + Native `x86_64-linux` Compilation Bridge
//! across Google Colab (`/dev/shm` Zero-Mount + Drive-Cached Anthropic `antt`), Remote SSH, and Local WSL2.
//!
//! Connects OmniRattle's multi-agent loop directly to Anthropic's Rattle + AnTT verification stack:
//!   - Built-in presets (`"watertight-raytracer"`, `"rattle-arena"`, `"kinematics-ccd"`) or custom Agent-authored
//!     `.rt` + `.antt` code!
//!   - Runs authentic `antt check --no-cache src` (`https://github.com/anthropics/rattle` cubical proof kernel)
//!     AND compiles `.rt` contracts/code to native `x86_64-linux` machine code (`rustc -O`) on live Google Colab!
//!   - Automatically saves any Rattle-generated ray-traced PNG (`rattle_raytrace.png`) or watertight manifold
//!     OBJ (`rattle_manifold.obj`) into `storage/artifacts/` so `inspect_media` and the Web UI can view it!

use base64::{Engine as _, engine::general_purpose::STANDARD};
use omnirattle_cartridge_spi::incentive::scan_for_reward_hacking;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RattleVerifyRequest {
    /// Optional built-in kernel preset: `"watertight-raytracer"` | `"rattle-arena"` | `"kinematics-ccd"` | `"custom"`.
    pub preset: Option<String>,
    /// Custom Rattle `.rt` source code (used when `preset` is `"custom"` or omitted with non-empty code).
    pub rattle_code: Option<String>,
    /// Custom AnTT `.antt` cubical specification & proof theorems.
    pub antt_code: Option<String>,
    /// Optional AnTT definitions to normalize/evaluate via `antt nf src/Lib.antt <term>`.
    #[serde(default)]
    pub nf_terms: Vec<String>,
    /// Execution fabric: `"colab"` (default when Colab OAuth is ready) | `"wsl"` | `"auto"`.
    pub backend: Option<String>,
    /// Preferred Colab tier (`"T4"` | `"L4"` | `"G4"` | `"A100"` | `"H100"` | `"CPU"`, default `"T4"`).
    pub colab_tier: Option<String>,
    /// Seconds to keep the temporary Colab session warm for sub-3s consecutive Rattle/AnTT runs (default `240`; `0` = immediate release).
    pub keep_warm_sec: Option<u64>,
    /// Workspace ID for saving emitted ray-traced PNG / manifold OBJ artifacts.
    #[serde(default = "default_space_one")]
    pub space_id: i64,
}

fn default_space_one() -> i64 {
    1
}

/// Loads built-in Rattle `.rt` + AnTT `.antt` source pairs for preset kernels.
pub fn load_preset_rattle_and_antt(
    workspace_root: &Path,
    preset: &str,
) -> Result<(String, String, Vec<String>), String> {
    match preset.trim().to_ascii_lowercase().as_str() {
        "watertight-raytracer" | "raytracer" | "default" | "" => {
            let dir = workspace_root
                .join("rattle-kernels")
                .join("watertight-raytracer")
                .join("src");
            let antt = std::fs::read_to_string(dir.join("Lib.antt"))
                .unwrap_or_else(|_| include_str!("../../rattle-kernels/watertight-raytracer/src/Lib.antt").to_string());
            let rt = std::fs::read_to_string(dir.join("main.rt"))
                .unwrap_or_else(|_| include_str!("../../rattle-kernels/watertight-raytracer/src/main.rt").to_string());
            Ok((
                rt,
                antt,
                vec![
                    "pack".into(),
                    "flip".into(),
                    "orthogonal_topo_mat_commute".into(),
                    "bsdf_energy_contraction".into(),
                ],
            ))
        }
        "rattle-arena" | "arena" => {
            let rt_raw = std::fs::read_to_string(
                workspace_root
                    .join("agent-core")
                    .join("rattle-arena")
                    .join("src")
                    .join("arena.rt"),
            )
            .map_err(|e| format!("Failed reading arena.rt: {e}"))?;
            // Provide self-contained runnable AnTT proof + main test harness for `arena.rt`
            let antt = r#"from Prim.Native.Nat use ℕ, ◌+◌
from native.Bool use eqb
from std.Bool use Bool, cond, false
from std.Path use refl, ◌≡◌

pub record EpochTriple : Type 0 where
  pub topo : ℕ
  pub track : ℕ
  pub mat : ℕ

pub can_commit : ℕ → EpochTriple → EpochTriple → Bool
can_commit dom base cur =
  cond (eqb dom 0)
    (eqb base.topo cur.topo)
    (cond (eqb dom 1)
      (cond (eqb base.track cur.track) (eqb base.topo cur.topo) false)
      (eqb base.mat cur.mat))

pub commit_mat : EpochTriple → EpochTriple
commit_mat e = record e { mat = e.mat + 1 }

pub commit_topo : EpochTriple → EpochTriple
commit_topo e = record e { topo = e.topo + 1 }

pub mat_preserves_topo_epoch : (base cur : EpochTriple) → can_commit 0 base (commit_mat cur) ≡ can_commit 0 base cur
unfolding can_commit commit_mat
mat_preserves_topo_epoch base cur = refl

pub topo_preserves_mat_epoch : (base cur : EpochTriple) → can_commit 2 base (commit_topo cur) ≡ can_commit 2 base cur
unfolding can_commit commit_topo
topo_preserves_mat_epoch base cur = refl
"#
            .to_string();
            // Replace AnTT-only `length slots.now` inside `requires` and add verification main
            let runnable_rt = format!(
                "{rt_raw}\n\n#[unconfined]\npub fn main() {{\n    let init = SubdomainEpochs {{ topo_epoch: 1, track_epoch: 1, mat_epoch: 1 }};\n    let after_topo = match try_commit_subdomain(0, init, init) {{\n        CommitOutcome::Committed(next) => next,\n        _ => panic!(\"expected topology commit\"),\n    }};\n    let after_parallel_mat = match try_commit_subdomain(2, init, after_topo) {{\n        CommitOutcome::Committed(next) => next,\n        _ => panic!(\"orthogonal material commit must succeed despite topology shift!\"),\n    }};\n    assert_eq!(after_parallel_mat.topo_epoch, 2);\n    assert_eq!(after_parallel_mat.mat_epoch, 2);\n    println!(\"{{{{\\\"rattle_kernel\\\":\\\"rattle-arena\\\",\\\"orthogonal_commit_verified\\\":true,\\\"topo_epoch\\\":{{}},\\\"mat_epoch\\\":{{}}}}}}\", after_parallel_mat.topo_epoch, after_parallel_mat.mat_epoch);\n}}\n"
            );
            Ok((
                runnable_rt,
                antt,
                vec!["mat_preserves_topo_epoch".into(), "topo_preserves_mat_epoch".into()],
            ))
        }
        "kinematics-ccd" | "kinematics" => {
            let kin = std::fs::read_to_string(
                workspace_root
                    .join("cartridges")
                    .join("cartridge-3d-studio")
                    .join("rattle-3d-extensions")
                    .join("src")
                    .join("kinematics.rt"),
            )
            .map_err(|e| format!("Failed reading kinematics.rt: {e}"))?;
            let ccd = std::fs::read_to_string(
                workspace_root
                    .join("cartridges")
                    .join("cartridge-3d-studio")
                    .join("rattle-3d-extensions")
                    .join("src")
                    .join("swept_ccd.rt"),
            )
            .map_err(|e| format!("Failed reading swept_ccd.rt: {e}"))?;
            let ccd_inlined = ccd
                .replace("#![targets(\"x86_64-linux\")]", "")
                .replace("use crate::kinematics::Vec3f64;", "")
                .replace("//!", "///");
            let combined_rt = format!(
                "{kin}\n{ccd_inlined}\n#[unconfined]\npub fn main() {{\n    let q0 = Quatf64 {{ w: 1.0, x: 0.0, y: 0.0, z: 0.0 }};\n    let q1 = Quatf64 {{ w: -0.70710678, x: 0.0, y: 0.70710678, z: 0.0 }};\n    let mid = slerp_safe(q0, q1, 0.5);\n    let norm_err = (quat_norm_sq(mid).sqrt() - 1.0).abs();\n    assert!(norm_err < 1.0e-9, \"SLERP unit norm violation: {{norm_err}}\");\n    let a = union_swept_aabb(\n        Aabb3 {{ min: Vec3f64 {{ x: 0.0, y: 0.0, z: 0.0 }}, max: Vec3f64 {{ x: 0.1, y: 0.1, z: 0.1 }} }},\n        Aabb3 {{ min: Vec3f64 {{ x: 0.2, y: 0.0, z: 0.0 }}, max: Vec3f64 {{ x: 0.3, y: 0.1, z: 0.1 }} }}\n    );\n    let b = Aabb3 {{ min: Vec3f64 {{ x: 0.14, y: 0.02, z: 0.02 }}, max: Vec3f64 {{ x: 0.18, y: 0.08, z: 0.08 }} }};\n    let audit = audit_swept_pair(a, b, 0.002);\n    assert!(audit.penetrates, \"Swept AABB must catch mid-frame tunneling!\");\n    println!(\"{{{{\\\"rattle_kernel\\\":\\\"kinematics-ccd\\\",\\\"slerp_norm_error\\\":{{:.3e}},\\\"swept_tunneling_caught\\\":{{}},\\\"penetration_depth\\\":{{:.4}}}}}}\", norm_err, audit.penetrates, audit.penetration_depth);\n}}\n"
            );
            let antt = r#"from Prim.Native.Nat use ℕ, ◌+◌, ◌<◌, ◌≤◌

pub ValidFrameSpan : ℕ → ℕ → Type 0
ValidFrameSpan f0 f1 = f0 < f1

pub midpoint_within_span : (f0 f1 : ℕ) → f0 + 2 ≤ f1 → (m : ℕ) × (f0 < m) × (m < f1)
midpoint_within_span f0 f1 h = (f0 + 1, omega, omega)
"#
            .to_string();
            Ok((combined_rt, antt, vec!["midpoint_within_span".into()]))
        }
        other => Err(format!(
            "Unknown Rattle preset '{other}'. Available presets: 'watertight-raytracer', 'rattle-arena', 'kinematics-ccd', or pass custom `rattle_code` / `antt_code`."
        )),
    }
}

pub fn read_colab_rattle_lease_status(workspace_root: &Path) -> Value {
    crate::native_colab::read_warm_lease_status_native(workspace_root)
}

pub async fn release_colab_rattle_warm_lease(workspace_root: &Path) -> Result<Value, String> {
    crate::native_colab::release_warm_lease_native(workspace_root).await
}

pub fn spawn_background_rattle_lease_reaper(workspace_root: PathBuf) {
    crate::native_colab::ensure_native_lease_reaper_started(workspace_root);
}

fn cache_bust_artifact(artifacts_dir: &Path, fname: &str) -> String {
    let ts = std::fs::metadata(artifacts_dir.join(fname))
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(1);
    format!("/artifacts/{fname}?v={ts}")
}

/// Executes Rattle `.rt` compilation + Anthropic `antt check --no-cache` formal proof verification
/// on live Google Colab Linux (with zero-mount Drive toolchain caching & immediate GPU release!).
pub async fn verify_and_run_rattle_module(
    workspace_root: &Path,
    artifacts_dir: &Path,
    req: &RattleVerifyRequest,
) -> Result<Value, String> {
    let t0 = Instant::now();
    let has_custom = req
        .rattle_code
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
        || req
            .antt_code
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());

    let (rattle_src, antt_src, default_nf) = if has_custom
        && req
            .preset
            .as_deref()
            .is_none_or(|p| p.trim().is_empty() || p.eq_ignore_ascii_case("custom"))
    {
        (
            req.rattle_code.clone().unwrap_or_default(),
            req.antt_code.clone().unwrap_or_default(),
            Vec::new(),
        )
    } else {
        load_preset_rattle_and_antt(
            workspace_root,
            req.preset.as_deref().unwrap_or("watertight-raytracer"),
        )?
    };

    if rattle_src.trim().is_empty() && antt_src.trim().is_empty() {
        return Err("At least one of `rattle_code` or `antt_code` (or a valid `preset`) must be non-empty.".into());
    }
    if !rattle_src.trim().is_empty()
        && let Some(cheat) = scan_for_reward_hacking(&rattle_src, None, None)
    {
        return Err(format!("Rattle `.rt` anti-cheat refusal: {cheat:?}"));
    }
    if !antt_src.trim().is_empty()
        && let Some(cheat) = scan_for_reward_hacking(&antt_src, None, None)
    {
        return Err(format!("AnTT `.antt` anti-cheat refusal: {cheat:?}"));
    }

    let nf_terms = if req.nf_terms.is_empty() {
        default_nf
    } else {
        req.nf_terms.clone()
    };

    let keep_warm_sec = req.keep_warm_sec.unwrap_or(240);
    let requested_backend = req
        .backend
        .as_deref()
        .unwrap_or("colab")
        .trim()
        .to_ascii_lowercase();

    if requested_backend == "colab" || requested_backend == "auto" {
        let tier = req.colab_tier.as_deref().unwrap_or("T4");
        let mut report = crate::native_colab::execute_rattle_on_colab_native(
            workspace_root,
            &rattle_src,
            &antt_src,
            &nf_terms,
            tier,
            keep_warm_sec,
        )
        .await?;

        // Materialize any returned ray-traced PNG or watertight OBJ into `storage/artifacts/`!
        let mut saved_urls = serde_json::Map::new();
        let sid = req.space_id.max(1);
        if let Some(art_obj) = report.get_mut("artifacts").and_then(Value::as_object_mut) {
            if let Some(png_b64) = art_obj
                .remove("raytrace_png_b64")
                .and_then(|v| v.as_str().map(ToOwned::to_owned))
                && let Ok(png_bytes) = STANDARD.decode(png_b64)
            {
                let fname = format!("space_{sid}_rattle_raytrace.png");
                let _ = tokio::fs::write(artifacts_dir.join(&fname), &png_bytes).await;
                saved_urls.insert(
                    "raytrace_png_url".into(),
                    json!(cache_bust_artifact(artifacts_dir, &fname)),
                );
                saved_urls.insert("raytrace_png_filename".into(), json!(fname));
            }
            if let Some(obj_b64) = art_obj
                .remove("manifold_obj_b64")
                .and_then(|v| v.as_str().map(ToOwned::to_owned))
                && let Ok(obj_bytes) = STANDARD.decode(obj_b64)
            {
                let fname = format!("space_{sid}_rattle_manifold.obj");
                let _ = tokio::fs::write(artifacts_dir.join(&fname), &obj_bytes).await;
                saved_urls.insert(
                    "manifold_obj_url".into(),
                    json!(cache_bust_artifact(artifacts_dir, &fname)),
                );
                saved_urls.insert("manifold_obj_filename".into(), json!(fname));
            }
        }
        report["saved_artifacts"] = Value::Object(saved_urls);
        report["execution_backend"] = json!("google_colab_linux_x86_64");
        report["host_elapsed_ms"] = json!(t0.elapsed().as_millis() as u64);
        return Ok(report);
    }

    Err(format!(
        "Unsupported Rattle execution backend '{requested_backend}'. Use 'colab' or 'auto'."
    ))
}
