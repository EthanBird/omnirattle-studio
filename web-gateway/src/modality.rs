//! Model Modality Capability Tags (`text`, `image`, `video`, `audio`, `pdf`) &
//! Tag-Driven Multimodal Media Inspection Engine (`inspect_media`).
//!
//! Enables OmniRattle Agents (`DirectorBunnyAgent` & subagents) to:
//!   1. View and critique their own 3D ray-traced renders (`preview`, `contact_sheet`, `filmstrip`),
//!      rendered animations (`video`), and any downloaded or user-uploaded media files.
//!   2. Route image, video, and audio understanding strictly according to each model's modality capability tags:
//!      - Infers accurate default modality tags by model family (e.g. `gemini-*` -> `text,image,video,audio,pdf`;
//!        `gpt-6*`/`gpt-5*`/`gpt-4o*`/`claude-*`/`kimi-k2.5` -> `text,image,video`; `*omni*`/`*audio*` -> `text,image,video,audio`;
//!        `deepseek-v4.1-flash` -> `text`), with full user customization in `ProviderTransportOptions`!
//!      - Uses native Gemini `v1beta/models/{model}:generateContent` `inlineData` for raw `video/*` and `audio/*`
//!        when routed to Gemini, OpenAI `input_audio` for audio-tagged OpenAI/OpenRouter models, and `Attachment`
//!        vision/storyboard inspection for `image`/`video`-tagged GPT/Claude/Kimi/Grok models.
//!      - Always computes deterministic signal/exposure diagnostics (resolution, luminance, highlight blowout %,
//!        shadow clipping %, dominant hex palette, `ffprobe` streams, `ffmpeg` 3x2 video keyframe sheet, and
//!        audio `volumedetect` dBFS + spectrogram) so even text-only models get exact physical measurements!

use crate::codex_provider::build_provider_target;
use crate::jcode_providers::{JCODE_PROVIDER_CATALOG, ProviderTransportOptions};
use crate::store::{DecryptedProviderAuth, StudioStore};
use crate::web_intel::{
    build_resilient_web_client, detect_mime_and_kind, download_file_to_workspace,
    parse_image_dimensions, probe_media_with_ffprobe,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use laravel::ai::{self, Attachment};
use omnirattle_cartridge_3d::Cartridge3dStudio;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::process::Command;

pub const CANONICAL_MODALITY_TAGS: &[&str] = &["text", "image", "video", "audio", "pdf"];

pub fn normalize_modality_tags(raw: &[String]) -> Vec<String> {
    let mut out = vec!["text".to_string()];
    for t in raw {
        let low = t.trim().to_ascii_lowercase();
        if matches!(low.as_str(), "image" | "video" | "audio" | "pdf")
            && !out.iter().any(|x| x == &low)
        {
            out.push(low);
        }
    }
    out
}

/// Infers built-in modality capability tags (`text`, `image`, `video`, `audio`, `pdf`) from provider & model ID.
pub fn infer_builtin_modality_tags(provider_slug: &str, model_id: &str) -> Vec<String> {
    let p = provider_slug.trim().to_ascii_lowercase();
    let m = model_id.trim().to_ascii_lowercase();

    // 1. Google Gemini family (API Key, Antigravity OAuth, and Google AI Plan): native multimodal across image, video, audio, and PDF
    if p == "gemini"
        || p == "antigravity-oauth"
        || p == "google-ai-plan"
        || m.starts_with("gemini-")
        || m.contains("/gemini-")
    {
        return vec![
            "text".into(),
            "image".into(),
            "video".into(),
            "audio".into(),
            "pdf".into(),
        ];
    }

    // 2. Explicit Omni / Native Audio+Vision models
    if m.contains("omni") || m.contains("realtime") {
        return vec![
            "text".into(),
            "image".into(),
            "video".into(),
            "audio".into(),
        ];
    }
    if m.contains("audio") {
        return vec!["text".into(), "image".into(), "audio".into()];
    }

    // 3. Anthropic Claude 3 / 3.5 / 3.7 / 4 / 5.5 / 5.6
    if p == "anthropic" || m.starts_with("claude-") || m.contains("/claude-") {
        return vec![
            "text".into(),
            "image".into(),
            "video".into(),
            "pdf".into(),
        ];
    }

    // 4. OpenAI / Codex GPT-6 / GPT-5 / GPT-4o / GPT-4.1 / o3 / o4-mini
    if p == "chatgpt-oauth"
        || p == "openai"
        || m.starts_with("gpt-6")
        || m.starts_with("gpt-5")
        || m.starts_with("gpt-4o")
        || m.starts_with("gpt-4.1")
        || m.contains("/gpt-6")
        || m.contains("/gpt-5")
        || m.contains("/gpt-4o")
        || m.starts_with("o3")
        || m.starts_with("o4-")
    {
        // Luna / Astra omni-tier GPT-6 models support image + video frame analysis (+ audio when tagged)
        return vec!["text".into(), "image".into(), "video".into()];
    }

    // 5. Multimodal Vision/Video Chinese & Frontier Models (Kimi K2.5, Grok-4, Qwen-VL, GLM-4V, Pixtral)
    if m.contains("kimi-k2.5")
        || m.contains("vision")
        || m.contains("-vl")
        || m.contains("glm-4v")
        || m.contains("glm-4.6v")
        || m.starts_with("grok-4")
        || m.contains("/grok-4")
        || m.contains("pixtral")
        || m.contains("llava")
    {
        return vec!["text".into(), "image".into(), "video".into()];
    }

    // 6. Text-only coding / reasoning models (`deepseek-v4.1-flash`, `MiniMax-M2.7`, `glm-5.1`, `qwen3-coder`, etc.)
    vec!["text".into()]
}

/// Resolves effective modality tags for `(provider_slug, model_id)`, honoring any user-configured overrides
/// in `ProviderTransportOptions` (`model_modality_overrides` or provider-wide `modality_tags`).
pub fn resolve_effective_modality_tags(
    store: &StudioStore,
    provider_slug: &str,
    model_id: &str,
) -> Vec<String> {
    if let Ok(summaries) = store.list_provider_summaries()
        && let Some(sum) = summaries
            .into_iter()
            .find(|s| s.provider_slug.eq_ignore_ascii_case(provider_slug))
    {
        let opts = ProviderTransportOptions::from_json_or_slug(
            &sum.extra_options_json,
            &sum.provider_slug,
        );
        for (k, tags) in &opts.model_modality_overrides {
            if k.eq_ignore_ascii_case(model_id) && !tags.is_empty() {
                return normalize_modality_tags(tags);
            }
        }
        if let Some(ref p_tags) = opts.modality_tags
            && !p_tags.is_empty()
        {
            return normalize_modality_tags(p_tags);
        }
    }
    infer_builtin_modality_tags(provider_slug, model_id)
}

pub fn model_supports_modality(tags: &[String], required_modality: &str) -> bool {
    let req = required_modality.trim().to_ascii_lowercase();
    tags.iter().any(|t| t.eq_ignore_ascii_case(&req))
}

/// Builds a serializable catalog of modality tags across connected providers + recommended catalog models
/// so the Web UI can display capability pills (`图像` / `视频` / `音频`) immediately.
pub fn build_modality_catalog_snapshot(store: &StudioStore) -> Value {
    let mut by_key: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if let Ok(summaries) = store.list_provider_summaries() {
        for s in &summaries {
            let tags =
                resolve_effective_modality_tags(store, &s.provider_slug, &s.default_model);
            by_key.insert(format!("{}:{}", s.provider_slug, s.default_model), tags);
            for dm in &s.discovered_models {
                let dtags = resolve_effective_modality_tags(store, &s.provider_slug, dm);
                by_key.insert(format!("{}:{dm}", s.provider_slug), dtags);
            }
        }
    }
    for cat in JCODE_PROVIDER_CATALOG {
        for &rec in cat.recommended_models {
            let key = format!("{}:{rec}", cat.slug);
            by_key
                .entry(key)
                .or_insert_with(|| resolve_effective_modality_tags(store, cat.slug, rec));
        }
    }
    json!(by_key)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedLocalMedia {
    pub local_path: PathBuf,
    pub public_url: String,
    pub mime_type: String,
    pub media_kind: String, // "image" | "video" | "audio"
    pub size_bytes: u64,
}

fn cache_bust(path: &Path, route_prefix: &str, filename: &str) -> String {
    let ts = std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(1);
    format!("{route_prefix}/{filename}?v={ts}")
}

/// Resolves `source` (`"preview"`, `"contact_sheet"`, `"filmstrip"`, `"video"`, `/artifacts/...`,
/// `/downloads/...`, `/uploads/...`, bare filename inside workspace `storage/`, or `https://...` URL)
/// into a verified local media file inside `storage/`.
pub async fn resolve_media_source_to_local_file(
    workspace_root: &Path,
    vendor_bob_dir: &Path,
    store: &StudioStore,
    space_id: i64,
    raw_source: &str,
) -> Result<ResolvedLocalMedia, String> {
    let trimmed = raw_source.trim();
    if trimmed.is_empty() {
        return Err("Media `source` cannot be empty (pass 'preview', 'contact_sheet', 'filmstrip', 'video', a filename, or an https:// URL)".into());
    }

    // 1. Remote HTTP/HTTPS URL -> auto-download into `storage/downloads/space_{space_id}/`
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let dl = download_file_to_workspace(workspace_root, space_id, trimmed, None, None).await?;
        let p = PathBuf::from(&dl.saved_path);
        return Ok(ResolvedLocalMedia {
            local_path: p,
            public_url: dl.public_url,
            mime_type: dl.mime_type,
            media_kind: dl.media_kind,
            size_bytes: dl.size_bytes,
        });
    }

    let storage_dir = workspace_root.join("storage");
    let artifacts_dir = storage_dir.join("artifacts");
    let downloads_dir = storage_dir
        .join("downloads")
        .join(format!("space_{}", space_id.max(1)));
    let uploads_dir = storage_dir
        .join("uploads")
        .join(format!("space_{}", space_id.max(1)));

    let clean_q = trimmed.split('?').next().unwrap_or(trimmed).trim();
    let low = clean_q.to_ascii_lowercase();

    // 2. Built-in 3D Studio shortcuts (`preview`, `contact_sheet`, `filmstrip`, `video` / `animation`)
    let candidate_path: PathBuf = match low.as_str() {
        "preview" | "render" | "preview.png" => {
            let p = artifacts_dir.join(format!("space_{space_id}_preview.png"));
            if !p.exists()
                && let Ok((cid, script)) = store.get_space_script_and_cartridge(space_id)
                && cid == "3d-studio"
            {
                let c3d = Cartridge3dStudio::new(vendor_bob_dir);
                let _ = omnirattle_cartridge_spi::DomainCartridge::evaluate_and_score_potential(
                    &c3d,
                    space_id as u64,
                    &script,
                    true,
                    &artifacts_dir,
                )
                .await;
            }
            p
        }
        "contact_sheet" | "4view" | "four_view" | "contact_sheet.png" => {
            let p = artifacts_dir.join(format!("space_{space_id}_contact_sheet.png"));
            if !p.exists()
                && let Ok((cid, script)) = store.get_space_script_and_cartridge(space_id)
                && cid == "3d-studio"
            {
                let c3d = Cartridge3dStudio::new(vendor_bob_dir);
                let _ = c3d
                    .render_4view_contact_sheet(
                        space_id as u64,
                        &script,
                        &artifacts_dir,
                        640,
                        24,
                        true,
                    )
                    .await;
            }
            p
        }
        "latest_probe" | "spatial_probe" => {
            let gallery = crate::spatial_probe::load_saved_probe_gallery(workspace_root, space_id);
            if let Some(first) = gallery.first() {
                let clean = first.image_url.split('?').next().unwrap_or(&first.image_url);
                let fname = clean.rsplit('/').next().unwrap_or("");
                artifacts_dir.join(fname)
            } else {
                artifacts_dir.join(format!("space_{space_id}_preview.png"))
            }
        }
        "filmstrip" | "filmstrip.png" => {
            let p = artifacts_dir.join(format!("space_{space_id}_filmstrip.png"));
            if !p.exists()
                && let Ok((cid, script)) = store.get_space_script_and_cartridge(space_id)
                && cid == "3d-studio"
            {
                let c3d = Cartridge3dStudio::new(vendor_bob_dir);
                let _ = c3d
                    .render_animation_filmstrip(
                        space_id as u64,
                        &script,
                        &artifacts_dir,
                        6,
                        None,
                        480,
                        18,
                        true,
                    )
                    .await;
            }
            p
        }
        "video" | "animation" | "mp4" | "anim.mp4" => {
            let mp4 = artifacts_dir.join(format!("space_{space_id}_anim.mp4"));
            if mp4.exists() {
                mp4
            } else {
                artifacts_dir.join(format!("space_{space_id}_anim.gif"))
            }
        }
        _ => {
            // Strip `/artifacts/`, `/downloads/<sid>/`, `/uploads/<sid>/` or search safe workspace storage dirs
            if let Some(rest) = clean_q.strip_prefix("/artifacts/") {
                artifacts_dir.join(Path::new(rest).file_name().unwrap_or_default())
            } else if let Some(rest) = clean_q.strip_prefix("/downloads/") {
                let parts: Vec<&str> = rest.splitn(2, '/').collect();
                if parts.len() == 2 {
                    storage_dir
                        .join("downloads")
                        .join(format!("space_{}", parts[0]))
                        .join(Path::new(parts[1]).file_name().unwrap_or_default())
                } else {
                    downloads_dir.join(Path::new(rest).file_name().unwrap_or_default())
                }
            } else if let Some(rest) = clean_q.strip_prefix("/uploads/") {
                let parts: Vec<&str> = rest.splitn(2, '/').collect();
                if parts.len() == 2 {
                    storage_dir
                        .join("uploads")
                        .join(format!("space_{}", parts[0]))
                        .join(Path::new(parts[1]).file_name().unwrap_or_default())
                } else {
                    uploads_dir.join(Path::new(rest).file_name().unwrap_or_default())
                }
            } else {
                let direct = PathBuf::from(clean_q);
                let base_name = direct
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(clean_q);
                if direct.is_absolute() && direct.exists() {
                    direct
                } else if uploads_dir.join(base_name).exists() {
                    uploads_dir.join(base_name)
                } else if downloads_dir.join(base_name).exists() {
                    downloads_dir.join(base_name)
                } else {
                    artifacts_dir.join(base_name)
                }
            }
        }
    };

    if !candidate_path.exists() {
        return Err(format!(
            "Media file not found at '{}'. Render the scene or download/upload the file first.",
            candidate_path.display()
        ));
    }

    // Security confinement: only allow inspecting files inside the workspace `storage/` or `docs/` directory!
    let canon_file = std::fs::canonicalize(&candidate_path)
        .map_err(|e| format!("Failed resolving media path: {e}"))?;
    let allowed_storage = std::fs::canonicalize(&storage_dir).ok();
    let allowed_docs = std::fs::canonicalize(workspace_root.join("docs")).ok();
    let in_allowed = allowed_storage
        .as_ref()
        .is_some_and(|root| canon_file.starts_with(root))
        || allowed_docs
            .as_ref()
            .is_some_and(|root| canon_file.starts_with(root));
    if !in_allowed {
        return Err(
            "Security boundary: `inspect_media` can only inspect files inside workspace `storage/` or `docs/`."
                .into(),
        );
    }

    let meta = tokio::fs::metadata(&canon_file)
        .await
        .map_err(|e| format!("Metadata error: {e}"))?;
    let head = {
        let raw = tokio::fs::read(&canon_file)
            .await
            .map_err(|e| format!("Read error: {e}"))?;
        raw[..raw.len().min(4096)].to_vec()
    };
    let fname = canon_file
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("media.bin")
        .to_string();
    let (mime_type, media_kind, _) = detect_mime_and_kind(&head, "", &fname);

    let public_url = if canon_file.parent().is_some_and(|p| p.ends_with("artifacts")) {
        cache_bust(&canon_file, "/artifacts", &fname)
    } else if canon_file
        .to_string_lossy()
        .replace('\\', "/")
        .contains("/downloads/")
    {
        cache_bust(
            &canon_file,
            &format!("/downloads/{}", space_id.max(1)),
            &fname,
        )
    } else if canon_file
        .to_string_lossy()
        .replace('\\', "/")
        .contains("/uploads/")
    {
        cache_bust(
            &canon_file,
            &format!("/uploads/{}", space_id.max(1)),
            &fname,
        )
    } else {
        fname.clone()
    };

    Ok(ResolvedLocalMedia {
        local_path: canon_file,
        public_url,
        mime_type,
        media_kind,
        size_bytes: meta.len(),
    })
}

// ==================== Deterministic Pixel, Video Keyframe & Audio Signal Diagnostics ====================

/// Computes physical pixel luminance, highlight blowout %, shadow clipping %, center-vs-border object framing,
/// and dominant RGB hex colors on any image via a fast `64x64` raw RGB24 decode through `ffmpeg` (with header fallback).
pub async fn analyze_image_signal_telemetry(path: &Path) -> Value {
    let raw_bytes = tokio::fs::read(path).await.unwrap_or_default();
    let dims = parse_image_dimensions(&raw_bytes);

    let rgb_probe = tokio::time::timeout(
        Duration::from_secs(5),
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-i",
            ])
            .arg(path)
            .args([
                "-vf",
                "scale=64:64:flags=area",
                "-frames:v",
                "1",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "pipe:1",
            ])
            .output(),
    )
    .await
    .ok()
    .and_then(|r| r.ok())
    .filter(|o| o.status.success() && o.stdout.len() >= 64 * 64 * 3);

    let Some(out) = rgb_probe else {
        return json!({
            "dimensions": dims.map(|(w, h)| json!({ "width": w, "height": h })),
            "file_bytes": raw_bytes.len(),
        });
    };

    let buf = &out.stdout[..64 * 64 * 3];
    let n_px = 64 * 64;
    let mut sum_lum = 0.0f64;
    let mut sum_lum_sq = 0.0f64;
    let mut blowout = 0usize;
    let mut shadow_clip = 0usize;
    let mut center_lum_sum = 0.0f64;
    let mut center_cnt = 0usize;
    let mut border_lum_sum = 0.0f64;
    let mut border_cnt = 0usize;
    let mut buckets: BTreeMap<(u8, u8, u8), usize> = BTreeMap::new();

    for y in 0..64usize {
        for x in 0..64usize {
            let idx = (y * 64 + x) * 3;
            let (r, g, b) = (buf[idx], buf[idx + 1], buf[idx + 2]);
            let lum = 0.2126 * (r as f64) + 0.7152 * (g as f64) + 0.0722 * (b as f64);
            sum_lum += lum;
            sum_lum_sq += lum * lum;
            if r >= 248 && g >= 248 && b >= 248 {
                blowout += 1;
            }
            if r <= 8 && g <= 8 && b <= 8 {
                shadow_clip += 1;
            }
            if (16..48).contains(&x) && (16..48).contains(&y) {
                center_lum_sum += lum;
                center_cnt += 1;
            } else if !(8..56).contains(&x) || !(8..56).contains(&y) {
                border_lum_sum += lum;
                border_cnt += 1;
            }
            let q = ((r / 32) * 32 + 16, (g / 32) * 32 + 16, (b / 32) * 32 + 16);
            *buckets.entry(q).or_insert(0) += 1;
        }
    }

    let mean_lum = sum_lum / (n_px as f64);
    let variance = (sum_lum_sq / (n_px as f64) - mean_lum * mean_lum).max(0.0);
    let contrast_std = variance.sqrt();
    let highlight_clip_pct = (blowout as f64) * 100.0 / (n_px as f64);
    let shadow_clip_pct = (shadow_clip as f64) * 100.0 / (n_px as f64);
    let center_mean = center_lum_sum / (center_cnt.max(1) as f64);
    let border_mean = border_lum_sum / (border_cnt.max(1) as f64);

    let exposure_verdict = if highlight_clip_pct > 38.0 || mean_lum > 228.0 {
        "overexposed_or_white_blowout"
    } else if shadow_clip_pct > 65.0 || mean_lum < 18.0 {
        "underexposed_too_dark"
    } else {
        "balanced_exposure"
    };

    let mut sorted_colors: Vec<((u8, u8, u8), usize)> = buckets.into_iter().collect();
    sorted_colors.sort_by(|a, b| b.1.cmp(&a.1));
    let dominant_hex: Vec<String> = sorted_colors
        .into_iter()
        .take(5)
        .map(|((r, g, b), _)| format!("#{r:02x}{g:02x}{b:02x}"))
        .collect();

    json!({
        "dimensions": dims.map(|(w, h)| json!({ "width": w, "height": h })),
        "file_bytes": raw_bytes.len(),
        "mean_luminance_0_255": (mean_lum * 10.0).round() / 10.0,
        "contrast_std": (contrast_std * 10.0).round() / 10.0,
        "highlight_clipping_pct": (highlight_clip_pct * 100.0).round() / 100.0,
        "shadow_clipping_pct": (shadow_clip_pct * 100.0).round() / 100.0,
        "center_mean_luminance": (center_mean * 10.0).round() / 10.0,
        "border_mean_luminance": (border_mean * 10.0).round() / 10.0,
        "exposure_verdict": exposure_verdict,
        "dominant_palette_hex": dominant_hex,
    })
}

/// Extracts a `3x2` 6-frame timestamped keyframe storyboard PNG from any video file using `ffmpeg`.
pub async fn extract_video_keyframe_sheet(
    video_path: &Path,
    artifacts_dir: &Path,
    space_id: i64,
    duration_sec: f64,
) -> Option<(PathBuf, String)> {
    let out_name = format!(
        "space_{}_video_inspect_sheet.png",
        space_id.max(1)
    );
    let out_path = artifacts_dir.join(&out_name);
    let fps_expr = if duration_sec > 0.4 {
        format!("{:.4}", (6.0 / duration_sec).clamp(0.1, 24.0))
    } else {
        "4".to_string()
    };
    let vf = format!("fps={fps_expr},scale=384:-1,tile=3x2:padding=6:margin=6:color=0x111216");
    let status = tokio::time::timeout(
        Duration::from_secs(12),
        Command::new("ffmpeg")
            .args(["-y", "-v", "error", "-i"])
            .arg(video_path)
            .args(["-vf", &vf, "-frames:v", "1"])
            .arg(&out_path)
            .status(),
    )
    .await
    .ok()?
    .ok()?;
    if status.success() && out_path.exists() {
        let url = cache_bust(&out_path, "/artifacts", &out_name);
        Some((out_path, url))
    } else {
        None
    }
}

/// Measures audio loudness (`mean_volume` & `max_volume` dBFS) via `ffmpeg -af volumedetect`
/// and renders a visual waveform + spectrogram PNG (`storage/artifacts/space_{id}_audio_spectrum.png`).
pub async fn analyze_audio_signal_and_spectrogram(
    media_path: &Path,
    artifacts_dir: &Path,
    space_id: i64,
) -> (Value, Option<(PathBuf, String)>) {
    let vol_out = tokio::time::timeout(
        Duration::from_secs(8),
        Command::new("ffmpeg")
            .args(["-i"])
            .arg(media_path)
            .args(["-af", "volumedetect", "-vn", "-sn", "-dn", "-f", "null", "-"])
            .output(),
    )
    .await
    .ok()
    .and_then(|r| r.ok());

    let mut mean_db: Option<f64> = None;
    let mut max_db: Option<f64> = None;
    if let Some(o) = vol_out {
        let stderr = String::from_utf8_lossy(&o.stderr);
        for line in stderr.lines() {
            if let Some((_, rest)) = line.split_once("mean_volume:") {
                mean_db = rest
                    .trim()
                    .trim_end_matches("dB")
                    .trim()
                    .parse::<f64>()
                    .ok();
            } else if let Some((_, rest)) = line.split_once("max_volume:") {
                max_db = rest
                    .trim()
                    .trim_end_matches("dB")
                    .trim()
                    .parse::<f64>()
                    .ok();
            }
        }
    }

    let spec_name = format!("space_{}_audio_spectrum.png", space_id.max(1));
    let spec_path = artifacts_dir.join(&spec_name);
    let spec_ok = tokio::time::timeout(
        Duration::from_secs(10),
        Command::new("ffmpeg")
            .args(["-y", "-v", "error", "-i"])
            .arg(media_path)
            .args([
                "-lavfi",
                "showspectrumpic=s=768x320:legend=1",
                "-frames:v",
                "1",
            ])
            .arg(&spec_path)
            .status(),
    )
    .await
    .ok()
    .and_then(|r| r.ok())
    .is_some_and(|s| s.success() && spec_path.exists());

    let spec_pair = if spec_ok {
        let url = cache_bust(&spec_path, "/artifacts", &spec_name);
        Some((spec_path, url))
    } else {
        None
    };

    let stats = json!({
        "mean_volume_dbfs": mean_db,
        "max_volume_dbfs": max_db,
        "is_silent": max_db.is_some_and(|m| m < -65.0),
        "clipping_risk": max_db.is_some_and(|m| m >= -0.2),
    });
    (stats, spec_pair)
}

/// Transcodes an audio file to compact 16 kHz mono WAV bytes (`<= 8 MB`) for OpenAI `input_audio` endpoints.
async fn transcode_audio_to_compact_wav(media_path: &Path) -> Option<Vec<u8>> {
    let out = tokio::time::timeout(
        Duration::from_secs(10),
        Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(media_path)
            .args(["-t", "60", "-ac", "1", "-ar", "16000", "-f", "wav", "pipe:1"])
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    (out.status.success() && !out.stdout.is_empty()).then_some(out.stdout)
}

// ==================== Native Gemini Multimodal (`inlineData`) & Vault Modality Router ====================

async fn call_gemini_native_multimodal(
    auth: &DecryptedProviderAuth,
    model_id: &str,
    mime_type: &str,
    raw_bytes: &[u8],
    prompt: &str,
) -> Result<String, String> {
    let clean_model = model_id
        .trim()
        .strip_prefix("models/")
        .or_else(|| model_id.trim().strip_prefix("google/"))
        .unwrap_or(model_id.trim());
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{clean_model}:generateContent?key={}",
        urlencoding::encode(auth.access_secret.trim())
    );
    let client = build_resilient_web_client(60)?;
    let b64 = STANDARD.encode(raw_bytes);
    let payload = json!({
        "contents": [{
            "role": "user",
            "parts": [
                {
                    "inline_data": {
                        "mime_type": mime_type,
                        "data": b64,
                    }
                },
                { "text": prompt }
            ]
        }],
        "generationConfig": {
            "temperature": 0.2,
            "maxOutputTokens": 1600
        }
    });
    let resp = client
        .post(&url)
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("Gemini multimodal HTTP error: {e}"))?;
    if !resp.status().is_success() {
        let code = resp.status();
        let txt = resp.text().await.unwrap_or_default();
        return Err(format!("Gemini multimodal HTTP {code}: {}", &txt[..txt.len().min(320)]));
    }
    let val: Value = resp
        .json()
        .await
        .map_err(|e| format!("Gemini JSON parse error: {e}"))?;
    let text = val
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(Value::as_array)
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    if text.trim().is_empty() {
        return Err("Gemini returned empty multimodal analysis".into());
    }
    Ok(text)
}

/// Returns an ordered list of multimodal candidate models `(DecryptedProviderAuth, model_id, effective_tags, delegated)`
/// in the Vault whose modality capability tags include `required_tag` (`"image"`, `"video"`, `"audio"`, or `"pdf"`).
/// Ordering prioritizes the active model (if capable), followed by verified connected Vault providers
/// (`gemini` -> `chatgpt-oauth` / `openai` -> `anthropic` -> `opencode-go` / `openrouter`) so runtime
/// quota or tier restrictions on one provider seamlessly fall over to the next connected multimodal model.
pub fn select_modality_capable_candidates(
    store: &StudioStore,
    active_auth: &DecryptedProviderAuth,
    active_model_id: &str,
    required_tag: &str,
    allow_vault_fallback: bool,
) -> Vec<(DecryptedProviderAuth, String, Vec<String>, bool)> {
    let mut out: Vec<(DecryptedProviderAuth, String, Vec<String>, bool)> = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();

    let active_tags =
        resolve_effective_modality_tags(store, &active_auth.provider_slug, active_model_id);
    if model_supports_modality(&active_tags, required_tag) {
        seen.push((
            active_auth.provider_slug.clone(),
            active_model_id.to_string(),
        ));
        out.push((
            active_auth.clone(),
            active_model_id.to_string(),
            active_tags,
            false,
        ));
    }
    if !allow_vault_fallback {
        return out;
    }

    if let Ok(mut summaries) = store.list_provider_summaries() {
        summaries.sort_by_key(|s| match s.provider_slug.as_str() {
            "antigravity-oauth" | "google-ai-plan" | "gemini" => 0,
            "chatgpt-oauth" | "openai" => 1,
            "anthropic" => 2,
            "opencode-go" | "openrouter" => 3,
            _ => 4,
        });

        // Pass 1: Verified models (`default_model` + `discovered_models`) across connected providers
        for include_unverified_recommended in [false, true] {
            for sum in &summaries {
                if !sum.is_connected {
                    continue;
                }
                let cand_auth = if sum.provider_slug == active_auth.provider_slug {
                    active_auth.clone()
                } else {
                    let Ok(Some(a)) = store.decrypt_provider_full(&sum.provider_slug) else {
                        continue;
                    };
                    a
                };

                let mut models: Vec<String> = Vec::new();
                if !include_unverified_recommended {
                    if !cand_auth.default_model.trim().is_empty() {
                        models.push(cand_auth.default_model.clone());
                    }
                    for dm in &sum.discovered_models {
                        if !models.iter().any(|m| m == dm) {
                            models.push(dm.clone());
                        }
                    }
                } else if sum.discovered_models.is_empty()
                    && let Some(cat) =
                        crate::jcode_providers::find_catalog_entry(&sum.provider_slug)
                {
                    for &rec in cat.recommended_models {
                        if !models.iter().any(|m| m == rec) {
                            models.push(rec.to_string());
                        }
                    }
                }

                for m in models {
                    if seen
                        .iter()
                        .any(|(ps, ms)| ps == &sum.provider_slug && ms == &m)
                    {
                        continue;
                    }
                    let tags = resolve_effective_modality_tags(store, &sum.provider_slug, &m);
                    if model_supports_modality(&tags, required_tag) {
                        seen.push((sum.provider_slug.clone(), m.clone()));
                        out.push((cand_auth.clone(), m, tags, true));
                        break; // Take top matching model per provider per pass for clean failover diversity
                    }
                }
            }
        }
    }
    out
}

/// Finds the primary `(DecryptedProviderAuth, model_id, effective_tags, delegated)` in the Vault
/// whose modality capability tags include `required_tag` (`"image"`, `"video"`, or `"audio"`).
pub fn select_modality_capable_model(
    store: &StudioStore,
    active_auth: &DecryptedProviderAuth,
    active_model_id: &str,
    required_tag: &str,
    allow_vault_fallback: bool,
) -> Option<(DecryptedProviderAuth, String, Vec<String>, bool)> {
    select_modality_capable_candidates(
        store,
        active_auth,
        active_model_id,
        required_tag,
        allow_vault_fallback,
    )
    .into_iter()
    .next()
}

/// Executes full multimodal media inspection (`image`, `video`, or `audio`) governed by Model Modality Tags!
pub async fn inspect_workspace_media(
    workspace_root: &Path,
    vendor_bob_dir: &Path,
    artifacts_dir: &Path,
    store: &Arc<StudioStore>,
    space_id: i64,
    active_auth: &DecryptedProviderAuth,
    active_model_id: &str,
    source: &str,
    question: Option<&str>,
    allow_vault_fallback: bool,
) -> Result<Value, String> {
    let t0 = Instant::now();
    let media = resolve_media_source_to_local_file(
        workspace_root,
        vendor_bob_dir,
        store,
        space_id,
        source,
    )
    .await?;

    let required_tag = match media.media_kind.as_str() {
        "image" => "image",
        "video" => "video",
        "audio" => "audio",
        "document" if media.mime_type == "application/pdf" => "pdf",
        other => {
            return Err(format!(
                "File '{}' has media_kind='{other}' (mime='{}'), which is not an image/video/audio/pdf media file.",
                media.local_path.display(),
                media.mime_type
            ));
        }
    };

    let active_tags =
        resolve_effective_modality_tags(store, &active_auth.provider_slug, active_model_id);
    let user_q = question
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(match required_tag {
            "image" => "Inspect this image/render thoroughly: describe geometry proportions, materials, lighting/exposure quality, framing, and any visual defects or improvements needed.",
            "video" => "Inspect this video animation: evaluate motion continuity, camera trajectory, object deformations/collisions, lighting consistency, and audio sync if present.",
            "audio" => "Analyze this audio clip: describe speech/music/sound-effects content, rhythm/timing, loudness balance, clarity, and any clipping or noise.",
            _ => "Analyze this document and summarize the key technical details.",
        });

    // 1. Always compute deterministic physical/signal diagnostics first!
    let mut signal_telemetry = json!({});
    let mut derived_visual_path: Option<PathBuf> = None;
    let mut derived_visual_url: Option<String> = None;

    match required_tag {
        "image" => {
            signal_telemetry = analyze_image_signal_telemetry(&media.local_path).await;
        }
        "video" => {
            let probe = probe_media_with_ffprobe(&media.local_path)
                .await
                .unwrap_or_else(|| json!({}));
            let dur = probe
                .get("duration_sec")
                .and_then(Value::as_f64)
                .unwrap_or(2.0);
            let sheet =
                extract_video_keyframe_sheet(&media.local_path, artifacts_dir, space_id, dur).await;
            let has_audio = probe
                .get("streams")
                .and_then(Value::as_array)
                .is_some_and(|arr| arr.iter().any(|s| s.get("type") == Some(&json!("audio"))));
            let audio_stats = if has_audio {
                let (st, _) =
                    analyze_audio_signal_and_spectrogram(&media.local_path, artifacts_dir, space_id)
                        .await;
                Some(st)
            } else {
                None
            };
            if let Some((sp, su)) = sheet {
                derived_visual_path = Some(sp);
                derived_visual_url = Some(su.clone());
                signal_telemetry = json!({
                    "ffprobe": probe,
                    "extracted_keyframe_sheet_url": su,
                    "audio_track_loudness": audio_stats,
                });
            } else {
                signal_telemetry = json!({
                    "ffprobe": probe,
                    "audio_track_loudness": audio_stats,
                });
            }
        }
        "audio" => {
            let probe = probe_media_with_ffprobe(&media.local_path)
                .await
                .unwrap_or_else(|| json!({}));
            let (vol_stats, spec_opt) =
                analyze_audio_signal_and_spectrogram(&media.local_path, artifacts_dir, space_id)
                    .await;
            if let Some((sp, su)) = spec_opt {
                derived_visual_path = Some(sp);
                derived_visual_url = Some(su.clone());
            }
            signal_telemetry = json!({
                "ffprobe": probe,
                "loudness": vol_stats,
                "spectrogram_url": derived_visual_url,
            });
        }
        _ => {}
    }

    // 2. Select modality-tagged LLM inspector candidates (active model if tagged, plus connected Vault multimodal models)
    let candidates = select_modality_capable_candidates(
        store,
        active_auth,
        active_model_id,
        required_tag,
        allow_vault_fallback,
    );

    let Some(first_cand) = candidates.first().cloned() else {
        return Ok(json!({
            "ok": true,
            "media_url": media.public_url,
            "media_kind": media.media_kind,
            "mime_type": media.mime_type,
            "size_bytes": media.size_bytes,
            "required_modality_tag": required_tag,
            "active_model": format!("{}/{}", active_auth.provider_slug, active_model_id),
            "active_model_tags": active_tags,
            "modality_tag_matched": false,
            "llm_analysis_executed": false,
            "signal_telemetry": signal_telemetry,
            "note": format!(
                "Active model `{}/{}` has modality tags {:?} (missing `{required_tag}`), and no connected Vault model carries the `{required_tag}` tag. Connect Google Gemini / GPT Omni (or enable the `{required_tag}` tag in Model Settings) for LLM {required_tag} analysis; deterministic signal telemetry is provided above.",
                active_auth.provider_slug, active_model_id, active_tags
            ),
            "elapsed_ms": t0.elapsed().as_millis() as u64,
        }));
    };

    if first_cand.0.access_secret.starts_with("fake_") {
        return Ok(json!({
            "ok": true,
            "media_url": media.public_url,
            "media_kind": media.media_kind,
            "required_modality_tag": required_tag,
            "inspector_model": format!("{}/{}", first_cand.0.provider_slug, first_cand.1),
            "inspector_tags": first_cand.2,
            "delegated_from_active_model": first_cand.3,
            "modality_tag_matched": true,
            "llm_analysis_executed": false,
            "signal_telemetry": signal_telemetry,
            "analysis": "Unit-test fake credential active; deterministic media signal telemetry verified.",
        }));
    }

    // 3. Execute multimodal LLM analysis across up to 3 prioritized Vault candidates for automatic failover!
    let mut llm_analysis: Result<String, String> = Err("Not executed".into());
    let mut chosen = first_cand;
    let prompt_with_telemetry = format!(
        "Multimodal Media Inspection Request ({required_tag}).\nQuestion / Goal: {user_q}\n\nDeterministic Signal Telemetry:\n{}\n\nProvide a precise, actionable visual/media critique.",
        serde_json::to_string_pretty(&signal_telemetry).unwrap_or_default()
    );

    for (cand_auth, cand_model, cand_tags, cand_delegated) in candidates.into_iter().take(3) {
        chosen = (
            cand_auth.clone(),
            cand_model.clone(),
            cand_tags,
            cand_delegated,
        );
        let mut attempt_res: Result<String, String> = Err("Not executed".into());
        let is_native_gemini_apikey = cand_auth.provider_slug.eq_ignore_ascii_case("gemini")
            && cand_auth.auth_kind == "api_key";
        let is_native_google_oauth = matches!(
            cand_auth.provider_slug.as_str(),
            "antigravity-oauth" | "google-ai-plan"
        ) || matches!(
            cand_auth.auth_kind.as_str(),
            "antigravity_oauth" | "google_ai_plan_oauth"
        );

        if is_native_gemini_apikey && media.size_bytes <= 20 * 1024 * 1024 {
            if let Ok(raw_bytes) = tokio::fs::read(&media.local_path).await {
                attempt_res = call_gemini_native_multimodal(
                    &cand_auth,
                    &cand_model,
                    &media.mime_type,
                    &raw_bytes,
                    &prompt_with_telemetry,
                )
                .await;
            }
        } else if is_native_google_oauth && media.size_bytes <= 20 * 1024 * 1024 {
            if let Ok(raw_bytes) = tokio::fs::read(&media.local_path).await {
                let resp = ai::agent(
                    "You are OmniRattle's Multimodal Media Analyst. Examine images, videos, audio, and documents thoroughly and provide actionable engineering feedback.",
                )
                .model(cand_model.as_str())
                .provider(build_provider_target(
                    store.clone(),
                    &cand_auth,
                    &cand_model,
                ))
                .prompt(&prompt_with_telemetry)
                .attach(
                    Attachment::from_bytes(raw_bytes, media.mime_type.as_str())
                        .name("inspect_media"),
                )
                .await;
                attempt_res = resp.map(|r| r.output).map_err(|e| {
                    format!(
                        "Google OAuth multimodal call failed ({}/{cand_model}): {e}",
                        cand_auth.provider_slug
                    )
                });
            }
        }

        if attempt_res.is_err() {
            match required_tag {
                "image" => {
                    let img_bytes = tokio::fs::read(&media.local_path)
                        .await
                        .map_err(|e| format!("Failed reading image: {e}"))?;
                    let resp = ai::agent(
                        "You are OmniRattle's Multimodal Render & Image Analyst. Examine lighting, PBR material fidelity, proportions, framing, and details accurately.",
                    )
                    .model(cand_model.as_str())
                    .provider(build_provider_target(
                        store.clone(),
                        &cand_auth,
                        &cand_model,
                    ))
                    .prompt(&prompt_with_telemetry)
                    .attach(Attachment::from_bytes(img_bytes, media.mime_type.as_str()).name("inspect_image"))
                    .await;
                    attempt_res = resp
                        .map(|r| r.output)
                        .map_err(|e| format!("Vision LLM call failed ({}/{cand_model}): {e}", cand_auth.provider_slug));
                }
                "video" => {
                    let Some(ref sheet_path) = derived_visual_path else {
                        return Err("Video keyframe extraction failed (ensure `ffmpeg` is installed or connect native Google Gemini API for raw MP4 upload)".into());
                    };
                    let sheet_bytes = tokio::fs::read(sheet_path)
                        .await
                        .map_err(|e| format!("Failed reading video keyframe sheet: {e}"))?;
                    let video_prompt = format!(
                        "{prompt_with_telemetry}\n\nNote: Attached is the 3x2 chronological keyframe storyboard extracted across the video duration (left-to-right, top-to-bottom)."
                    );
                    let resp = ai::agent(
                        "You are OmniRattle's Multimodal Video & Animation Analyst. Critique motion arcs, camera framing across keyframes, object continuity, lighting, and audio levels.",
                    )
                    .model(cand_model.as_str())
                    .provider(build_provider_target(
                        store.clone(),
                        &cand_auth,
                        &cand_model,
                    ))
                    .prompt(video_prompt)
                    .attach(Attachment::from_bytes(sheet_bytes, "image/png").name("video_keyframes_3x2.png"))
                    .await;
                    attempt_res = resp
                        .map(|r| r.output)
                        .map_err(|e| format!("Video storyboard LLM call failed ({}/{cand_model}): {e}", cand_auth.provider_slug));
                }
                "audio" => {
                    if let Some(wav_bytes) = transcode_audio_to_compact_wav(&media.local_path).await {
                        let resp = ai::agent(
                            "You are OmniRattle's Multimodal Audio Analyst. Analyze spoken content, sound effects, music, timing, loudness, and audio quality.",
                        )
                        .model(cand_model.as_str())
                        .provider(build_provider_target(
                            store.clone(),
                            &cand_auth,
                            &cand_model,
                        ))
                        .prompt(&prompt_with_telemetry)
                        .attach(Attachment::from_bytes(wav_bytes, "audio/wav").name("inspect_audio.wav"))
                        .await;
                        if let Ok(r) = resp {
                            attempt_res = Ok(r.output);
                        }
                    }
                    if attempt_res.is_err()
                        && let Some(ref spec_p) = derived_visual_path
                        && let Ok(spec_bytes) = tokio::fs::read(spec_p).await
                    {
                        let resp = ai::agent(
                            "You are OmniRattle's Audio Signal & Spectrogram Analyst. Interpret the frequency spectrogram and volumedetect telemetry.",
                        )
                        .model(cand_model.as_str())
                        .provider(build_provider_target(
                            store.clone(),
                            &cand_auth,
                            &cand_model,
                        ))
                        .prompt(format!(
                            "{prompt_with_telemetry}\n\nAttached is the rendered frequency-time spectrogram PNG."
                        ))
                        .attach(Attachment::from_bytes(spec_bytes, "image/png").name("audio_spectrogram.png"))
                        .await;
                        attempt_res = resp
                            .map(|r| r.output)
                            .map_err(|e| format!("Audio LLM call failed ({}/{cand_model}): {e}", cand_auth.provider_slug));
                    }
                }
                _ => {}
            }
        }

        llm_analysis = attempt_res;
        if llm_analysis.is_ok() {
            break;
        }
    }

    let (inspector_auth, inspector_model, inspector_tags, was_delegated) = chosen;

    match llm_analysis {
        Ok(analysis_text) => Ok(json!({
            "ok": true,
            "media_url": media.public_url,
            "derived_sheet_or_spectrum_url": derived_visual_url,
            "media_kind": media.media_kind,
            "mime_type": media.mime_type,
            "size_bytes": media.size_bytes,
            "required_modality_tag": required_tag,
            "active_model": format!("{}/{}", active_auth.provider_slug, active_model_id),
            "active_model_tags": active_tags,
            "inspector_model": format!("{}/{}", inspector_auth.provider_slug, inspector_model),
            "inspector_tags": inspector_tags,
            "delegated_from_active_model": was_delegated,
            "modality_tag_matched": true,
            "llm_analysis_executed": true,
            "signal_telemetry": signal_telemetry,
            "analysis": analysis_text,
            "elapsed_ms": t0.elapsed().as_millis() as u64,
        })),
        Err(err) => Ok(json!({
            "ok": true,
            "media_url": media.public_url,
            "derived_sheet_or_spectrum_url": derived_visual_url,
            "media_kind": media.media_kind,
            "mime_type": media.mime_type,
            "size_bytes": media.size_bytes,
            "required_modality_tag": required_tag,
            "active_model": format!("{}/{}", active_auth.provider_slug, active_model_id),
            "active_model_tags": active_tags,
            "inspector_model": format!("{}/{}", inspector_auth.provider_slug, inspector_model),
            "inspector_tags": inspector_tags,
            "delegated_from_active_model": was_delegated,
            "modality_tag_matched": true,
            "llm_analysis_executed": false,
            "llm_error": err,
            "signal_telemetry": signal_telemetry,
            "elapsed_ms": t0.elapsed().as_millis() as u64,
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modality_tag_inference_matches_model_families() {
        assert_eq!(
            infer_builtin_modality_tags("gemini", "gemini-3.1-pro"),
            vec!["text", "image", "video", "audio", "pdf"]
        );
        assert_eq!(
            infer_builtin_modality_tags("chatgpt-oauth", "gpt-6.3-astra"),
            vec!["text", "image", "video"]
        );
        assert_eq!(
            infer_builtin_modality_tags("opencode-go", "deepseek-v4.1-flash"),
            vec!["text"]
        );
        assert_eq!(
            infer_builtin_modality_tags("opencode-go", "kimi-k2.5"),
            vec!["text", "image", "video"]
        );
        assert_eq!(
            infer_builtin_modality_tags("openai", "gpt-4o-audio-preview"),
            vec!["text", "image", "audio"]
        );
    }
}
