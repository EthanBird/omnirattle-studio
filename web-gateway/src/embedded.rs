//! Self-Contained Single-Binary Frontend Asset Server & First-Boot Embedded Runtime Extractor.
//!
//! Embeds the compiled `frontend/dist` React + Three.js Web Studio AND the platform-native
//! `bndrwe/bob` (CPU + GPU), `fastcolab`, and `colab_gpu_dispatcher.py` assets directly inside
//! `omnirattle-studio(.exe)` so users can download and double-click a SINGLE executable file!

use std::fs;
use std::path::{Path, PathBuf};

include!(concat!(env!("OUT_DIR"), "/embedded_assets.rs"));

pub fn has_embedded_frontend() -> bool {
    !EMBEDDED_FRONTEND_FILES.is_empty()
}

/// Resolves an embedded frontend asset or SPA client-side route (`index.html` fallback) from RAM.
pub fn lookup_embedded_frontend(uri_path: &str) -> Option<(&'static str, &'static [u8], &'static str)> {
    if EMBEDDED_FRONTEND_FILES.is_empty() {
        return None;
    }
    let clean = uri_path.trim_start_matches('/');
    let target = if clean.is_empty() { "index.html" } else { clean };

    if let Some((_, mime, bytes)) = EMBEDDED_FRONTEND_FILES
        .iter()
        .find(|(rel, _, _)| *rel == target)
    {
        let cache = if target.starts_with("assets/") {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        return Some((*mime, *bytes, cache));
    }

    // SPA client-side fallback for non-API / non-artifact extensionless paths
    if !target.starts_with("api/")
        && !target.starts_with("artifacts/")
        && !target.starts_with("downloads/")
        && !target.starts_with("uploads/")
        && !target.contains('.')
    {
        if let Some((_, mime, bytes)) = EMBEDDED_FRONTEND_FILES
            .iter()
            .find(|(rel, _, _)| *rel == "index.html")
        {
            return Some((*mime, *bytes, "no-cache"));
        }
    }

    None
}

/// Transparently unpacks embedded `bob`, `fastcolab`, and `colab_gpu_dispatcher.py` into
/// `<storage_dir>/.runtime` on first launch when running as a standalone single binary!
pub fn ensure_embedded_runtime_extracted(storage_dir: &Path) -> Result<PathBuf, String> {
    let runtime_dir = storage_dir.join(".runtime");
    fs::create_dir_all(&runtime_dir)
        .map_err(|e| format!("Failed creating embedded runtime dir: {e}"))?;

    for (name, is_exec, bytes) in EMBEDDED_RUNTIME_FILES {
        let dest = runtime_dir.join(name);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating parent dir for '{name}': {e}"))?;
        }
        let already_matches = fs::metadata(&dest)
            .map(|m| m.is_file() && m.len() == bytes.len() as u64)
            .unwrap_or(false);

        if !already_matches {
            fs::write(&dest, bytes)
                .map_err(|e| format!("Failed unpacking embedded runtime '{name}': {e}"))?;
        }

        #[cfg(unix)]
        if *is_exec {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = fs::metadata(&dest) {
                let mut perms = meta.permissions();
                if perms.mode() & 0o111 == 0 {
                    perms.set_mode(0o755);
                    let _ = fs::set_permissions(&dest, perms);
                }
            }
        }
        #[cfg(not(unix))]
        let _ = is_exec;
    }

    Ok(runtime_dir)
}
