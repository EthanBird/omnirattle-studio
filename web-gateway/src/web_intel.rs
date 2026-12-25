//! Live Internet Search (`web_search`), Technical Documentation Lookup (`docs_lookup`),
//! and Built-in `taehnkim/webxtract` (`v0.0.7` Local GBDT ML Model) Web Page Extraction (`web_extract`).
//!
//! Designed for both repo-mode and single-executable `omnirattle-studio(.exe)` deployments:
//!   - Automatically detects and bypasses dead loopback `HTTPS_PROXY`/`HTTP_PROXY` environment variables
//!     so Windows/Linux TUN or direct routing never fails with proxy connection refused.
//!   - Runs the zero-dependency `taehnkim/webxtract` v0.0.7 ML DOM extractor (`vendor/webxtract/` or
//!     embedded `storage/.runtime/webxtract/`), with a pure-Rust HTML-to-Markdown fallback if `node` is absent.

use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
    (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 OmniRattleStudio/0.4";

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

/// Checks whether a configured loopback proxy (`127.0.0.1:<port>` or `localhost:<port>`) is actually listening.
/// If the OS has a stale closed loopback proxy set in `HTTPS_PROXY` / `HTTP_PROXY`, returns `true` so we call `.no_proxy()`.
fn has_dead_loopback_proxy_env() -> bool {
    for key in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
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

/// Applies OmniRattle's TUN-safe proxy policy to any `reqwest::ClientBuilder` (used across Web Intel,
/// OpenCode Go / DeepSeek / MiniMax `jcode_providers`, and ChatGPT Codex OAuth `codex_provider`).
pub fn apply_resilient_proxy_policy(mut builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    if let Ok(explicit_proxy) = std::env::var("OMNIRATTLE_WEB_PROXY")
        && !explicit_proxy.trim().is_empty()
    {
        if let Ok(proxy) = reqwest::Proxy::all(explicit_proxy.trim()) {
            builder = builder.proxy(proxy);
        }
    } else if has_dead_loopback_proxy_env() || cfg!(target_os = "windows") {
        // On Windows hosts using TUN mode (Clash/Mihomo/Sing-box), HKCU Internet Settings often retains
        // a stale `127.0.0.1:7897` HTTP proxy entry even when upstream nodes route via TUN.
        builder = builder.no_proxy();
    }
    builder
}

/// Builds a resilient `reqwest::Client` that routes directly via system/TUN interfaces by default
/// (avoiding broken Windows Registry loopback proxy leftovers unless `OMNIRATTLE_WEB_PROXY` is explicitly set).
pub fn build_resilient_web_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    let builder = reqwest::Client::builder()
        .user_agent(BROWSER_UA)
        .redirect(Policy::limited(6))
        .timeout(Duration::from_secs(timeout_secs.clamp(3, 60)));

    apply_resilient_proxy_policy(builder)
        .build()
        .map_err(|e| format!("Failed building HTTP client: {e}"))
}

/// Resolves the directory containing `webxtract_runner.mjs` and `dist/index.js`,
/// checking both repo `vendor/webxtract` and single-binary `storage/.runtime/webxtract`.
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
    // Attempt on-demand unpack from embedded single-binary assets if available
    if let Ok(extracted_root) = crate::embedded::ensure_embedded_runtime_extracted(&storage_dir) {
        let unpacked = extracted_root.join("webxtract");
        if unpacked.join("webxtract_runner.mjs").exists() {
            return Some(unpacked);
        }
    }
    None
}

fn validate_external_http_url(raw_url: &str) -> Result<String, String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err("URL cannot be empty".into());
    }
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let parsed = reqwest::Url::parse(&with_scheme).map_err(|e| format!("Invalid URL '{trimmed}': {e}"))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(format!("Unsupported URL scheme '{}': only http/https allowed", parsed.scheme()));
    }
    let allow_local = std::env::var("OMNIRATTLE_ALLOW_LOCAL_WEB_EXTRACT")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    if !allow_local && let Some(host) = parsed.host_str() {
        let h = host.trim_matches(['[', ']']).to_ascii_lowercase();
        if h == "localhost" || h.ends_with(".localhost") || h == "metadata.google.internal" {
            return Err("Refusing loopback/metadata host in web_extract".into());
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
                return Err(format!("Refusing private/loopback IP '{ip}' in web_extract"));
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
    // Strip <script>, <style>, <noscript>, <svg>, <nav>, <footer>
    let mut cleaned = html.to_string();
    for tag in ["script", "style", "noscript", "svg", "nav", "footer"] {
        cleaned = strip_tag_block_ci(&cleaned, tag);
    }
    // Convert block breaks to newlines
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

fn focus_window_markdown(markdown: &str, focus_query: Option<&str>, max_chars: usize) -> (String, bool) {
    let cap = max_chars.clamp(1200, 60_000);
    if markdown.chars().count() <= cap {
        return (markdown.to_string(), false);
    }
    if let Some(q) = focus_query.map(str::trim).filter(|s| !s.is_empty()) {
        let terms: Vec<String> = q
            .split_whitespace()
            .map(|w| w.to_lowercase())
            .filter(|w| w.chars().count() >= 2)
            .collect();
        if !terms.is_empty() {
            let blocks: Vec<&str> = markdown.split("\n\n").collect();
            let mut scored: Vec<(usize, i32, &str)> = blocks
                .iter()
                .enumerate()
                .map(|(idx, blk)| {
                    let low = blk.to_lowercase();
                    let mut sc = if idx < 2 { 2 } else { 0 };
                    if blk.trim_start().starts_with('#') {
                        sc += 1;
                    }
                    if blk.contains("```") {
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

/// Fetches a live URL and extracts structured Markdown, metadata, code blocks, and equations
/// using the built-in `taehnkim/webxtract` (`v0.0.7`) local ML model!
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
    let cap = max_chars.unwrap_or(16_000);

    // Direct Markdown / Plain-text / JSON endpoints (e.g. `llms.txt`, raw GitHub README, JSON APIs)
    if (content_type.contains("text/markdown")
        || content_type.contains("text/plain")
        || content_type.contains("application/json"))
        && !body_str.trim_start().starts_with("<!DOCTYPE")
        && !body_str.trim_start().starts_with("<html")
    {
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
            code_blocks: Vec::new(),
            equations: Vec::new(),
            images: Vec::new(),
            truncated,
        });
    }

    // Primary path: Built-in `taehnkim/webxtract` v0.0.7 ML DOM Extractor!
    match run_webxtract_ml_on_html(workspace_root, &body_str, Some(&final_url), include_frontmatter).await {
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

// ==================== Multi-Source Zero-Key Live Internet Search (`web_search`) ====================

/// Executes live internet search across configured API keys (Tavily/Brave if set) + zero-key live web
/// search engines (DuckDuckGo HTML, Bing Web, GitHub REST, and Wikipedia EN/ZH).
pub async fn web_search_live(
    query: &str,
    max_results: usize,
    domain_filter: Option<&str>,
) -> Result<Value, String> {
    let q_trimmed = query.trim();
    if q_trimmed.is_empty() {
        return Err("Search query cannot be empty".into());
    }
    let limit = max_results.clamp(1, 15);
    let effective_query = match domain_filter.map(str::trim).filter(|d| !d.is_empty()) {
        Some(dom) if !q_trimmed.contains("site:") => format!("{q_trimmed} site:{dom}"),
        _ => q_trimmed.to_string(),
    };

    let client = build_resilient_web_client(14)?;
    let mut hits: Vec<WebSearchHit> = Vec::new();
    let mut engines_used: Vec<String> = Vec::new();

    // 1. Optional Tavily API key acceleration if configured in env
    if let Ok(tavily_key) = std::env::var("TAVILY_API_KEY")
        && !tavily_key.trim().is_empty()
    {
        if let Ok(resp) = client
            .post("https://api.tavily.com/search")
            .json(&json!({
                "api_key": tavily_key.trim(),
                "query": effective_query,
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

    // 2. Concurrent Zero-Key Multi-Engine Search (`cn.bing.com` + `GitHub REST` + `DuckDuckGo HTML` in parallel!)
    if hits.len() < limit {
        let fast_client = build_resilient_web_client(6)?;
        let has_cjk = q_trimmed.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
        let bing_url = if has_cjk {
            format!(
                "https://cn.bing.com/search?q={}",
                urlencoding::encode(&effective_query)
            )
        } else {
            format!(
                "https://cn.bing.com/search?q={}&ensearch=1",
                urlencoding::encode(&effective_query)
            )
        };
        let ddg_url = format!(
            "https://html.duckduckgo.com/html/?q={}",
            urlencoding::encode(&effective_query)
        );
        let gh_url = format!(
            "https://api.github.com/search/repositories?q={}&per_page=5",
            urlencoding::encode(q_trimmed)
        );
        let want_gh = domain_filter.is_none_or(|d| d.contains("github.com"));

        let bing_fut = async {
            let resp = fast_client
                .get(&bing_url)
                .header("Accept-Language", "zh-CN,zh;q=0.9,en-US;q=0.85,en;q=0.8")
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let html = resp.text().await.ok()?;
            let parsed = parse_bing_html_results(&html);
            (!parsed.is_empty()).then_some(parsed)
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
            for item in items.iter().take(5) {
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
                    gh_hits.push(WebSearchHit {
                        title: format!("{full_name} (★ {stars})"),
                        url: html_url.to_string(),
                        snippet: desc.to_string(),
                        domain: "github.com".into(),
                        source: "github".into(),
                    });
                }
            }
            (!gh_hits.is_empty()).then_some(gh_hits)
        };

        let (bing_res, ddg_res, gh_res) = tokio::join!(bing_fut, ddg_fut, gh_fut);

        if let Some(ddg_hits) = ddg_res {
            engines_used.push("duckduckgo".into());
            hits.extend(ddg_hits);
        }
        if let Some(bing_hits) = bing_res {
            engines_used.push("bing".into());
            hits.extend(bing_hits);
        }
        if let Some(gh_hits) = gh_res {
            engines_used.push("github".into());
            hits.extend(gh_hits);
        }
    }

    // 5. Wikipedia API fallback for factual/scientific/dimensional queries
    if hits.len() < 3 && domain_filter.is_none() {
        let has_cjk = q_trimmed.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
        let wiki_host = if has_cjk {
            "zh.wikipedia.org"
        } else {
            "en.wikipedia.org"
        };
        let wiki_url = format!(
            "https://{wiki_host}/w/api.php?action=query&list=search&srsearch={}&utf8=1&format=json&srlimit=3",
            urlencoding::encode(q_trimmed)
        );
        if let Ok(resp) = client.get(&wiki_url).send().await
            && resp.status().is_success()
            && let Ok(val) = resp.json::<Value>().await
            && let Some(arr) = val
                .get("query")
                .and_then(|q| q.get("search"))
                .and_then(Value::as_array)
        {
            let mut added = false;
            for item in arr {
                if let Some(title) = item.get("title").and_then(Value::as_str) {
                    let raw_snip = item.get("snippet").and_then(Value::as_str).unwrap_or("");
                    let (_, clean_snip) = fallback_rust_html_to_markdown(raw_snip);
                    let page_url = format!(
                        "https://{wiki_host}/wiki/{}",
                        urlencoding::encode(&title.replace(' ', "_"))
                    );
                    hits.push(WebSearchHit {
                        title: format!("{title} - Wikipedia"),
                        url: page_url,
                        snippet: clean_snip.replace('\n', " "),
                        domain: wiki_host.into(),
                        source: "wikipedia".into(),
                    });
                    added = true;
                }
            }
            if added {
                engines_used.push("wikipedia".into());
            }
        }
    }

    // Deduplicate by URL and enforce optional `domain_filter`
    let mut seen = HashSet::new();
    let dom_filter = domain_filter
        .map(|d| d.trim().to_ascii_lowercase())
        .filter(|d| !d.is_empty());
    let mut deduped = Vec::new();
    for hit in hits {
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
        if seen.insert(norm_key) {
            deduped.push(hit);
            if deduped.len() >= limit {
                break;
            }
        }
    }

    Ok(json!({
        "ok": true,
        "query": q_trimmed,
        "engines_used": engines_used,
        "count": deduped.len(),
        "results": deduped,
    }))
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
    let cap = max_chars.unwrap_or(14_000).clamp(1500, 40_000);
    let client = build_resilient_web_client(16)?;
    let lib_lower = lib.to_ascii_lowercase();

    // 1. Check Context7 public LLMs.txt documentation API first (`https://context7.com/api/v1/search`)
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
                "https://context7.com/{id_clean}/llms.txt?topic={}&tokens=3500",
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

    // 2. Rust Crate Direct `crates.io` + `docs.rs` Resolution when querying Rust crates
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

    // 3. Targeted web search for official documentation pages + `taehnkim/webxtract` extraction!
    let search_q = if q.is_empty() {
        format!("{lib} official documentation reference")
    } else if lib.is_empty() {
        format!("{q} documentation")
    } else {
        format!("{lib} {q} documentation")
    };
    let search_res = web_search_live(&search_q, 6, None).await?;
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

    // Extract top 2 documentation pages using built-in `taehnkim/webxtract`!
    let mut extracted_docs = Vec::new();
    let per_doc_cap = (cap / 2).max(2500);
    for doc_url in candidate_urls.iter().take(3) {
        if extracted_docs.len() >= 2 {
            break;
        }
        // If it's a GitHub repo root URL `https://github.com/<owner>/<repo>`, fetch raw README directly or extract repo page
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

// ==================== HTML Search Result Parsers & Helpers ====================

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

fn parse_bing_html_results(html: &str) -> Vec<WebSearchHit> {
    let mut out = Vec::new();
    for block in html.split("<li class=\"b_algo").skip(1).take(16) {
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
        let title = strip_inline_tags(h2_inner);
        if title.is_empty() {
            continue;
        }
        let snippet = extract_tag_inner_ci(block, "p")
            .map(strip_inline_tags)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                block
                    .split_once("b_caption")
                    .and_then(|(_, rest)| extract_tag_inner_ci(rest, "div"))
                    .map(strip_inline_tags)
            })
            .unwrap_or_default();
        out.push(WebSearchHit {
            title,
            domain: extract_domain(&real_url),
            url: real_url,
            snippet,
            source: "bing".into(),
        });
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
}
