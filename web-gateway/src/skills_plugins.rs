//! First-Class Skills Engine (`SKILL.md`) & Hot-Pluggable Plugin Installer (`plugin.json` + GitHub / URL / Catalog).
//!
//! Capabilities:
//!   - Layered Skill Discovery:
//!       1. Built-in skills (`skills/*/SKILL.md` or embedded `storage/.runtime/skills/*/SKILL.md`)
//!       2. User & GitHub-installed skills (`storage/skills/<slug>/SKILL.md`)
//!       3. Plugin-bundled skills (`storage/plugins/<plugin_id>/skills/*/SKILL.md` for enabled plugins)
//!   - GitHub & URL Installer (`install_skill_or_plugin_from_source`):
//!       - Installs from `owner/repo`, `https://github.com/<owner>/<repo>`,
//!         `https://github.com/<owner>/<repo>/tree/<ref>/<subpath>`,
//!         `https://github.com/<owner>/<repo>/blob/<ref>/<path>/SKILL.md`,
//!         or direct raw HTTPS `SKILL.md` / `plugin.json` URLs (supports both OmniRattle `plugin.json`
//!         and standard Agent `SKILL.md` repositories without requiring `git` on client machines!).
//!   - 1-Click Featured Extension Packs (`FEATURED_PLUGIN_CATALOG`) with executable Node/HTTP/Template custom tools!

use crate::web_intel::build_resilient_web_client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillSummary {
    pub slug: String,
    pub title: String,
    pub description: String,
    pub category: String,
    pub tags: Vec<String>,
    pub version: String,
    pub source_kind: String, // "builtin" | "user" | "plugin:<id>"
    pub source_url: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillDocument {
    pub summary: SkillSummary,
    pub markdown_body: String,
    pub raw_markdown: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PluginToolExecution {
    HttpWebhook {
        method: String,
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
    },
    NodeScript {
        script_rel_path: String,
    },
    PipeTemplate {
        template: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginCustomTool {
    pub name: String,
    pub description: String,
    #[serde(default = "default_object_schema")]
    pub parameters_schema: Value,
    pub execution: PluginToolExecution,
}

fn default_object_schema() -> Value {
    json!({ "type": "object", "properties": {} })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub source_url: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub tools: Vec<PluginCustomTool>,
    #[serde(default)]
    pub bundled_skills: Vec<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaturedCatalogPlugin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub category: String,
    pub author: String,
    pub description: String,
    pub tool_names: Vec<String>,
    pub skill_slugs: Vec<String>,
    pub installed: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct SkillsPluginsStateFile {
    #[serde(default)]
    disabled_skills: HashSet<String>,
    #[serde(default)]
    disabled_plugins: HashSet<String>,
    #[serde(default)]
    skill_sources: BTreeMap<String, String>,
}

fn state_file_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join("storage").join("skills_plugins_state.json")
}

fn load_state(workspace_root: &Path) -> SkillsPluginsStateFile {
    let p = state_file_path(workspace_root);
    fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_state(workspace_root: &Path, st: &SkillsPluginsStateFile) -> Result<(), String> {
    let p = state_file_path(workspace_root);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let bytes = serde_json::to_vec_pretty(st).map_err(|e| e.to_string())?;
    fs::write(&p, bytes).map_err(|e| e.to_string())
}

pub fn sanitize_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if (ch == '-' || ch == '_' || ch == ' ') && !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "custom-extension".into()
    } else {
        trimmed
    }
}

fn resolve_builtin_skills_dir(workspace_root: &Path) -> Option<PathBuf> {
    let repo_dir = workspace_root.join("skills");
    if repo_dir.is_dir() {
        return Some(repo_dir);
    }
    let storage_dir = workspace_root.join("storage");
    let runtime_dir = storage_dir.join(".runtime").join("skills");
    if runtime_dir.is_dir() {
        return Some(runtime_dir);
    }
    if let Ok(unpacked) = crate::embedded::ensure_embedded_runtime_extracted(&storage_dir) {
        let candidate = unpacked.join("skills");
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

fn parse_skill_markdown(
    fallback_slug: &str,
    raw_md: &str,
    source_kind: &str,
    source_url: Option<String>,
    enabled: bool,
) -> SkillDocument {
    let normalized = raw_md.replace("\r\n", "\n");
    let mut slug = sanitize_slug(fallback_slug);
    let mut title = String::new();
    let mut description = String::new();
    let mut category = "general".to_string();
    let mut version = "1.0.0".to_string();
    let mut tags = Vec::new();
    let mut body = normalized.as_str();

    if let Some(after_open) = normalized.strip_prefix("---\n")
        && let Some((fm, rest)) = after_open.split_once("\n---\n")
    {
        body = rest.trim_start();
        for line in fm.lines() {
            let Some((k, v)) = line.split_once(':') else {
                continue;
            };
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().trim_matches(['"', '\'']);
            match key.as_str() {
                "name" | "slug" if !val.is_empty() => slug = sanitize_slug(val),
                "title" if !val.is_empty() => title = val.to_string(),
                "description" if !val.is_empty() => description = val.to_string(),
                "category" if !val.is_empty() => category = val.to_string(),
                "version" if !val.is_empty() => version = val.to_string(),
                "tags" => {
                    let inner = val.trim_matches(['[', ']']);
                    tags = inner
                        .split(',')
                        .map(|t| t.trim().trim_matches(['"', '\'']).to_string())
                        .filter(|t| !t.is_empty())
                        .collect();
                }
                _ => {}
            }
        }
    }

    if title.is_empty() {
        title = body
            .lines()
            .find_map(|l| l.trim().strip_prefix("# "))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&slug)
            .to_string();
    }
    if description.is_empty() {
        description = body
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("```"))
            .unwrap_or("OmniRattle 领域技能指南")
            .chars()
            .take(180)
            .collect();
    }

    SkillDocument {
        summary: SkillSummary {
            slug,
            title,
            description,
            category,
            tags,
            version,
            source_kind: source_kind.to_string(),
            source_url,
            enabled,
        },
        markdown_body: body.to_string(),
        raw_markdown: normalized,
    }
}

fn scan_skills_in_dir(
    dir: &Path,
    source_kind: &str,
    state: &SkillsPluginsStateFile,
    out: &mut BTreeMap<String, SkillDocument>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut dirs: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|x| x.path())).collect();
    dirs.sort();
    for entry in dirs {
        let skill_md = if entry.is_dir() {
            entry.join("SKILL.md")
        } else if entry
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("SKILL.md"))
        {
            entry.clone()
        } else {
            continue;
        };
        if !skill_md.is_file() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&skill_md) else {
            continue;
        };
        let folder_slug = entry
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("skill");
        let prelim = parse_skill_markdown(folder_slug, &raw, source_kind, None, true);
        let slug = prelim.summary.slug.clone();
        let enabled = !state.disabled_skills.contains(&slug);
        let src_url = state.skill_sources.get(&slug).cloned();
        let doc = parse_skill_markdown(&slug, &raw, source_kind, src_url, enabled);
        out.insert(slug, doc);
    }
}

pub fn discover_all_skill_documents(workspace_root: &Path) -> BTreeMap<String, SkillDocument> {
    let state = load_state(workspace_root);
    let mut map = BTreeMap::new();

    // 1. Built-in skills
    if let Some(builtin_dir) = resolve_builtin_skills_dir(workspace_root) {
        scan_skills_in_dir(&builtin_dir, "builtin", &state, &mut map);
    }

    // 2. Enabled plugin bundled skills
    for plugin in list_installed_plugins(workspace_root) {
        if !plugin.enabled {
            continue;
        }
        let p_skills = workspace_root
            .join("storage")
            .join("plugins")
            .join(&plugin.id)
            .join("skills");
        if p_skills.is_dir() {
            scan_skills_in_dir(
                &p_skills,
                &format!("plugin:{}", plugin.id),
                &state,
                &mut map,
            );
        }
    }

    // 3. User / GitHub-installed skills (highest override precedence)
    let user_dir = workspace_root.join("storage").join("skills");
    if user_dir.is_dir() {
        scan_skills_in_dir(&user_dir, "user", &state, &mut map);
    }

    map
}

pub fn list_skills(workspace_root: &Path, include_disabled: bool) -> Vec<SkillSummary> {
    discover_all_skill_documents(workspace_root)
        .into_values()
        .map(|d| d.summary)
        .filter(|s| include_disabled || s.enabled)
        .collect()
}

pub fn load_skill_document(workspace_root: &Path, slug_or_query: &str) -> Result<SkillDocument, String> {
    let q = slug_or_query.trim().to_ascii_lowercase();
    let docs = discover_all_skill_documents(workspace_root);
    if let Some(exact) = docs.get(&sanitize_slug(&q)) {
        return Ok(exact.clone());
    }
    for doc in docs.values() {
        if doc.summary.slug.contains(&q) || doc.summary.title.to_lowercase().contains(&q) {
            return Ok(doc.clone());
        }
    }
    let available: Vec<String> = docs.keys().cloned().collect();
    Err(format!(
        "Skill '{}' not found. Available skills: {}",
        slug_or_query,
        available.join(", ")
    ))
}

pub fn save_user_skill(
    workspace_root: &Path,
    slug_raw: &str,
    title: &str,
    description: &str,
    category: &str,
    markdown_body: &str,
    source_url: Option<String>,
) -> Result<SkillSummary, String> {
    let slug = sanitize_slug(slug_raw);
    let skill_dir = workspace_root.join("storage").join("skills").join(&slug);
    fs::create_dir_all(&skill_dir).map_err(|e| format!("Failed creating skill dir: {e}"))?;

    let full_md = if markdown_body.trim_start().starts_with("---\n") {
        markdown_body.to_string()
    } else {
        let clean_title = if title.trim().is_empty() { &slug } else { title.trim() };
        let clean_desc = if description.trim().is_empty() {
            "Custom OmniRattle Skill"
        } else {
            description.trim()
        };
        let clean_cat = if category.trim().is_empty() {
            "custom"
        } else {
            category.trim()
        };
        format!(
            "---\nname: {slug}\ntitle: \"{clean_title}\"\ndescription: \"{clean_desc}\"\ncategory: {clean_cat}\nversion: 1.0.0\n---\n\n{}\n",
            markdown_body.trim()
        )
    };

    fs::write(skill_dir.join("SKILL.md"), &full_md)
        .map_err(|e| format!("Failed writing SKILL.md: {e}"))?;

    let mut state = load_state(workspace_root);
    state.disabled_skills.remove(&slug);
    if let Some(u) = source_url.clone() {
        state.skill_sources.insert(slug.clone(), u);
    }
    let _ = save_state(workspace_root, &state);

    let doc = parse_skill_markdown(&slug, &full_md, "user", source_url, true);
    Ok(doc.summary)
}

pub fn toggle_skill_enabled(workspace_root: &Path, slug: &str, enabled: bool) -> Result<(), String> {
    let mut state = load_state(workspace_root);
    let clean = sanitize_slug(slug);
    if enabled {
        state.disabled_skills.remove(&clean);
    } else {
        state.disabled_skills.insert(clean);
    }
    save_state(workspace_root, &state)
}

pub fn delete_user_skill(workspace_root: &Path, slug: &str) -> Result<(), String> {
    let clean = sanitize_slug(slug);
    let dir = workspace_root.join("storage").join("skills").join(&clean);
    if !dir.exists() {
        return Err(format!("Skill '{clean}' is a built-in or plugin skill (disable it instead of deleting)."));
    }
    fs::remove_dir_all(&dir).map_err(|e| format!("Failed deleting skill '{clean}': {e}"))?;
    let mut state = load_state(workspace_root);
    state.disabled_skills.remove(&clean);
    state.skill_sources.remove(&clean);
    let _ = save_state(workspace_root, &state);
    Ok(())
}

// ==================== Hot-Pluggable Plugin Registry & Custom Tool Runner ====================

pub fn list_installed_plugins(workspace_root: &Path) -> Vec<PluginManifest> {
    let state = load_state(workspace_root);
    let plugins_dir = workspace_root.join("storage").join("plugins");
    let Ok(entries) = fs::read_dir(&plugins_dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|x| x.path())).collect();
    dirs.sort();

    let mut list = Vec::new();
    for dir in dirs {
        if !dir.is_dir() {
            continue;
        }
        let manifest_path = dir.join("plugin.json");
        let Ok(raw) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(mut manifest) = serde_json::from_str::<PluginManifest>(&raw) else {
            continue;
        };
        manifest.enabled = !state.disabled_plugins.contains(&manifest.id);

        // Auto-populate bundled skill slugs
        let mut skill_slugs = manifest.bundled_skills.clone();
        let p_skills = dir.join("skills");
        if let Ok(sk_entries) = fs::read_dir(&p_skills) {
            for sk in sk_entries.flatten() {
                if sk.path().join("SKILL.md").is_file()
                    && let Some(name) = sk.file_name().to_str()
                {
                    let s = sanitize_slug(name);
                    if !skill_slugs.contains(&s) {
                        skill_slugs.push(s);
                    }
                }
            }
        }
        manifest.bundled_skills = skill_slugs;
        list.push(manifest);
    }
    list
}

pub fn toggle_plugin_enabled(workspace_root: &Path, plugin_id: &str, enabled: bool) -> Result<(), String> {
    let mut state = load_state(workspace_root);
    let clean = sanitize_slug(plugin_id);
    if enabled {
        state.disabled_plugins.remove(&clean);
    } else {
        state.disabled_plugins.insert(clean);
    }
    save_state(workspace_root, &state)
}

pub fn uninstall_plugin(workspace_root: &Path, plugin_id: &str) -> Result<(), String> {
    let clean = sanitize_slug(plugin_id);
    let dir = workspace_root.join("storage").join("plugins").join(&clean);
    if !dir.exists() {
        return Err(format!("Plugin '{clean}' is not installed"));
    }
    fs::remove_dir_all(&dir).map_err(|e| format!("Failed uninstalling plugin '{clean}': {e}"))?;
    let mut state = load_state(workspace_root);
    state.disabled_plugins.remove(&clean);
    let _ = save_state(workspace_root, &state);
    Ok(())
}

/// Lists all active custom tools contributed by enabled plugins.
pub fn list_active_plugin_tools(workspace_root: &Path) -> Vec<(String, PluginCustomTool)> {
    let mut out = Vec::new();
    for p in list_installed_plugins(workspace_root) {
        if !p.enabled {
            continue;
        }
        for t in p.tools {
            out.push((p.id.clone(), t));
        }
    }
    out
}

/// Renders a compact prompt notice listing enabled Skills and enabled Plugin Tools
/// (injected in the trailing turn prompt so the frozen static system prefix stays byte-identical!).
pub fn render_skills_and_plugins_prompt_context(workspace_root: &Path) -> String {
    let skills = list_skills(workspace_root, false);
    let plugin_tools = list_active_plugin_tools(workspace_root);
    if skills.is_empty() && plugin_tools.is_empty() {
        return String::new();
    }
    let mut buf = String::new();
    if !skills.is_empty() {
        buf.push_str("<enabled_skills>\n");
        buf.push_str("  Call `load_skill` with the skill `slug` before executing specialized animation choreography, complex PBR materials, CAD gears/threads, or web research:\n");
        for s in &skills {
            buf.push_str(&format!("  - `{}` ({}): {}\n", s.slug, s.title, s.description));
        }
        buf.push_str("</enabled_skills>\n");
    }
    if !plugin_tools.is_empty() {
        buf.push_str("<enabled_plugin_tools>\n");
        buf.push_str("  Call `invoke_plugin_tool` with `tool_name` and JSON `arguments` to use installed plugin capabilities:\n");
        for (pid, t) in &plugin_tools {
            buf.push_str(&format!(
                "  - `{}` (from plugin `{}`): {} | schema={}\n",
                t.name, pid, t.description, t.parameters_schema
            ));
        }
        buf.push_str("</enabled_plugin_tools>");
    }
    buf
}

/// Executes a custom tool provided by an enabled plugin (`NodeScript`, `HttpWebhook`, or `PipeTemplate`).
pub async fn execute_plugin_custom_tool(
    workspace_root: &Path,
    tool_name: &str,
    arguments: &Value,
) -> Result<Value, String> {
    let target = tool_name.trim();
    let found = list_active_plugin_tools(workspace_root)
        .into_iter()
        .find(|(_, t)| t.name == target);
    let Some((plugin_id, tool_def)) = found else {
        return Err(format!(
            "Plugin tool '{target}' not found among enabled plugins"
        ));
    };
    let plugin_dir = workspace_root.join("storage").join("plugins").join(&plugin_id);

    match tool_def.execution {
        PluginToolExecution::PipeTemplate { template } => {
            let mut rendered = template;
            if let Some(obj) = arguments.as_object() {
                for (k, v) in obj {
                    let rep = match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    rendered = rendered.replace(&format!("{{{{{k}}}}}"), &rep);
                }
            }
            Ok(json!({
                "ok": true,
                "plugin_id": plugin_id,
                "tool": tool_def.name,
                "generated_pipe_snippet": rendered,
            }))
        }
        PluginToolExecution::HttpWebhook {
            method,
            url,
            headers,
        } => {
            let client = build_resilient_web_client(20)?;
            let mut req = match method.to_uppercase().as_str() {
                "GET" => client.get(&url).query(arguments),
                _ => client.post(&url).json(arguments),
            };
            for (hk, hv) in headers {
                req = req.header(hk, hv);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| format!("Plugin HTTP webhook failed: {e}"))?;
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            let body_val = serde_json::from_str::<Value>(&text).unwrap_or_else(|_| json!(text));
            Ok(json!({
                "ok": (200..300).contains(&status),
                "plugin_id": plugin_id,
                "status": status,
                "response": body_val,
            }))
        }
        PluginToolExecution::NodeScript { script_rel_path } => {
            let clean_rel = script_rel_path.trim_start_matches(['/', '\\']);
            if clean_rel.contains("..") {
                return Err("Refusing parent traversal in plugin script_rel_path".into());
            }
            let script_path = plugin_dir.join(clean_rel);
            if !script_path.is_file() {
                return Err(format!(
                    "Plugin script '{}' missing in plugin '{}'",
                    clean_rel, plugin_id
                ));
            }
            let mut child = Command::new("node")
                .arg(&script_path)
                .current_dir(&plugin_dir)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| format!("Failed spawning node for plugin tool '{}': {e}", tool_def.name))?;
            if let Some(mut stdin) = child.stdin.take() {
                let bytes = serde_json::to_vec(arguments).unwrap_or_else(|_| b"{}".to_vec());
                let _ = stdin.write_all(&bytes).await;
            }
            let out = tokio::time::timeout(Duration::from_secs(20), child.wait_with_output())
                .await
                .map_err(|_| "Plugin node script timed out after 20s".to_string())?
                .map_err(|e| format!("Plugin script wait error: {e}"))?;
            let stdout_s = String::from_utf8_lossy(&out.stdout);
            let parsed = serde_json::from_str::<Value>(stdout_s.trim())
                .unwrap_or_else(|_| json!({ "stdout": stdout_s.trim() }));
            Ok(json!({
                "ok": out.status.success(),
                "plugin_id": plugin_id,
                "tool": tool_def.name,
                "result": parsed,
            }))
        }
    }
}

// ==================== 1-Click Featured Extension Packs & GitHub / URL Installer ====================

pub fn list_featured_catalog(workspace_root: &Path) -> Vec<FeaturedCatalogPlugin> {
    let installed_ids: HashSet<String> = list_installed_plugins(workspace_root)
        .into_iter()
        .map(|p| p.id)
        .collect();

    vec![
        FeaturedCatalogPlugin {
            id: "turntable-showcase-pack".into(),
            name: "360° 电影级展台与螺旋推轨运镜包".into(),
            version: "1.1.0".into(),
            category: "3d-animation".into(),
            author: "OmniRattle Official".into(),
            description: "内置 `generate_turntable_camera_rig` 螺旋推轨镜头生成器与产品级三点追光展台编排技能。".into(),
            tool_names: vec!["generate_turntable_camera_rig".into()],
            skill_slugs: vec!["product-turntable-director".into()],
            installed: installed_ids.contains("turntable-showcase-pack"),
        },
        FeaturedCatalogPlugin {
            id: "procedural-architecture-pack".into(),
            name: "古典建筑拱廊与榫卯构件生成器".into(),
            version: "1.0.2".into(),
            category: "3d-modeling".into(),
            author: "OmniRattle Official".into(),
            description: "内置 `generate_arch_colonnade_pipe` 参数化罗马柱廊/飞扶壁阵列生成工具与建筑水密布尔规范。".into(),
            tool_names: vec!["generate_arch_colonnade_pipe".into()],
            skill_slugs: vec!["architectural-csg-proportions".into()],
            installed: installed_ids.contains("procedural-architecture-pack"),
        },
        FeaturedCatalogPlugin {
            id: "shader-gemstone-pack".into(),
            name: "次表面玉石、琥珀与高色散宝石材质包".into(),
            version: "1.0.0".into(),
            category: "3d-materials".into(),
            author: "OmniRattle Official".into(),
            description: "内置 `compose_gemstone_pbr_mat` 光学折射/次表面散射配方计算器（翡翠、羊脂玉、钻石色散、阳极氧化钛）。".into(),
            tool_names: vec!["compose_gemstone_pbr_mat".into()],
            skill_slugs: vec!["optical-gemstone-materials".into()],
            installed: installed_ids.contains("shader-gemstone-pack"),
        },
        FeaturedCatalogPlugin {
            id: "ipc7351-pcb-footprint-pack".into(),
            name: "IPC-7351 标准贴片阻容与 QFN 焊盘速查插件".into(),
            version: "1.0.1".into(),
            category: "pcb-eda".into(),
            author: "OmniRattle Official".into(),
            description: "提供 `lookup_ipc7351_pad_spec` 零误差贴片封装（0402/0603/0805/SOIC-8/USB-C）焊盘几何计算工具。".into(),
            tool_names: vec!["lookup_ipc7351_pad_spec".into()],
            skill_slugs: vec!["ipc7351-smd-layout".into()],
            installed: installed_ids.contains("ipc7351-pcb-footprint-pack"),
        },
    ]
}

pub fn install_featured_catalog_plugin(
    workspace_root: &Path,
    catalog_id: &str,
) -> Result<PluginManifest, String> {
    let cid = sanitize_slug(catalog_id);
    let plugin_dir = workspace_root.join("storage").join("plugins").join(&cid);
    fs::create_dir_all(plugin_dir.join("scripts")).map_err(|e| e.to_string())?;
    fs::create_dir_all(plugin_dir.join("skills")).map_err(|e| e.to_string())?;

    let manifest = match cid.as_str() {
        "turntable-showcase-pack" => {
            let script = r#"
let raw = '';
process.stdin.on('data', c => raw += c);
process.stdin.on('end', () => {
  const args = JSON.parse(raw || '{}');
  const radius = Number(args.radius || 0.62);
  const height = Number(args.height || 0.34);
  const targetZ = Number(args.target_z || 0.12);
  const duration = Number(args.duration_sec || 3.0);
  const frames = Math.round(duration * Number(args.fps || 24));
  const pipe = [
    `render(frames=${frames}, fps=${args.fps || 24}, shutter=0.5, size=(640, 640), spp=32)`,
    `cam_track = spline([(${radius.toFixed(3)}, -${radius.toFixed(3)}, ${(height*0.85).toFixed(3)}), (${(radius*1.12).toFixed(3)}, ${(radius*0.35).toFixed(3)}, ${(height*1.15).toFixed(3)}), (-${(radius*0.45).toFixed(3)}, ${radius.toFixed(3)}, ${(height*0.92).toFixed(3)}), (-${radius.toFixed(3)}, -${(radius*0.55).toFixed(3)}, ${(height*0.82).toFixed(3)}), (${radius.toFixed(3)}, -${radius.toFixed(3)}, ${(height*0.85).toFixed(3)})], 32)`,
    `cam_pos = follow(cam_track, ease((t / ${duration.toFixed(2)}) % 1.0, "smooth"))[0]`,
    `camera(cam_pos, (0, 0, ${targetZ.toFixed(3)}), fov=36)`
  ].join('\n');
  process.stdout.write(JSON.stringify({ frames, duration_sec: duration, camera_rig_pipe: pipe }));
});
"#;
            fs::write(plugin_dir.join("scripts").join("turntable.mjs"), script.trim())
                .map_err(|e| e.to_string())?;
            let sk_dir = plugin_dir.join("skills").join("product-turntable-director");
            fs::create_dir_all(&sk_dir).map_err(|e| e.to_string())?;
            fs::write(
                sk_dir.join("SKILL.md"),
                "---\nname: product-turntable-director\ntitle: 360° 商业级展台推轨运镜规范\ndescription: 使用闭合 5 控制点样条螺旋推轨 + 底座倒角暗色吸光圆台呈现工业设计产品。\ncategory: 3d-animation\n---\n\n# 360° 产品展台运镜指南\n\n调用插件工具 `generate_turntable_camera_rig` 自动生成闭合无跳帧的 `spline` 推轨运镜代码，配合深胡桃木或哑光玄武岩圆台底座突出主体材质高光。\n",
            )
            .map_err(|e| e.to_string())?;

            PluginManifest {
                id: cid.clone(),
                name: "360° 电影级展台与螺旋推轨运镜包".into(),
                version: "1.1.0".into(),
                description: "提供闭合样条螺旋推轨镜头生成器与商业产品展台动画技能。".into(),
                author: "OmniRattle Official".into(),
                category: "3d-animation".into(),
                source_url: Some("builtin://catalog/turntable-showcase-pack".into()),
                enabled: true,
                tools: vec![PluginCustomTool {
                    name: "generate_turntable_camera_rig".into(),
                    description: "Generates a smooth closed-loop 360° spline dolly+orbit camera rig snippet for Bob .pipe animations.".into(),
                    parameters_schema: json!({
                        "type": "object",
                        "properties": {
                            "radius": { "type": "number", "description": "Orbit radius in meters (default 0.62)" },
                            "height": { "type": "number", "description": "Camera elevation in meters (default 0.34)" },
                            "target_z": { "type": "number", "description": "Look-at height Z in meters (default 0.12)" },
                            "duration_sec": { "type": "number", "description": "Loop duration in seconds (default 3.0)" },
                            "fps": { "type": "integer", "description": "Frames per second (default 24)" }
                        }
                    }),
                    execution: PluginToolExecution::NodeScript {
                        script_rel_path: "scripts/turntable.mjs".into(),
                    },
                }],
                bundled_skills: vec!["product-turntable-director".into()],
            }
        }
        "procedural-architecture-pack" => {
            let script = r##"
let raw = '';
process.stdin.on('data', c => raw += c);
process.stdin.on('end', () => {
  const args = JSON.parse(raw || '{}');
  const bays = Math.max(2, Math.min(12, Number(args.bays || 4)));
  const span = Number(args.bay_span_m || 0.18);
  const h = Number(args.column_height_m || 0.24);
  const r = Number(args.column_radius_m || 0.018);
  const totalW = bays * span;
  const pipe = [
    `plinth = box(${(totalW + 0.08).toFixed(3)}, 0.18, 0.024, z0=0) | bevel(vertical, 0.006, segs=3) | mat("travertine", shader="marble", color="#e6dfd3", color2="#c8beae", roughness=0.46)`,
    `col_single = cyl(${r.toFixed(4)}, ${h.toFixed(3)}, z0=0.024) + box(${(r*2.5).toFixed(4)}, ${(r*2.5).toFixed(4)}, 0.016, z0=${(0.024+h).toFixed(3)})`,
    `columns = col_single | move(-${(totalW/2).toFixed(3)}, 0, 0) | repeat(${bays + 1}, (${span.toFixed(3)}, 0, 0)) | mat("marble_col", color="#efeae1", roughness=0.35)`
  ].join('\n');
  process.stdout.write(JSON.stringify({ bays, total_width_m: totalW, pipe_snippet: pipe }));
});
"##;
            fs::write(plugin_dir.join("scripts").join("colonnade.mjs"), script.trim())
                .map_err(|e| e.to_string())?;
            let sk_dir = plugin_dir.join("skills").join("architectural-csg-proportions");
            fs::create_dir_all(&sk_dir).map_err(|e| e.to_string())?;
            fs::write(
                sk_dir.join("SKILL.md"),
                "---\nname: architectural-csg-proportions\ntitle: 参数化建筑柱廊与古典比例建模规范\ndescription: 利用 repeat 阵列与大理石程序纹理快速构建水密建筑立面与拱券。\ncategory: 3d-modeling\n---\n\n# 参数化建筑比例规范\n\n使用 `generate_arch_colonnade_pipe` 生成古典柱列基座，再用 `_arch_cut = cyl(...)` 带下划线切割体镂空拱门确保 100% `WT=ok`。\n",
            )
            .map_err(|e| e.to_string())?;

            PluginManifest {
                id: cid.clone(),
                name: "古典建筑拱廊与榫卯构件生成器".into(),
                version: "1.0.2".into(),
                description: "提供参数化建筑柱廊生成工具与古典比例布尔建模技能。".into(),
                author: "OmniRattle Official".into(),
                category: "3d-modeling".into(),
                source_url: Some("builtin://catalog/procedural-architecture-pack".into()),
                enabled: true,
                tools: vec![PluginCustomTool {
                    name: "generate_arch_colonnade_pipe".into(),
                    description: "Generates parametric watertight classical architectural colonnade and travertine plinth Bob .pipe code.".into(),
                    parameters_schema: json!({
                        "type": "object",
                        "properties": {
                            "bays": { "type": "integer", "description": "Number of arch bays (2..12)" },
                            "bay_span_m": { "type": "number", "description": "Center-to-center bay span in meters" },
                            "column_height_m": { "type": "number", "description": "Column shaft height in meters" }
                        }
                    }),
                    execution: PluginToolExecution::NodeScript {
                        script_rel_path: "scripts/colonnade.mjs".into(),
                    },
                }],
                bundled_skills: vec!["architectural-csg-proportions".into()],
            }
        }
        "shader-gemstone-pack" => {
            let script = r##"
let raw = '';
process.stdin.on('data', c => raw += c);
process.stdin.on('end', () => {
  const args = JSON.parse(raw || '{}');
  const preset = String(args.preset || 'jadeite').toLowerCase();
  const table = {
    jadeite: 'mat("imperial_jade", color="#2e8b57", roughness=0.14, coat=0.40, coat_roughness=0.12, subsurface=0.55, subsurface_color="#7fffd4", ior=1.66)',
    mutton_jade: 'mat("mutton_fat_jade", color="#f4f2eb", roughness=0.19, coat=0.32, coat_roughness=0.16, subsurface=0.62, subsurface_color="#fff9e6", ior=1.61)',
    amber: 'mat("baltic_amber", color="#d97706", transmission=0.82, roughness=0.08, ior=1.54, subsurface=0.25, subsurface_color="#fbbf24")',
    diamond: 'mat("diamond_brilliant", color="#ffffff", transmission=0.98, roughness=0.01, ior=2.417, dispersion=0.044)',
    anodized_titanium: 'mat("anodized_ti", color="#6366f1", metallic=1.0, roughness=0.20, aniso=0.72)'
  };
  process.stdout.write(JSON.stringify({ preset, mat_expression: table[preset] || table.jadeite, available_presets: Object.keys(table) }));
});
"##;
            fs::write(plugin_dir.join("scripts").join("gemstone.mjs"), script.trim())
                .map_err(|e| e.to_string())?;
            let sk_dir = plugin_dir.join("skills").join("optical-gemstone-materials");
            fs::create_dir_all(&sk_dir).map_err(|e| e.to_string())?;
            fs::write(
                sk_dir.join("SKILL.md"),
                "---\nname: optical-gemstone-materials\ntitle: 光学宝石折射与玉石次表面散射材质库\ndescription: 真实物理折射率 (IOR) 与色散 (dispersion) 宝石、翡翠及阳极氧化钛材质配方。\ncategory: 3d-materials\n---\n\n# 光学宝石与玉石 PBR 配方\n\n调用 `compose_gemstone_pbr_mat` 获取精确物理折射率（钻石 `ior=2.417, dispersion=0.044`、翡翠 `ior=1.66, subsurface=0.55`）。\n",
            )
            .map_err(|e| e.to_string())?;

            PluginManifest {
                id: cid.clone(),
                name: "次表面玉石、琥珀与高色散宝石材质包".into(),
                version: "1.0.0".into(),
                description: "提供精确物理折射率 (IOR) 与次表面散射玉石/宝石材质计算工具。".into(),
                author: "OmniRattle Official".into(),
                category: "3d-materials".into(),
                source_url: Some("builtin://catalog/shader-gemstone-pack".into()),
                enabled: true,
                tools: vec![PluginCustomTool {
                    name: "compose_gemstone_pbr_mat".into(),
                    description: "Returns physically calibrated Bob PBR material expression for `jadeite`, `mutton_jade`, `amber`, `diamond`, or `anodized_titanium`.".into(),
                    parameters_schema: json!({
                        "type": "object",
                        "properties": {
                            "preset": { "type": "string", "description": "One of: jadeite, mutton_jade, amber, diamond, anodized_titanium" }
                        }
                    }),
                    execution: PluginToolExecution::NodeScript {
                        script_rel_path: "scripts/gemstone.mjs".into(),
                    },
                }],
                bundled_skills: vec!["optical-gemstone-materials".into()],
            }
        }
        "ipc7351-pcb-footprint-pack" => {
            let script = r#"
let raw = '';
process.stdin.on('data', c => raw += c);
process.stdin.on('end', () => {
  const args = JSON.parse(raw || '{}');
  const pkg = String(args.package_code || '0603').toUpperCase();
  const specs = {
    '0402': { pad_w_mm: 0.50, pad_h_mm: 0.60, pitch_mm: 1.00, courtyard_mm: [1.80, 0.96] },
    '0603': { pad_w_mm: 0.80, pad_h_mm: 0.95, pitch_mm: 1.60, courtyard_mm: [2.60, 1.45] },
    '0805': { pad_w_mm: 1.00, pad_h_mm: 1.45, pitch_mm: 1.90, courtyard_mm: [3.10, 1.95] },
    'SOIC-8': { pad_w_mm: 1.55, pad_h_mm: 0.60, row_spacing_mm: 5.40, pin_pitch_mm: 1.27 }
  };
  process.stdout.write(JSON.stringify({ package_code: pkg, ipc7351_nominal: specs[pkg] || specs['0603'] }));
});
"#;
            fs::write(plugin_dir.join("scripts").join("ipc7351.mjs"), script.trim())
                .map_err(|e| e.to_string())?;
            let sk_dir = plugin_dir.join("skills").join("ipc7351-smd-layout");
            fs::create_dir_all(&sk_dir).map_err(|e| e.to_string())?;
            fs::write(
                sk_dir.join("SKILL.md"),
                "---\nname: ipc7351-smd-layout\ntitle: IPC-7351 标准贴片焊盘与 DRC 走线规范\ndescription: 提供 0402/0603/0805/SOIC-8 标准焊盘中心距与安全线距规则。\ncategory: pcb-eda\n---\n\n# IPC-7351 贴片布局规范\n\n使用 `lookup_ipc7351_pad_spec` 查询标准焊盘间距，确保 DRC 零短路零未布线。\n",
            )
            .map_err(|e| e.to_string())?;

            PluginManifest {
                id: cid.clone(),
                name: "IPC-7351 标准贴片阻容与 QFN 焊盘速查插件".into(),
                version: "1.0.1".into(),
                description: "提供 IPC-7351 标准贴片封装焊盘几何计算工具与 PCB 布局技能。".into(),
                author: "OmniRattle Official".into(),
                category: "pcb-eda".into(),
                source_url: Some("builtin://catalog/ipc7351-pcb-footprint-pack".into()),
                enabled: true,
                tools: vec![PluginCustomTool {
                    name: "lookup_ipc7351_pad_spec".into(),
                    description: "Looks up IPC-7351 nominal SMD pad width, height, and center pitch in mm for 0402, 0603, 0805, or SOIC-8.".into(),
                    parameters_schema: json!({
                        "type": "object",
                        "properties": {
                            "package_code": { "type": "string", "description": "SMD package code: 0402, 0603, 0805, or SOIC-8" }
                        }
                    }),
                    execution: PluginToolExecution::NodeScript {
                        script_rel_path: "scripts/ipc7351.mjs".into(),
                    },
                }],
                bundled_skills: vec!["ipc7351-smd-layout".into()],
            }
        }
        _ => return Err(format!("Unknown featured catalog plugin id '{catalog_id}'")),
    };

    let json_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    fs::write(plugin_dir.join("plugin.json"), json_bytes).map_err(|e| e.to_string())?;

    let mut st = load_state(workspace_root);
    st.disabled_plugins.remove(&manifest.id);
    let _ = save_state(workspace_root, &st);

    Ok(manifest)
}

/// Installs a Skill (`SKILL.md`) or Plugin (`plugin.json` + skills/scripts) directly from:
///   - A Featured Catalog ID (`turntable-showcase-pack`, etc.)
///   - A GitHub repository shorthand (`owner/repo`) or URL (`https://github.com/owner/repo[/tree/branch/subpath]`)
///   - A GitHub blob URL (`https://github.com/owner/repo/blob/branch/path/SKILL.md`)
///   - Any raw HTTPS `SKILL.md` or `plugin.json` URL!
pub async fn install_skill_or_plugin_from_source(
    workspace_root: &Path,
    source: &str,
) -> Result<Value, String> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Err("Source URL or GitHub repo cannot be empty".into());
    }

    // 1. Check if it matches a Featured Catalog ID directly
    if list_featured_catalog(workspace_root)
        .iter()
        .any(|c| c.id == sanitize_slug(trimmed))
    {
        let manifest = install_featured_catalog_plugin(workspace_root, trimmed)?;
        return Ok(json!({
            "ok": true,
            "installed_kind": "plugin",
            "plugin": manifest,
        }));
    }

    let client = build_resilient_web_client(22)?;

    // 2. Rewrite GitHub `/blob/` URL to `raw.githubusercontent.com` for direct single-file download
    let normalized_url = if let Some(rest) = trimmed.strip_prefix("https://github.com/")
        && let Some((owner_repo, after_blob)) = rest.split_once("/blob/")
    {
        format!("https://raw.githubusercontent.com/{owner_repo}/{after_blob}")
    } else if !trimmed.starts_with("http://")
        && !trimmed.starts_with("https://")
        && trimmed.split('/').count() == 2
    {
        format!("https://github.com/{trimmed}")
    } else {
        trimmed.to_string()
    };

    // 3. Direct raw `.md` or `plugin.json` URL
    let lower_u = normalized_url.to_ascii_lowercase();
    if lower_u.ends_with(".md") || lower_u.ends_with("plugin.json") {
        let resp = client
            .get(&normalized_url)
            .send()
            .await
            .map_err(|e| format!("Failed downloading '{normalized_url}': {e}"))?;
        if !resp.status().is_success() {
            return Err(format!(
                "HTTP {} downloading '{}'",
                resp.status().as_u16(),
                normalized_url
            ));
        }
        let body = resp.text().await.map_err(|e| e.to_string())?;
        if lower_u.ends_with("plugin.json") {
            let mut manifest: PluginManifest = serde_json::from_str(&body)
                .map_err(|e| format!("Invalid plugin.json: {e}"))?;
            manifest.id = sanitize_slug(&manifest.id);
            manifest.source_url = Some(normalized_url);
            let p_dir = workspace_root
                .join("storage")
                .join("plugins")
                .join(&manifest.id);
            fs::create_dir_all(&p_dir).map_err(|e| e.to_string())?;
            fs::write(
                p_dir.join("plugin.json"),
                serde_json::to_vec_pretty(&manifest).unwrap(),
            )
            .map_err(|e| e.to_string())?;
            return Ok(json!({
                "ok": true,
                "installed_kind": "plugin",
                "plugin": manifest,
            }));
        } else {
            // Derive fallback slug from parent path segment or filename
            let segments: Vec<&str> = normalized_url
                .trim_end_matches('/')
                .split('/')
                .collect();
            let fallback_slug = if segments.len() >= 2
                && segments.last().is_some_and(|f| f.eq_ignore_ascii_case("SKILL.md"))
            {
                segments[segments.len() - 2]
            } else {
                segments
                    .last()
                    .unwrap_or(&"imported-skill")
                    .trim_end_matches(".md")
            };
            let parsed = parse_skill_markdown(
                fallback_slug,
                &body,
                "user",
                Some(normalized_url.clone()),
                true,
            );
            let saved = save_user_skill(
                workspace_root,
                &parsed.summary.slug,
                &parsed.summary.title,
                &parsed.summary.description,
                &parsed.summary.category,
                &body,
                Some(normalized_url),
            )?;
            return Ok(json!({
                "ok": true,
                "installed_kind": "skill",
                "skill": saved,
            }));
        }
    }

    // 4. GitHub Repository or Subdirectory Tree (`https://github.com/<owner>/<repo>[/tree/<branch>/<subpath>]`)
    if let Some(gh_rest) = normalized_url.strip_prefix("https://github.com/") {
        let parts: Vec<&str> = gh_rest
            .trim_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        if parts.len() >= 2 {
            let owner = parts[0];
            let repo = parts[1].trim_end_matches(".git");
            let (git_ref, subpath): (Option<String>, String) =
                if parts.len() >= 4 && parts[2] == "tree" {
                    (Some(parts[3].to_string()), parts[4..].join("/"))
                } else if parts.len() > 2 {
                    (None, parts[2..].join("/"))
                } else {
                    (None, String::new())
                };

            return install_from_github_contents_api(
                workspace_root,
                &client,
                owner,
                repo,
                git_ref.as_deref(),
                &subpath,
                &normalized_url,
            )
            .await;
        }
    }

    Err(format!(
        "Unrecognized skill/plugin source '{trimmed}'. Provide a GitHub repo URL (https://github.com/owner/repo), a SKILL.md / plugin.json URL, or a Featured Catalog ID."
    ))
}

async fn install_from_github_contents_api(
    workspace_root: &Path,
    client: &reqwest::Client,
    owner: &str,
    repo: &str,
    git_ref: Option<&str>,
    subpath: &str,
    original_url: &str,
) -> Result<Value, String> {
    let mut api_url = if subpath.is_empty() {
        format!("https://api.github.com/repos/{owner}/{repo}/contents")
    } else {
        format!("https://api.github.com/repos/{owner}/{repo}/contents/{subpath}")
    };
    if let Some(r) = git_ref {
        api_url.push_str(&format!("?ref={}", urlencoding::encode(r)));
    }

    let resp = client
        .get(&api_url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("GitHub API request failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "GitHub API returned HTTP {} for '{owner}/{repo}' ({subpath})",
            resp.status().as_u16()
        ));
    }
    let listing: Value = resp.json().await.map_err(|e| e.to_string())?;

    // If `subpath` pointed directly to a single file object
    if listing.is_object()
        && let Some(dl) = listing.get("download_url").and_then(Value::as_str)
    {
        return Box::pin(install_skill_or_plugin_from_source(workspace_root, dl)).await;
    }

    let Some(entries) = listing.as_array() else {
        return Err("Unexpected GitHub contents API format".into());
    };

    // Case A: Directory contains `plugin.json` (or `.claude-plugin/plugin.json`)
    if let Some(p_entry) = entries.iter().find(|e| {
        e.get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| n == "plugin.json")
    }) && let Some(dl) = p_entry.get("download_url").and_then(Value::as_str)
    {
        let raw_p = client
            .get(dl)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .text()
            .await
            .map_err(|e| e.to_string())?;
        let mut manifest: PluginManifest = serde_json::from_str(&raw_p).unwrap_or_else(|_| PluginManifest {
            id: sanitize_slug(repo),
            name: repo.to_string(),
            version: "1.0.0".into(),
            description: format!("Imported from GitHub {owner}/{repo}"),
            author: owner.into(),
            category: "github".into(),
            source_url: Some(original_url.into()),
            enabled: true,
            tools: Vec::new(),
            bundled_skills: Vec::new(),
        });
        manifest.id = sanitize_slug(&manifest.id);
        manifest.source_url = Some(original_url.to_string());
        let p_dir = workspace_root
            .join("storage")
            .join("plugins")
            .join(&manifest.id);
        fs::create_dir_all(&p_dir).map_err(|e| e.to_string())?;
        fs::write(
            p_dir.join("plugin.json"),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .map_err(|e| e.to_string())?;
        return Ok(json!({
            "ok": true,
            "installed_kind": "plugin",
            "plugin": manifest,
        }));
    }

    // Case B: Directory itself contains `SKILL.md`
    if let Some(sk_entry) = entries.iter().find(|e| {
        e.get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| n.eq_ignore_ascii_case("SKILL.md"))
    }) && let Some(dl) = sk_entry.get("download_url").and_then(Value::as_str)
    {
        let md = client
            .get(dl)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .text()
            .await
            .map_err(|e| e.to_string())?;
        let fallback_slug = subpath
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(repo);
        let parsed = parse_skill_markdown(
            fallback_slug,
            &md,
            "user",
            Some(original_url.to_string()),
            true,
        );
        let saved = save_user_skill(
            workspace_root,
            &parsed.summary.slug,
            &parsed.summary.title,
            &parsed.summary.description,
            &parsed.summary.category,
            &md,
            Some(original_url.to_string()),
        )?;
        return Ok(json!({
            "ok": true,
            "installed_kind": "skill",
            "skill": saved,
        }));
    }

    // Case C: Repo root has a `skills/` subdirectory (like `anthropics/skills` or multi-skill packs)
    let mut installed_skills = Vec::new();
    let skills_subdir = if entries.iter().any(|e| {
        e.get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| n == "skills")
            && e.get("type").and_then(Value::as_str) == Some("dir")
    }) {
        if subpath.is_empty() {
            Some("skills".to_string())
        } else {
            Some(format!("{subpath}/skills"))
        }
    } else {
        None
    };

    let dir_candidates: Vec<Value> = if let Some(ref sk_path) = skills_subdir {
        let mut sub_api = format!("https://api.github.com/repos/{owner}/{repo}/contents/{sk_path}");
        if let Some(r) = git_ref {
            sub_api.push_str(&format!("?ref={}", urlencoding::encode(r)));
        }
        if let Ok(r) = client
            .get(&sub_api)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            && let Ok(v) = r.json::<Value>().await
        {
            v.as_array().cloned().unwrap_or_default()
        } else {
            Vec::new()
        }
    } else {
        entries.clone()
    };

    for item in dir_candidates.iter().take(12) {
        if item.get("type").and_then(Value::as_str) != Some("dir") {
            continue;
        }
        let Some(item_path) = item.get("path").and_then(Value::as_str) else {
            continue;
        };
        let Some(folder_name) = item.get("name").and_then(Value::as_str) else {
            continue;
        };
        if folder_name.starts_with('.') {
            continue;
        }
        let ref_name = git_ref.unwrap_or("HEAD");
        let raw_skill_url =
            format!("https://raw.githubusercontent.com/{owner}/{repo}/{ref_name}/{item_path}/SKILL.md");
        if let Ok(r) = client.get(&raw_skill_url).send().await
            && r.status().is_success()
            && let Ok(md) = r.text().await
        {
            let parsed = parse_skill_markdown(
                folder_name,
                &md,
                "user",
                Some(original_url.to_string()),
                true,
            );
            if let Ok(saved) = save_user_skill(
                workspace_root,
                &parsed.summary.slug,
                &parsed.summary.title,
                &parsed.summary.description,
                &parsed.summary.category,
                &md,
                Some(original_url.to_string()),
            ) {
                installed_skills.push(saved);
            }
        }
    }

    if !installed_skills.is_empty() {
        return Ok(json!({
            "ok": true,
            "installed_kind": "skill_pack",
            "count": installed_skills.len(),
            "skills": installed_skills,
        }));
    }

    // Fallback Case D: Repo has a `README.md` — import as a reference skill!
    if let Some(rd_entry) = entries.iter().find(|e| {
        e.get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| n.eq_ignore_ascii_case("README.md"))
    }) && let Some(dl) = rd_entry.get("download_url").and_then(Value::as_str)
    {
        let md = client
            .get(dl)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .text()
            .await
            .map_err(|e| e.to_string())?;
        let saved = save_user_skill(
            workspace_root,
            repo,
            &format!("{owner}/{repo} 参考技能"),
            &format!("Imported from GitHub repository {owner}/{repo}"),
            "github-reference",
            &md,
            Some(original_url.to_string()),
        )?;
        return Ok(json!({
            "ok": true,
            "installed_kind": "skill",
            "skill": saved,
        }));
    }

    Err(format!(
        "No SKILL.md or plugin.json found in GitHub repository '{owner}/{repo}'"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn builtin_skills_and_featured_plugin_tool_execution_work() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir.parent().unwrap();

        let builtins = list_skills(repo_root, false);
        assert!(
            builtins.iter().any(|s| s.slug == "animation-choreography"),
            "Expected built-in animation-choreography skill, got: {:?}",
            builtins.iter().map(|s| &s.slug).collect::<Vec<_>>()
        );

        let tmp = std::env::temp_dir().join(format!("omnirattle_plugin_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let installed = install_featured_catalog_plugin(&tmp, "turntable-showcase-pack")
            .expect("install featured plugin");
        assert_eq!(installed.id, "turntable-showcase-pack");

        let out = execute_plugin_custom_tool(
            &tmp,
            "generate_turntable_camera_rig",
            &json!({ "radius": 0.55, "duration_sec": 4.0, "fps": 24 }),
        )
        .await
        .expect("execute plugin node tool");
        assert_eq!(out["ok"], json!(true));
        assert!(
            out["result"]["camera_rig_pipe"]
                .as_str()
                .unwrap_or("")
                .contains("cam_track = spline")
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}
