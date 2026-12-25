//! Native `EthanBird/fastcolab` Integration & Web-Triggered Google Colab OAuth 2.0 Login Bridge.
//!
//! Integrates `vendor/fastcolab` (Rust native fast-paths for Google Colab CLI v0.8.1:
//! `< 2ms` SQLite-locked local session store, zero-redirect `ureq` Jupyter Contents API,
//! and native `tungstenite` WebSocket kernel execution with `--env` secret isolation)
//! alongside an interactive Web-UI OAuth 2.0 login flow (ephemeral loopback callback +
//! remote headless copy-paste fallback) that writes `google-colab-cli`-compatible
//! authorized user credentials without ever printing or exposing raw tokens.

use crate::runtime_bus::{RuntimeEventBus, StudioSseEvent};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub const GOOGLE_OAUTH_AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub const GOOGLE_OAUTH_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const GOOGLE_USERINFO_URL: &str = "https://www.googleapis.com/oauth2/v2/userinfo";

pub const COLAB_PUBLIC_SCOPES: &[&str] = &[
    "openid",
    "https://www.googleapis.com/auth/userinfo.profile",
    "https://www.googleapis.com/auth/userinfo.email",
    "https://www.googleapis.com/auth/cloud-platform",
    "https://www.googleapis.com/auth/colaboratory",
    "https://www.googleapis.com/auth/drive.file",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FastColabSessionView {
    pub name: String,
    pub endpoint: String,
    pub hardware: String,
    pub shape: String,
    pub variant: String,
    pub status: String,
    pub token_fresh: bool,
    pub token_expires_at: Option<String>,
    pub is_protected_cpu_resident: bool,
    pub colab_web_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FastColabStatusReport {
    pub fastcolab_available: bool,
    pub fastcolab_binary: Option<String>,
    pub fastcolab_version: Option<String>,
    pub upstream_colab_available: bool,
    pub upstream_colab_binary: Option<String>,
    pub oauth_client_configured: bool,
    pub oauth_authenticated: bool,
    pub account_email: Option<String>,
    pub has_refresh_token: bool,
    pub token_expiry: Option<String>,
    pub token_store_path: String,
    pub local_sessions: Vec<FastColabSessionView>,
}

#[derive(Debug, Clone)]
pub struct PendingColabWebOAuth {
    pub client_id: String,
    pub client_secret: Option<String>,
    pub state: String,
    pub code_verifier: String,
    pub redirect_uri: String,
    pub authorize_url: String,
    pub callback_port: u16,
}

fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Discovers the compiled `fastcolab` binary (workspace target, vendor build, or system PATH).
pub fn resolve_fastcolab_binary(workspace_root: &Path) -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("OMNIRATTLE_FASTCOLAB_BIN") {
        let p = PathBuf::from(explicit.trim());
        if p.exists() {
            return Some(p);
        }
    }
    let exe_name = if cfg!(windows) {
        "fastcolab.exe"
    } else {
        "fastcolab"
    };
    let candidates = [
        workspace_root
            .join("storage")
            .join(".runtime")
            .join(exe_name),
        workspace_root.join("target").join("release").join(exe_name),
        workspace_root.join("target").join("debug").join(exe_name),
        workspace_root
            .join("vendor")
            .join("fastcolab")
            .join("target")
            .join("release")
            .join(exe_name),
        home_dir().join(".cargo").join("bin").join(exe_name),
        home_dir().join(".local").join("bin").join(exe_name),
    ];
    for c in candidates {
        if c.exists() {
            return Some(c);
        }
    }
    // Check PATH
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(exe_name);
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Discovers the Python interpreter inside the `google-colab-cli` tool virtual environment across Linux, macOS, and Windows.
pub fn resolve_colab_cli_python() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("COLAB_CLI_PYTHON") {
        let p = PathBuf::from(explicit.trim());
        if p.exists() {
            return Some(p);
        }
    }
    let home = home_dir();
    let candidates = [
        home.join(".local")
            .join("share")
            .join("uv")
            .join("tools")
            .join("google-colab-cli")
            .join(if cfg!(windows) { "Scripts" } else { "bin" })
            .join(if cfg!(windows) { "python.exe" } else { "python" }),
        home.join("AppData")
            .join("Roaming")
            .join("uv")
            .join("tools")
            .join("google-colab-cli")
            .join("Scripts")
            .join("python.exe"),
        PathBuf::from(r"E:\colab-cli\tools\google-colab-cli\Scripts\python.exe"),
    ];
    candidates.into_iter().find(|c| c.exists())
}

/// Discovers upstream official `colab` CLI binary (`FASTCOLAB_UPSTREAM` / `uv` tool bin / `PATH`).
pub fn resolve_upstream_colab_binary() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("FASTCOLAB_UPSTREAM") {
        let p = PathBuf::from(explicit.trim());
        if p.exists() {
            return Some(p);
        }
    }
    let exe_name = if cfg!(windows) { "colab.exe" } else { "colab" };
    let candidates = [
        PathBuf::from(r"E:\colab-cli\bin\colab.exe"),
        PathBuf::from(r"E:\colab-cli\tools\google-colab-cli\Scripts\colab.exe"),
        home_dir().join(".local").join("bin").join(exe_name),
    ];
    for c in candidates {
        if c.exists() {
            return Some(c);
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(exe_name);
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Primary token storage paths used by `google-colab-cli` and `colab_gpu_dispatcher.py`.
pub fn primary_colab_token_path() -> PathBuf {
    if let Ok(p) = std::env::var("COLAB_CLI_TOKEN_PATH") {
        if !p.trim().is_empty() {
            return PathBuf::from(p.trim());
        }
    }
    let win_default = PathBuf::from(r"E:\colab-cli\config\token.json");
    if cfg!(windows) && (win_default.exists() || Path::new(r"E:\colab-cli").exists()) {
        return win_default;
    }
    home_dir()
        .join(".config")
        .join("colab-cli")
        .join("token.json")
}

fn candidate_colab_token_paths() -> Vec<PathBuf> {
    let mut paths = vec![primary_colab_token_path()];
    let extras = [
        PathBuf::from(r"E:\colab-cli\config\token.json"),
        home_dir()
            .join(".gemini")
            .join("config")
            .join("skills")
            .join("colab-gdrive-direct")
            .join("credentials")
            .join("colab_token.json"),
        home_dir()
            .join(".config")
            .join("colab-cli")
            .join("token.json"),
        home_dir().join(".colab-cli-token.json"),
    ];
    for p in extras {
        if !paths.contains(&p) {
            paths.push(p);
        }
    }
    paths
}

/// Resolves Google OAuth2 Desktop/Installed-App client credentials (`client_id`, `client_secret`)
/// from standard `google-colab-cli` locations or environment variables without exposing secrets.
pub fn load_colab_oauth_client_credentials() -> Result<(String, Option<String>), String> {
    if let Ok(cid) = std::env::var("COLAB_OAUTH_CLIENT_ID") {
        if !cid.trim().is_empty() {
            let csec = std::env::var("COLAB_OAUTH_CLIENT_SECRET")
                .ok()
                .filter(|s| !s.trim().is_empty());
            return Ok((cid.trim().to_string(), csec));
        }
    }

    let config_candidates = [
        home_dir().join(".colab-cli-oauth-config.json"),
        PathBuf::from(
            r"E:\colab-cli\tools\google-colab-cli\Lib\site-packages\colab_cli\oauth_config.json",
        ),
        home_dir()
            .join(".gemini")
            .join("config")
            .join("skills")
            .join("colab-gdrive-direct")
            .join("credentials")
            .join("colab_client_oauth_config.json"),
        home_dir()
            .join(".local")
            .join("share")
            .join("uv")
            .join("tools")
            .join("google-colab-cli")
            .join("lib")
            .join("site-packages")
            .join("colab_cli")
            .join("oauth_config.json"),
    ];

    for path in config_candidates {
        if let Ok(raw) = std::fs::read_to_string(&path) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                let node = v
                    .get("installed")
                    .or_else(|| v.get("web"))
                    .unwrap_or(&v);
                if let Some(cid) = node
                    .get("client_id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                {
                    let csec = node
                        .get("client_secret")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .map(ToOwned::to_owned);
                    return Ok((cid.to_string(), csec));
                }
            }
        }
    }

    // Fallback: inspect existing authorized token file's embedded `client_id` / `client_secret`
    for tok_path in candidate_colab_token_paths() {
        if let Ok(raw) = std::fs::read_to_string(&tok_path) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                if let Some(cid) = v
                    .get("client_id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                {
                    let csec = v
                        .get("client_secret")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .map(ToOwned::to_owned);
                    return Ok((cid.to_string(), csec));
                }
            }
        }
    }

    Err("未找到 Google Colab OAuth Client 配置（请放置 ~/.colab-cli-oauth-config.json 或安装 google-colab-cli）".into())
}

/// Pure-Rust Howard Hinnant civil-from-days UTC RFC3339 formatter (`YYYY-MM-DDTHH:MM:SSZ`).
fn unix_secs_to_rfc3339_utc(unix_secs: i64) -> String {
    let days = unix_secs.div_euclid(86_400);
    let secs_of_day = unix_secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    let hh = secs_of_day / 3600;
    let mm = (secs_of_day % 3600) / 60;
    let ss = secs_of_day % 60;
    format!("{year:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

fn current_unix_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Reads `~/.config/colab-cli/sessions.json` directly using `fastcolab`'s schema,
/// stripping all proxy tokens so zero credentials ever cross the API boundary.
pub fn read_local_sessions_snapshot() -> Vec<FastColabSessionView> {
    let sessions_path = home_dir()
        .join(".config")
        .join("colab-cli")
        .join("sessions.json");
    let Ok(raw) = std::fs::read_to_string(&sessions_path) else {
        return Vec::new();
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };

    let min_expiry_iso = unix_secs_to_rfc3339_utc(current_unix_secs() + 300);
    let mut out = Vec::new();
    for (key, s) in map {
        let hardware = match s.get("accelerator").and_then(Value::as_str) {
            None | Some("NONE") | Some("") => "CPU".to_string(),
            Some(v) => v.to_string(),
        };
        let shape = if s.get("machine_shape") == Some(&json!("HIGH_RAM"))
            || s.get("machine_shape") == Some(&json!(1))
        {
            "High-RAM".to_string()
        } else {
            "Standard".to_string()
        };
        let variant = s
            .get("variant")
            .and_then(Value::as_str)
            .unwrap_or("DEFAULT")
            .to_string();
        let endpoint = s
            .get("endpoint")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let status = if let Some(run_desc) = s.get("running").and_then(Value::as_str) {
            format!("BUSY ({run_desc})")
        } else {
            "IDLE".to_string()
        };
        let token_expires_at = s
            .get("token_expires_at")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let has_tok = s
            .get("token")
            .and_then(Value::as_str)
            .is_some_and(|t| !t.is_empty());
        let token_fresh = has_tok
            && token_expires_at
                .as_deref()
                .is_some_and(|ts| ts > min_expiry_iso.as_str());
        let is_protected_cpu_resident = variant == "DEFAULT" || hardware == "CPU";
        let path_enc = format!("%2Ftun%2Fm%2F{}", urlencoding::encode(&endpoint));
        let colab_web_url = if endpoint.is_empty() {
            "https://colab.research.google.com".to_string()
        } else {
            format!(
                "https://colab.research.google.com/notebooks/empty.ipynb?dbu={path_enc}#datalabBackendUrl=https://colab.research.google.com/tun/m/{endpoint}"
            )
        };

        out.push(FastColabSessionView {
            name: key,
            endpoint,
            hardware,
            shape,
            variant,
            status,
            token_fresh,
            token_expires_at,
            is_protected_cpu_resident,
            colab_web_url,
        });
    }
    out
}

pub async fn inspect_fastcolab_status(workspace_root: &Path) -> FastColabStatusReport {
    let fc_bin = resolve_fastcolab_binary(workspace_root);
    let up_bin = resolve_upstream_colab_binary();

    let fc_version = if let Some(ref bin) = fc_bin {
        tokio::time::timeout(
            Duration::from_secs(3),
            tokio::process::Command::new(bin).arg("--version").output(),
        )
        .await
        .ok()
        .and_then(|r| r.ok())
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    } else {
        None
    };

    let oauth_client_configured = load_colab_oauth_client_credentials().is_ok();
    let primary_tok = primary_colab_token_path();

    let mut oauth_authenticated = false;
    let mut has_refresh_token = false;
    let mut token_expiry = None;
    let mut account_email = None;
    let mut active_tok_path = primary_tok.display().to_string();

    for cand in candidate_colab_token_paths() {
        if let Ok(raw) = std::fs::read_to_string(&cand) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                let has_tok = v
                    .get("token")
                    .or_else(|| v.get("access_token"))
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.is_empty());
                let has_rt = v
                    .get("refresh_token")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.is_empty());
                if has_tok || has_rt {
                    oauth_authenticated = true;
                    has_refresh_token = has_rt;
                    active_tok_path = cand.display().to_string();
                    token_expiry = v
                        .get("expiry")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned);
                    account_email = v
                        .get("account_email")
                        .or_else(|| v.get("account"))
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned);
                    break;
                }
            }
        }
    }

    FastColabStatusReport {
        fastcolab_available: fc_bin.is_some(),
        fastcolab_binary: fc_bin.map(|p| p.display().to_string()),
        fastcolab_version: fc_version,
        upstream_colab_available: up_bin.is_some(),
        upstream_colab_binary: up_bin.map(|p| p.display().to_string()),
        oauth_client_configured,
        oauth_authenticated,
        account_email,
        has_refresh_token,
        token_expiry,
        token_store_path: active_tok_path,
        local_sessions: read_local_sessions_snapshot(),
    }
}

/// Starts a Web-Triggered Google Colab OAuth 2.0 PKCE Login session:
///   1. Binds an ephemeral local loopback listener (`http://localhost:<port>/`) so local browser logins
///      complete automatically with 0 copy-paste!
///   2. Also stores `PendingColabWebOAuth` in memory so remote Linux deployments can complete login
///      by pasting the redirected callback URL or `code` in the Web UI!
pub async fn start_fastcolab_web_oauth(
    pending_slot: Arc<Mutex<Option<PendingColabWebOAuth>>>,
    event_bus: Arc<RuntimeEventBus>,
) -> Result<Value, String> {
    let (client_id, client_secret) = load_colab_oauth_client_credentials()?;

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("Failed binding loopback OAuth callback listener: {e}"))?;
    let callback_port = listener
        .local_addr()
        .map_err(|e| format!("Failed reading listener port: {e}"))?
        .port();
    let redirect_uri = format!("http://localhost:{callback_port}/");

    let mut verifier_bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut verifier_bytes);
    let code_verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);

    let mut sha = Sha256::new();
    sha.update(code_verifier.as_bytes());
    let code_challenge = URL_SAFE_NO_PAD.encode(sha.finalize());

    let mut state_bytes = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut state_bytes);
    let state = URL_SAFE_NO_PAD.encode(state_bytes);

    let scopes_joined = COLAB_PUBLIC_SCOPES.join(" ");
    let authorize_url = format!(
        "{GOOGLE_OAUTH_AUTH_URL}?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}&access_type=offline&prompt={}&code_challenge={}&code_challenge_method=S256",
        urlencoding::encode(&client_id),
        urlencoding::encode(&redirect_uri),
        urlencoding::encode(&scopes_joined),
        urlencoding::encode(&state),
        urlencoding::encode("consent select_account"),
        urlencoding::encode(&code_challenge),
    );

    let pending = PendingColabWebOAuth {
        client_id,
        client_secret,
        state: state.clone(),
        code_verifier,
        redirect_uri: redirect_uri.clone(),
        authorize_url: authorize_url.clone(),
        callback_port,
    };

    {
        let mut guard = pending_slot.lock().unwrap();
        *guard = Some(pending.clone());
    }

    // Spawn automatic loopback callback receiver (auto-completes when user signs in on same workstation)
    let slot_bg = pending_slot.clone();
    let bus_bg = event_bus.clone();
    tokio::spawn(async move {
        let accept_res = tokio::time::timeout(Duration::from_secs(600), listener.accept()).await;
        let Ok(Ok((mut socket, _))) = accept_res else {
            return;
        };
        let mut buf = vec![0u8; 8192];
        let Ok(n) = socket.read(&mut buf).await else {
            return;
        };
        let req_txt = String::from_utf8_lossy(&buf[..n]);
        let first_line = req_txt.lines().next().unwrap_or("");
        let path_and_q = first_line.split_whitespace().nth(1).unwrap_or("/");

        let result = complete_fastcolab_web_oauth(&slot_bg, path_and_q).await;
        let html = match &result {
            Ok(email_opt) => {
                let acct = email_opt.as_deref().unwrap_or("Google Colab Account");
                bus_bg.emit(StudioSseEvent::FastcolabAuthCompleted {
                    account_email: acct.to_string(),
                });
                format!(
                    "<!doctype html><html><head><meta charset='utf-8'><title>FastColab 登录成功</title></head>\
                     <body style='background:#0d0d0f;color:#f4f4f5;font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;margin:0;'>\
                     <div style='background:#16161a;border:1px solid #27272a;border-radius:16px;padding:32px 40px;max-width:440px;text-align:center;'>\
                     <div style='color:#10b981;font-size:15px;font-weight:600;margin-bottom:8px;'>FastColab &amp; Google Colab 授权成功</div>\
                     <div style='color:#a1a1aa;font-size:13px;line-height:1.6;'>已绑定账号：{acct}<br/>您可以直接关闭此浏览器标签页并返回 OmniRattle Studio。</div>\
                     </div></body></html>"
                )
            }
            Err(err_msg) => format!(
                "<!doctype html><html><head><meta charset='utf-8'><title>授权失败</title></head>\
                 <body style='background:#0d0d0f;color:#f4f4f5;font-family:system-ui,sans-serif;padding:40px;'>\
                 <h3>FastColab OAuth 回调失败</h3><p style='color:#f87171;'>{err_msg}</p></body></html>"
            ),
        };
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        let _ = socket.write_all(resp.as_bytes()).await;
        let _ = socket.shutdown().await;
    });

    Ok(json!({
        "ok": true,
        "authorize_url": authorize_url,
        "redirect_uri": redirect_uri,
        "callback_port": callback_port,
        "state": state,
        "supports_auto_loopback": true,
        "supports_manual_paste": true,
    }))
}

/// Completes Google Colab OAuth 2.0 code exchange (either from automatic loopback listener
/// or from manual callback URL / authorization code paste on remote Linux hosts).
pub async fn complete_fastcolab_web_oauth(
    pending_slot: &Arc<Mutex<Option<PendingColabWebOAuth>>>,
    pasted_url_or_code: &str,
) -> Result<Option<String>, String> {
    let pending = {
        let guard = pending_slot.lock().unwrap();
        guard
            .clone()
            .ok_or_else(|| "当前没有进行中的 FastColab 登录会话，请先点击「拉起 Colab 登录页」".to_string())?
    };

    let (code, pasted_state) =
        crate::vault::OAuthPkceChallenge::parse_pasted_callback_or_code(pasted_url_or_code)?;
    if let Some(st) = pasted_state {
        if !st.is_empty() && st != pending.state {
            return Err("OAuth state 校验不匹配，请重新发起登录".into());
        }
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let mut form: Vec<(&str, &str)> = vec![
        ("grant_type", "authorization_code"),
        ("client_id", pending.client_id.as_str()),
        ("code", code.as_str()),
        ("redirect_uri", pending.redirect_uri.as_str()),
        ("code_verifier", pending.code_verifier.as_str()),
    ];
    if let Some(ref sec) = pending.client_secret {
        form.push(("client_secret", sec.as_str()));
    }

    let token_resp = client
        .post(GOOGLE_OAUTH_TOKEN_URL)
        .form(&form)
        .send()
        .await
        .map_err(|e| format!("Google OAuth token exchange request failed: {e}"))?;

    let status = token_resp.status();
    let payload: Value = token_resp
        .json()
        .await
        .map_err(|e| format!("Invalid Google OAuth token JSON (HTTP {status}): {e}"))?;

    if !status.is_success() {
        let desc = payload
            .get("error_description")
            .or_else(|| payload.get("error"))
            .and_then(Value::as_str)
            .unwrap_or("Google OAuth authorization_code rejected");
        return Err(format!("Google OAuth HTTP {status}: {desc}"));
    }

    let access_token = payload
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Google OAuth response missing `access_token`".to_string())?;

    let mut refresh_token = payload
        .get("refresh_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    // Preserve previous refresh_token if Google omitted it on re-consent
    if refresh_token.is_none() {
        for cand in candidate_colab_token_paths() {
            if let Ok(existing_raw) = std::fs::read_to_string(&cand) {
                if let Ok(existing_v) = serde_json::from_str::<Value>(&existing_raw) {
                    if let Some(old_rt) = existing_v
                        .get("refresh_token")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        refresh_token = Some(old_rt.to_string());
                        break;
                    }
                }
            }
        }
    }

    let expires_in = payload
        .get("expires_in")
        .and_then(Value::as_i64)
        .unwrap_or(3600);
    let expiry_iso = unix_secs_to_rfc3339_utc(current_unix_secs() + expires_in);

    // Best-effort fetch of signed-in Google email for UI display (never logs token)
    let account_email = match client
        .get(GOOGLE_USERINFO_URL)
        .bearer_auth(access_token)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r
            .json::<Value>()
            .await
            .ok()
            .and_then(|u| u.get("email").and_then(Value::as_str).map(ToOwned::to_owned)),
        _ => None,
    };

    // Write standard `google.oauth2.credentials.Credentials.to_json()` format compatible with `colab-cli` 0.8.1
    let authorized_user_doc = json!({
        "token": access_token,
        "refresh_token": refresh_token,
        "token_uri": GOOGLE_OAUTH_TOKEN_URL,
        "client_id": pending.client_id,
        "client_secret": pending.client_secret.unwrap_or_default(),
        "scopes": COLAB_PUBLIC_SCOPES,
        "universe_domain": "googleapis.com",
        "account": account_email.clone().unwrap_or_default(),
        "account_email": account_email,
        "expiry": expiry_iso,
    });

    let serialized = serde_json::to_string_pretty(&authorized_user_doc)
        .map_err(|e| format!("Serialize token JSON error: {e}"))?;

    let primary_path = primary_colab_token_path();
    if let Some(parent) = primary_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Create token directory failed: {e}"))?;
    }
    std::fs::write(&primary_path, &serialized)
        .map_err(|e| format!("Write Colab token file failed: {e}"))?;

    // Also mirror to colab-gdrive-direct skill token location if its directory already exists
    let skill_tok = home_dir()
        .join(".gemini")
        .join("config")
        .join("skills")
        .join("colab-gdrive-direct")
        .join("credentials")
        .join("colab_token.json");
    if let Some(parent) = skill_tok.parent() {
        if parent.exists() && skill_tok != primary_path {
            let _ = std::fs::write(&skill_tok, &serialized);
        }
    }

    {
        let mut guard = pending_slot.lock().unwrap();
        *guard = None;
    }

    Ok(account_email)
}

/// Runs `fastcolab sessions` (online upstream sync) or `fastcolab sessions --local` (zero-latency Rust path)
/// and returns updated status + stdout summary without leaking proxy tokens.
pub async fn run_fastcolab_sync_or_probe(
    workspace_root: &Path,
    online_sync: bool,
) -> Result<Value, String> {
    let Some(fc_bin) = resolve_fastcolab_binary(workspace_root) else {
        return Err("fastcolab 可执行文件尚未编译或未安装".into());
    };
    let mut cmd = tokio::process::Command::new(&fc_bin);
    if let Some(up) = resolve_upstream_colab_binary() {
        cmd.env("FASTCOLAB_UPSTREAM", up);
    }
    cmd.arg("sessions");
    if !online_sync {
        cmd.arg("--local");
    }

    let t0 = std::time::Instant::now();
    let out = tokio::time::timeout(Duration::from_secs(if online_sync { 20 } else { 4 }), cmd.output())
        .await
        .map_err(|_| "fastcolab 执行超时".to_string())?
        .map_err(|e| format!("fastcolab 启动失败: {e}"))?;

    let elapsed_ms = t0.elapsed().as_millis() as u64;
    let stdout_txt = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr_txt = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let report = inspect_fastcolab_status(workspace_root).await;

    Ok(json!({
        "ok": out.status.success(),
        "elapsed_ms": elapsed_ms,
        "mode": if online_sync { "online_upstream_sync" } else { "rust_local_fast_path" },
        "stdout": stdout_txt,
        "stderr": stderr_txt,
        "status": report,
    }))
}
