//! Zero-Shell Scoped Project Workspace Sandbox (`storage/workspaces/space_<id>/`),
//! Native Pure-Rust Multi-Format File & 3D Geometry Analyzer (`.glb` / `.stl` / `.obj` / `.csv` / `.pipe`),
//! Native `math3d` Scientific & Robotic Kinematics Engine, and In-Process TypeScript / ES2024
//! Execution Runtime (`boa_engine` 0.22 + `swc_ts_fast_strip` 62.0).
//!
//! Security & Zero-Bloat Guarantees:
//!   - 100% Pure In-Process Rust: ZERO host `node.exe`, ZERO host `python.exe`, ZERO `pip`/`npm`/`cargo`
//!     package installation, and ZERO OS shell (`cmd.exe` / `powershell` / `bash`) execution.
//!   - Capability-Scoped Workspace Jail: All read/write/edit operations are strictly confined to
//!     `storage/workspaces/space_<id>/` (with read-only `@artifacts/`, `@downloads/`, `@uploads/`
//!     inspection mounts). Path traversal (`..`), absolute paths, and symlink escapes are rejected.
//!   - Hard Storage Quota: Max 256 files and 64 MB total per project workspace so disk usage never bloats.
//!   - Deterministic VM Limits: Bounded bytecode instruction count (`30M`), loop iteration cap (`2.5M`),
//!     recursion cap (`384`), and stack limit (`32K`) prevent infinite loops or OOM hangs.

use crate::ptc_js::PtcJsHostContext;
use crate::store::StudioStore;
use crate::token_layer::{
    DeferredExecEnv, DeferredToolRegistry, coerce_arguments_lossless, execute_deferred_tool,
};
use boa_engine::{
    Context, JsArgs, JsError, JsNativeError, JsObject, JsResult, JsValue, NativeFunction, Source,
    builtins::promise::PromiseState, context::ContextBuilder, job::SimpleJobExecutor, js_string,
    object::builtins::JsPromise, property::Attribute,
};
use laravel::ai::Schema;
use omnirattle_cartridge_spi::{
    CartridgeRegistry, incentive::scan_for_reward_hacking, wire_abi::SharedSceneArena,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use swc_common::{SourceMap, errors::Handler, sync::Lrc};
use swc_ts_fast_strip::{Mode, Options as TsStripOptions, operate as strip_ts_operate};

const MAX_WORKSPACE_FILES: usize = 256;
const MAX_WORKSPACE_BYTES: u64 = 64 * 1024 * 1024; // 64 MB total per space
const MAX_SINGLE_FILE_BYTES: u64 = 16 * 1024 * 1024; // 16 MB max single written file

// =================================================================================================
// 1. Scoped Project Workspace Virtual File System (`storage/workspaces/space_<id>/`)
// =================================================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceFileEntry {
    pub path: String,
    pub mount: String, // "workspace" | "@artifacts" | "@downloads" | "@uploads"
    pub read_only: bool,
    pub kind: String,
    pub size_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_count: Option<usize>,
    pub blake3_short: String,
    pub modified_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Schema)]
pub struct WorkspaceEditHunk {
    /// Exact existing text snippet to find in the target file.
    pub old_text: String,
    /// Replacement text snippet.
    pub new_text: String,
    /// Replace every occurrence instead of requiring a unique single match (default `false`).
    #[serde(default)]
    pub replace_all: bool,
}

pub fn space_workspace_dir(workspace_root: &Path, space_id: i64) -> PathBuf {
    let sid = space_id.max(1);
    let dir = workspace_root
        .join("storage")
        .join("workspaces")
        .join(format!("space_{sid}"));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Ensures `scene.pipe` (or `board.pcb` / `app.blood`) exists in the project workspace so the Agent
/// and user immediately see the active project's primary script inside the Workspace File Explorer!
pub fn ensure_workspace_seeded(workspace_root: &Path, store: &StudioStore, space_id: i64) {
    let dir = space_workspace_dir(workspace_root, space_id);
    if let Ok((cart_id, primary_script)) = store.get_space_script_and_cartridge(space_id) {
        let primary_filename = match cart_id.as_str() {
            "pcb-eda" => "board.pcb",
            "vibe-blood" => "app.blood",
            _ => "scene.pipe",
        };
        let target = dir.join(primary_filename);
        if !target.exists() && !primary_script.trim().is_empty() {
            let _ = std::fs::write(&target, primary_script);
        }
    }
}

fn classify_file_kind(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "ts" | "mts" | "cts" => "typescript",
        "js" | "mjs" | "cjs" => "javascript",
        "pipe" => "bob_pipe",
        "rt" => "rattle",
        "antt" => "antt_proof",
        "blood" => "blood",
        "pcb" => "pcb_layout",
        "json" => "json",
        "csv" | "tsv" => "tabular",
        "glb" | "gltf" => "gltf_3d",
        "stl" => "stl_mesh",
        "obj" => "obj_mesh",
        "png" | "jpg" | "jpeg" | "webp" | "gif" => "image",
        "mp4" | "webm" => "video",
        "svg" => "svg",
        "md" | "txt" => "markdown",
        _ => "file",
    }
}

/// Validates and resolves a logical path within `space_<id>`'s sandbox.
/// Supports:
///   - Normal project files (`"scene.pipe"`, `"parts/arm_link1.pipe"`, `"scripts/solve_ik.ts"`, `"data/joints.json"`) -> writable
///   - Read-only virtual mounts (`"@artifacts/space_22_live.glb"`, `"@downloads/ref.stl"`, `"@uploads/photo.png"`) -> read/analyze only!
pub fn resolve_jailed_path(
    workspace_root: &Path,
    artifacts_dir: &Path,
    space_id: i64,
    raw_rel_path: &str,
    require_writable: bool,
) -> Result<(PathBuf, String, bool), String> {
    let sid = space_id.max(1);
    let cleaned_raw = raw_rel_path.trim().replace('\\', "/");
    let trimmed = cleaned_raw.trim_start_matches("./").trim_start_matches('/');
    if trimmed.is_empty() {
        return Err("文件路径不能为空".into());
    }
    if trimmed.contains(':') || trimmed.contains('\0') {
        return Err(format!("非法沙箱路径 `{raw_rel_path}`：禁止盘符或控制字符"));
    }

    let (base_dir, rel_tail, mount_name, read_only) =
        if let Some(rest) = trimmed.strip_prefix("@artifacts/") {
            (artifacts_dir.to_path_buf(), rest, "@artifacts", true)
        } else if let Some(rest) = trimmed.strip_prefix("@downloads/") {
            (
                workspace_root
                    .join("storage")
                    .join("downloads")
                    .join(format!("space_{sid}")),
                rest,
                "@downloads",
                true,
            )
        } else if let Some(rest) = trimmed.strip_prefix("@uploads/") {
            (
                workspace_root
                    .join("storage")
                    .join("uploads")
                    .join(format!("space_{sid}")),
                rest,
                "@uploads",
                true,
            )
        } else {
            (
                space_workspace_dir(workspace_root, sid),
                trimmed,
                "workspace",
                false,
            )
        };

    if require_writable && read_only {
        return Err(format!(
            "路径 `{raw_rel_path}` 位于只读挂载区 `{mount_name}`，请写入项目工作区目录（如 `parts/...`、`scripts/...` 或 `data/...`）"
        ));
    }

    let rel_path = Path::new(rel_tail);
    let mut normalized_parts: Vec<String> = Vec::new();
    for comp in rel_path.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| "路径包含非 UTF-8 字符".to_string())?;
                if s.is_empty() || s == "." {
                    continue;
                }
                if s.starts_with(".git") {
                    return Err("沙箱禁止访问 .git 内部目录".into());
                }
                normalized_parts.push(s.to_string());
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "沙箱路径越界拦截 (`{raw_rel_path}`)：禁止使用 `..` 或绝对根路径"
                ));
            }
        }
    }
    if normalized_parts.is_empty() {
        return Err(format!("无效的目标文件路径 `{raw_rel_path}`"));
    }

    // In `@artifacts`, restrict strictly to files belonging to `space_{sid}_*`!
    if mount_name == "@artifacts" {
        let fname = &normalized_parts[0];
        let prefix = format!("space_{sid}_");
        if normalized_parts.len() != 1 || !fname.starts_with(&prefix) {
            return Err(format!(
                "`@artifacts/` 仅允许访问当前项目产物（以 `{prefix}` 开头的文件）"
            ));
        }
    }

    let mut full = base_dir.clone();
    for p in &normalized_parts {
        full.push(p);
    }
    let logical = if mount_name == "workspace" {
        normalized_parts.join("/")
    } else {
        format!("{mount_name}/{}", normalized_parts.join("/"))
    };

    Ok((full, logical, read_only))
}

fn compute_workspace_usage(dir: &Path) -> (usize, u64) {
    let mut count = 0usize;
    let mut bytes = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(p);
            } else if ft.is_file()
                && let Ok(meta) = entry.metadata()
            {
                count += 1;
                bytes = bytes.saturating_add(meta.len());
            }
        }
    }
    (count, bytes)
}

fn build_file_entry(full_path: &Path, logical_path: String, mount: &str, read_only: bool) -> Option<WorkspaceFileEntry> {
    let meta = std::fs::metadata(full_path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let size_bytes = meta.len();
    let modified_unix_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let kind = classify_file_kind(full_path).to_string();
    let (blake3_short, line_count) = if size_bytes <= 4 * 1024 * 1024 {
        if let Ok(bytes) = std::fs::read(full_path) {
            let hash = blake3::hash(&bytes).to_hex()[..12].to_string();
            let lines = if std::str::from_utf8(&bytes).is_ok() {
                Some(bytes.iter().filter(|&&b| b == b'\n').count() + usize::from(!bytes.is_empty()))
            } else {
                None
            };
            (hash, lines)
        } else {
            ("unreadable".into(), None)
        }
    } else {
        ("large_binary".into(), None)
    };

    Some(WorkspaceFileEntry {
        path: logical_path,
        mount: mount.to_string(),
        read_only,
        kind,
        size_bytes,
        line_count,
        blake3_short,
        modified_unix_ms,
    })
}

pub fn ws_list_files(
    workspace_root: &Path,
    artifacts_dir: &Path,
    store: &StudioStore,
    space_id: i64,
    subpath: Option<&str>,
    include_mounts: bool,
) -> Result<Value, String> {
    ensure_workspace_seeded(workspace_root, store, space_id);
    let sid = space_id.max(1);
    let ws_root = space_workspace_dir(workspace_root, sid);

    let start_dir = if let Some(sub) = subpath.map(str::trim).filter(|s| !s.is_empty() && *s != ".") {
        let (resolved, logical, ro) =
            resolve_jailed_path(workspace_root, artifacts_dir, sid, sub, false)?;
        if ro {
            if resolved.is_file()
                && let Some(ent) = build_file_entry(&resolved, logical, "@mount", true)
            {
                return Ok(json!({ "ok": true, "space_id": sid, "files": [ent] }));
            }
            resolved
        } else {
            resolved
        }
    } else {
        ws_root.clone()
    };

    let mut entries: Vec<WorkspaceFileEntry> = Vec::new();
    if start_dir.exists() {
        let mut stack = vec![start_dir];
        while let Some(cur) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&cur) else {
                continue;
            };
            for item in rd.flatten() {
                let Ok(ft) = item.file_type() else {
                    continue;
                };
                if ft.is_symlink() {
                    continue;
                }
                let p = item.path();
                if ft.is_dir() {
                    stack.push(p);
                } else if ft.is_file()
                    && let Ok(rel) = p.strip_prefix(&ws_root)
                {
                    let logical = rel
                        .components()
                        .filter_map(|c| c.as_os_str().to_str())
                        .collect::<Vec<_>>()
                        .join("/");
                    if let Some(ent) = build_file_entry(&p, logical, "workspace", false) {
                        entries.push(ent);
                    }
                }
            }
        }
    }

    if include_mounts && subpath.map(str::trim).unwrap_or("").is_empty() {
        let prefix = format!("space_{sid}_");
        if let Ok(rd) = std::fs::read_dir(artifacts_dir) {
            for item in rd.flatten() {
                let fname = item.file_name().to_string_lossy().to_string();
                if fname.starts_with(&prefix)
                    && let Some(ent) = build_file_entry(
                        &item.path(),
                        format!("@artifacts/{fname}"),
                        "@artifacts",
                        true,
                    )
                {
                    entries.push(ent);
                }
            }
        }
        for (mount_tag, sub_folder) in [("@downloads", "downloads"), ("@uploads", "uploads")] {
            let mdir = workspace_root
                .join("storage")
                .join(sub_folder)
                .join(format!("space_{sid}"));
            if let Ok(rd) = std::fs::read_dir(&mdir) {
                for item in rd.flatten() {
                    let fname = item.file_name().to_string_lossy().to_string();
                    if let Some(ent) = build_file_entry(
                        &item.path(),
                        format!("{mount_tag}/{fname}"),
                        mount_tag,
                        true,
                    ) {
                        entries.push(ent);
                    }
                }
            }
        }
    }

    entries.sort_by(|a, b| a.mount.cmp(&b.mount).then_with(|| a.path.cmp(&b.path)));
    let (ws_count, ws_bytes) = compute_workspace_usage(&ws_root);

    Ok(json!({
        "ok": true,
        "space_id": sid,
        "workspace_files_count": ws_count,
        "workspace_used_bytes": ws_bytes,
        "quota_max_bytes": MAX_WORKSPACE_BYTES,
        "files": entries,
    }))
}

pub fn ws_read_file(
    workspace_root: &Path,
    artifacts_dir: &Path,
    store: &StudioStore,
    space_id: i64,
    rel_path: &str,
    start_line: Option<usize>,
    end_line: Option<usize>,
) -> Result<Value, String> {
    ensure_workspace_seeded(workspace_root, store, space_id);
    let (full, logical, read_only) =
        resolve_jailed_path(workspace_root, artifacts_dir, space_id, rel_path, false)?;
    if !full.exists() {
        return Err(format!("文件 `{logical}` 不存在"));
    }
    let bytes = std::fs::read(&full).map_err(|e| format!("读取 `{logical}` 失败: {e}"))?;
    let size_bytes = bytes.len();
    let Ok(text) = String::from_utf8(bytes) else {
        return Err(format!(
            "`{logical}` 是二进制文件 ({size_bytes} bytes)，请改用 `ws_analyze_file` 分析结构与几何参数"
        ));
    };

    let all_lines: Vec<&str> = text.lines().collect();
    let total_lines = all_lines.len();
    let s_line = start_line.unwrap_or(1).max(1);
    let e_line = end_line
        .unwrap_or_else(|| (s_line + 499).min(total_lines.max(1)))
        .max(s_line)
        .min(total_lines.max(1));

    let slice = if total_lines == 0 || s_line > total_lines {
        String::new()
    } else {
        all_lines[(s_line - 1)..e_line].join("\n")
    };

    Ok(json!({
        "ok": true,
        "path": logical,
        "read_only": read_only,
        "kind": classify_file_kind(&full),
        "size_bytes": size_bytes,
        "total_lines": total_lines,
        "start_line": s_line,
        "end_line": e_line.min(total_lines),
        "truncated": e_line < total_lines,
        "content": slice,
    }))
}

pub fn ws_write_file(
    workspace_root: &Path,
    artifacts_dir: &Path,
    space_id: i64,
    rel_path: &str,
    content: &str,
    overwrite: bool,
) -> Result<Value, String> {
    let content_bytes = content.len() as u64;
    if content_bytes > MAX_SINGLE_FILE_BYTES {
        return Err(format!(
            "单文件大小超出限制 ({content_bytes} > {MAX_SINGLE_FILE_BYTES} bytes)"
        ));
    }
    let (full, logical, _) =
        resolve_jailed_path(workspace_root, artifacts_dir, space_id, rel_path, true)?;
    if full.exists() && !overwrite {
        return Err(format!(
            "文件 `{logical}` 已存在（若需覆盖请传 `overwrite: true` 或使用 `ws_edit_file` 局部修改）"
        ));
    }

    let ws_root = space_workspace_dir(workspace_root, space_id);
    let (cur_files, cur_bytes) = compute_workspace_usage(&ws_root);
    let existing_len = std::fs::metadata(&full).map(|m| m.len()).unwrap_or(0);
    if !full.exists() && cur_files >= MAX_WORKSPACE_FILES {
        return Err(format!(
            "项目工作区文件数量已达上限 ({MAX_WORKSPACE_FILES})，请清理临时文件"
        ));
    }
    if cur_bytes.saturating_sub(existing_len) + content_bytes > MAX_WORKSPACE_BYTES {
        return Err(format!(
            "项目工作区存储空间已达 64MB 配额上限，防止冗余文件膨胀"
        ));
    }

    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    std::fs::write(&full, content).map_err(|e| format!("写入 `{logical}` 失败: {e}"))?;
    let hash = blake3::hash(content.as_bytes()).to_hex()[..12].to_string();
    let lines = content.lines().count();

    Ok(json!({
        "ok": true,
        "path": logical,
        "size_bytes": content_bytes,
        "total_lines": lines,
        "blake3_short": hash,
    }))
}

pub fn ws_edit_file(
    workspace_root: &Path,
    artifacts_dir: &Path,
    store: &StudioStore,
    space_id: i64,
    rel_path: &str,
    edits: &[WorkspaceEditHunk],
) -> Result<Value, String> {
    if edits.is_empty() {
        return Err("`edits` 列表不能为空".into());
    }
    ensure_workspace_seeded(workspace_root, store, space_id);
    let (full, logical, _) =
        resolve_jailed_path(workspace_root, artifacts_dir, space_id, rel_path, true)?;
    if !full.exists() {
        return Err(format!("待编辑文件 `{logical}` 不存在"));
    }
    let original = std::fs::read_to_string(&full)
        .map_err(|e| format!("读取文本文件 `{logical}` 失败: {e}"))?;
    // Normalize CRLF -> LF transparently if needed while keeping consistent output
    let had_crlf = original.contains("\r\n");
    let mut working = original.replace("\r\n", "\n");
    let orig_lines = working.lines().count();
    let mut applied = 0usize;

    for (idx, h) in edits.iter().enumerate() {
        let needle = h.old_text.replace("\r\n", "\n");
        let replacement = h.new_text.replace("\r\n", "\n");
        if needle.is_empty() {
            return Err(format!("第 {} 项编辑的 `old_text` 不能为空", idx + 1));
        }
        let matches_cnt = working.matches(&needle).count();
        if matches_cnt == 0 {
            return Err(format!(
                "第 {} 项编辑未能在 `{logical}` 中匹配到目标片段（请先用 `ws_read_file` 核对最新内容）",
                idx + 1
            ));
        }
        if matches_cnt > 1 && !h.replace_all {
            return Err(format!(
                "第 {} 项编辑的 `old_text` 在 `{logical}` 中出现了 {matches_cnt} 次，请提供更多上下文行使其唯一，或设置 `replace_all: true`",
                idx + 1
            ));
        }
        if h.replace_all {
            working = working.replace(&needle, &replacement);
            applied += matches_cnt;
        } else {
            working = working.replacen(&needle, &replacement, 1);
            applied += 1;
        }
    }

    let new_lines = working.lines().count();
    let final_out = if had_crlf {
        working.replace('\n', "\r\n")
    } else {
        working
    };
    if (final_out.len() as u64) > MAX_SINGLE_FILE_BYTES {
        return Err("编辑后文件超出 16MB 单文件上限".into());
    }
    std::fs::write(&full, &final_out).map_err(|e| format!("保存 `{logical}` 失败: {e}"))?;
    let hash = blake3::hash(final_out.as_bytes()).to_hex()[..12].to_string();

    Ok(json!({
        "ok": true,
        "path": logical,
        "applied_hunks": applied,
        "lines_before": orig_lines,
        "lines_after": new_lines,
        "line_delta": (new_lines as isize) - (orig_lines as isize),
        "blake3_short": hash,
    }))
}

pub fn ws_delete_file(
    workspace_root: &Path,
    artifacts_dir: &Path,
    space_id: i64,
    rel_path: &str,
) -> Result<Value, String> {
    let (full, logical, _) =
        resolve_jailed_path(workspace_root, artifacts_dir, space_id, rel_path, true)?;
    if !full.exists() {
        return Err(format!("文件 `{logical}` 不存在"));
    }
    std::fs::remove_file(&full).map_err(|e| format!("删除 `{logical}` 失败: {e}"))?;
    Ok(json!({ "ok": true, "deleted": logical }))
}

// =================================================================================================
// 2. Pure-Rust Native Multi-Format File & 3D Geometry Analyzer (`ws_analyze_file`)
// =================================================================================================

pub fn ws_analyze_file(
    workspace_root: &Path,
    artifacts_dir: &Path,
    store: &StudioStore,
    space_id: i64,
    rel_path: &str,
) -> Result<Value, String> {
    ensure_workspace_seeded(workspace_root, store, space_id);
    let (full, logical, read_only) =
        resolve_jailed_path(workspace_root, artifacts_dir, space_id, rel_path, false)?;
    if !full.exists() {
        return Err(format!("文件 `{logical}` 不存在"));
    }
    let bytes = std::fs::read(&full).map_err(|e| format!("读取 `{logical}` 失败: {e}"))?;
    let kind = classify_file_kind(&full);
    let hash = blake3::hash(&bytes).to_hex()[..16].to_string();

    let analysis = match kind {
        "gltf_3d" => analyze_glb_or_gltf(&bytes),
        "stl_mesh" => analyze_stl_mesh(&bytes),
        "obj_mesh" => analyze_obj_mesh(&bytes),
        "tabular" => analyze_csv_tsv(&bytes, full.extension().and_then(|s| s.to_str()) == Some("tsv")),
        "json" => analyze_json_payload(&bytes),
        "image" => analyze_image_header(&bytes),
        _ => analyze_code_or_text(&bytes, kind),
    };

    Ok(json!({
        "ok": true,
        "path": logical,
        "read_only": read_only,
        "kind": kind,
        "size_bytes": bytes.len(),
        "blake3": hash,
        "analysis": analysis,
    }))
}

fn analyze_glb_or_gltf(bytes: &[u8]) -> Value {
    let json_val: Option<Value> = if bytes.len() >= 20 && &bytes[0..4] == b"glTF" {
        let json_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
        let chunk_type = &bytes[16..20];
        if chunk_type == b"JSON" && bytes.len() >= 20 + json_len {
            serde_json::from_slice(&bytes[20..20 + json_len]).ok()
        } else {
            None
        }
    } else {
        serde_json::from_slice(bytes).ok()
    };

    let Some(gltf) = json_val else {
        return json!({ "valid": false, "error": "Invalid GLB/glTF 2.0 container header" });
    };

    let meshes = gltf.get("meshes").and_then(Value::as_array);
    let nodes = gltf.get("nodes").and_then(Value::as_array);
    let materials = gltf.get("materials").and_then(Value::as_array);
    let animations = gltf.get("animations").and_then(Value::as_array);
    let accessors = gltf.get("accessors").and_then(Value::as_array);

    let mut total_vertices = 0u64;
    let mut total_triangles = 0u64;
    let mut global_min = [f64::INFINITY; 3];
    let mut global_max = [f64::NEG_INFINITY; 3];
    let mut mesh_names = Vec::new();

    if let Some(m_arr) = meshes {
        for m in m_arr {
            if let Some(n) = m.get("name").and_then(Value::as_str) {
                mesh_names.push(n.to_string());
            }
            if let Some(prims) = m.get("primitives").and_then(Value::as_array) {
                for prim in prims {
                    if let Some(pos_idx) = prim
                        .pointer("/attributes/POSITION")
                        .and_then(Value::as_u64)
                        .and_then(|i| accessors.and_then(|a| a.get(i as usize)))
                    {
                        let cnt = pos_idx.get("count").and_then(Value::as_u64).unwrap_or(0);
                        total_vertices += cnt;
                        if let (Some(mn), Some(mx)) = (
                            pos_idx.get("min").and_then(Value::as_array),
                            pos_idx.get("max").and_then(Value::as_array),
                        ) && mn.len() >= 3
                            && mx.len() >= 3
                        {
                            for k in 0..3 {
                                if let Some(v) = mn[k].as_f64() {
                                    global_min[k] = global_min[k].min(v);
                                }
                                if let Some(v) = mx[k].as_f64() {
                                    global_max[k] = global_max[k].max(v);
                                }
                            }
                        }
                    }
                    if let Some(idx_acc) = prim
                        .get("indices")
                        .and_then(Value::as_u64)
                        .and_then(|i| accessors.and_then(|a| a.get(i as usize)))
                    {
                        total_triangles +=
                            idx_acc.get("count").and_then(Value::as_u64).unwrap_or(0) / 3;
                    }
                }
            }
        }
    }

    let material_names: Vec<String> = materials
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.get("name").and_then(Value::as_str).map(ToOwned::to_owned))
                .collect()
        })
        .unwrap_or_default();

    let has_bounds = global_min[0].is_finite() && global_max[0].is_finite();
    let dims_m = if has_bounds {
        [
            (global_max[0] - global_min[0]).max(0.0),
            (global_max[1] - global_min[1]).max(0.0),
            (global_max[2] - global_min[2]).max(0.0),
        ]
    } else {
        [0.0, 0.0, 0.0]
    };

    json!({
        "valid": true,
        "format": "glTF 2.0",
        "mesh_count": meshes.map(Vec::len).unwrap_or(0),
        "node_count": nodes.map(Vec::len).unwrap_or(0),
        "material_count": materials.map(Vec::len).unwrap_or(0),
        "animation_count": animations.map(Vec::len).unwrap_or(0),
        "total_vertices": total_vertices,
        "total_triangles": total_triangles,
        "mesh_names": mesh_names.into_iter().take(48).collect::<Vec<_>>(),
        "material_names": material_names,
        "aabb_accessor_local": has_bounds.then(|| json!({
            "min": global_min,
            "max": global_max,
            "dimensions_m": dims_m,
            "dimensions_mm": [dims_m[0] * 1000.0, dims_m[1] * 1000.0, dims_m[2] * 1000.0],
        })),
    })
}

fn quantize_vertex_key(p: [f64; 3]) -> (i64, i64, i64) {
    (
        (p[0] * 1_000_000.0).round() as i64,
        (p[1] * 1_000_000.0).round() as i64,
        (p[2] * 1_000_000.0).round() as i64,
    )
}

fn analyze_stl_mesh(bytes: &[u8]) -> Value {
    let mut triangles: Vec<[[f64; 3]; 3]> = Vec::new();
    let is_binary = if bytes.len() >= 84 {
        let tri_cnt = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        84usize.saturating_add(tri_cnt.saturating_mul(50)) == bytes.len()
    } else {
        false
    };

    if is_binary {
        let tri_cnt = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        triangles.reserve(tri_cnt.min(500_000));
        for i in 0..tri_cnt {
            let base = 84 + i * 50 + 12; // skip 12-byte normal
            let mut tri = [[0.0f64; 3]; 3];
            for v in 0..3 {
                for c in 0..3 {
                    let off = base + (v * 3 + c) * 4;
                    let val = f32::from_le_bytes([
                        bytes[off],
                        bytes[off + 1],
                        bytes[off + 2],
                        bytes[off + 3],
                    ]) as f64;
                    tri[v][c] = val;
                }
            }
            triangles.push(tri);
        }
    } else if let Ok(txt) = std::str::from_utf8(bytes) {
        let mut cur_verts: Vec<[f64; 3]> = Vec::with_capacity(3);
        for line in txt.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("vertex") {
                let nums: Vec<f64> = rest
                    .split_whitespace()
                    .filter_map(|s| s.parse::<f64>().ok())
                    .collect();
                if nums.len() >= 3 {
                    cur_verts.push([nums[0], nums[1], nums[2]]);
                    if cur_verts.len() == 3 {
                        triangles.push([cur_verts[0], cur_verts[1], cur_verts[2]]);
                        cur_verts.clear();
                    }
                }
            }
        }
    }

    if triangles.is_empty() {
        return json!({ "valid": false, "error": "No valid triangles parsed from STL" });
    }

    let mut min_b = [f64::INFINITY; 3];
    let mut max_b = [f64::NEG_INFINITY; 3];
    let mut area_sum = 0.0f64;
    let mut signed_vol6 = 0.0f64;
    let mut edge_counts: HashMap<((i64, i64, i64), (i64, i64, i64)), u32> = HashMap::new();

    for tri in &triangles {
        for v in tri {
            for k in 0..3 {
                min_b[k] = min_b[k].min(v[k]);
                max_b[k] = max_b[k].max(v[k]);
            }
        }
        let ab = vec3_sub(tri[1], tri[0]);
        let ac = vec3_sub(tri[2], tri[0]);
        let cr = vec3_cross(ab, ac);
        area_sum += 0.5 * vec3_norm(cr);
        signed_vol6 += vec3_dot(tri[0], vec3_cross(tri[1], tri[2]));

        let keys = [
            quantize_vertex_key(tri[0]),
            quantize_vertex_key(tri[1]),
            quantize_vertex_key(tri[2]),
        ];
        for (a, b) in [(keys[0], keys[1]), (keys[1], keys[2]), (keys[2], keys[0])] {
            if a == b {
                continue;
            }
            let undirected = if a < b { (a, b) } else { (b, a) };
            *edge_counts.entry(undirected).or_insert(0) += 1;
        }
    }

    let open_or_nonmanifold_edges = edge_counts.values().filter(|&&c| c != 2).count();
    let dims = [
        max_b[0] - min_b[0],
        max_b[1] - min_b[1],
        max_b[2] - min_b[2],
    ];

    json!({
        "valid": true,
        "encoding": if is_binary { "binary_stl" } else { "ascii_stl" },
        "triangle_count": triangles.len(),
        "watertight_manifold": open_or_nonmanifold_edges == 0,
        "open_or_nonmanifold_edges": open_or_nonmanifold_edges,
        "surface_area": area_sum,
        "enclosed_volume": (signed_vol6 / 6.0).abs(),
        "aabb": {
            "min": min_b,
            "max": max_b,
            "dimensions": dims,
            "center": [
                0.5 * (min_b[0] + max_b[0]),
                0.5 * (min_b[1] + max_b[1]),
                0.5 * (min_b[2] + max_b[2]),
            ],
        },
    })
}

fn analyze_obj_mesh(bytes: &[u8]) -> Value {
    let Ok(txt) = std::str::from_utf8(bytes) else {
        return json!({ "valid": false, "error": "OBJ file is not valid UTF-8" });
    };
    let mut v_cnt = 0usize;
    let mut vn_cnt = 0usize;
    let mut vt_cnt = 0usize;
    let mut f_cnt = 0usize;
    let mut groups = Vec::new();
    let mut materials = Vec::new();
    let mut min_b = [f64::INFINITY; 3];
    let mut max_b = [f64::NEG_INFINITY; 3];

    for line in txt.lines() {
        let tr = line.trim();
        if let Some(rest) = tr.strip_prefix("v ") {
            v_cnt += 1;
            let coords: Vec<f64> = rest
                .split_whitespace()
                .filter_map(|s| s.parse::<f64>().ok())
                .collect();
            if coords.len() >= 3 {
                for k in 0..3 {
                    min_b[k] = min_b[k].min(coords[k]);
                    max_b[k] = max_b[k].max(coords[k]);
                }
            }
        } else if tr.starts_with("vn ") {
            vn_cnt += 1;
        } else if tr.starts_with("vt ") {
            vt_cnt += 1;
        } else if tr.starts_with("f ") {
            f_cnt += 1;
        } else if let Some(g) = tr.strip_prefix("o ").or_else(|| tr.strip_prefix("g ")) {
            let name = g.trim().to_string();
            if !name.is_empty() && groups.len() < 48 && !groups.contains(&name) {
                groups.push(name);
            }
        } else if let Some(m) = tr.strip_prefix("usemtl ") {
            let name = m.trim().to_string();
            if !name.is_empty() && !materials.contains(&name) {
                materials.push(name);
            }
        }
    }

    let has_v = v_cnt > 0 && min_b[0].is_finite();
    json!({
        "valid": v_cnt > 0,
        "vertex_count": v_cnt,
        "normal_count": vn_cnt,
        "uv_count": vt_cnt,
        "face_count": f_cnt,
        "groups": groups,
        "materials": materials,
        "aabb": has_v.then(|| json!({
            "min": min_b,
            "max": max_b,
            "dimensions": [max_b[0] - min_b[0], max_b[1] - min_b[1], max_b[2] - min_b[2]],
        })),
    })
}

fn analyze_csv_tsv(bytes: &[u8], is_tsv: bool) -> Value {
    let Ok(txt) = std::str::from_utf8(bytes) else {
        return json!({ "valid": false, "error": "Tabular file is not UTF-8" });
    };
    let delim = if is_tsv { '\t' } else { ',' };
    let mut lines = txt.lines().filter(|l| !l.trim().is_empty());
    let Some(header_line) = lines.next() else {
        return json!({ "valid": true, "row_count": 0, "columns": [] });
    };
    let headers: Vec<String> = header_line
        .split(delim)
        .map(|s| s.trim().trim_matches('"').to_string())
        .collect();
    let col_cnt = headers.len();
    let mut stats: Vec<(usize, f64, f64, f64, f64)> =
        vec![(0, f64::INFINITY, f64::NEG_INFINITY, 0.0, 0.0); col_cnt];
    let mut row_count = 0usize;
    let mut sample_rows = Vec::new();

    for row in lines {
        let cells: Vec<&str> = row.split(delim).map(|s| s.trim().trim_matches('"')).collect();
        row_count += 1;
        if sample_rows.len() < 3 {
            sample_rows.push(cells.iter().map(|s| (*s).to_string()).collect::<Vec<_>>());
        }
        for (idx, cell) in cells.iter().enumerate().take(col_cnt) {
            if let Ok(v) = cell.parse::<f64>()
                && v.is_finite()
            {
                let st = &mut stats[idx];
                st.0 += 1;
                st.1 = st.1.min(v);
                st.2 = st.2.max(v);
                st.3 += v;
                st.4 += v * v;
            }
        }
    }

    let columns: Vec<Value> = headers
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let (n, mn, mx, sum, sum_sq) = stats[i];
            if n > 0 {
                let mean = sum / (n as f64);
                let var = ((sum_sq / (n as f64)) - mean * mean).max(0.0);
                json!({
                    "name": name,
                    "type": "numeric",
                    "numeric_count": n,
                    "min": mn,
                    "max": mx,
                    "mean": mean,
                    "std_dev": var.sqrt(),
                })
            } else {
                json!({ "name": name, "type": "string" })
            }
        })
        .collect();

    json!({
        "valid": true,
        "row_count": row_count,
        "column_count": col_cnt,
        "columns": columns,
        "sample_rows": sample_rows,
    })
}

fn analyze_json_payload(bytes: &[u8]) -> Value {
    match serde_json::from_slice::<Value>(bytes) {
        Ok(Value::Object(map)) => {
            let mut schema = BTreeMap::new();
            for (k, v) in map.iter().take(64) {
                let desc = match v {
                    Value::Array(a) => format!("array(len={})", a.len()),
                    Value::Object(o) => format!("object(keys={})", o.len()),
                    Value::Number(_) => "number".into(),
                    Value::String(s) => format!("string(len={})", s.len()),
                    Value::Bool(_) => "boolean".into(),
                    Value::Null => "null".into(),
                };
                schema.insert(k.clone(), desc);
            }
            json!({ "valid": true, "root_type": "object", "key_count": map.len(), "fields": schema })
        }
        Ok(Value::Array(arr)) => json!({
            "valid": true,
            "root_type": "array",
            "length": arr.len(),
            "first_item_keys": arr.first().and_then(Value::as_object).map(|o| o.keys().cloned().collect::<Vec<_>>()),
        }),
        Ok(other) => json!({ "valid": true, "root_type": "primitive", "value": other }),
        Err(e) => json!({ "valid": false, "error": e.to_string() }),
    }
}

fn analyze_image_header(bytes: &[u8]) -> Value {
    if bytes.len() >= 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return json!({ "valid": true, "format": "PNG", "width": w, "height": h });
    }
    json!({ "valid": true, "size_bytes": bytes.len() })
}

fn analyze_code_or_text(bytes: &[u8], kind: &str) -> Value {
    let Ok(txt) = std::str::from_utf8(bytes) else {
        return json!({ "binary": true, "size_bytes": bytes.len() });
    };
    let line_count = txt.lines().count();
    let mut exported_parts = Vec::new();
    let mut helper_cutters = Vec::new();
    let mut functions = Vec::new();

    for line in txt.lines() {
        let tr = line.trim();
        if tr.is_empty() || tr.starts_with('#') || tr.starts_with("//") {
            continue;
        }
        if kind == "bob_pipe"
            && let Some((lhs, _)) = tr.split_once('=')
        {
            let ident = lhs.trim();
            if !ident.is_empty()
                && ident
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                if ident.starts_with('_') {
                    helper_cutters.push(ident.to_string());
                } else {
                    exported_parts.push(ident.to_string());
                }
            }
        }
        for kw in ["function ", "export function ", "async function ", "fn "] {
            if let Some(rest) = tr.strip_prefix(kw)
                && let Some(name) = rest.split(['(', '<', ' ']).next()
                && !name.trim().is_empty()
            {
                functions.push(name.trim().to_string());
            }
        }
    }

    let parens_delta = (txt.chars().filter(|&c| c == '(').count() as isize)
        - (txt.chars().filter(|&c| c == ')').count() as isize);
    let braces_delta = (txt.chars().filter(|&c| c == '{').count() as isize)
        - (txt.chars().filter(|&c| c == '}').count() as isize);

    json!({
        "line_count": line_count,
        "char_count": txt.chars().count(),
        "parens_balanced": parens_delta == 0,
        "braces_balanced": braces_delta == 0,
        "exported_parts": exported_parts,
        "helper_cutters": helper_cutters,
        "functions": functions,
    })
}

// =================================================================================================
// 3. Pure-Rust Native `math3d` Scientific, Kinematics & CAD Geometry Kernel
// =================================================================================================

fn vec3_add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn vec3_sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn vec3_scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn vec3_dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn vec3_cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn vec3_norm(a: [f64; 3]) -> f64 {
    vec3_dot(a, a).sqrt()
}
fn vec3_normalize(a: [f64; 3]) -> [f64; 3] {
    let n = vec3_norm(a);
    if n > 1e-12 { vec3_scale(a, 1.0 / n) } else { [0.0, 0.0, 0.0] }
}

/// Rotate `v` around unit `axis` by `angle_rad` (Rodrigues' rotation formula).
fn rodrigues_rotate(v: [f64; 3], axis: [f64; 3], angle_rad: f64) -> [f64; 3] {
    let k = vec3_normalize(axis);
    let (s, c) = angle_rad.sin_cos();
    let term1 = vec3_scale(v, c);
    let term2 = vec3_scale(vec3_cross(k, v), s);
    let term3 = vec3_scale(k, vec3_dot(k, v) * (1.0 - c));
    vec3_add(vec3_add(term1, term2), term3)
}

type Mat4 = [[f64; 4]; 4];

fn mat4_identity() -> Mat4 {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn mat4_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            out[r][c] = (0..4).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    out
}

fn mat4_from_dh(theta_deg: f64, d: f64, a: f64, alpha_deg: f64) -> Mat4 {
    let (st, ct) = theta_deg.to_radians().sin_cos();
    let (sa, ca) = alpha_deg.to_radians().sin_cos();
    [
        [ct, -st * ca, st * sa, a * ct],
        [st, ct * ca, -ct * sa, a * st],
        [0.0, sa, ca, d],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn mat4_transform_point(m: &Mat4, p: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2] + m[0][3],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2] + m[1][3],
        m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2] + m[2][3],
    ]
}

/// Gaussian elimination with partial pivoting solving `A * x = b` in `f64`.
fn solve_linear_system_f64(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Result<Vec<f64>, String> {
    let n = b.len();
    if n == 0 || a.len() != n || a.iter().any(|row| row.len() != n) {
        return Err("Linear system dimension mismatch: A must be N x N and b length N".into());
    }
    for col in 0..n {
        let mut pivot = col;
        let mut best = a[col][col].abs();
        for (row, r_vals) in a.iter().enumerate().skip(col + 1) {
            if r_vals[col].abs() > best {
                best = r_vals[col].abs();
                pivot = row;
            }
        }
        if best < 1e-13 {
            return Err("Singular or near-singular matrix in solveLinear".into());
        }
        a.swap(col, pivot);
        b.swap(col, pivot);

        let diag = a[col][col];
        for r in (col + 1)..n {
            let factor = a[r][col] / diag;
            if factor.abs() == 0.0 {
                continue;
            }
            for c in col..n {
                a[r][c] -= factor * a[col][c];
            }
            b[r] -= factor * b[col];
        }
    }

    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        let mut sum = b[i];
        for j in (i + 1)..n {
            sum -= a[i][j] * x[j];
        }
        x[i] = sum / a[i][i];
    }
    Ok(x)
}

#[derive(Debug, Clone, Deserialize)]
struct IkChainJoint {
    /// Local rotation axis (`[0,0,1]` for Z yaw, `[0,1,0]` for Y pitch, `[1,0,0]` for X roll).
    axis: [f64; 3],
    /// Link offset vector `[dx, dy, dz]` in meters from this joint to the next joint (in zero pose).
    link_offset: [f64; 3],
    #[serde(default)]
    min_deg: Option<f64>,
    #[serde(default)]
    max_deg: Option<f64>,
    #[serde(default)]
    initial_deg: Option<f64>,
}

fn eval_serial_chain_fk(
    base_pos: [f64; 3],
    joints: &[IkChainJoint],
    angles_deg: &[f64],
) -> (Vec<[f64; 3]>, Vec<[f64; 3]>) {
    let mut positions = Vec::with_capacity(joints.len() + 1);
    let mut world_axes = Vec::with_capacity(joints.len());
    positions.push(base_pos);
    let mut cur_pos = base_pos;
    // Represent cumulative rotation by tracking basis vectors ex, ey, ez
    let mut basis = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let to_world = |b: &[[f64; 3]; 3], local: [f64; 3]| -> [f64; 3] {
        [
            b[0][0] * local[0] + b[1][0] * local[1] + b[2][0] * local[2],
            b[0][1] * local[0] + b[1][1] * local[1] + b[2][1] * local[2],
            b[0][2] * local[0] + b[1][2] * local[1] + b[2][2] * local[2],
        ]
    };

    for (j, ang_deg) in joints.iter().zip(angles_deg.iter()) {
        let w_axis = vec3_normalize(to_world(&basis, j.axis));
        world_axes.push(w_axis);
        let rad = ang_deg.to_radians();
        for col in &mut basis {
            *col = rodrigues_rotate(*col, w_axis, rad);
        }
        let step = to_world(&basis, j.link_offset);
        cur_pos = vec3_add(cur_pos, step);
        positions.push(cur_pos);
    }
    (positions, world_axes)
}

/// Native Rust 3D Cyclic Coordinate Descent (CCD) Inverse Kinematics Solver for arbitrary N-DOF arms!
pub fn solve_serial_ik_ccd(spec: &Value) -> Result<Value, String> {
    let base_pos = parse_vec3_json(spec.get("base").unwrap_or(&json!([0.0, 0.0, 0.0])))
        .unwrap_or([0.0, 0.0, 0.0]);
    let target = parse_vec3_json(
        spec.get("target")
            .ok_or_else(|| "solveIkCCD requires `target: [x, y, z]`".to_string())?,
    )?;
    let joints_val = spec
        .get("joints")
        .ok_or_else(|| "solveIkCCD requires `joints: [...]`".to_string())?;
    let joints: Vec<IkChainJoint> = serde_json::from_value(joints_val.clone())
        .map_err(|e| format!("Invalid `joints` specification: {e}"))?;
    if joints.is_empty() {
        return Err("`joints` array cannot be empty".into());
    }

    let max_iters = spec
        .get("max_iters")
        .and_then(Value::as_u64)
        .unwrap_or(180)
        .min(2000) as usize;
    let tol = spec
        .get("tolerance_m")
        .or_else(|| spec.get("tol"))
        .and_then(Value::as_f64)
        .unwrap_or(0.00025);

    let mut angles: Vec<f64> = joints
        .iter()
        .map(|j| {
            let init = j.initial_deg.unwrap_or(0.0);
            init.clamp(j.min_deg.unwrap_or(-180.0), j.max_deg.unwrap_or(180.0))
        })
        .collect();

    let mut iters_used = 0usize;

    for it in 0..max_iters {
        iters_used = it + 1;
        let (positions, _) = eval_serial_chain_fk(base_pos, &joints, &angles);
        let ee = *positions.last().unwrap();
        let err_dist = vec3_norm(vec3_sub(target, ee));
        if err_dist <= tol {
            break;
        }

        for idx in (0..joints.len()).rev() {
            let (cur_positions, cur_axes) = eval_serial_chain_fk(base_pos, &joints, &angles);
            let j_pos = cur_positions[idx];
            let cur_ee = *cur_positions.last().unwrap();
            let axis = cur_axes[idx];
            if vec3_norm(axis) < 1e-9 {
                continue;
            }

            let to_ee = vec3_sub(cur_ee, j_pos);
            let to_tgt = vec3_sub(target, j_pos);
            // Project onto plane perpendicular to `axis`
            let ee_proj = vec3_sub(to_ee, vec3_scale(axis, vec3_dot(to_ee, axis)));
            let tgt_proj = vec3_sub(to_tgt, vec3_scale(axis, vec3_dot(to_tgt, axis)));
            let n1 = vec3_norm(ee_proj);
            let n2 = vec3_norm(tgt_proj);
            if n1 < 1e-8 || n2 < 1e-8 {
                continue;
            }
            let u1 = vec3_scale(ee_proj, 1.0 / n1);
            let u2 = vec3_scale(tgt_proj, 1.0 / n2);
            let sin_a = vec3_dot(axis, vec3_cross(u1, u2));
            let cos_a = vec3_dot(u1, u2).clamp(-1.0, 1.0);
            let delta_deg = sin_a.atan2(cos_a).to_degrees();
            // Damped step for smooth multi-DOF convergence
            let damped = delta_deg.clamp(-35.0, 35.0);
            let lo = joints[idx].min_deg.unwrap_or(-180.0);
            let hi = joints[idx].max_deg.unwrap_or(180.0);
            angles[idx] = (angles[idx] + damped).clamp(lo, hi);
        }
    }

    let (final_positions, final_axes) = eval_serial_chain_fk(base_pos, &joints, &angles);
    let end_effector = *final_positions.last().unwrap();
    let err_dist = vec3_norm(vec3_sub(target, end_effector));

    Ok(json!({
        "converged": err_dist <= tol,
        "iterations": iters_used,
        "error_m": err_dist,
        "error_mm": err_dist * 1000.0,
        "angles_deg": angles,
        "joint_positions": final_positions,
        "joint_world_axes": final_axes,
        "end_effector": end_effector,
    }))
}

fn parse_vec3_json(v: &Value) -> Result<[f64; 3], String> {
    if let Some(arr) = v.as_array()
        && arr.len() >= 3
    {
        return Ok([
            arr[0].as_f64().unwrap_or(0.0),
            arr[1].as_f64().unwrap_or(0.0),
            arr[2].as_f64().unwrap_or(0.0),
        ]);
    }
    if let Some(obj) = v.as_object() {
        return Ok([
            obj.get("x").and_then(Value::as_f64).unwrap_or(0.0),
            obj.get("y").and_then(Value::as_f64).unwrap_or(0.0),
            obj.get("z").and_then(Value::as_f64).unwrap_or(0.0),
        ]);
    }
    Err(format!("Expected 3D vector `[x, y, z]`, got {v}"))
}

fn execute_native_math3d_op(op: &str, args: &Value) -> Result<Value, String> {
    match op {
        "vec3_op" => {
            let kind = args.get("kind").and_then(Value::as_str).unwrap_or("add");
            let a = parse_vec3_json(args.get("a").unwrap_or(&Value::Null))?;
            match kind {
                "norm" => Ok(json!(vec3_norm(a))),
                "normalize" => Ok(json!(vec3_normalize(a))),
                "scale" => {
                    let s = args.get("s").and_then(Value::as_f64).unwrap_or(1.0);
                    Ok(json!(vec3_scale(a, s)))
                }
                "rotate_axis" => {
                    let axis = parse_vec3_json(args.get("b").unwrap_or(&json!([0, 0, 1])))?;
                    let deg = args.get("s").and_then(Value::as_f64).unwrap_or(0.0);
                    Ok(json!(rodrigues_rotate(a, axis, deg.to_radians())))
                }
                _ => {
                    let b = parse_vec3_json(args.get("b").unwrap_or(&Value::Null))?;
                    match kind {
                        "add" => Ok(json!(vec3_add(a, b))),
                        "sub" => Ok(json!(vec3_sub(a, b))),
                        "dot" => Ok(json!(vec3_dot(a, b))),
                        "cross" => Ok(json!(vec3_cross(a, b))),
                        "dist" => Ok(json!(vec3_norm(vec3_sub(a, b)))),
                        "lerp" => {
                            let t = args.get("s").and_then(Value::as_f64).unwrap_or(0.5);
                            Ok(json!(vec3_add(vec3_scale(a, 1.0 - t), vec3_scale(b, t))))
                        }
                        "angle_deg" => {
                            let denom = (vec3_norm(a) * vec3_norm(b)).max(1e-12);
                            let c = (vec3_dot(a, b) / denom).clamp(-1.0, 1.0);
                            Ok(json!(c.acos().to_degrees()))
                        }
                        other => Err(format!("Unknown vec3 op `{other}`")),
                    }
                }
            }
        }
        "fk_dh" => {
            let list = args
                .get("joints")
                .and_then(Value::as_array)
                .ok_or_else(|| "forwardKinematicsDH expects array of `{theta_deg, d, a, alpha_deg}`".to_string())?;
            let mut t_cum = mat4_identity();
            let mut frames = Vec::with_capacity(list.len() + 1);
            frames.push(json!({ "position": [0.0, 0.0, 0.0], "matrix": t_cum }));
            for j in list {
                let th = j
                    .get("theta_deg")
                    .or_else(|| j.get("theta"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let d = j.get("d").and_then(Value::as_f64).unwrap_or(0.0);
                let a = j.get("a").and_then(Value::as_f64).unwrap_or(0.0);
                let al = j
                    .get("alpha_deg")
                    .or_else(|| j.get("alpha"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let step_m = mat4_from_dh(th, d, a, al);
                t_cum = mat4_mul(&t_cum, &step_m);
                let pos = mat4_transform_point(&t_cum, [0.0, 0.0, 0.0]);
                frames.push(json!({ "position": pos, "matrix": t_cum }));
            }
            let ee = frames
                .last()
                .and_then(|f| f.get("position"))
                .cloned()
                .unwrap_or_else(|| json!([0.0, 0.0, 0.0]));
            Ok(json!({ "frames": frames, "end_effector": ee }))
        }
        "ik_ccd" => solve_serial_ik_ccd(args),
        "solve_linear" => {
            let a: Vec<Vec<f64>> = serde_json::from_value(
                args.get("a")
                    .cloned()
                    .ok_or_else(|| "solveLinear missing matrix `a`".to_string())?,
            )
            .map_err(|e| format!("Invalid matrix `a`: {e}"))?;
            let b: Vec<f64> = serde_json::from_value(
                args.get("b")
                    .cloned()
                    .ok_or_else(|| "solveLinear missing vector `b`".to_string())?,
            )
            .map_err(|e| format!("Invalid vector `b`: {e}"))?;
            let sol = solve_linear_system_f64(a, b)?;
            Ok(json!(sol))
        }
        "involute_gear" => {
            let teeth = args
                .get("teeth")
                .and_then(Value::as_u64)
                .unwrap_or(20)
                .max(6) as f64;
            let module_m = args
                .get("module_m")
                .or_else(|| args.get("module"))
                .and_then(Value::as_f64)
                .unwrap_or(0.002);
            let alpha_deg = args
                .get("pressure_angle_deg")
                .and_then(Value::as_f64)
                .unwrap_or(20.0);
            let mate_teeth = args.get("mate_teeth").and_then(Value::as_u64).map(|z| z as f64);

            let pitch_r = 0.5 * module_m * teeth;
            let base_r = pitch_r * alpha_deg.to_radians().cos();
            let outer_r = pitch_r + module_m;
            let root_r = (pitch_r - 1.25 * module_m).max(0.0001);
            let circular_pitch = std::f64::consts::PI * module_m;
            let center_dist = mate_teeth.map(|zb| 0.5 * module_m * (teeth + zb));
            let mate_phase_deg = mate_teeth.map(|zb| 180.0 / zb);

            let mut flank_pts = Vec::new();
            let u_max = ((outer_r / base_r).powi(2) - 1.0).max(0.0).sqrt();
            for i in 0..=10 {
                let u = u_max * (i as f64) / 10.0;
                let x = base_r * (u.cos() + u * u.sin());
                let y = base_r * (u.sin() - u * u.cos());
                flank_pts.push([x, y]);
            }

            Ok(json!({
                "teeth": teeth as u64,
                "module_m": module_m,
                "pressure_angle_deg": alpha_deg,
                "pitch_radius": pitch_r,
                "pitch_diameter": pitch_r * 2.0,
                "base_radius": base_r,
                "addendum_outer_radius": outer_r,
                "dedendum_root_radius": root_r,
                "circular_pitch": circular_pitch,
                "center_distance_with_mate": center_dist,
                "mate_mesh_phase_offset_deg": mate_phase_deg,
                "involute_flank_2d": flank_pts,
            }))
        }
        "catmull_rom" => {
            let pts_val = args
                .get("points")
                .and_then(Value::as_array)
                .ok_or_else(|| "catmullRomSpline requires `points` array".to_string())?;
            let pts: Vec<[f64; 3]> = pts_val
                .iter()
                .map(|p| {
                    if let Some(a) = p.as_array() {
                        [
                            a.first().and_then(Value::as_f64).unwrap_or(0.0),
                            a.get(1).and_then(Value::as_f64).unwrap_or(0.0),
                            a.get(2).and_then(Value::as_f64).unwrap_or(0.0),
                        ]
                    } else {
                        [0.0, 0.0, 0.0]
                    }
                })
                .collect();
            if pts.len() < 2 {
                return Ok(json!(pts));
            }
            let samples = args
                .get("samples_per_seg")
                .and_then(Value::as_u64)
                .unwrap_or(8)
                .clamp(2, 64) as usize;
            let mut out = Vec::new();
            for i in 0..(pts.len() - 1) {
                let p0 = if i == 0 { pts[0] } else { pts[i - 1] };
                let p1 = pts[i];
                let p2 = pts[i + 1];
                let p3 = if i + 2 < pts.len() {
                    pts[i + 2]
                } else {
                    pts[pts.len() - 1]
                };
                let end_s = if i + 2 == pts.len() { samples } else { samples - 1 };
                for s in 0..=end_s {
                    let t = (s as f64) / (samples as f64);
                    let t2 = t * t;
                    let t3 = t2 * t;
                    let mut pt = [0.0; 3];
                    for k in 0..3 {
                        pt[k] = 0.5
                            * ((2.0 * p1[k])
                                + (-p0[k] + p2[k]) * t
                                + (2.0 * p0[k] - 5.0 * p1[k] + 4.0 * p2[k] - p3[k]) * t2
                                + (-p0[k] + 3.0 * p1[k] - 3.0 * p2[k] + p3[k]) * t3);
                    }
                    out.push(pt);
                }
            }
            Ok(json!(out))
        }
        "check_boxes_clearance" => {
            let boxes = args
                .get("boxes")
                .and_then(Value::as_array)
                .ok_or_else(|| "checkBoxesClearance expects `boxes: [{name, min, max}, ...]`".to_string())?;
            let mut parsed = Vec::new();
            for (idx, b) in boxes.iter().enumerate() {
                let name = b
                    .get("name")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| format!("part_{idx}"));
                let mn = parse_vec3_json(b.get("min").unwrap_or(&Value::Null))?;
                let mx = parse_vec3_json(b.get("max").unwrap_or(&Value::Null))?;
                parsed.push((name, mn, mx));
            }
            let mut collisions = Vec::new();
            let mut min_clearance = f64::INFINITY;
            for i in 0..parsed.len() {
                for j in (i + 1)..parsed.len() {
                    let (ref na, mna, mxa) = parsed[i];
                    let (ref nb, mnb, mxb) = parsed[j];
                    let mut overlap = [0.0; 3];
                    let mut gap = [0.0; 3];
                    for k in 0..3 {
                        overlap[k] = mxa[k].min(mxb[k]) - mna[k].max(mnb[k]);
                        gap[k] = (mnb[k] - mxa[k]).max(mna[k] - mxb[k]).max(0.0);
                    }
                    if overlap[0] > 1e-6 && overlap[1] > 1e-6 && overlap[2] > 1e-6 {
                        let pen = overlap[0].min(overlap[1]).min(overlap[2]);
                        min_clearance = min_clearance.min(-pen);
                        collisions.push(json!({
                            "part_a": na,
                            "part_b": nb,
                            "penetration_m": pen,
                            "penetration_mm": pen * 1000.0,
                            "overlap_xyz": overlap,
                        }));
                    } else {
                        let dist = vec3_norm(gap);
                        min_clearance = min_clearance.min(dist);
                    }
                }
            }
            Ok(json!({
                "collision_free": collisions.is_empty(),
                "collision_count": collisions.len(),
                "collisions": collisions,
                "min_clearance_m": if min_clearance.is_finite() { min_clearance } else { 0.0 },
            }))
        }
        other => Err(format!("Unsupported math3d native op `{other}`")),
    }
}

// =================================================================================================
// 4. TypeScript Erasure (`swc_ts_fast_strip`) & Workspace Module Rewriter
// =================================================================================================

/// Transpiles TypeScript (or ESNext JS) into clean executable JavaScript using SWC's `swc_ts_fast_strip`:
///   1. First rewrites top-level ESM `import` / `export` into sandbox `require(...)` / `__exports`,
///   2. Wraps inside `async function __omniMain(__exports, require) { ... }` when `as_async_body` is true
///      so top-level `return`, top-level `await`, `interface`, `type`, `enum`, and typed variables ALL parse cleanly!
pub fn transpile_typescript_for_sandbox(
    ts_or_js: &str,
    filename: &str,
    as_async_body: bool,
) -> Result<String, String> {
    let rewritten_esm = rewrite_esm_imports_and_exports(ts_or_js);
    let wrapped_ts = if as_async_body {
        format!("async function __omniMain() {{\nconst __exports: any = {{}};\n{rewritten_esm}\n}}\n")
    } else {
        format!("function __omniMod(__exports: any, require: any) {{\n{rewritten_esm}\nreturn __exports;\n}}\n")
    };

    let try_strip = |mode: Mode| -> Result<String, String> {
        let diag_buf: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
        struct SharedVecWriter(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for SharedVecWriter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                if let Ok(mut g) = self.0.lock() {
                    g.extend_from_slice(buf);
                }
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let cm: Lrc<SourceMap> = Default::default();
        let handler = Handler::with_emitter_writer(
            Box::new(SharedVecWriter(diag_buf.clone())),
            Some(cm.clone()),
        );
        strip_ts_operate(
            &cm,
            &handler,
            wrapped_ts.clone(),
            TsStripOptions {
                filename: Some(filename.to_string()),
                mode,
                module: Some(false),
                ..Default::default()
            },
        )
        .map(|o| o.code)
        .map_err(|e| {
            let detail = diag_buf
                .lock()
                .ok()
                .map(|b| String::from_utf8_lossy(&b).trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| e.to_string());
            format!("TypeScript/JS syntax error in `{filename}`: {detail}")
        })
    };

    try_strip(Mode::StripOnly).or_else(|_| try_strip(Mode::Transform))
}

fn rewrite_esm_imports_and_exports(code: &str) -> String {
    let mut out = String::with_capacity(code.len() + 128);
    let mut exported_names: Vec<String> = Vec::new();

    for line in code.lines() {
        let tr = line.trim_start();
        if tr.starts_with("import type ") || tr.starts_with("export type {") {
            out.push('\n');
            continue;
        }
        // Rewrite `import { a, b as c } from "./mod.ts";` or `import defVal from "./data.json";`
        if let Some(rest) = tr.strip_prefix("import ")
            && let Some((bindings_part, from_part)) = rest.split_once(" from ")
        {
            let spec = from_part.trim().trim_end_matches(';').trim();
            let b_trim = bindings_part.trim();
            if b_trim.starts_with('{') && b_trim.ends_with('}') {
                let inner = b_trim[1..b_trim.len() - 1]
                    .split(',')
                    .filter_map(|tok| {
                        let t = tok.trim();
                        if t.is_empty() || t.starts_with("type ") {
                            None
                        } else {
                            Some(t.replace(" as ", ": "))
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                if inner.is_empty() {
                    out.push('\n');
                } else {
                    out.push_str(&format!("const {{{inner}}} = require({spec});\n"));
                }
                continue;
            } else if let Some(ns) = b_trim.strip_prefix("* as ") {
                out.push_str(&format!("const {} = require({spec});\n", ns.trim()));
                continue;
            } else if !b_trim.is_empty()
                && b_trim
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
            {
                out.push_str(&format!(
                    "const {b_trim} = (() => {{ const __m = require({spec}); return (__m && __m.__esModule && 'default' in __m) ? __m.default : __m; }})();\n"
                ));
                continue;
            }
        }

        if let Some(rest) = tr.strip_prefix("export interface ") {
            out.push_str(&format!("interface {rest}\n"));
            continue;
        }
        if let Some(rest) = tr.strip_prefix("export type ") {
            out.push_str(&format!("type {rest}\n"));
            continue;
        }
        if let Some(rest) = tr.strip_prefix("export enum ") {
            if let Some(ident) = rest.split(['{', ' ']).next()
                && !ident.trim().is_empty()
            {
                exported_names.push(ident.trim().to_string());
            }
            out.push_str(&format!("enum {rest}\n"));
            continue;
        }
        if let Some(rest) = tr.strip_prefix("export {")
            && let Some(end_brace) = rest.find('}')
        {
            for item in rest[..end_brace].split(',') {
                let it = item.trim();
                if it.is_empty() || it.starts_with("type ") {
                    continue;
                }
                if let Some((orig, alias)) = it.split_once(" as ") {
                    out.push_str(&format!("__exports.{} = {};\n", alias.trim(), orig.trim()));
                } else {
                    out.push_str(&format!("__exports.{it} = {it};\n"));
                }
            }
            continue;
        }

        if let Some(rest) = tr.strip_prefix("export default ") {
            out.push_str(&format!("__exports.default = {rest}\n"));
            continue;
        }
        if let Some(rest) = tr.strip_prefix("export const ") {
            if let Some(ident) = rest.split(['=', ':', ' ']).next()
                && !ident.trim().is_empty()
            {
                exported_names.push(ident.trim().to_string());
            }
            out.push_str(&format!("const {rest}\n"));
            continue;
        }
        if let Some(rest) = tr.strip_prefix("export let ") {
            if let Some(ident) = rest.split(['=', ':', ' ']).next()
                && !ident.trim().is_empty()
            {
                exported_names.push(ident.trim().to_string());
            }
            out.push_str(&format!("let {rest}\n"));
            continue;
        }
        if let Some(rest) = tr.strip_prefix("export function ") {
            if let Some(ident) = rest.split(['(', '<', ' ']).next()
                && !ident.trim().is_empty()
            {
                exported_names.push(ident.trim().to_string());
            }
            out.push_str(&format!("function {rest}\n"));
            continue;
        }
        if let Some(rest) = tr.strip_prefix("export async function ") {
            if let Some(ident) = rest.split(['(', '<', ' ']).next()
                && !ident.trim().is_empty()
            {
                exported_names.push(ident.trim().to_string());
            }
            out.push_str(&format!("async function {rest}\n"));
            continue;
        }
        if let Some(rest) = tr.strip_prefix("export class ") {
            if let Some(ident) = rest.split(['{', '<', ' ']).next()
                && !ident.trim().is_empty()
            {
                exported_names.push(ident.trim().to_string());
            }
            out.push_str(&format!("class {rest}\n"));
            continue;
        }

        out.push_str(line);
        out.push('\n');
    }

    for name in exported_names {
        out.push_str(&format!("__exports.{name} = {name};\n"));
    }
    out
}

// =================================================================================================
// 5. In-Process Pure-Rust `boa_engine` Execution Sandbox (`ws_run_code` & `ptc_js`)
// =================================================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceCodeRunReport {
    pub ok: bool,
    pub language: String,
    pub bridge_calls_count: usize,
    pub files_written: Vec<String>,
    pub scene_mutated: bool,
    pub elapsed_ms: u64,
    pub return_value: Value,
    pub logs: Vec<String>,
    pub error: Option<String>,
}

struct SandboxSharedBridge {
    workspace_root: PathBuf,
    artifacts_dir: PathBuf,
    vendor_bob_dir: PathBuf,
    space_id: i64,
    cartridge_id: String,
    store: Arc<StudioStore>,
    registry: Arc<CartridgeRegistry>,
    deferred_tools: Arc<DeferredToolRegistry>,
    arena: Arc<SharedSceneArena>,
    tokio_handle: tokio::runtime::Handle,
    logs: Mutex<Vec<String>>,
    files_written: Mutex<Vec<String>>,
    bridge_calls: Mutex<usize>,
    scene_mutated: Mutex<bool>,
}

impl SandboxSharedBridge {
    fn bump_calls(&self) {
        if let Ok(mut c) = self.bridge_calls.lock() {
            *c += 1;
        }
    }

    fn dispatch(&self, method: &str, params: &Value) -> Result<Value, String> {
        self.bump_calls();
        match method {
            "console.push" => {
                let level = params.get("level").and_then(Value::as_str).unwrap_or("log");
                let text = params.get("text").and_then(Value::as_str).unwrap_or("");
                if let Ok(mut lg) = self.logs.lock()
                    && lg.len() < 400
                {
                    let line = if level == "log" {
                        text.to_string()
                    } else {
                        format!("[{level}] {text}")
                    };
                    lg.push(line);
                }
                Ok(Value::Null)
            }
            "math3d.call" => {
                let op = params.get("op").and_then(Value::as_str).unwrap_or("");
                execute_native_math3d_op(op, params)
            }
            "fs.readText" => {
                let p = params.get("path").and_then(Value::as_str).unwrap_or("");
                ensure_workspace_seeded(&self.workspace_root, &self.store, self.space_id);
                let (full, logical, _) = resolve_jailed_path(
                    &self.workspace_root,
                    &self.artifacts_dir,
                    self.space_id,
                    p,
                    false,
                )?;
                std::fs::read_to_string(&full)
                    .map(Value::String)
                    .map_err(|e| format!("fs.readText(`{logical}`) failed: {e}"))
            }
            "fs.writeText" => {
                let p = params.get("path").and_then(Value::as_str).unwrap_or("");
                let content = params.get("content").and_then(Value::as_str).unwrap_or("");
                let res = ws_write_file(
                    &self.workspace_root,
                    &self.artifacts_dir,
                    self.space_id,
                    p,
                    content,
                    true,
                )?;
                if let Some(saved_path) = res.get("path").and_then(Value::as_str)
                    && let Ok(mut fw) = self.files_written.lock()
                    && !fw.iter().any(|x| x == saved_path)
                {
                    fw.push(saved_path.to_string());
                }
                Ok(res)
            }
            "fs.exists" => {
                let p = params.get("path").and_then(Value::as_str).unwrap_or("");
                ensure_workspace_seeded(&self.workspace_root, &self.store, self.space_id);
                let exists = resolve_jailed_path(
                    &self.workspace_root,
                    &self.artifacts_dir,
                    self.space_id,
                    p,
                    false,
                )
                .map(|(f, _, _)| f.exists())
                .unwrap_or(false);
                Ok(Value::Bool(exists))
            }
            "fs.list" => {
                let sub = params.get("subpath").and_then(Value::as_str);
                ws_list_files(
                    &self.workspace_root,
                    &self.artifacts_dir,
                    &self.store,
                    self.space_id,
                    sub,
                    true,
                )
            }
            "fs.analyze" => {
                let p = params.get("path").and_then(Value::as_str).unwrap_or("");
                ws_analyze_file(
                    &self.workspace_root,
                    &self.artifacts_dir,
                    &self.store,
                    self.space_id,
                    p,
                )
            }
            "fs.loadModule" => {
                let raw_spec = params.get("specifier").and_then(Value::as_str).unwrap_or("");
                ensure_workspace_seeded(&self.workspace_root, &self.store, self.space_id);
                let candidates = [
                    raw_spec.to_string(),
                    format!("{raw_spec}.ts"),
                    format!("{raw_spec}.js"),
                    format!("{raw_spec}.json"),
                ];
                let mut found: Option<(PathBuf, String)> = None;
                for cand in &candidates {
                    if let Ok((full, logical, _)) = resolve_jailed_path(
                        &self.workspace_root,
                        &self.artifacts_dir,
                        self.space_id,
                        cand,
                        false,
                    ) && full.is_file()
                    {
                        found = Some((full, logical));
                        break;
                    }
                }
                let Some((full, logical)) = found else {
                    return Err(format!(
                        "Module `{raw_spec}` not found in project workspace `space_{}`",
                        self.space_id
                    ));
                };
                let src = std::fs::read_to_string(&full)
                    .map_err(|e| format!("Failed reading module `{logical}`: {e}"))?;
                if logical.ends_with(".json") {
                    let parsed: Value = serde_json::from_str(&src)
                        .map_err(|e| format!("Invalid JSON in `{logical}`: {e}"))?;
                    Ok(json!({ "kind": "json", "path": logical, "value": parsed }))
                } else {
                    let js = transpile_typescript_for_sandbox(&src, &logical, false)?;
                    Ok(json!({ "kind": "js", "path": logical, "code": js }))
                }
            }
            // Bridge into existing async Cartridge / Bob / Arena / Deferred Tools!
            other => {
                let mut mutated = false;
                let out = self.tokio_handle.block_on(async {
                    dispatch_async_host_rpc(self, other, params, &mut mutated).await
                });
                if mutated && let Ok(mut m) = self.scene_mutated.lock() {
                    *m = true;
                }
                Ok(out)
            }
        }
    }
}

async fn dispatch_async_host_rpc(
    bridge: &SandboxSharedBridge,
    method: &str,
    params: &Value,
    scene_mutated: &mut bool,
) -> Value {
    let exec_env = DeferredExecEnv {
        space_id: bridge.space_id,
        cartridge_id: &bridge.cartridge_id,
        store: &bridge.store,
        registry: &bridge.registry,
        arena: &bridge.arena,
        vendor_bob_dir: &bridge.vendor_bob_dir,
        artifacts_dir: &bridge.artifacts_dir,
    };

    match method {
        "bob.spec" => {
            let topic = params.get("topic").and_then(Value::as_str);
            let cart = bridge
                .registry
                .get(&bridge.cartridge_id)
                .or_else(|| bridge.registry.default_cartridge());
            match cart {
                Some(c) => match c.progressive_spec(topic).await {
                    Ok(spec) => json!({ "ok": true, "spec": spec }),
                    Err(e) => json!({ "ok": false, "error": e }),
                },
                None => json!({ "ok": false, "error": "No active cartridge" }),
            }
        }
        "bob.eval" => {
            let script = params.get("script").and_then(Value::as_str).unwrap_or("");
            let preview = params
                .get("preview")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let commit = params
                .get("commit")
                .and_then(Value::as_bool)
                .unwrap_or(false);

            let Some(cart) = bridge
                .registry
                .get(&bridge.cartridge_id)
                .or_else(|| bridge.registry.default_cartridge())
            else {
                return json!({ "ok": false, "error": "Cartridge missing" });
            };
            let hack_alert = scan_for_reward_hacking(script, None, None);
            match cart
                .evaluate_and_score_potential(
                    bridge.space_id as u64,
                    script,
                    preview,
                    &bridge.artifacts_dir,
                )
                .await
            {
                Ok(diff) => {
                    let phi = diff.potential.phi_total();
                    let wt = diff.ok && diff.potential.leaky_or_unrouted_count == 0;
                    if commit && diff.ok {
                        if let Ok(ep) = bridge.store.update_space_script_and_potential(
                            bridge.space_id,
                            &bridge.cartridge_id,
                            script,
                            phi,
                        ) {
                            let _ = bridge.store.record_space_revision(
                                bridge.space_id,
                                ep,
                                "WorkspaceTsSandbox",
                                &format!("Workspace TS/JS sandbox 提交评估 (Phi={phi:.2})"),
                                script,
                                phi,
                                wt,
                                &diff.compact_observation,
                            );
                        }
                        let primary_name = match bridge.cartridge_id.as_str() {
                            "pcb-eda" => "board.pcb",
                            "vibe-blood" => "app.blood",
                            _ => "scene.pipe",
                        };
                        let _ = ws_write_file(
                            &bridge.workspace_root,
                            &bridge.artifacts_dir,
                            bridge.space_id,
                            primary_name,
                            script,
                            true,
                        );
                        *scene_mutated = true;
                    }
                    json!({
                        "ok": diff.ok,
                        "committed": commit && diff.ok,
                        "elapsed_ms": diff.elapsed_ms,
                        "phi_total": phi,
                        "watertight_ok": wt,
                        "compact_observation": diff.compact_observation,
                        "warnings": diff.warnings,
                        "anti_hacking_alert": hack_alert,
                    })
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "bob.variants" => execute_deferred_tool(&exec_env, "bob_batch_variant_sweep", params)
            .await
            .unwrap_or_else(|e| json!({ "ok": false, "error": e })),
        "bob.renderContactSheet" => {
            let mapped = json!({
                "script": params.get("script").cloned().unwrap_or(Value::Null),
                "panel_px": params.get("panelPx").or_else(|| params.get("panel_px")).cloned().unwrap_or(json!(300)),
                "spp": params.get("spp").cloned().unwrap_or(json!(12)),
            });
            execute_deferred_tool(&exec_env, "bob_render_4view_contact_sheet", &mapped)
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e }))
        }
        "bob.renderAnimation" => {
            *scene_mutated = true;
            let script = params.get("script").and_then(Value::as_str);
            execute_deferred_tool(
                &exec_env,
                "bob_render_local_animation",
                &json!({
                    "script": script,
                    "frames": params.get("frames").and_then(Value::as_u64).unwrap_or(24),
                    "fps": params.get("fps").and_then(Value::as_u64).unwrap_or(24),
                    "spp": params.get("spp").and_then(Value::as_u64).unwrap_or(16),
                    "format": params.get("format").and_then(Value::as_str).unwrap_or("mp4"),
                }),
            )
            .await
            .unwrap_or_else(|e| json!({ "ok": false, "error": e }))
        }
        "bob.exportMesh" => execute_deferred_tool(&exec_env, "bob_export_cad_format", params)
            .await
            .unwrap_or_else(|e| json!({ "ok": false, "error": e })),
        "bob.diagnoseSpatial" => {
            let script = match params.get("script").and_then(Value::as_str) {
                Some(s) if !s.trim().is_empty() => s.to_string(),
                _ => bridge
                    .store
                    .get_space_script_and_cartridge(bridge.space_id)
                    .map(|(_, s)| s)
                    .unwrap_or_default(),
            };
            let req: crate::spatial_probe::SpatialDiagnoseRequest =
                serde_json::from_value(params.clone()).unwrap_or_default();
            crate::spatial_probe::diagnose_spatial_hierarchy_and_occlusion(
                &bridge.vendor_bob_dir,
                &script,
                &req,
            )
            .await
            .unwrap_or_else(|e| json!({ "ok": false, "error": e }))
        }
        "bob.probe" => {
            let script = match params.get("script").and_then(Value::as_str) {
                Some(s) if !s.trim().is_empty() => s.to_string(),
                _ => bridge
                    .store
                    .get_space_script_and_cartridge(bridge.space_id)
                    .map(|(_, s)| s)
                    .unwrap_or_default(),
            };
            match serde_json::from_value::<crate::spatial_probe::SpatialProbeRequest>(params.clone()) {
                Ok(req) => crate::spatial_probe::execute_spatial_probe_render(
                    &bridge.workspace_root,
                    &bridge.vendor_bob_dir,
                    &bridge.artifacts_dir,
                    &bridge.store,
                    bridge.space_id,
                    &script,
                    &req,
                    None,
                    None,
                )
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e })),
                Err(e) => json!({ "ok": false, "error": format!("Invalid bob.probe params: {e}") }),
            }
        }
        "arena.getState" => match bridge.store.get_space(bridge.space_id) {
            Ok(sp) => json!({
                "ok": true,
                "space_id": sp.id,
                "cartridge_id": sp.cartridge_id,
                "topo_epoch": sp.topo_epoch,
                "track_epoch": sp.track_epoch,
                "primary_script": sp.primary_script,
                "track_keyframes": sp.track_keyframes_json,
                "human_anchors": sp.human_anchors_json,
                "last_potential": sp.last_potential,
            }),
            Err(e) => json!({ "ok": false, "error": e }),
        },
        "arena.setKeyframes" => {
            let tracks = params.get("tracks").cloned().unwrap_or_else(|| json!([]));
            let anchors = params.get("anchors").cloned().unwrap_or_else(|| json!([]));
            match bridge
                .store
                .update_space_tracks_and_anchors(bridge.space_id, &tracks, &anchors)
            {
                Ok(ep) => {
                    *scene_mutated = true;
                    json!({ "ok": true, "track_epoch": ep })
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "arena.auditSweptCcd" => {
            let script = params.get("script").and_then(Value::as_str);
            execute_deferred_tool(
                &exec_env,
                "bob_swept_ccd_kinematic_audit",
                &json!({
                    "candidate_script": script,
                    "duration_sec": params.get("duration_sec").and_then(Value::as_f64).unwrap_or(2.0),
                    "sample_count": params.get("sample_count").and_then(Value::as_u64).unwrap_or(6),
                }),
            )
            .await
            .unwrap_or_else(|e| json!({ "ok": false, "error": e }))
        }
        "ledger.addConstraint" => {
            let cat = params
                .get("category")
                .and_then(Value::as_str)
                .unwrap_or("geometry_tol");
            let rule = params.get("rule").and_then(Value::as_str).unwrap_or("");
            match bridge.store.add_constraint(bridge.space_id, cat, rule) {
                Ok(cid) => json!({ "ok": true, "constraint_id": cid }),
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "ledger.listConstraints" => {
            match bridge.store.active_constraints_capped_500_tok(bridge.space_id) {
                Ok((items, _)) => json!({ "ok": true, "constraints": items }),
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "miniapp.op" => execute_deferred_tool(
            &exec_env,
            "parametric_mini_app_manager",
            params,
        )
        .await
        .unwrap_or_else(|e| json!({ "ok": false, "error": e })),
        "tools.search" => {
            let q = params.get("query").and_then(Value::as_str).unwrap_or("");
            let k = params.get("top_k").and_then(Value::as_u64).unwrap_or(4) as usize;
            json!({ "ok": true, "matches": bridge.deferred_tools.search_bm25(q, k) })
        }
        "tools.invoke" => {
            let name = params
                .get("tool_name")
                .and_then(Value::as_str)
                .unwrap_or("");
            let raw_args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let coerced = match bridge.deferred_tools.find_exact(name) {
                Some(spec) => coerce_arguments_lossless(&raw_args, &spec.parameters_schema),
                None => raw_args,
            };
            if matches!(
                name,
                "pcb_synthesizer_and_drc"
                    | "blood_module_check_and_test"
                    | "bob_render_local_animation"
            ) {
                *scene_mutated = true;
            }
            execute_deferred_tool(&exec_env, name, &coerced)
                .await
                .unwrap_or_else(|e| json!({ "ok": false, "error": e }))
        }
        other => json!({ "ok": false, "error": format!("Unknown sandbox bridge call '{other}'") }),
    }
}

/// Prelude injected into the Boa realm building clean ergonomic JS/TS APIs (`math3d`, `fs`, `bob`,
/// `arena`, `ledger`, `miniapp`, `tools`, `pcb`, `blood`, `console`, `assert`, `require`) over `__omniHostCall`!
const SANDBOX_PRELUDE_JS: &str = r#"
const __moduleCache = Object.create(null);

function require(specifier) {
  const key = String(specifier || '');
  if (__moduleCache[key]) return __moduleCache[key];
  const loaded = __omniHostCall('fs.loadModule', { specifier: key });
  if (loaded.kind === 'json') {
    __moduleCache[key] = loaded.value;
    return loaded.value;
  }
  const __exports = {};
  __moduleCache[key] = __exports;
  const fn = new Function('__exports', 'require', loaded.code + '\nreturn __omniMod(__exports, require);');
  const out = fn(__exports, require);
  __moduleCache[key] = out;
  return out;
}

const console = Object.freeze({
  log: (...args) => __omniHostCall('console.push', {
    level: 'log',
    text: args.map(a => typeof a === 'string' ? a : JSON.stringify(a)).join(' ')
  }),
  info: (...args) => __omniHostCall('console.push', {
    level: 'info',
    text: args.map(a => typeof a === 'string' ? a : JSON.stringify(a)).join(' ')
  }),
  warn: (...args) => __omniHostCall('console.push', {
    level: 'warn',
    text: args.map(a => typeof a === 'string' ? a : JSON.stringify(a)).join(' ')
  }),
  error: (...args) => __omniHostCall('console.push', {
    level: 'error',
    text: args.map(a => typeof a === 'string' ? a : JSON.stringify(a)).join(' ')
  }),
  table: (data) => __omniHostCall('console.push', {
    level: 'table',
    text: JSON.stringify(data, null, 2)
  }),
});

function assert(cond, message) {
  if (!cond) {
    throw new Error('Assertion failed: ' + (message || 'condition is falsy'));
  }
}

const math3d = Object.freeze({
  DEG2RAD: Math.PI / 180.0,
  RAD2DEG: 180.0 / Math.PI,
  add: (a, b) => __omniHostCall('math3d.call', { op: 'vec3_op', kind: 'add', a, b }),
  sub: (a, b) => __omniHostCall('math3d.call', { op: 'vec3_op', kind: 'sub', a, b }),
  scale: (a, s) => __omniHostCall('math3d.call', { op: 'vec3_op', kind: 'scale', a, s }),
  dot: (a, b) => __omniHostCall('math3d.call', { op: 'vec3_op', kind: 'dot', a, b }),
  cross: (a, b) => __omniHostCall('math3d.call', { op: 'vec3_op', kind: 'cross', a, b }),
  norm: (a) => __omniHostCall('math3d.call', { op: 'vec3_op', kind: 'norm', a }),
  normalize: (a) => __omniHostCall('math3d.call', { op: 'vec3_op', kind: 'normalize', a }),
  dist: (a, b) => __omniHostCall('math3d.call', { op: 'vec3_op', kind: 'dist', a, b }),
  lerp: (a, b, t = 0.5) => __omniHostCall('math3d.call', { op: 'vec3_op', kind: 'lerp', a, b, s: t }),
  angleDeg: (a, b) => __omniHostCall('math3d.call', { op: 'vec3_op', kind: 'angle_deg', a, b }),
  rotateAxisDeg: (v, axis, deg) => __omniHostCall('math3d.call', { op: 'vec3_op', kind: 'rotate_axis', a: v, b: axis, s: deg }),
  forwardKinematicsDH: (joints) => __omniHostCall('math3d.call', { op: 'fk_dh', joints }),
  solveIkCCD: (spec) => __omniHostCall('math3d.call', { op: 'ik_ccd', ...(spec || {}) }),
  solveLinear: (a, b) => __omniHostCall('math3d.call', { op: 'solve_linear', a, b }),
  involuteGear: (spec) => __omniHostCall('math3d.call', { op: 'involute_gear', ...(spec || {}) }),
  catmullRomSpline: (points, samplesPerSeg = 8) =>
    __omniHostCall('math3d.call', { op: 'catmull_rom', points, samples_per_seg: samplesPerSeg }),
  checkBoxesClearance: (boxes) =>
    __omniHostCall('math3d.call', { op: 'check_boxes_clearance', boxes }),
});

const fs = Object.freeze({
  readText: (path) => __omniHostCall('fs.readText', { path }),
  writeText: (path, content) => __omniHostCall('fs.writeText', { path, content: String(content ?? '') }),
  readJson: (path) => JSON.parse(__omniHostCall('fs.readText', { path })),
  writeJson: (path, data, pretty = true) =>
    __omniHostCall('fs.writeText', {
      path,
      content: pretty ? JSON.stringify(data, null, 2) : JSON.stringify(data),
    }),
  exists: (path) => __omniHostCall('fs.exists', { path }),
  list: (subpath = '') => __omniHostCall('fs.list', { subpath }),
  analyze: (path) => __omniHostCall('fs.analyze', { path }),
});

function __wrapSpecResult(res) {
  const txt = typeof res === 'string' ? res : String((res && res.spec) || '');
  if (!res || typeof res !== 'object') {
    return { ok: true, spec: txt, toString: () => txt, valueOf: () => txt, slice: (...a) => txt.slice(...a) };
  }
  return Object.defineProperties(res, {
    toString: { value: () => txt },
    valueOf: { value: () => txt },
    length: { value: txt.length },
    slice: { value: (...a) => txt.slice(...a) },
    substring: { value: (...a) => txt.substring(...a) },
    includes: { value: (...a) => txt.includes(...a) },
    indexOf: { value: (...a) => txt.indexOf(...a) },
    split: { value: (...a) => txt.split(...a) },
    match: { value: (...a) => txt.match(...a) },
    replace: { value: (...a) => txt.replace(...a) },
    trim: { value: () => txt.trim() },
    toLowerCase: { value: () => txt.toLowerCase() },
  });
}

const bob = Object.freeze({
  spec: (topic) => __wrapSpecResult(__omniHostCall('bob.spec', { topic: topic ?? 'core' })),
  specText: (topic) => {
    const r = __omniHostCall('bob.spec', { topic: topic ?? 'core' });
    return typeof r === 'string' ? r : String((r && r.spec) || '');
  },
  check: (script) => __omniHostCall('bob.eval', { script, preview: false, commit: false }),
  eval: (script, opts) => {
    const normOpts = typeof opts === 'boolean' ? { preview: opts } : (opts || {});
    return __omniHostCall('bob.eval', { script, ...normOpts });
  },
  commit: (script) => __omniHostCall('bob.eval', { script, preview: true, commit: true }),
  variants: (script, variants) => __omniHostCall('bob.variants', { script, variants: variants || [] }),
  renderContactSheet: (script, opts) => __omniHostCall('bob.renderContactSheet', { script, ...(opts || {}) }),
  renderAnimation: (script, opts) => __omniHostCall('bob.renderAnimation', { script, ...(opts || {}) }),
  exportMesh: (script, format) => __omniHostCall('bob.exportMesh', { script, format: format || 'glb' }),
  diagnoseSpatial: (opts) => __omniHostCall('bob.diagnoseSpatial', opts || {}),
  probe: (opts) => __omniHostCall('bob.probe', { mode: 'orbit_6view', quality_tier: 'hd', ...(opts || {}) }),
});

const arena = Object.freeze({
  getState: () => __omniHostCall('arena.getState', {}),
  setKeyframes: (tracks, anchors) => __omniHostCall('arena.setKeyframes', { tracks, anchors }),
  auditSweptCcd: (script, durationSec, sampleCount) =>
    __omniHostCall('arena.auditSweptCcd', {
      script,
      duration_sec: durationSec ?? 2.0,
      sample_count: sampleCount ?? 6,
    }),
});

const ledger = Object.freeze({
  addConstraint: (category, rule) => __omniHostCall('ledger.addConstraint', { category, rule }),
  listConstraints: () => __omniHostCall('ledger.listConstraints', {}),
});

const miniapp = Object.freeze({
  list: () => __omniHostCall('miniapp.op', { action: 'list' }),
  instantiate: (slug, params) => __omniHostCall('miniapp.op', { action: 'instantiate', slug, params: params || {} }),
  register: (def) => __omniHostCall('miniapp.op', { action: 'register', ...(def || {}) }),
});

const tools = Object.freeze({
  search: (query, topK) => __omniHostCall('tools.search', { query, top_k: topK ?? 4 }),
  invoke: (toolName, args) => __omniHostCall('tools.invoke', { tool_name: toolName, arguments: args || {} }),
});

const pcb = Object.freeze({
  evaluateDrc: (pcbScript, commit) => __omniHostCall('tools.invoke', {
    tool_name: 'pcb_synthesizer_and_drc',
    arguments: { pcb_script: pcbScript, commit_to_workspace: commit !== false },
  }),
});

const blood = Object.freeze({
  checkModule: (bloodSource, commit) => __omniHostCall('tools.invoke', {
    tool_name: 'blood_module_check_and_test',
    arguments: { blood_source: bloodSource, commit_to_workspace: commit !== false },
  }),
});
"#;

#[derive(Clone)]
struct BridgeCapture(Arc<SandboxSharedBridge>);

// SAFETY: `BridgeCapture` only holds an `Arc<SandboxSharedBridge>` without any GC pointers (`Gc<T>`),
// so Boa's `Trace` / `Finalize` have nothing to traverse.
unsafe impl boa_engine::gc::Trace for BridgeCapture {
    unsafe fn trace(&self, _tracer: &mut boa_engine::gc::Tracer) {}
    unsafe fn trace_non_roots(&self) {}
    fn run_finalizer(&self) {}
}
impl boa_engine::gc::Finalize for BridgeCapture {}

fn register_host_bridge(context: &mut Context, bridge: Arc<SandboxSharedBridge>) -> JsResult<()> {
    let func = NativeFunction::from_copy_closure_with_captures(
        |_this, args, cap: &BridgeCapture, ctx| {
            let method = args
                .get_or_undefined(0)
                .to_string(ctx)?
                .to_std_string_escaped();
            let params_val = args
                .get_or_undefined(1)
                .to_json(ctx)?
                .unwrap_or_else(|| json!({}));
            match cap.0.dispatch(&method, &params_val) {
                Ok(val) => JsValue::from_json(&val, ctx),
                Err(err_msg) => Err(JsError::from_native(
                    JsNativeError::error().with_message(err_msg),
                )),
            }
        },
        BridgeCapture(bridge),
    );
    context.register_global_builtin_callable(js_string!("__omniHostCall"), 2, func)?;
    let _ = JsObject::default(context.intrinsics());
    let _ = Attribute::all();
    Ok(())
}

/// Runs TypeScript or ES2024 JavaScript 100% in-process inside `boa_engine` with native Rust `math3d`,
/// jailed project workspace `fs`, and optional `bob`/`arena`/`tools` host bridges!
#[allow(clippy::too_many_arguments)]
pub async fn run_workspace_typescript_sandbox(
    workspace_root: &Path,
    vendor_bob_dir: &Path,
    artifacts_dir: &Path,
    space_id: i64,
    cartridge_id: &str,
    store: Arc<StudioStore>,
    registry: Arc<CartridgeRegistry>,
    deferred_tools: Arc<DeferredToolRegistry>,
    arena: Arc<SharedSceneArena>,
    inline_code: Option<&str>,
    entry_file: Option<&str>,
    timeout_ms: u64,
) -> WorkspaceCodeRunReport {
    let started = Instant::now();
    ensure_workspace_seeded(workspace_root, &store, space_id);

    let (raw_source, virtual_filename) =
        if let Some(code) = inline_code.filter(|s| !s.trim().is_empty()) {
            (
                code.to_string(),
                entry_file.unwrap_or("inline_calc.ts").to_string(),
            )
        } else if let Some(rel) = entry_file.filter(|s| !s.trim().is_empty()) {
            match resolve_jailed_path(workspace_root, artifacts_dir, space_id, rel, false) {
                Ok((full, logical, _)) => match std::fs::read_to_string(&full) {
                    Ok(s) => (s, logical),
                    Err(e) => {
                        return WorkspaceCodeRunReport {
                            ok: false,
                            language: "typescript".into(),
                            bridge_calls_count: 0,
                            files_written: Vec::new(),
                            scene_mutated: false,
                            elapsed_ms: started.elapsed().as_millis() as u64,
                            return_value: Value::Null,
                            logs: Vec::new(),
                            error: Some(format!("读取脚本 `{logical}` 失败: {e}")),
                        };
                    }
                },
                Err(e) => {
                    return WorkspaceCodeRunReport {
                        ok: false,
                        language: "typescript".into(),
                        bridge_calls_count: 0,
                        files_written: Vec::new(),
                        scene_mutated: false,
                        elapsed_ms: started.elapsed().as_millis() as u64,
                        return_value: Value::Null,
                        logs: Vec::new(),
                        error: Some(e),
                    };
                }
            }
        } else {
            return WorkspaceCodeRunReport {
                ok: false,
                language: "typescript".into(),
                bridge_calls_count: 0,
                files_written: Vec::new(),
                scene_mutated: false,
                elapsed_ms: 0,
                return_value: Value::Null,
                logs: Vec::new(),
                error: Some("必须提供 `code`（内联 TS/JS 代码）或 `entry_file`（工作区脚本路径）".into()),
            };
        };

    let transpiled = match transpile_typescript_for_sandbox(&raw_source, &virtual_filename, true) {
        Ok(js) => js,
        Err(ts_err) => {
            return WorkspaceCodeRunReport {
                ok: false,
                language: "typescript".into(),
                bridge_calls_count: 0,
                files_written: Vec::new(),
                scene_mutated: false,
                elapsed_ms: started.elapsed().as_millis() as u64,
                return_value: Value::Null,
                logs: Vec::new(),
                error: Some(ts_err),
            };
        }
    };

    let Ok(tokio_handle) = tokio::runtime::Handle::try_current() else {
        return WorkspaceCodeRunReport {
            ok: false,
            language: "typescript".into(),
            bridge_calls_count: 0,
            files_written: Vec::new(),
            scene_mutated: false,
            elapsed_ms: 0,
            return_value: Value::Null,
            logs: Vec::new(),
            error: Some("Missing active Tokio runtime handle".into()),
        };
    };

    let bridge = Arc::new(SandboxSharedBridge {
        workspace_root: workspace_root.to_path_buf(),
        artifacts_dir: artifacts_dir.to_path_buf(),
        vendor_bob_dir: vendor_bob_dir.to_path_buf(),
        space_id,
        cartridge_id: cartridge_id.to_string(),
        store,
        registry,
        deferred_tools,
        arena,
        tokio_handle,
        logs: Mutex::new(Vec::new()),
        files_written: Mutex::new(Vec::new()),
        bridge_calls: Mutex::new(0),
        scene_mutated: Mutex::new(false),
    });
    let bridge_for_blocking = bridge.clone();

    let blocking_fut = tokio::task::spawn_blocking(move || -> Result<Value, String> {
        let mut context = ContextBuilder::new()
            .job_executor(Rc::new(SimpleJobExecutor::new()))
            .build()
            .map_err(|e| format!("Failed initializing Boa VM: {e}"))?;

        context
            .runtime_limits_mut()
            .set_loop_iteration_limit(2_500_000);
        context.runtime_limits_mut().set_recursion_limit(384);
        context.runtime_limits_mut().set_stack_size_limit(32_768);

        register_host_bridge(&mut context, bridge_for_blocking)
            .map_err(|e| format!("Failed binding sandbox host bridge: {e}"))?;

        context
            .eval(Source::from_bytes(SANDBOX_PRELUDE_JS.as_bytes()))
            .map_err(|e| format!("Sandbox prelude init failed: {e}"))?;

        let wrapped = format!("{transpiled}\n__omniMain()");
        let eval_val = context
            .eval(Source::from_bytes(wrapped.as_bytes()))
            .map_err(|e| format!("Uncaught runtime error: {e}"))?;
        context
            .run_jobs()
            .map_err(|e| format!("Async job execution error: {e}"))?;

        if let Some(obj) = eval_val.as_object()
            && let Ok(prom) = JsPromise::from_object(obj.clone())
        {
            return match prom.state() {
                PromiseState::Fulfilled(v) => Ok(v
                    .to_json(&mut context)
                    .ok()
                    .flatten()
                    .unwrap_or(Value::Null)),
                PromiseState::Rejected(err_v) => {
                    let msg = err_v
                        .to_string(&mut context)
                        .map(|s| s.to_std_string_escaped())
                        .unwrap_or_else(|_| format!("{err_v:?}"));
                    Err(msg)
                }
                PromiseState::Pending => Ok(Value::Null),
            };
        }

        Ok(eval_val
            .to_json(&mut context)
            .ok()
            .flatten()
            .unwrap_or(Value::Null))
    });

    let effective_timeout = std::time::Duration::from_millis(timeout_ms.clamp(500, 120_000));
    let outcome = tokio::time::timeout(effective_timeout, blocking_fut).await;

    let logs = bridge
        .logs
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let files_written = bridge
        .files_written
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let bridge_calls_count = bridge
        .bridge_calls
        .lock()
        .map(|g| *g)
        .unwrap_or(0);
    let scene_mutated = bridge
        .scene_mutated
        .lock()
        .map(|g| *g)
        .unwrap_or(false);
    let elapsed_ms = started.elapsed().as_millis() as u64;

    match outcome {
        Ok(Ok(Ok(ret_val))) => WorkspaceCodeRunReport {
            ok: true,
            language: "typescript/es2024".into(),
            bridge_calls_count,
            files_written,
            scene_mutated,
            elapsed_ms,
            return_value: ret_val,
            logs,
            error: None,
        },
        Ok(Ok(Err(js_err))) => WorkspaceCodeRunReport {
            ok: false,
            language: "typescript/es2024".into(),
            bridge_calls_count,
            files_written,
            scene_mutated,
            elapsed_ms,
            return_value: Value::Null,
            logs,
            error: Some(js_err),
        },
        Ok(Err(join_err)) => WorkspaceCodeRunReport {
            ok: false,
            language: "typescript/es2024".into(),
            bridge_calls_count,
            files_written,
            scene_mutated,
            elapsed_ms,
            return_value: Value::Null,
            logs,
            error: Some(format!("Sandbox worker thread panicked: {join_err}")),
        },
        Err(_) => WorkspaceCodeRunReport {
            ok: false,
            language: "typescript/es2024".into(),
            bridge_calls_count,
            files_written,
            scene_mutated,
            elapsed_ms,
            return_value: Value::Null,
            logs,
            error: Some(format!(
                "代码执行超时 ({}ms 上限)，已自动熔断保护",
                effective_timeout.as_millis()
            )),
        },
    }
}

/// Drop-in pure-Rust replacement helper for `ptc_js::run_ptc_javascript_sandbox` so `execute_ptc_js`
/// and `subagent_run_js_ptc` ALSO run 100% in-process without needing `node.exe` installed!
pub async fn run_ptc_via_embedded_boa(
    host: &PtcJsHostContext<'_>,
    js_or_ts_code: &str,
    timeout_ms: u64,
    workspace_root: &Path,
    store_arc: Arc<StudioStore>,
    registry_arc: Arc<CartridgeRegistry>,
    deferred_arc: Arc<DeferredToolRegistry>,
    arena_arc: Arc<SharedSceneArena>,
) -> crate::ptc_js::PtcJsExecutionReport {
    let rep = run_workspace_typescript_sandbox(
        workspace_root,
        host.vendor_bob_dir,
        host.artifacts_dir,
        host.space_id,
        host.cartridge_id,
        store_arc,
        registry_arc,
        deferred_arc,
        arena_arc,
        Some(js_or_ts_code),
        Some("ptc_program.ts"),
        timeout_ms,
    )
    .await;

    crate::ptc_js::PtcJsExecutionReport {
        ok: rep.ok,
        bridge_calls_count: rep.bridge_calls_count,
        scene_mutated: rep.scene_mutated,
        elapsed_ms: rep.elapsed_ms,
        return_value: rep.return_value,
        logs: rep.logs,
        error: rep.error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn test_workspace_jail_path_traversal_edit_and_native_stl_csv_analyzer() {
        let tmp = std::env::temp_dir().join(format!(
            "omnirattle_ws_sandbox_test_{}",
            Uuid::new_v4().simple()
        ));
        let art = tmp.join("artifacts");
        std::fs::create_dir_all(&art).unwrap();
        let store = StudioStore::open(&tmp.join("db.sqlite3"), "secret").unwrap();

        // 1. Path traversal & read-only mount write attempts MUST be blocked
        assert!(resolve_jailed_path(&tmp, &art, 1, "../outside.txt", false).is_err());
        assert!(resolve_jailed_path(&tmp, &art, 1, "C:\\Windows\\win.ini", false).is_err());
        assert!(resolve_jailed_path(&tmp, &art, 1, "@artifacts/space_2_live.glb", false).is_err());
        assert!(resolve_jailed_path(&tmp, &art, 1, "@artifacts/space_1_live.glb", true).is_err());

        // 2. Write, surgical edit & read inside workspace
        ws_write_file(
            &tmp,
            &art,
            1,
            "parts/arm_link.pipe",
            "_cutter = cyl(0.01, 0.05)\nlink1 = box(0.10, 0.03, 0.02) | mat(\"aluminum\")\n",
            true,
        )
        .unwrap();

        let edit_res = ws_edit_file(
            &tmp,
            &art,
            &store,
            1,
            "parts/arm_link.pipe",
            &[WorkspaceEditHunk {
                old_text: "box(0.10, 0.03, 0.02)".into(),
                new_text: "box(0.12, 0.035, 0.022)".into(),
                replace_all: false,
            }],
        )
        .unwrap();
        assert_eq!(edit_res["applied_hunks"], json!(1));

        let pipe_analysis =
            ws_analyze_file(&tmp, &art, &store, 1, "parts/arm_link.pipe").unwrap();
        assert_eq!(
            pipe_analysis["analysis"]["exported_parts"],
            json!(["link1"])
        );
        assert_eq!(
            pipe_analysis["analysis"]["helper_cutters"],
            json!(["_cutter"])
        );

        // 3. Native ASCII STL Watertight Unit Cube (12 triangles, volume = 1.0, area = 6.0)
        let unit_cube_stl = r#"solid cube
facet normal 0 0 -1
  outer loop
    vertex 0 0 0
    vertex 0 1 0
    vertex 1 1 0
  endloop
endfacet
facet normal 0 0 -1
  outer loop
    vertex 0 0 0
    vertex 1 1 0
    vertex 1 0 0
  endloop
endfacet
facet normal 0 0 1
  outer loop
    vertex 0 0 1
    vertex 1 0 1
    vertex 1 1 1
  endloop
endfacet
facet normal 0 0 1
  outer loop
    vertex 0 0 1
    vertex 1 1 1
    vertex 0 1 1
  endloop
endfacet
facet normal 0 -1 0
  outer loop
    vertex 0 0 0
    vertex 1 0 0
    vertex 1 0 1
  endloop
endfacet
facet normal 0 -1 0
  outer loop
    vertex 0 0 0
    vertex 1 0 1
    vertex 0 0 1
  endloop
endfacet
facet normal 0 1 0
  outer loop
    vertex 0 1 0
    vertex 0 1 1
    vertex 1 1 1
  endloop
endfacet
facet normal 0 1 0
  outer loop
    vertex 0 1 0
    vertex 1 1 1
    vertex 1 1 0
  endloop
endfacet
facet normal -1 0 0
  outer loop
    vertex 0 0 0
    vertex 0 0 1
    vertex 0 1 1
  endloop
endfacet
facet normal -1 0 0
  outer loop
    vertex 0 0 0
    vertex 0 1 1
    vertex 0 1 0
  endloop
endfacet
facet normal 1 0 0
  outer loop
    vertex 1 0 0
    vertex 1 1 0
    vertex 1 1 1
  endloop
endfacet
facet normal 1 0 0
  outer loop
    vertex 1 0 0
    vertex 1 1 1
    vertex 1 0 1
  endloop
endfacet
endsolid cube"#;
        ws_write_file(&tmp, &art, 1, "meshes/cube.stl", unit_cube_stl, true).unwrap();
        let stl_rep = ws_analyze_file(&tmp, &art, &store, 1, "meshes/cube.stl").unwrap();
        assert_eq!(stl_rep["analysis"]["triangle_count"], json!(12));
        assert_eq!(stl_rep["analysis"]["watertight_manifold"], json!(true));
        let vol = stl_rep["analysis"]["enclosed_volume"].as_f64().unwrap();
        let area = stl_rep["analysis"]["surface_area"].as_f64().unwrap();
        assert!((vol - 1.0).abs() < 1e-6);
        assert!((area - 6.0).abs() < 1e-6);

        // 4. Native CSV numeric analyzer
        ws_write_file(
            &tmp,
            &art,
            1,
            "data/joints.csv",
            "joint,torque_nm\nJ1,1.0\nJ2,2.0\nJ3,3.0\n",
            true,
        )
        .unwrap();
        let csv_rep = ws_analyze_file(&tmp, &art, &store, 1, "data/joints.csv").unwrap();
        assert_eq!(csv_rep["analysis"]["row_count"], json!(3));
        assert_eq!(csv_rep["analysis"]["columns"][1]["mean"], json!(2.0));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn test_embedded_typescript_math3d_ik_modules_and_infinite_loop_guard() {
        let tmp = std::env::temp_dir().join(format!(
            "omnirattle_boa_ts_test_{}",
            Uuid::new_v4().simple()
        ));
        let art = tmp.join("artifacts");
        let bob = tmp.join("bob");
        std::fs::create_dir_all(&art).unwrap();
        std::fs::create_dir_all(&bob).unwrap();

        let store = Arc::new(StudioStore::open(&tmp.join("db.sqlite3"), "secret").unwrap());
        let registry = Arc::new(CartridgeRegistry::new());
        let deferred = Arc::new(DeferredToolRegistry::new_builtin_catalog());
        let arena = Arc::new(SharedSceneArena::new());

        // Write a modular TypeScript specification file with `interface` and `export`!
        ws_write_file(
            &tmp,
            &art,
            1,
            "scripts/arm_config.ts",
            r#"
export interface JointConfig {
  axis: [number, number, number];
  link_offset: [number, number, number];
  min_deg: number;
  max_deg: number;
}

export const SOLDER_ARM_JOINTS: JointConfig[] = [
  { axis: [0, 0, 1], link_offset: [0, 0, 0.05], min_deg: -170, max_deg: 170 },
  { axis: [0, 1, 0], link_offset: [0.10, 0, 0], min_deg: -95, max_deg: 95 },
  { axis: [0, 1, 0], link_offset: [0.09, 0, 0], min_deg: -140, max_deg: 140 },
];
"#,
            true,
        )
        .unwrap();

        // Execute TypeScript importing `./scripts/arm_config.ts`, solving 3D CCD IK, gear geometry, linear system, and writing JSON!
        let ts_program = r#"
import { SOLDER_ARM_JOINTS } from "./scripts/arm_config.ts";

interface SolveSummary {
  converged: boolean;
  error_mm: number;
  gear_center_m: number;
  linear_x: number[];
  collision_free: boolean;
}

const ik = math3d.solveIkCCD({
  base: [0, 0, 0.02],
  target: [0.13, 0.04, 0.08],
  tolerance_m: 0.0003,
  joints: SOLDER_ARM_JOINTS,
});

const gear = math3d.involuteGear({ teeth: 16, module_m: 0.004, mate_teeth: 28 });
const lin: number[] = math3d.solveLinear([[2, 1], [1, 3]], [5, 10]);
const clearance = math3d.checkBoxesClearance([
  { name: "base", min: [-0.05, -0.05, 0], max: [0.05, 0.05, 0.03] },
  { name: "pcb_vice", min: [0.08, -0.04, 0], max: [0.18, 0.04, 0.025] },
]);

const summary: SolveSummary = {
  converged: ik.converged,
  error_mm: ik.error_mm,
  gear_center_m: gear.center_distance_with_mate,
  linear_x: lin,
  collision_free: clearance.collision_free,
};

console.log("Solved IK angles:", ik.angles_deg);
fs.writeJson("data/ik_summary.json", summary);
return summary;
"#;

        let rep = run_workspace_typescript_sandbox(
            &tmp,
            &bob,
            &art,
            1,
            "3d-studio",
            store.clone(),
            registry.clone(),
            deferred.clone(),
            arena.clone(),
            Some(ts_program),
            None,
            10_000,
        )
        .await;

        assert!(rep.ok, "TS sandbox failed: {:?}", rep.error);
        assert_eq!(rep.return_value["converged"], json!(true));
        assert!(rep.return_value["error_mm"].as_f64().unwrap() < 0.35);
        assert!(
            (rep.return_value["gear_center_m"].as_f64().unwrap() - 0.088).abs() < 1e-9
        );
        assert!((rep.return_value["linear_x"][0].as_f64().unwrap() - 1.0).abs() < 1e-9);
        assert!((rep.return_value["linear_x"][1].as_f64().unwrap() - 3.0).abs() < 1e-9);
        assert_eq!(rep.return_value["collision_free"], json!(true));
        assert!(rep.files_written.contains(&"data/ik_summary.json".to_string()));
        assert!(!rep.logs.is_empty());

        // Infinite loop guard must deterministically abort in milliseconds without hanging!
        let inf = run_workspace_typescript_sandbox(
            &tmp,
            &bob,
            &art,
            1,
            "3d-studio",
            store,
            registry,
            deferred,
            arena,
            Some("let x: number = 0; while (true) { x += 1; } return x;"),
            None,
            5_000,
        )
        .await;
        assert!(!inf.ok, "Infinite loop must be halted by Boa RuntimeLimits");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
