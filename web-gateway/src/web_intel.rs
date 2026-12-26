//! Deep Federated Internet Search (`web_search`), Technical Documentation Lookup (`docs_lookup`),
//! Built-in `taehnkim/webxtract` (`v0.0.7` Local GBDT ML Model) Web Page Extraction (`web_extract`),
//! and Safe Streaming File Downloader (`download_file`).
//!
//! Designed for both repo-mode and single-executable `omnirattle-studio(.exe)` deployments:
//!   - Automatically detects and bypasses dead loopback `HTTPS_PROXY`/`HTTP_PROXY` environment variables
//!     so Windows/Linux TUN or direct routing never fails with proxy connection refused.
//!   - Federates Bing Web (EN + ZH), Baidu Web, DuckDuckGo, GitHub REST, StackOverflow REST,
//!     Wikipedia Full Intro Extracts, arXiv Scientific Abstracts, Crates.io/npmmirror, and optional
//!     Tavily / Brave / SearXNG endpoints in parallel.
//!   - Supports automatic `deep_read` (`auto_extract_top_k`) running `taehnkim/webxtract` + GitHub Raw
//!     fast-path in parallel on the top search hits so a single `web_search` call returns rich multi-paragraph
//!     facts, specifications, tables, and code blocks.
//!   - Streams remote files (`download_file_to_workspace`) with SSRF protection, GitHub `/blob/` raw
//!     rewriting, SHA-256 verification, magic-byte MIME & image dimension parsing, and `ffprobe` metadata.

use futures_util::StreamExt;
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::task::JoinSet;

const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
    (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 OmniRattleStudio/0.5";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebSearchHit {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub domain: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebExtractReport {
    pub ok: bool,
    pub url: String,
    pub final_url: String,
    pub engine: String,
    pub model_version: String,
    pub extractor_type: String,
    pub is_article: bool,
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub published_at: Option<String>,
    pub domain: Option<String>,
    pub description: Option<String>,
    pub language: Option<String>,
    pub word_count: usize,
    pub parse_time_ms: f64,
    pub total_elapsed_ms: u64,
    pub markdown: String,
    pub code_blocks: Vec<Value>,
    pub equations: Vec<Value>,
    pub images: Vec<Value>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadedFileReport {
    pub ok: bool,
    pub source_url: String,
    pub final_url: String,
    pub filename: String,
    pub saved_path: String,
    pub public_url: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub mime_type: String,
    pub media_kind: String,
    pub image_dimensions: Option<(u32, u32)>,
    pub media_probe: Option<Value>,
    pub text_preview: Option<String>,
    pub elapsed_ms: u64,
}

/// Checks whether a configured loopback proxy (`127.0.0.1:<port>` or `localhost:<port>`) is actually listening.
fn has_dead_loopback_proxy_env() -> bool {
    for key in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        let Ok(val) = std::env::var(key) else {
            continue;
        };
        let trimmed = val.trim();
        if trimmed.is_empty() {
            continue;
        }
        let without_scheme = trimmed
            .split_once("://")
            .map(|(_, rest)| rest)
            .unwrap_or(trimmed);
        let host_port = without_scheme
            .rsplit_once('@')
            .map(|(_, hp)| hp)
            .unwrap_or(without_scheme)
            .split('/')
            .next()
            .unwrap_or("");
        if let Some((host, port_s)) = host_port.rsplit_once(':') {
            let h = host.trim_matches(['[', ']']);
            if (h.eq_ignore_ascii_case("127.0.0.1") || h.eq_ignore_ascii_case("localhost"))
                && let Ok(port) = port_s.parse::<u16>()
            {
                let addr = SocketAddr::from(([127, 0, 0, 1], port));
                if TcpStream::connect_timeout(&addr, Duration::from_millis(120)).is_err() {
                    return true;
                }
            }
        }
    }
    false
}

/// Applies OmniRattle's TUN-safe proxy policy to any `reqwest::ClientBuilder`.
pub fn apply_resilient_proxy_policy(mut builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    if let Ok(explicit_proxy) = std::env::var("OMNIRATTLE_WEB_PROXY")
        && !explicit_proxy.trim().is_empty()
    {
        if let Ok(proxy) = reqwest::Proxy::all(explicit_proxy.trim()) {
            builder = builder.proxy(proxy);
        }
    } else if has_dead_loopback_proxy_env() || cfg!(target_os = "windows") {
        builder = builder.no_proxy();
    }
    builder
}

/// Applies TUN-safe proxy bypass environment variables to child subprocesses (`python`, `colab.exe`, `fastcolab`)
/// so Python `urllib.request.getproxies()` never routes through stale Windows Registry `127.0.0.1:7897` proxies.
pub fn apply_resilient_subprocess_env(cmd: &mut Command) {
    if std::env::var("OMNIRATTLE_WEB_PROXY")
        .map(|s| s.trim().is_empty())
        .unwrap_or(true)
        && (has_dead_loopback_proxy_env() || cfg!(target_os = "windows"))
    {
        cmd.env("NO_PROXY", "*")
            .env("no_proxy", "*")
            .env_remove("HTTP_PROXY")
            .env_remove("HTTPS_PROXY")
            .env_remove("ALL_PROXY")
            .env_remove("http_proxy")
            .env_remove("https_proxy")
            .env_remove("all_proxy");
    }
}

/// Builds a resilient `reqwest::Client` that routes directly via system/TUN interfaces by default.
pub fn build_resilient_web_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    let builder = reqwest::Client::builder()
        .user_agent(BROWSER_UA)
        .redirect(Policy::limited(8))
        .timeout(Duration::from_secs(timeout_secs.clamp(3, 120)));

    apply_resilient_proxy_policy(builder)
        .build()
        .map_err(|e| format!("Failed building HTTP client: {e}"))
}

/// Resolves the directory containing `webxtract_runner.mjs` and `dist/index.js`.
pub fn resolve_webxtract_dir(workspace_root: &Path) -> Option<PathBuf> {
    let repo_candidate = workspace_root.join("vendor").join("webxtract");
    if repo_candidate.join("webxtract_runner.mjs").exists()
        && repo_candidate.join("dist").join("index.js").exists()
    {
        return Some(repo_candidate);
    }
    let storage_dir = workspace_root.join("storage");
    let runtime_candidate = storage_dir.join(".runtime").join("webxtract");
    if runtime_candidate.join("webxtract_runner.mjs").exists()
        && runtime_candidate.join("dist").join("index.js").exists()
    {
        return Some(runtime_candidate);
    }
    if let Ok(extracted_root) = crate::embedded::ensure_embedded_runtime_extracted(&storage_dir) {
        let unpacked = extracted_root.join("webxtract");
        if unpacked.join("webxtract_runner.mjs").exists() {
            return Some(unpacked);
        }
    }
    None
}

pub fn validate_external_http_url(raw_url: &str) -> Result<String, String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err("URL cannot be empty".into());
    }
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let parsed =
        reqwest::Url::parse(&with_scheme).map_err(|e| format!("Invalid URL '{trimmed}': {e}"))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(format!(
            "Unsupported URL scheme '{}': only http/https allowed",
            parsed.scheme()
        ));
    }
    let allow_local = std::env::var("OMNIRATTLE_ALLOW_LOCAL_WEB_EXTRACT")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    if !allow_local && let Some(host) = parsed.host_str() {
        let h = host.trim_matches(['[', ']']).to_ascii_lowercase();
        if h == "localhost" || h.ends_with(".localhost") || h == "metadata.google.internal" {
            return Err("Refusing loopback/metadata host".into());
        }
        if let Ok(ip) = h.parse::<IpAddr>() {
            let blocked = match ip {
                IpAddr::V4(v4) => {
                    v4.is_loopback()
                        || v4.is_link_local()
                        || v4.is_private()
                        || v4.is_unspecified()
                }
                IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
            };
            if blocked {
                return Err(format!("Refusing private/loopback IP '{ip}'"));
            }
        }
    }
    Ok(parsed.to_string())
}

fn extract_domain(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(ToOwned::to_owned))
        .unwrap_or_default()
}

/// Runs `taehnkim/webxtract` (`v0.0.7` zero-dependency ML GBDT extractor) on raw HTML via Node.js.
pub async fn run_webxtract_ml_on_html(
    workspace_root: &Path,
    html: &str,
    source_url: Option<&str>,
    frontmatter: bool,
) -> Result<Value, String> {
    let dir = resolve_webxtract_dir(workspace_root)
        .ok_or_else(|| "webxtract runtime assets not found".to_string())?;
    let runner = dir.join("webxtract_runner.mjs");

    let payload = json!({
        "html": html,
        "url": source_url,
        "frontmatter": frontmatter,
    });
    let payload_bytes = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;

    let mut child = Command::new("node")
        .arg(&runner)
        .current_dir(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed spawning node for webxtract: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(&payload_bytes)
            .await
            .map_err(|e| format!("Failed writing HTML to webxtract stdin: {e}"))?;
    }

    let out = tokio::time::timeout(Duration::from_secs(15), child.wait_with_output())
        .await
        .map_err(|_| "webxtract timed out after 15s".to_string())?
        .map_err(|e| format!("webxtract wait error: {e}"))?;

    let stdout_s = String::from_utf8_lossy(&out.stdout);
    let parsed: Value = serde_json::from_str(stdout_s.trim()).map_err(|e| {
        format!(
            "Invalid webxtract JSON output ({e}); stderr: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )
    })?;
    if !parsed.get("ok").and_then(Value::as_bool).unwrap_or(false) {
        return Err(parsed
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("webxtract extraction failed")
            .to_string());
    }
    Ok(parsed)
}

/// Pure-Rust lightweight HTML-to-Markdown fallback used only if `node` is unavailable on a minimal host.
pub fn fallback_rust_html_to_markdown(html: &str) -> (Option<String>, String) {
    let title = extract_tag_inner_ci(html, "title").map(|t| decode_html_entities(t.trim()));
    let mut cleaned = html.to_string();
    for tag in ["script", "style", "noscript", "svg", "nav", "footer"] {
        cleaned = strip_tag_block_ci(&cleaned, tag);
    }
    let mut text = String::with_capacity(cleaned.len() / 2);
    let mut in_tag = false;
    let mut tag_buf = String::new();
    for ch in cleaned.chars() {
        if ch == '<' {
            in_tag = true;
            tag_buf.clear();
        } else if ch == '>' && in_tag {
            in_tag = false;
            let t = tag_buf.trim().to_ascii_lowercase();
            if matches!(
                t.split_whitespace().next().unwrap_or(""),
                "p" | "/p" | "br" | "br/" | "div" | "/div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "pre"
            ) {
                text.push('\n');
            }
            if t.starts_with("h1") {
                text.push_str("# ");
            } else if t.starts_with("h2") {
                text.push_str("## ");
            } else if t.starts_with("h3") {
                text.push_str("### ");
            } else if t == "li" || t.starts_with("li ") {
                text.push_str("- ");
            }
        } else if in_tag {
            tag_buf.push(ch);
        } else {
            text.push(ch);
        }
    }
    let decoded = decode_html_entities(&text);
    let lines: Vec<&str> = decoded
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    (title, lines.join("\n"))
}

fn extract_fenced_code_blocks(markdown: &str) -> Vec<Value> {
    let mut blocks = Vec::new();
    let mut in_fence = false;
    let mut lang = String::new();
    let mut buf = Vec::new();
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("```") {
            if !in_fence {
                in_fence = true;
                lang = rest.trim().to_string();
                buf.clear();
            } else {
                in_fence = false;
                if !buf.is_empty() {
                    blocks.push(json!({
                        "language": lang,
                        "code": buf.join("\n"),
                    }));
                }
                buf.clear();
            }
        } else if in_fence {
            buf.push(line);
        }
        if blocks.len() >= 12 {
            break;
        }
    }
    blocks
}

fn focus_window_markdown(markdown: &str, focus_query: Option<&str>, max_chars: usize) -> (String, bool) {
    let cap = max_chars.clamp(1000, 60_000);
    if markdown.chars().count() <= cap {
        return (markdown.to_string(), false);
    }
    if let Some(q) = focus_query.map(str::trim).filter(|s| !s.is_empty()) {
        let terms: Vec<String> = q
            .split_whitespace()
            .map(|w| w.trim_matches(['"', '\'', '(', ')']).to_lowercase())
            .filter(|w| w.chars().count() >= 2)
            .collect();
        if !terms.is_empty() {
            let blocks: Vec<&str> = markdown.split("\n\n").collect();
            let mut scored: Vec<(usize, i32, &str)> = blocks
                .iter()
                .enumerate()
                .map(|(idx, blk)| {
                    let low = blk.to_lowercase();
                    let mut sc = if idx < 2 { 3 } else { 0 };
                    if blk.trim_start().starts_with('#') {
                        sc += 2;
                    }
                    if blk.contains("```") || blk.contains('|') {
                        sc += 2;
                    }
                    for t in &terms {
                        if low.contains(t) {
                            sc += 6;
                        }
                    }
                    (idx, sc, *blk)
                })
                .collect();
            scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

            let mut chosen_indices = Vec::new();
            let mut used = 0usize;
            for (idx, sc, blk) in scored {
                if sc <= 0 && !chosen_indices.is_empty() {
                    continue;
                }
                let len = blk.chars().count() + 2;
                if used + len > cap && !chosen_indices.is_empty() {
                    continue;
                }
                chosen_indices.push(idx);
                used += len;
                if used >= cap {
                    break;
                }
            }
            if !chosen_indices.is_empty() {
                chosen_indices.sort_unstable();
                let joined = chosen_indices
                    .into_iter()
                    .map(|i| blocks[i])
                    .collect::<Vec<_>>()
                    .join("\n\n");
                let clipped: String = joined.chars().take(cap).collect();
                return (clipped, true);
            }
        }
    }
    let clipped: String = markdown.chars().take(cap).collect();
    (clipped, true)
}

/// Fast-path structured GitHub Repository / File / README extractor via GitHub REST API (`application/vnd.github.raw+json`),
/// avoiding bloated React SPA HTML scraping and returning 100% clean Markdown + repo tree + code!
async fn try_github_api_fast_extract(
    client: &reqwest::Client,
    url: &str,
    focus_query: Option<&str>,
    cap: usize,
    t0: Instant,
) -> Option<WebExtractReport> {
    let parsed = reqwest::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    if host != "github.com" && host != "www.github.com" {
        return None;
    }
    let segs: Vec<&str> = parsed
        .path_segments()?
        .filter(|s| !s.is_empty())
        .collect();
    if segs.len() < 2 {
        return None;
    }
    let owner = segs[0];
    let repo = segs[1].trim_end_matches(".git");
    if matches!(
        owner,
        "topics" | "trending" | "search" | "explore" | "settings" | "orgs" | "marketplace"
    ) {
        return None;
    }

    // Case 1: Specific file `https://github.com/<owner>/<repo>/blob/<ref>/<path...>`
    if segs.len() >= 5 && (segs[2] == "blob" || segs[2] == "raw") {
        let git_ref = segs[3];
        let file_path = segs[4..].join("/");
        let api_url = format!(
            "https://api.github.com/repos/{owner}/{repo}/contents/{file_path}?ref={}",
            urlencoding::encode(git_ref)
        );
        let resp = client
            .get(&api_url)
            .header("Accept", "application/vnd.github.raw+json")
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let raw_text = resp.text().await.ok()?;
        let ext = file_path.rsplit('.').next().unwrap_or("");
        let formatted = if ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("mdx") {
            raw_text.clone()
        } else {
            format!("# `{owner}/{repo}/{file_path}` (`{git_ref}`)\n\n```{ext}\n{raw_text}\n```")
        };
        let codes = extract_fenced_code_blocks(&formatted);
        let (md, truncated) = focus_window_markdown(&formatted, focus_query, cap);
        let wc = raw_text.split_whitespace().count();
        return Some(WebExtractReport {
            ok: true,
            url: url.to_string(),
            final_url: url.to_string(),
            engine: "github-rest-raw-fastpath".into(),
            model_version: "v3".into(),
            extractor_type: "source_file".into(),
            is_article: true,
            title: Some(format!("{owner}/{repo}: {file_path}")),
            authors: vec![owner.to_string()],
            published_at: None,
            domain: Some("github.com".into()),
            description: Some(format!("Raw source file `{file_path}` from `{owner}/{repo}`")),
            language: Some(ext.to_string()),
            word_count: wc,
            parse_time_ms: 0.4,
            total_elapsed_ms: t0.elapsed().as_millis() as u64,
            markdown: md,
            code_blocks: codes,
            equations: Vec::new(),
            images: Vec::new(),
            truncated,
        });
    }

    // Case 2: Repo root or `/tree/<ref>[/<subdir>]`
    if segs.len() == 2 || (segs.len() >= 4 && segs[2] == "tree") {
        let ref_q = if segs.len() >= 4 && segs[2] == "tree" {
            format!("?ref={}", urlencoding::encode(segs[3]))
        } else {
            String::new()
        };
        let subdir = if segs.len() > 4 && segs[2] == "tree" {
            segs[4..].join("/")
        } else {
            String::new()
        };

        let meta_url = format!("https://api.github.com/repos/{owner}/{repo}");
        let readme_url = if subdir.is_empty() {
            format!("https://api.github.com/repos/{owner}/{repo}/readme{ref_q}")
        } else {
            format!("https://api.github.com/repos/{owner}/{repo}/readme/{subdir}{ref_q}")
        };
        let tree_url = if subdir.is_empty() {
            format!("https://api.github.com/repos/{owner}/{repo}/contents{ref_q}")
        } else {
            format!("https://api.github.com/repos/{owner}/{repo}/contents/{subdir}{ref_q}")
        };

        let (meta_r, readme_r, tree_r) = tokio::join!(
            client
                .get(&meta_url)
                .header("Accept", "application/vnd.github+json")
                .send(),
            client
                .get(&readme_url)
                .header("Accept", "application/vnd.github.raw+json")
                .send(),
            client
                .get(&tree_url)
                .header("Accept", "application/vnd.github+json")
                .send(),
        );

        let readme_txt = match readme_r {
            Ok(r) if r.status().is_success() => r.text().await.unwrap_or_default(),
            _ => String::new(),
        };
        if readme_txt.trim().is_empty() {
            return None;
        }

        let mut header_md = format!("# GitHub Repository: `{owner}/{repo}`\n");
        let mut desc_opt = None;
        let mut lang_opt = None;
        let mut updated_opt = None;
        if let Ok(mr) = meta_r
            && mr.status().is_success()
            && let Ok(mv) = mr.json::<Value>().await
        {
            let stars = mv.get("stargazers_count").and_then(Value::as_u64).unwrap_or(0);
            let forks = mv.get("forks_count").and_then(Value::as_u64).unwrap_or(0);
            let desc = mv.get("description").and_then(Value::as_str).unwrap_or("");
            let lang = mv.get("language").and_then(Value::as_str).unwrap_or("unknown");
            let branch = mv.get("default_branch").and_then(Value::as_str).unwrap_or("main");
            updated_opt = mv.get("pushed_at").and_then(Value::as_str).map(ToOwned::to_owned);
            if !desc.is_empty() {
                desc_opt = Some(desc.to_string());
                header_md.push_str(&format!("> {desc}\n\n"));
            }
            lang_opt = Some(lang.to_string());
            header_md.push_str(&format!(
                "- **Stars**: {stars} · **Forks**: {forks} · **Primary Language**: `{lang}` · **Default Branch**: `{branch}`\n"
            ));
        }
        if let Ok(tr) = tree_r
            && tr.status().is_success()
            && let Ok(Value::Array(items)) = tr.json::<Value>().await
        {
            let entries: Vec<String> = items
                .iter()
                .take(28)
                .filter_map(|it| {
                    let n = it.get("name")?.as_str()?;
                    let kind = it.get("type").and_then(Value::as_str).unwrap_or("file");
                    Some(if kind == "dir" {
                        format!("`{n}/`")
                    } else {
                        format!("`{n}`")
                    })
                })
                .collect();
            if !entries.is_empty() {
                header_md.push_str(&format!("- **Directory Contents**: {}\n", entries.join(", ")));
            }
        }
        header_md.push_str("\n---\n\n");
        header_md.push_str(&readme_txt);

        let codes = extract_fenced_code_blocks(&readme_txt);
        let wc = header_md.split_whitespace().count();
        let (md, truncated) = focus_window_markdown(&header_md, focus_query, cap);
        return Some(WebExtractReport {
            ok: true,
            url: url.to_string(),
            final_url: url.to_string(),
            engine: "github-rest-readme-fastpath".into(),
            model_version: "v3".into(),
            extractor_type: "repository".into(),
            is_article: true,
            title: Some(format!("{owner}/{repo}")),
            authors: vec![owner.to_string()],
            published_at: updated_opt,
            domain: Some("github.com".into()),
            description: desc_opt,
            language: lang_opt,
            word_count: wc,
            parse_time_ms: 0.6,
            total_elapsed_ms: t0.elapsed().as_millis() as u64,
            markdown: md,
            code_blocks: codes,
            equations: Vec::new(),
            images: Vec::new(),
            truncated,
        });
    }

    None
}

/// Fetches a live URL and extracts structured Markdown, metadata, code blocks, and equations
/// using GitHub Raw Fast-Path or the built-in `taehnkim/webxtract` (`v0.0.7`) local ML model!
pub async fn web_extract_url(
    workspace_root: &Path,
    raw_url: &str,
    focus_query: Option<&str>,
    max_chars: Option<usize>,
    include_frontmatter: bool,
) -> Result<WebExtractReport, String> {
    let t0 = Instant::now();
    let url = validate_external_http_url(raw_url)?;
    let client = build_resilient_web_client(20)?;
    let cap = max_chars.unwrap_or(18_000);

    // 0. GitHub Repo / Source File Fast-Path (10x faster and cleaner than scraping GitHub React HTML!)
    if let Some(gh_report) = try_github_api_fast_extract(&client, &url, focus_query, cap, t0).await {
        return Ok(gh_report);
    }

    let mut resp_opt = None;
    let mut fetch_err = None;
    for attempt in 0..3u64 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(250 * attempt)).await;
        }
        match client
            .get(&url)
            .header(
                "Accept",
                "text/html,application/xhtml+xml,text/markdown,text/plain;q=0.9,*/*;q=0.8",
            )
            .header("Accept-Language", "zh-CN,zh;q=0.95,en-US;q=0.9,en;q=0.85")
            .send()
            .await
        {
            Ok(r) => {
                resp_opt = Some(r);
                break;
            }
            Err(e) => fetch_err = Some(e),
        }
    }
    let resp = resp_opt.ok_or_else(|| {
        format!(
            "Failed fetching '{url}': {}",
            fetch_err.map(|e| e.to_string()).unwrap_or_default()
        )
    })?;

    let status = resp.status();
    if !status.is_success() {
        return Err(format!("HTTP {} when fetching '{url}'", status.as_u16()));
    }
    let final_url = resp.url().to_string();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    let raw_bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed reading response body from '{url}': {e}"))?;
    let capped_slice = &raw_bytes[..raw_bytes.len().min(4 * 1024 * 1024)];
    let body_str = String::from_utf8_lossy(capped_slice).into_owned();

    // Direct Markdown / Plain-text / JSON endpoints
    if (content_type.contains("text/markdown")
        || content_type.contains("text/plain")
        || content_type.contains("application/json"))
        && !body_str.trim_start().starts_with("<!DOCTYPE")
        && !body_str.trim_start().starts_with("<html")
    {
        let codes = extract_fenced_code_blocks(&body_str);
        let (md, truncated) = focus_window_markdown(&body_str, focus_query, cap);
        let wc = body_str.split_whitespace().count();
        return Ok(WebExtractReport {
            ok: true,
            url,
            final_url: final_url.clone(),
            engine: "direct-plaintext-passthrough".into(),
            model_version: "0.0.7".into(),
            extractor_type: "document".into(),
            is_article: true,
            title: Some(final_url.clone()),
            authors: Vec::new(),
            published_at: None,
            domain: Some(extract_domain(&final_url)),
            description: None,
            language: None,
            word_count: wc,
            parse_time_ms: 0.2,
            total_elapsed_ms: t0.elapsed().as_millis() as u64,
            markdown: md,
            code_blocks: codes,
            equations: Vec::new(),
            images: Vec::new(),
            truncated,
        });
    }

    // Primary path: Built-in `taehnkim/webxtract` v0.0.7 ML DOM Extractor!
    match run_webxtract_ml_on_html(workspace_root, &body_str, Some(&final_url), include_frontmatter)
        .await
    {
        Ok(wx) => {
            let raw_md = wx
                .get("markdown")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .or_else(|| wx.get("body_text").and_then(Value::as_str))
                .unwrap_or("");
            let effective_raw = if raw_md.trim().is_empty() {
                let (_, fb) = fallback_rust_html_to_markdown(&body_str);
                fb
            } else {
                raw_md.to_string()
            };
            let (md, truncated) = focus_window_markdown(&effective_raw, focus_query, cap);
            Ok(WebExtractReport {
                ok: true,
                url,
                final_url: final_url.clone(),
                engine: wx
                    .get("engine")
                    .and_then(Value::as_str)
                    .unwrap_or("taehnkim/webxtract@0.0.7")
                    .to_string(),
                model_version: wx
                    .get("model_version")
                    .and_then(Value::as_str)
                    .unwrap_or("0.0.7")
                    .to_string(),
                extractor_type: wx
                    .get("extractor_type")
                    .and_then(Value::as_str)
                    .unwrap_or("document")
                    .to_string(),
                is_article: wx.get("is_article").and_then(Value::as_bool).unwrap_or(false),
                title: wx.get("title").and_then(Value::as_str).map(ToOwned::to_owned),
                authors: wx
                    .get("authors")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(ToOwned::to_owned)
                            .collect()
                    })
                    .unwrap_or_default(),
                published_at: wx
                    .get("published_at")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                domain: wx
                    .get("domain")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
                    .or_else(|| Some(extract_domain(&final_url))),
                description: wx
                    .get("description")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                language: wx
                    .get("language")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                word_count: wx.get("word_count").and_then(Value::as_u64).unwrap_or(0) as usize,
                parse_time_ms: wx.get("parse_time_ms").and_then(Value::as_f64).unwrap_or(0.0),
                total_elapsed_ms: t0.elapsed().as_millis() as u64,
                markdown: md,
                code_blocks: wx
                    .get("code_blocks")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
                equations: wx
                    .get("equations")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
                images: wx
                    .get("images")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
                truncated,
            })
        }
        Err(_) => {
            let (title, raw_md) = fallback_rust_html_to_markdown(&body_str);
            let (md, truncated) = focus_window_markdown(&raw_md, focus_query, cap);
            let wc = raw_md.split_whitespace().count();
            Ok(WebExtractReport {
                ok: true,
                url,
                final_url: final_url.clone(),
                engine: "rust-dom-fallback".into(),
                model_version: "fallback-1.0".into(),
                extractor_type: "document".into(),
                is_article: true,
                title,
                authors: Vec::new(),
                published_at: None,
                domain: Some(extract_domain(&final_url)),
                description: None,
                language: None,
                word_count: wc,
                parse_time_ms: 1.0,
                total_elapsed_ms: t0.elapsed().as_millis() as u64,
                markdown: md,
                code_blocks: Vec::new(),
                equations: Vec::new(),
                images: Vec::new(),
                truncated,
            })
        }
    }
}

// ==================== Rich Multi-Source Federated & Deep-Read Search (`web_search`) ====================

/// Lightweight SERP-only wrapper (backwards-compatible signature).
pub async fn web_search_live(
    query: &str,
    max_results: usize,
    domain_filter: Option<&str>,
) -> Result<Value, String> {
    web_search_deep(None, query, max_results, domain_filter, 0).await
}

/// Deep Federated Internet Search:
///   1. Queries up to 8 live sources in parallel (Tavily/Brave/SearXNG if configured + Bing EN/ZH +
///      Baidu Web + DuckDuckGo + GitHub Repos + StackOverflow Technical Q&A + Wikipedia Full Intro
///      Extracts + arXiv Papers).
///   2. Reranks & deduplicates results by query-term relevance and technical authority.
///   3. When `deep_read_top_k > 0` (default `3` for Agent calls!) and `workspace_root` is provided,
///      automatically extracts the top `K` URLs in parallel via `taehnkim/webxtract` + GitHub Raw
///      Fast-Path so a single search call returns thousands of characters of clean facts, specs & code!
pub async fn web_search_deep(
    workspace_root: Option<&Path>,
    query: &str,
    max_results: usize,
    domain_filter: Option<&str>,
    deep_read_top_k: usize,
) -> Result<Value, String> {
    let t0 = Instant::now();
    let q_trimmed = query.trim();
    if q_trimmed.is_empty() {
        return Err("Search query cannot be empty".into());
    }
    let limit = max_results.clamp(1, 20);
    let effective_query = match domain_filter.map(str::trim).filter(|d| !d.is_empty()) {
        Some(dom) if !q_trimmed.contains("site:") => format!("{q_trimmed} site:{dom}"),
        _ => q_trimmed.to_string(),
    };

    // Quote dotted technical tokens (e.g. `three.js` -> `"three.js"`) for Bing so `cn.bing.com` doesn't split `.` into unrelated local portals
    let bing_normalized_query = effective_query
        .split_whitespace()
        .map(|tok| {
            if tok.contains('.')
                && !tok.starts_with("site:")
                && !tok.starts_with("http")
                && !tok.starts_with('"')
            {
                format!("\"{tok}\"")
            } else {
                tok.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");

    let client = build_resilient_web_client(12)?;
    let fast_client = build_resilient_web_client(7)?;
    let mut hits: Vec<WebSearchHit> = Vec::new();
    let mut engines_used: Vec<String> = Vec::new();

    // 1. Optional Configured Search API Acceleration (`TAVILY_API_KEY` / `BRAVE_SEARCH_API_KEY` / `SEARXNG_BASE_URL`)
    if let Ok(tavily_key) = std::env::var("TAVILY_API_KEY")
        && !tavily_key.trim().is_empty()
    {
        if let Ok(resp) = client
            .post("https://api.tavily.com/search")
            .json(&json!({
                "api_key": tavily_key.trim(),
                "query": effective_query,
                "search_depth": "advanced",
                "max_results": limit,
            }))
            .send()
            .await
            && let Ok(val) = resp.json::<Value>().await
            && let Some(arr) = val.get("results").and_then(Value::as_array)
        {
            for item in arr {
                if let (Some(t), Some(u)) = (
                    item.get("title").and_then(Value::as_str),
                    item.get("url").and_then(Value::as_str),
                ) {
                    hits.push(WebSearchHit {
                        title: t.trim().to_string(),
                        url: u.trim().to_string(),
                        snippet: item
                            .get("content")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .to_string(),
                        domain: extract_domain(u),
                        source: "tavily".into(),
                    });
                }
            }
            if !hits.is_empty() {
                engines_used.push("tavily".into());
            }
        }
    }

    if let Ok(brave_key) = std::env::var("BRAVE_SEARCH_API_KEY")
        && !brave_key.trim().is_empty()
    {
        let brave_u = format!(
            "https://api.search.brave.com/res/v1/web/search?q={}&count={limit}",
            urlencoding::encode(&effective_query)
        );
        if let Ok(resp) = client
            .get(&brave_u)
            .header("X-Subscription-Token", brave_key.trim())
            .header("Accept", "application/json")
            .send()
            .await
            && let Ok(val) = resp.json::<Value>().await
            && let Some(arr) = val
                .get("web")
                .and_then(|w| w.get("results"))
                .and_then(Value::as_array)
        {
            let mut added = false;
            for item in arr {
                if let (Some(t), Some(u)) = (
                    item.get("title").and_then(Value::as_str),
                    item.get("url").and_then(Value::as_str),
                ) {
                    hits.push(WebSearchHit {
                        title: strip_inline_tags(t),
                        url: u.trim().to_string(),
                        snippet: strip_inline_tags(
                            item.get("description").and_then(Value::as_str).unwrap_or(""),
                        ),
                        domain: extract_domain(u),
                        source: "brave".into(),
                    });
                    added = true;
                }
            }
            if added {
                engines_used.push("brave".into());
            }
        }
    }

    if let Ok(searx_base) = std::env::var("SEARXNG_BASE_URL")
        && !searx_base.trim().is_empty()
    {
        let sx = format!(
            "{}/search?q={}&format=json",
            searx_base.trim().trim_end_matches('/'),
            urlencoding::encode(&effective_query)
        );
        if let Ok(resp) = fast_client.get(&sx).send().await
            && let Ok(val) = resp.json::<Value>().await
            && let Some(arr) = val.get("results").and_then(Value::as_array)
        {
            let mut added = false;
            for item in arr.iter().take(limit) {
                if let (Some(t), Some(u)) = (
                    item.get("title").and_then(Value::as_str),
                    item.get("url").and_then(Value::as_str),
                ) {
                    hits.push(WebSearchHit {
                        title: t.trim().to_string(),
                        url: u.trim().to_string(),
                        snippet: item
                            .get("content")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .to_string(),
                        domain: extract_domain(u),
                        source: "searxng".into(),
                    });
                    added = true;
                }
            }
            if added {
                engines_used.push("searxng".into());
            }
        }
    }

    // 2. Concurrent Zero-Key Multi-Source Federated Search!
    let has_cjk = q_trimmed.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
    let has_ascii_tech = q_trimmed.chars().any(|c| c.is_ascii_alphabetic());
    let q_lower = q_trimmed.to_lowercase();

    let bing_zh_url = format!(
        "https://cn.bing.com/search?q={}&count=15",
        urlencoding::encode(&bing_normalized_query)
    );
    let bing_en_url = format!(
        "https://cn.bing.com/search?q={}&ensearch=1&count=15",
        urlencoding::encode(&bing_normalized_query)
    );
    let baidu_url = format!(
        "https://www.baidu.com/s?wd={}&rn=10",
        urlencoding::encode(&effective_query)
    );
    let ddg_url = format!(
        "https://html.duckduckgo.com/html/?q={}",
        urlencoding::encode(&effective_query)
    );
    let gh_url = format!(
        "https://api.github.com/search/repositories?q={}&per_page=6",
        urlencoding::encode(q_trimmed)
    );
    let so_url = format!(
        "https://api.stackexchange.com/2.3/search/advanced?order=desc&sort=relevance&q={}&site=stackoverflow&pagesize=5",
        urlencoding::encode(q_trimmed)
    );
    let wiki_host = if has_cjk {
        "zh.wikipedia.org"
    } else {
        "en.wikipedia.org"
    };
    let wiki_url = format!(
        "https://{wiki_host}/w/api.php?action=query&generator=search&gsrsearch={}&gsrlimit=4&prop=extracts|info&exintro=1&explaintext=1&exchars=1100&inprop=url&utf8=1&format=json",
        urlencoding::encode(q_trimmed)
    );
    let want_arxiv = domain_filter.is_none_or(|d| d.contains("arxiv.org"))
        && (q_lower.contains("arxiv")
            || q_lower.contains("paper")
            || q_lower.contains("论文")
            || q_lower.contains("ray")
            || q_lower.contains("bsdf")
            || q_lower.contains("pbr")
            || q_lower.contains("mesh")
            || q_lower.contains("sdf")
            || q_lower.contains("theorem")
            || q_lower.contains("cubical")
            || q_lower.contains("agent"));
    let arxiv_url = format!(
        "https://export.arxiv.org/api/query?search_query=all:{}&start=0&max_results=4",
        urlencoding::encode(q_trimmed)
    );

    let want_gh = domain_filter.is_none_or(|d| d.contains("github.com"));
    let want_so = domain_filter.is_none_or(|d| d.contains("stackoverflow.com"));
    let want_wiki = domain_filter.is_none_or(|d| d.contains("wikipedia.org"));

    let bing_primary_fut = async {
        let primary_u = if has_cjk { &bing_zh_url } else { &bing_en_url };
        let resp = fast_client
            .get(primary_u)
            .header("Accept-Language", "zh-CN,zh;q=0.9,en-US;q=0.85,en;q=0.8")
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let html = resp.text().await.ok()?;
        let parsed = parse_bing_html_results(&html, has_ascii_tech && !has_cjk);
        (!parsed.is_empty()).then_some(parsed)
    };

    let bing_secondary_fut = async {
        // Also query international Bing view when query contains mixed CJK + technical English terms!
        if !(has_cjk && has_ascii_tech) {
            return None;
        }
        let resp = fast_client
            .get(&bing_en_url)
            .header("Accept-Language", "en-US,en;q=0.9")
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let html = resp.text().await.ok()?;
        let parsed = parse_bing_html_results(&html, true);
        (!parsed.is_empty()).then_some(parsed)
    };

    let baidu_fut = async {
        if !has_cjk && domain_filter.is_some() {
            return None;
        }
        let resp = fast_client
            .get(&baidu_url)
            .header("Accept-Language", "zh-CN,zh;q=0.95")
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let html = resp.text().await.ok()?;
        let mut parsed = parse_baidu_html_results(&html);
        if parsed.is_empty() {
            return None;
        }
        // Resolve Baidu redirect links (`www.baidu.com/link?url=...`) via non-redirecting HEAD/GET Location header
        if let Ok(no_redir) = apply_resilient_proxy_policy(
            reqwest::Client::builder()
                .user_agent(BROWSER_UA)
                .redirect(Policy::none())
                .timeout(Duration::from_millis(1800)),
        )
        .build()
        {
            for hit in parsed.iter_mut().take(6) {
                if hit.url.contains("baidu.com/link?")
                    && let Ok(r) = no_redir.get(&hit.url).send().await
                    && let Some(loc) = r
                        .headers()
                        .get(reqwest::header::LOCATION)
                        .and_then(|v| v.to_str().ok())
                    && (loc.starts_with("http://") || loc.starts_with("https://"))
                {
                    hit.domain = extract_domain(loc);
                    hit.url = loc.to_string();
                }
            }
        }
        Some(parsed)
    };

    let ddg_fut = async {
        let resp = fast_client.get(&ddg_url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let html = resp.text().await.ok()?;
        let parsed = parse_ddg_html_results(&html);
        (!parsed.is_empty()).then_some(parsed)
    };

    let gh_fut = async {
        if !want_gh {
            return None;
        }
        let resp = fast_client
            .get(&gh_url)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let val = resp.json::<Value>().await.ok()?;
        let items = val.get("items")?.as_array()?;
        let mut gh_hits = Vec::new();
        for item in items.iter().take(6) {
            if let (Some(full_name), Some(html_url)) = (
                item.get("full_name").and_then(Value::as_str),
                item.get("html_url").and_then(Value::as_str),
            ) {
                let desc = item
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let stars = item
                    .get("stargazers_count")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let lang = item
                    .get("language")
                    .and_then(Value::as_str)
                    .unwrap_or("polyglot");
                let topics: Vec<&str> = item
                    .get("topics")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).take(5).collect())
                    .unwrap_or_default();
                let topic_suffix = if topics.is_empty() {
                    String::new()
                } else {
                    format!(" [topics: {}]", topics.join(", "))
                };
                gh_hits.push(WebSearchHit {
                    title: format!("{full_name} (★ {stars} · {lang})"),
                    url: html_url.to_string(),
                    snippet: format!("{desc}{topic_suffix}"),
                    domain: "github.com".into(),
                    source: "github".into(),
                });
            }
        }
        (!gh_hits.is_empty()).then_some(gh_hits)
    };

    let so_fut = async {
        if !want_so || !has_ascii_tech {
            return None;
        }
        let resp = fast_client.get(&so_url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let val = resp.json::<Value>().await.ok()?;
        let items = val.get("items")?.as_array()?;
        let mut so_hits = Vec::new();
        for it in items.iter().take(4) {
            let title = decode_html_entities(it.get("title").and_then(Value::as_str)?);
            let link = it.get("link").and_then(Value::as_str)?;
            let score = it.get("score").and_then(Value::as_i64).unwrap_or(0);
            let ans = it.get("answer_count").and_then(Value::as_u64).unwrap_or(0);
            let accepted = it
                .get("is_answered")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let tags: Vec<&str> = it
                .get("tags")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).take(5).collect())
                .unwrap_or_default();
            so_hits.push(WebSearchHit {
                title: format!("{title} (StackOverflow ▲{score} · {ans} answers)"),
                url: link.to_string(),
                snippet: format!(
                    "Answered={accepted}, Score={score}, Answers={ans}, Tags=[{}]",
                    tags.join(", ")
                ),
                domain: "stackoverflow.com".into(),
                source: "stackoverflow".into(),
            });
        }
        (!so_hits.is_empty()).then_some(so_hits)
    };

    let wiki_fut = async {
        if !want_wiki {
            return None;
        }
        let resp = fast_client.get(&wiki_url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let val = resp.json::<Value>().await.ok()?;
        let pages = val.get("query")?.get("pages")?.as_object()?;
        let mut pairs: Vec<(i64, WebSearchHit)> = Vec::new();
        for (_pid, page) in pages {
            let Some(title) = page.get("title").and_then(Value::as_str) else {
                continue;
            };
            let idx = page.get("index").and_then(Value::as_i64).unwrap_or(99);
            let extract = page
                .get("extract")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if extract.is_empty() {
                continue;
            }
            let full_url = page
                .get("fullurl")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| {
                    format!(
                        "https://{wiki_host}/wiki/{}",
                        urlencoding::encode(&title.replace(' ', "_"))
                    )
                });
            pairs.push((
                idx,
                WebSearchHit {
                    title: format!("{title} - Wikipedia"),
                    url: full_url,
                    snippet: extract.replace('\n', " "),
                    domain: wiki_host.into(),
                    source: "wikipedia".into(),
                },
            ));
        }
        pairs.sort_by_key(|(idx, _)| *idx);
        let out: Vec<WebSearchHit> = pairs.into_iter().map(|(_, h)| h).collect();
        (!out.is_empty()).then_some(out)
    };

    let arxiv_fut = async {
        if !want_arxiv {
            return None;
        }
        let resp = fast_client.get(&arxiv_url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let xml = resp.text().await.ok()?;
        let parsed = parse_arxiv_atom_entries(&xml);
        (!parsed.is_empty()).then_some(parsed)
    };

    let (bing1, bing2, baidu_res, ddg_res, gh_res, so_res, wiki_res, arxiv_res) = tokio::join!(
        bing_primary_fut,
        bing_secondary_fut,
        baidu_fut,
        ddg_fut,
        gh_fut,
        so_fut,
        wiki_fut,
        arxiv_fut
    );

    if let Some(h) = ddg_res {
        engines_used.push("duckduckgo".into());
        hits.extend(h);
    }
    if let Some(h) = bing1 {
        engines_used.push("bing".into());
        hits.extend(h);
    }
    if let Some(h) = bing2 {
        if !engines_used.iter().any(|e| e == "bing_intl") {
            engines_used.push("bing_intl".into());
        }
        hits.extend(h);
    }
    if let Some(h) = baidu_res {
        engines_used.push("baidu".into());
        hits.extend(h);
    }
    if let Some(h) = gh_res {
        engines_used.push("github".into());
        hits.extend(h);
    }
    if let Some(h) = so_res {
        engines_used.push("stackoverflow".into());
        hits.extend(h);
    }
    if let Some(h) = wiki_res {
        engines_used.push("wikipedia".into());
        hits.extend(h);
    }
    if let Some(h) = arxiv_res {
        engines_used.push("arxiv".into());
        hits.extend(h);
    }

    // Deduplicate by normalized URL and score by query-term relevance
    let mut seen = HashSet::new();
    let dom_filter = domain_filter
        .map(|d| d.trim().to_ascii_lowercase())
        .filter(|d| !d.is_empty());
    let query_terms: Vec<String> = q_lower
        .split_whitespace()
        .map(|w| w.trim_matches(['"', '\'']).to_string())
        .filter(|w| w.chars().count() >= 2)
        .collect();

    let mut scored_hits: Vec<(i32, usize, WebSearchHit)> = Vec::new();
    for (orig_idx, hit) in hits.into_iter().enumerate() {
        if hit.url.is_empty() || hit.title.is_empty() {
            continue;
        }
        if let Some(ref df) = dom_filter
            && !hit.domain.to_ascii_lowercase().contains(df)
            && !hit.url.to_ascii_lowercase().contains(df)
        {
            continue;
        }
        let norm_key = hit.url.trim_end_matches('/').to_string();
        if !seen.insert(norm_key) {
            continue;
        }
        let hay_title = hit.title.to_lowercase();
        let hay_snip = hit.snippet.to_lowercase();
        let mut sc: i32 = match hit.source.as_str() {
            "tavily" | "brave" => 28,
            "bing" | "bing_intl" | "duckduckgo" => 22,
            "baidu" => 20,
            "wikipedia" => 21,
            "github" => 19,
            "stackoverflow" | "arxiv" => 18,
            _ => 15,
        };
        for term in &query_terms {
            if hay_title.contains(term) {
                sc += 12;
            }
            if hay_snip.contains(term) {
                sc += 6;
            }
            if hit.url.to_lowercase().contains(term) {
                sc += 5;
            }
        }
        if hit.snippet.chars().count() > 160 {
            sc += 4;
        }
        scored_hits.push((sc, orig_idx, hit));
    }

    scored_hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let deduped: Vec<WebSearchHit> = scored_hits
        .into_iter()
        .take(limit)
        .map(|(_, _, h)| h)
        .collect();

    // 3. Automatic Parallel Deep Read (`taehnkim/webxtract` + GitHub Raw Fast-Path) on top K hits!
    let mut deep_excerpts: Vec<Value> = Vec::new();
    let k_extract = deep_read_top_k.min(4);
    if k_extract > 0
        && let Some(root) = workspace_root
        && !deduped.is_empty()
    {
        let mut join_set = JoinSet::new();
        let mut queued = 0usize;
        for (rank, hit) in deduped.iter().enumerate() {
            if queued >= k_extract {
                break;
            }
            // Wikipedia hits already carry 1,100-char clean intro extracts unless they are the #1 hit and few others exist
            if hit.source == "wikipedia" && deduped.len() > k_extract + 1 && hit.snippet.len() > 450
            {
                continue;
            }
            if hit.url.contains("baidu.com/link?") {
                continue;
            }
            let root_buf = root.to_path_buf();
            let u = hit.url.clone();
            let fq = q_trimmed.to_string();
            let fallback_title = hit.title.clone();
            queued += 1;

            join_set.spawn(async move {
                let res = tokio::time::timeout(
                    Duration::from_secs(9),
                    web_extract_url(&root_buf, &u, Some(&fq), Some(3400), false),
                )
                .await;
                match res {
                    Ok(Ok(rep)) if rep.markdown.trim().len() >= 80 => Some((
                        rank,
                        json!({
                            "rank": rank + 1,
                            "title": rep.title.unwrap_or(fallback_title),
                            "url": rep.final_url,
                            "engine": rep.engine,
                            "word_count": rep.word_count,
                            "focused_markdown": rep.markdown,
                            "code_blocks": rep.code_blocks.into_iter().take(4).collect::<Vec<_>>(),
                            "images": rep.images.into_iter().take(5).collect::<Vec<_>>(),
                        }),
                    )),
                    _ => None,
                }
            });
        }

        let mut pairs = Vec::new();
        while let Some(joined) = join_set.join_next().await {
            if let Ok(Some(pair)) = joined {
                pairs.push(pair);
            }
        }
        pairs.sort_by_key(|(r, _)| *r);
        deep_excerpts = pairs.into_iter().map(|(_, v)| v).collect();
    }

    Ok(json!({
        "ok": true,
        "query": q_trimmed,
        "engines_used": engines_used,
        "elapsed_ms": t0.elapsed().as_millis() as u64,
        "count": deduped.len(),
        "deep_read_count": deep_excerpts.len(),
        "results": deduped,
        "deep_excerpts": deep_excerpts,
    }))
}

// ==================== Safe Streaming File Downloader (`download_file`) ====================

fn rewrite_github_blob_for_download(url: &str) -> Option<(String, bool)> {
    let parsed = reqwest::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    if host != "github.com" && host != "www.github.com" {
        return None;
    }
    let segs: Vec<&str> = parsed
        .path_segments()?
        .filter(|s| !s.is_empty())
        .collect();
    if segs.len() >= 5 && segs[2] == "blob" {
        let owner = segs[0];
        let repo = segs[1];
        let git_ref = segs[3];
        let file_path = segs[4..].join("/");
        let api_raw = format!(
            "https://api.github.com/repos/{owner}/{repo}/contents/{file_path}?ref={}",
            urlencoding::encode(git_ref)
        );
        return Some((api_raw, true));
    }
    None
}

pub fn sanitize_download_filename(raw: &str, default_ext: &str) -> String {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(raw)
        .split(['?', '#'])
        .next()
        .unwrap_or(raw)
        .trim();
    let mut cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric()
                || matches!(c, '.' | '-' | '_')
                || ('\u{4e00}'..='\u{9fff}').contains(&c)
            {
                c
            } else {
                '_'
            }
        })
        .collect();
    while cleaned.contains("..") {
        cleaned = cleaned.replace("..", "_");
    }
    let cleaned = cleaned.trim_matches(['.', '_']).to_string();
    let mut final_name = if cleaned.is_empty() {
        format!(
            "download_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        )
    } else if cleaned.chars().count() > 96 {
        cleaned.chars().take(96).collect()
    } else {
        cleaned
    };
    if !final_name.contains('.') && !default_ext.is_empty() {
        final_name.push('.');
        final_name.push_str(default_ext.trim_start_matches('.'));
    }
    final_name
}

pub fn detect_mime_and_kind(bytes: &[u8], header_ct: &str, filename: &str) -> (String, String, &'static str) {
    let lower_fn = filename.to_ascii_lowercase();
    // 1. Magic-byte signature detection first (prevents mislabelled `application/octet-stream`)
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return ("image/png".into(), "image".into(), "png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return ("image/jpeg".into(), "image".into(), "jpg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return ("image/gif".into(), "image".into(), "gif");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return ("image/webp".into(), "image".into(), "webp");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        return ("audio/wav".into(), "audio".into(), "wav");
    }
    if bytes.starts_with(b"ID3") || (bytes.len() >= 2 && bytes[0] == 0xFF && (bytes[1] & 0xE0) == 0xE0) {
        return ("audio/mpeg".into(), "audio".into(), "mp3");
    }
    if bytes.starts_with(b"OggS") {
        return ("audio/ogg".into(), "audio".into(), "ogg");
    }
    if bytes.starts_with(b"fLaC") {
        return ("audio/flac".into(), "audio".into(), "flac");
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        if lower_fn.ends_with(".m4a") {
            return ("audio/mp4".into(), "audio".into(), "m4a");
        }
        return ("video/mp4".into(), "video".into(), "mp4");
    }
    if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return ("video/webm".into(), "video".into(), "webm");
    }
    if bytes.starts_with(b"glTF") {
        return ("model/gltf-binary".into(), "model_3d".into(), "glb");
    }
    if bytes.starts_with(b"%PDF-") {
        return ("application/pdf".into(), "document".into(), "pdf");
    }
    if bytes.starts_with(b"PK\x03\x04") {
        return ("application/zip".into(), "archive".into(), "zip");
    }

    // 2. Extension / Content-Type fallback
    if lower_fn.ends_with(".stl") {
        return ("model/stl".into(), "model_3d".into(), "stl");
    }
    if lower_fn.ends_with(".obj") {
        return ("model/obj".into(), "model_3d".into(), "obj");
    }
    if lower_fn.ends_with(".svg") || header_ct.contains("image/svg") {
        return ("image/svg+xml".into(), "image".into(), "svg");
    }
    if lower_fn.ends_with(".json") || header_ct.contains("application/json") {
        return ("application/json".into(), "text".into(), "json");
    }
    if lower_fn.ends_with(".md") || header_ct.contains("text/markdown") {
        return ("text/markdown".into(), "text".into(), "md");
    }
    if lower_fn.ends_with(".csv") || header_ct.contains("text/csv") {
        return ("text/csv".into(), "text".into(), "csv");
    }
    if header_ct.starts_with("image/") {
        return (header_ct.to_string(), "image".into(), "bin");
    }
    if header_ct.starts_with("video/") {
        return (header_ct.to_string(), "video".into(), "mp4");
    }
    if header_ct.starts_with("audio/") {
        return (header_ct.to_string(), "audio".into(), "mp3");
    }
    if header_ct.starts_with("text/") || std::str::from_utf8(&bytes[..bytes.len().min(512)]).is_ok() {
        return ("text/plain".into(), "text".into(), "txt");
    }
    ("application/octet-stream".into(), "binary".into(), "bin")
}

/// Parses `(width, height)` directly from PNG, GIF, WebP, or JPEG headers without heavy native deps.
pub fn parse_image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    // PNG IHDR at bytes 16..24
    if bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return (w > 0 && h > 0).then_some((w, h));
    }
    // GIF logical screen descriptor at bytes 6..10 (little-endian u16)
    if bytes.len() >= 10 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        let w = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
        let h = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
        return (w > 0 && h > 0).then_some((w, h));
    }
    // JPEG SOF0 / SOF1 / SOF2 markers
    if bytes.len() >= 4 && bytes.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2usize;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            while i < bytes.len() && bytes[i] == 0xFF {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let marker = bytes[i];
            i += 1;
            if marker == 0xD8 || marker == 0xD9 || (0xD0..=0xD7).contains(&marker) {
                continue;
            }
            if i + 2 > bytes.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
            if seg_len < 2 {
                break;
            }
            if matches!(marker, 0xC0 | 0xC1 | 0xC2 | 0xC3 | 0xC5 | 0xC6 | 0xC7 | 0xC9 | 0xCA | 0xCB)
                && i + 7 <= bytes.len()
            {
                let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
                let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                return (w > 0 && h > 0).then_some((w, h));
            }
            i += seg_len;
        }
    }
    None
}

/// Optional `ffprobe` inspection for video & audio downloads (`mp4`, `webm`, `wav`, `mp3`, etc.).
pub async fn probe_media_with_ffprobe(path: &Path) -> Option<Value> {
    let out = tokio::time::timeout(
        Duration::from_secs(6),
        Command::new("ffprobe")
            .args([
                "-v",
                "quiet",
                "-print_format",
                "json",
                "-show_format",
                "-show_streams",
            ])
            .arg(path)
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !out.status.success() {
        return None;
    }
    let val: Value = serde_json::from_slice(&out.stdout).ok()?;
    let duration_sec = val
        .get("format")
        .and_then(|f| f.get("duration"))
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<f64>().ok());
    let mut streams_summary = Vec::new();
    if let Some(arr) = val.get("streams").and_then(Value::as_array) {
        for s in arr {
            let codec_type = s.get("codec_type").and_then(Value::as_str).unwrap_or("");
            let codec_name = s.get("codec_name").and_then(Value::as_str).unwrap_or("");
            if codec_type == "video" {
                streams_summary.push(json!({
                    "type": "video",
                    "codec": codec_name,
                    "width": s.get("width"),
                    "height": s.get("height"),
                    "r_frame_rate": s.get("r_frame_rate"),
                }));
            } else if codec_type == "audio" {
                streams_summary.push(json!({
                    "type": "audio",
                    "codec": codec_name,
                    "sample_rate": s.get("sample_rate"),
                    "channels": s.get("channels"),
                }));
            }
        }
    }
    Some(json!({
        "duration_sec": duration_sec,
        "streams": streams_summary,
    }))
}

/// Streams a remote URL (`<= max_bytes`, default `100 MB`) to `storage/downloads/space_{space_id}/`,
/// returning SHA-256, MIME, dimensions/probe metadata, and local `/downloads/{space_id}/{file}` URL!
pub async fn download_file_to_workspace(
    workspace_root: &Path,
    space_id: i64,
    raw_url: &str,
    save_as: Option<&str>,
    max_bytes: Option<u64>,
) -> Result<DownloadedFileReport, String> {
    let t0 = Instant::now();
    let validated = validate_external_http_url(raw_url)?;
    let byte_cap = max_bytes.unwrap_or(100 * 1024 * 1024).clamp(64 * 1024, 250 * 1024 * 1024);
    let client = build_resilient_web_client(60)?;

    let (fetch_url, is_gh_raw) = rewrite_github_blob_for_download(&validated)
        .unwrap_or_else(|| (validated.clone(), false));

    let mut resp_opt = None;
    let mut last_err = None;
    for attempt in 0..3u64 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(300 * attempt)).await;
        }
        let mut req = client.get(&fetch_url);
        if is_gh_raw {
            req = req.header("Accept", "application/vnd.github.raw+json");
        }
        match req.send().await {
            Ok(r) => {
                resp_opt = Some(r);
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    let resp = resp_opt.ok_or_else(|| {
        format!(
            "Download request failed for '{validated}': {}",
            last_err.map(|e| e.to_string()).unwrap_or_default()
        )
    })?;

    if !resp.status().is_success() {
        return Err(format!(
            "HTTP {} when downloading '{validated}'",
            resp.status().as_u16()
        ));
    }
    if let Some(cl) = resp.content_length()
        && cl > byte_cap
    {
        return Err(format!(
            "Remote file size ({cl} bytes) exceeds download limit ({byte_cap} bytes)"
        ));
    }

    let final_url = resp.url().to_string();
    let header_ct = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let cd_filename = resp
        .headers()
        .get(reqwest::header::CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .and_then(|cd| {
            cd.split("filename=")
                .nth(1)
                .map(|s| s.trim_matches(['"', '\'', ' ']).to_string())
        });

    let downloads_dir = workspace_root
        .join("storage")
        .join("downloads")
        .join(format!("space_{}", space_id.max(1)));
    tokio::fs::create_dir_all(&downloads_dir)
        .await
        .map_err(|e| format!("Failed creating downloads directory: {e}"))?;

    let temp_part = downloads_dir.join(format!(".part_{}", uuid::Uuid::new_v4().simple()));
    let mut file = tokio::fs::File::create(&temp_part)
        .await
        .map_err(|e| format!("Failed creating temp download file: {e}"))?;

    let mut hasher = Sha256::new();
    let mut head_sample = Vec::with_capacity(4096);
    let mut total: u64 = 0;
    let mut stream = resp.bytes_stream();

    while let Some(chunk_res) = stream.next().await {
        let chunk = match chunk_res {
            Ok(c) => c,
            Err(e) => {
                let _ = tokio::fs::remove_file(&temp_part).await;
                return Err(format!("Stream read error while downloading '{validated}': {e}"));
            }
        };
        total += chunk.len() as u64;
        if total > byte_cap {
            let _ = tokio::fs::remove_file(&temp_part).await;
            return Err(format!("Download exceeded maximum size limit ({byte_cap} bytes)"));
        }
        if head_sample.len() < 4096 {
            let take_n = (4096 - head_sample.len()).min(chunk.len());
            head_sample.extend_from_slice(&chunk[..take_n]);
        }
        hasher.update(&chunk);
        if let Err(e) = file.write_all(&chunk).await {
            let _ = tokio::fs::remove_file(&temp_part).await;
            return Err(format!("Disk write error: {e}"));
        }
    }
    let _ = file.flush().await;
    drop(file);

    let url_hint_name = reqwest::Url::parse(&validated)
        .ok()
        .and_then(|u| {
            u.path_segments()
                .and_then(|mut s| s.next_back().map(ToOwned::to_owned))
        })
        .unwrap_or_default();
    let candidate_raw = save_as
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or(cd_filename)
        .filter(|s| !s.is_empty())
        .unwrap_or(url_hint_name);

    let (mime_type, media_kind, inferred_ext) =
        detect_mime_and_kind(&head_sample, &header_ct, &candidate_raw);
    let safe_name = sanitize_download_filename(&candidate_raw, inferred_ext);
    let dest_path = downloads_dir.join(&safe_name);
    if dest_path.exists() {
        let _ = tokio::fs::remove_file(&dest_path).await;
    }
    tokio::fs::rename(&temp_part, &dest_path)
        .await
        .map_err(|e| format!("Failed finalizing downloaded file: {e}"))?;

    let sha256 = format!("{:x}", hasher.finalize());
    let image_dimensions = if media_kind == "image" {
        let full_head = tokio::fs::read(&dest_path)
            .await
            .ok()
            .unwrap_or(head_sample.clone());
        parse_image_dimensions(&full_head)
    } else {
        None
    };
    let media_probe = if media_kind == "video" || media_kind == "audio" {
        probe_media_with_ffprobe(&dest_path).await
    } else {
        None
    };
    let text_preview = if media_kind == "text" && total <= 256 * 1024 {
        tokio::fs::read_to_string(&dest_path)
            .await
            .ok()
            .map(|s| s.chars().take(2400).collect::<String>())
    } else {
        None
    };

    Ok(DownloadedFileReport {
        ok: true,
        source_url: validated,
        final_url,
        filename: safe_name.clone(),
        saved_path: dest_path.display().to_string(),
        public_url: format!("/downloads/{}/{safe_name}", space_id.max(1)),
        size_bytes: total,
        sha256,
        mime_type,
        media_kind,
        image_dimensions,
        media_probe,
        text_preview,
        elapsed_ms: t0.elapsed().as_millis() as u64,
    })
}

/// Live Technical & Library Documentation Lookup (`docs_lookup`):
/// Combines Context7 / `docs.rs` / GitHub README & docs / official documentation search +
/// automatic `taehnkim/webxtract` Markdown + code-block extraction!
pub async fn docs_lookup_live(
    workspace_root: &Path,
    library_or_topic: &str,
    query: &str,
    max_chars: Option<usize>,
) -> Result<Value, String> {
    let lib = library_or_topic.trim();
    let q = query.trim();
    if lib.is_empty() && q.is_empty() {
        return Err("library_or_topic or query is required".into());
    }
    let cap = max_chars.unwrap_or(16_000).clamp(1500, 45_000);
    let client = build_resilient_web_client(16)?;
    let lib_lower = lib.to_ascii_lowercase();

    // 1. Context7 public LLMs.txt documentation API
    let mut context7_excerpt: Option<Value> = None;
    if !lib.is_empty() {
        let c7_search_url = format!(
            "https://context7.com/api/v1/search?query={}",
            urlencoding::encode(lib)
        );
        if let Ok(resp) = client.get(&c7_search_url).send().await
            && resp.status().is_success()
            && let Ok(val) = resp.json::<Value>().await
            && let Some(first_id) = val
                .get("results")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(|item| item.get("id").and_then(Value::as_str))
        {
            let id_clean = first_id.trim_start_matches('/');
            let c7_txt_url = format!(
                "https://context7.com/{id_clean}/llms.txt?topic={}&tokens=4000",
                urlencoding::encode(if q.is_empty() { lib } else { q })
            );
            if let Ok(txt_resp) = client.get(&c7_txt_url).send().await
                && txt_resp.status().is_success()
                && let Ok(txt) = txt_resp.text().await
                && txt.trim().len() > 120
                && !txt.trim_start().starts_with("<!DOCTYPE")
            {
                let (clipped, _) = focus_window_markdown(&txt, Some(q), cap / 2);
                context7_excerpt = Some(json!({
                    "library_id": first_id,
                    "source_url": c7_txt_url,
                    "markdown": clipped,
                }));
            }
        }
    }

    // 2. Rust Crate Direct `crates.io` + `docs.rs` Resolution
    let mut docs_rs_url: Option<String> = None;
    if lib_lower.contains("rust")
        || lib_lower.contains("tokio")
        || lib_lower.contains("axum")
        || lib_lower.contains("serde")
        || lib_lower.contains("reqwest")
        || lib_lower.contains("laravel")
        || (!lib.contains(' ') && lib.contains('-'))
    {
        let crate_candidate = lib_lower
            .trim_start_matches("rust ")
            .trim_start_matches("crate ")
            .trim();
        let crates_api = format!(
            "https://crates.io/api/v1/crates/{}",
            urlencoding::encode(crate_candidate)
        );
        if let Ok(resp) = client.get(&crates_api).send().await
            && resp.status().is_success()
            && let Ok(val) = resp.json::<Value>().await
            && val.get("crate").is_some()
        {
            let doc_u = val
                .get("crate")
                .and_then(|c| c.get("documentation"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| format!("https://docs.rs/{crate_candidate}/latest/"));
            docs_rs_url = Some(doc_u);
        }
    }

    // 3. Targeted deep web search + parallel `taehnkim/webxtract` / GitHub Raw extraction!
    let search_q = if q.is_empty() {
        format!("{lib} official documentation reference")
    } else if lib.is_empty() {
        format!("{q} documentation")
    } else {
        format!("{lib} {q} documentation")
    };
    let search_res = web_search_deep(None, &search_q, 8, None, 0).await?;
    let mut candidate_urls: Vec<String> = Vec::new();
    if let Some(u) = docs_rs_url {
        candidate_urls.push(u);
    }
    if let Some(arr) = search_res.get("results").and_then(Value::as_array) {
        for item in arr {
            if let Some(u) = item.get("url").and_then(Value::as_str)
                && !candidate_urls.iter().any(|x| x == u)
            {
                candidate_urls.push(u.to_string());
            }
        }
    }

    let mut extracted_docs = Vec::new();
    let per_doc_cap = (cap / 2).max(3200);
    for doc_url in candidate_urls.iter().take(4) {
        if extracted_docs.len() >= 3 {
            break;
        }
        if let Ok(rep) = web_extract_url(
            workspace_root,
            doc_url,
            if q.is_empty() { None } else { Some(q) },
            Some(per_doc_cap),
            false,
        )
        .await
            && !rep.markdown.trim().is_empty()
        {
            extracted_docs.push(json!({
                "url": rep.final_url,
                "title": rep.title,
                "engine": rep.engine,
                "word_count": rep.word_count,
                "markdown": rep.markdown,
                "code_blocks": rep.code_blocks,
            }));
        }
    }

    Ok(json!({
        "ok": true,
        "library_or_topic": lib,
        "query": q,
        "context7": context7_excerpt,
        "search_candidates": search_res.get("results").cloned().unwrap_or_else(|| json!([])),
        "extracted_docs": extracted_docs,
    }))
}

// ==================== HTML / Atom Search Result Parsers & Helpers ====================

fn parse_ddg_html_results(html: &str) -> Vec<WebSearchHit> {
    let mut out = Vec::new();
    for chunk in html.split("result__a").skip(1).take(16) {
        let Some(href_raw) = extract_attr_value(chunk, "href") else {
            continue;
        };
        let real_url = decode_ddg_redirect_url(&href_raw);
        if !real_url.starts_with("http://") && !real_url.starts_with("https://") {
            continue;
        }
        if real_url.contains("duckduckgo.com/y.js") {
            continue;
        }
        let title_part = chunk
            .split_once('>')
            .and_then(|(_, rest)| rest.split_once("</a>"))
            .map(|(inner, _)| strip_inline_tags(inner))
            .unwrap_or_default();
        if title_part.is_empty() {
            continue;
        }
        let snippet = chunk
            .split_once("result__snippet")
            .and_then(|(_, s_rest)| s_rest.split_once('>'))
            .and_then(|(_, s_inner)| {
                s_inner
                    .split_once("</a>")
                    .or_else(|| s_inner.split_once("</div>"))
                    .or_else(|| s_inner.split_once("</span>"))
            })
            .map(|(s, _)| strip_inline_tags(s))
            .unwrap_or_default();

        out.push(WebSearchHit {
            title: title_part,
            domain: extract_domain(&real_url),
            url: real_url,
            snippet,
            source: "duckduckgo".into(),
        });
    }
    out
}

fn parse_bing_html_results(html: &str, filter_cn_telecom_spam: bool) -> Vec<WebSearchHit> {
    let mut out = Vec::new();
    for block in html.split("<li class=\"b_algo").skip(1).take(18) {
        let Some(h2_inner) = extract_tag_inner_ci(block, "h2") else {
            continue;
        };
        let Some(href_raw) = extract_attr_value(h2_inner, "href") else {
            continue;
        };
        let decoded_href = decode_html_entities(&href_raw);
        let real_url = decode_bing_redirect_url(&decoded_href);
        if !real_url.starts_with("http://") && !real_url.starts_with("https://") {
            continue;
        }
        let domain = extract_domain(&real_url);
        if filter_cn_telecom_spam
            && (domain.ends_with("10086.cn")
                || domain.ends_with("189.cn")
                || domain.ends_with("10010.com"))
        {
            continue;
        }
        let title = strip_inline_tags(h2_inner);
        if title.is_empty() {
            continue;
        }
        // Gather ALL `<p>` and `b_caption` / `b_factrow` text in the result block for richer snippets
        let mut snip_parts = Vec::new();
        if let Some(p_txt) = extract_tag_inner_ci(block, "p").map(strip_inline_tags)
            && !p_txt.is_empty()
        {
            snip_parts.push(p_txt);
        }
        if let Some((_, cap_rest)) = block.split_once("b_caption")
            && let Some(div_txt) = extract_tag_inner_ci(cap_rest, "div").map(strip_inline_tags)
            && !div_txt.is_empty()
            && !snip_parts.iter().any(|existing| existing.contains(&div_txt))
        {
            snip_parts.push(div_txt);
        }
        let snippet = snip_parts.join(" — ");
        out.push(WebSearchHit {
            title,
            domain,
            url: real_url,
            snippet,
            source: "bing".into(),
        });
    }
    out
}

fn parse_baidu_html_results(html: &str) -> Vec<WebSearchHit> {
    let mut out = Vec::new();
    for block in html.split("c-container").skip(1).take(14) {
        let Some(h3_inner) = extract_tag_inner_ci(block, "h3") else {
            continue;
        };
        let Some(href_raw) = extract_attr_value(h3_inner, "href") else {
            continue;
        };
        let decoded_href = decode_html_entities(&href_raw);
        let url = if decoded_href.starts_with("//") {
            format!("https:{decoded_href}")
        } else {
            decoded_href
        };
        if !url.starts_with("http://") && !url.starts_with("https://") {
            continue;
        }
        let title = strip_inline_tags(h3_inner);
        if title.is_empty() {
            continue;
        }
        let snippet = block
            .split_once("content-right")
            .or_else(|| block.split_once("c-abstract"))
            .or_else(|| block.split_once("c-span-last"))
            .and_then(|(_, rest)| {
                rest.split_once('>')
                    .and_then(|(_, inner)| inner.split_once("</span>").or_else(|| inner.split_once("</div>")))
            })
            .map(|(s, _)| strip_inline_tags(s))
            .unwrap_or_default();
        out.push(WebSearchHit {
            title,
            domain: extract_domain(&url),
            url,
            snippet,
            source: "baidu".into(),
        });
    }
    out
}

fn parse_arxiv_atom_entries(xml: &str) -> Vec<WebSearchHit> {
    let mut out = Vec::new();
    for entry in xml.split("<entry>").skip(1).take(5) {
        let Some(id_url) = extract_tag_inner_ci(entry, "id").map(|s| s.trim().to_string()) else {
            continue;
        };
        let Some(title_raw) = extract_tag_inner_ci(entry, "title") else {
            continue;
        };
        let title = strip_inline_tags(title_raw);
        let summary = extract_tag_inner_ci(entry, "summary")
            .map(strip_inline_tags)
            .unwrap_or_default();
        if !title.is_empty() && id_url.starts_with("http") {
            let clipped_sum: String = summary.chars().take(700).collect();
            out.push(WebSearchHit {
                title: format!("[arXiv] {title}"),
                domain: "arxiv.org".into(),
                url: id_url,
                snippet: clipped_sum,
                source: "arxiv".into(),
            });
        }
    }
    out
}

fn decode_ddg_redirect_url(raw_href: &str) -> String {
    let clean = decode_html_entities(raw_href);
    if let Some((_, query)) = clean.split_once("uddg=") {
        let encoded = query.split('&').next().unwrap_or(query);
        if let Ok(decoded) = urlencoding::decode(encoded) {
            return decoded.into_owned();
        }
    }
    if clean.starts_with("//") {
        format!("https:{clean}")
    } else {
        clean
    }
}

fn decode_bing_redirect_url(raw_href: &str) -> String {
    if raw_href.contains("bing.com/ck/a")
        && let Some((_, after_u)) = raw_href.split_once("u=a1")
    {
        let b64_part = after_u.split('&').next().unwrap_or(after_u);
        use base64::Engine;
        let padded = format!(
            "{}{}",
            b64_part,
            "=".repeat((4 - (b64_part.len() % 4)) % 4)
        );
        if let Ok(bytes) = base64::engine::general_purpose::URL_SAFE
            .decode(&padded)
            .or_else(|_| base64::engine::general_purpose::STANDARD.decode(&padded))
            && let Ok(u) = String::from_utf8(bytes)
            && (u.starts_with("http://") || u.starts_with("https://"))
        {
            return u;
        }
    }
    raw_href.to_string()
}

fn extract_attr_value(fragment: &str, attr: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let pat = format!("{attr}={quote}");
        if let Some(pos) = fragment.find(&pat) {
            let rest = &fragment[pos + pat.len()..];
            if let Some(end) = rest.find(quote) {
                return Some(rest[..end].to_string());
            }
        }
    }
    None
}

fn extract_tag_inner_ci<'a>(html: &'a str, tag: &str) -> Option<&'a str> {
    let lower = html.to_ascii_lowercase();
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");
    let start_tag = lower.find(&open_pat)?;
    let after_open = start_tag + html[start_tag..].find('>')? + 1;
    let end_rel = lower[after_open..].find(&close_pat)?;
    Some(&html[after_open..after_open + end_rel])
}

fn strip_tag_block_ci(html: &str, tag: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let lower = html.to_ascii_lowercase();
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");
    let mut cursor = 0usize;
    while let Some(rel) = lower[cursor..].find(&open_pat) {
        let open_idx = cursor + rel;
        out.push_str(&html[cursor..open_idx]);
        if let Some(close_rel) = lower[open_idx..].find(&close_pat) {
            cursor = open_idx + close_rel + close_pat.len();
        } else {
            cursor = html.len();
            break;
        }
    }
    out.push_str(&html[cursor..]);
    out
}

fn strip_inline_tags(fragment: &str) -> String {
    let mut out = String::with_capacity(fragment.len());
    let mut in_tag = false;
    for c in fragment.chars() {
        if c == '<' {
            in_tag = true;
        } else if c == '>' {
            in_tag = false;
        } else if !in_tag {
            out.push(c);
        }
    }
    decode_html_entities(&out)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn webxtract_ml_extracts_article_markdown_and_code() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir.parent().unwrap();
        let sample_html = r#"<!DOCTYPE html>
        <html lang="zh-CN">
        <head><title>Rattle 3D 骨骼动画指南</title></head>
        <body>
          <nav><a href="/">首页</a><a href="/login">登录</a></nav>
          <article>
            <h1>Rattle 3D 骨骼与弹簧物理编排</h1>
            <p>使用 Bob @rig 模块可以在毫秒级构建双足角色骨骼绑定与次级弹簧物理跟随。</p>
            <p>通过 cycle 与 jiggle 原语组合，可以导出多片段 glTF 2.0 动画模型。</p>
            <pre><code class="language-python">rig = skeleton("biped", size=1.7)
p = cycle(rig, "walk", t)</code></pre>
          </article>
          <footer>Copyright 2026</footer>
        </body></html>"#;

        let res = run_webxtract_ml_on_html(
            repo_root,
            sample_html,
            Some("https://docs.omnirattle.dev/rigging"),
            false,
        )
        .await
        .expect("webxtract should succeed");

        assert_eq!(
            res.get("engine").and_then(Value::as_str),
            Some("taehnkim/webxtract@0.0.7")
        );
        let md = res.get("markdown").and_then(Value::as_str).unwrap_or("");
        assert!(md.contains("骨骼"), "Expected Chinese heading/body in markdown: {md}");
        assert!(md.contains("skeleton"), "Expected code snippet in markdown: {md}");
    }

    #[test]
    fn png_header_dimensions_and_filename_sanitizer_work() {
        let fake_png = [
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0,
            0, 0x02, 0x80, 0, 0, 0x01, 0xE0,
        ];
        assert_eq!(parse_image_dimensions(&fake_png), Some((640, 480)));
        let (mime, kind, ext) = detect_mime_and_kind(&fake_png, "application/octet-stream", "x");
        assert_eq!(mime, "image/png");
        assert_eq!(kind, "image");
        assert_eq!(ext, "png");
        assert_eq!(
            sanitize_download_filename("../../evil/render?v=1", "png"),
            "render.png"
        );
    }
}
