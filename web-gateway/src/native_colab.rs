//! 100% Pure-Rust Google Colab Tunnel Control Plane + `fastcolab` Jupyter Kernel WebSocket Engine
//! + Zero-Mount Google Drive v3 OAuth Credential Reader + In-Memory Warm Session Pool & Tokio Reaper.
//!
//! Eliminates ALL host `python.exe` / `colab.exe` subprocesses:
//!   - `/api/colab/status` (`GET /tun/m/ccu-info` + `GET /tun/m/assignments` in ~300ms pure Rust)
//!   - `/api/colab/emergency-release` (`GET` + `POST /tun/m/unassign/{ep}` strictly on `GPU` sessions)
//!   - `/api/fastcolab/sync` (pure-Rust online session sync into `~/.config/colab-cli/sessions.json`)
//!   - `/api/rattle/verify`, `/api/rattle/lease`, `/api/rattle/release`, and `rattle_prove_and_compile`
//!     (persistent in-memory TLS `tungstenite::WebSocket` + native Tokio idle-TTL reaper — 0 host Python!)
//!   - `dispatch_bob_optix_render_native` (3D OptiX master cloud rendering without `colab_gpu_dispatcher.py`!)

use crate::fastcolab_bridge;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use reqwest::{Client, redirect};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tungstenite::{Message, WebSocket, client::IntoClientRequest, stream::MaybeTlsStream};
use url::Url;
use uuid::Uuid;

const TUN_PREFIX: &str = "https://colab.research.google.com/tun/m";
const GOOGLE_TOKEN_URI: &str = "https://oauth2.googleapis.com/token";
const XSSI_PREFIX: &str = ")]}'\n";

/// Embedded 71 dereferenced `antt/lib` symlinked stdlib `.antt` files (`224 KB`) for standalone binary mode.
const ANTT_STDLIB_OVERLAY_BYTES: &[u8] = include_bytes!(
    "../../cartridges/cartridge-3d-studio/colab-optix-worker/antt_stdlib_overlay.tar.gz"
);

type KernelSocket = WebSocket<MaybeTlsStream<TcpStream>>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColabAssignment {
    pub endpoint: String,
    pub accelerator: String,
    /// `0` = DEFAULT (CPU), `1` = GPU, `2` = TPU
    pub variant_code: i64,
    pub variant_label: String,
    pub machine_shape: String,
    pub runtime_url: String,
    pub proxy_token: String,
    pub token_expires_in_sec: i64,
}

impl ColabAssignment {
    pub fn is_gpu(&self) -> bool {
        self.variant_code == 1 || self.variant_label.eq_ignore_ascii_case("GPU")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColabCcuSummary {
    pub paid_cu_balance: f64,
    pub burn_rate_hourly: f64,
    pub assignments_count: i64,
}

#[derive(Debug, Clone)]
pub struct GDriveOAuthCreds {
    pub client_id: String,
    pub client_secret: String,
    pub refresh_token: String,
}

struct CachedColabBearer {
    access_token: String,
    valid_until: Instant,
}

struct WarmColabSession {
    assignment: ColabAssignment,
    protected_endpoints: HashSet<String>,
    kernel_id: String,
    session_id: String,
    ws_socket: Option<KernelSocket>,
    ws_last_used: Instant,
    created_at_unix: f64,
    last_used_unix: f64,
    ttl_sec: u64,
    in_flight: usize,
}

static BEARER_CACHE: OnceLock<tokio::sync::Mutex<Option<CachedColabBearer>>> = OnceLock::new();
static WARM_SESSION_POOL: OnceLock<Arc<tokio::sync::Mutex<Option<WarmColabSession>>>> =
    OnceLock::new();
static REAPER_STARTED: OnceLock<()> = OnceLock::new();

fn warm_pool() -> &'static Arc<tokio::sync::Mutex<Option<WarmColabSession>>> {
    WARM_SESSION_POOL.get_or_init(|| Arc::new(tokio::sync::Mutex::new(None)))
}

fn now_unix_f64() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

static HTTP_FOLLOW_POOL: OnceLock<Client> = OnceLock::new();
static HTTP_DIRECT_POOL: OnceLock<Client> = OnceLock::new();

fn build_pooled_client(follow_redirects: bool) -> Result<Client, String> {
    let mut b = Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .pool_idle_timeout(Duration::from_secs(90))
        .tcp_nodelay(true)
        .redirect(if follow_redirects {
            redirect::Policy::limited(5)
        } else {
            redirect::Policy::none()
        });
    if let Ok(explicit_proxy) = std::env::var("OMNIRATTLE_WEB_PROXY") {
        let p = explicit_proxy.trim();
        if !p.is_empty()
            && let Ok(px) = reqwest::Proxy::all(p)
        {
            b = b.proxy(px);
        } else {
            b = b.no_proxy();
        }
    } else {
        // Bypass stale Windows Registry loopback proxy (`127.0.0.1:7897`) and route cleanly via system TUN!
        b = b.no_proxy();
    }
    b.build()
        .map_err(|e| format!("Failed building Colab HTTP client: {e}"))
}

fn build_http_client(follow_redirects: bool, _timeout_secs: u64) -> Result<Client, String> {
    let slot = if follow_redirects {
        &HTTP_FOLLOW_POOL
    } else {
        &HTTP_DIRECT_POOL
    };
    if let Some(c) = slot.get() {
        return Ok(c.clone());
    }
    let fresh = build_pooled_client(follow_redirects)?;
    let _ = slot.set(fresh.clone());
    Ok(fresh)
}

fn strip_xssi(raw: &str) -> &str {
    raw.strip_prefix(XSSI_PREFIX)
        .or_else(|| raw.strip_prefix(")]}'\r\n"))
        .unwrap_or(raw)
}

fn uuid_to_colab_nbh(u: Uuid) -> String {
    let s = u.to_string().replace('-', "_");
    let pad = 44usize.saturating_sub(s.len());
    format!("{s}{}", ".".repeat(pad))
}

/// Pure-Rust Google OAuth2 bearer token loader & automatic silent refresher (`token.json`).
pub async fn get_valid_colab_access_token() -> Result<String, String> {
    let lock = BEARER_CACHE.get_or_init(|| tokio::sync::Mutex::new(None));
    let mut guard = lock.lock().await;

    if let Some(cached) = guard.as_ref()
        && Instant::now() < cached.valid_until
    {
        return Ok(cached.access_token.clone());
    }

    let mut chosen_path: Option<PathBuf> = None;
    let mut chosen_json: Option<Value> = None;
    for p in fastcolab_bridge::candidate_colab_token_paths() {
        if let Ok(raw) = tokio::fs::read_to_string(&p).await
            && let Ok(v) = serde_json::from_str::<Value>(&raw)
            && (v.get("token").is_some() || v.get("refresh_token").is_some())
        {
            chosen_path = Some(p);
            chosen_json = Some(v);
            break;
        }
    }

    let (tok_path, mut tok_val) = chosen_path.zip(chosen_json).ok_or_else(|| {
        "未检测到 Colab OAuth 登录凭据（请在设置 → FastColab 面板点击一键登录 Colab）".to_string()
    })?;

    let existing_token = tok_val
        .get("token")
        .or_else(|| tok_val.get("access_token"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();

    let expiry_opt = tok_val
        .get("expiry")
        .and_then(Value::as_str)
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&Utc));

    if !existing_token.is_empty()
        && let Some(exp) = expiry_opt
    {
        let now = Utc::now();
        if exp > now + ChronoDuration::minutes(4) {
            let valid_secs = ((exp - now).num_seconds() - 180).clamp(30, 3300) as u64;
            *guard = Some(CachedColabBearer {
                access_token: existing_token.clone(),
                valid_until: Instant::now() + Duration::from_secs(valid_secs),
            });
            return Ok(existing_token);
        }
    }

    // Refresh via OAuth2 `refresh_token` directly in Rust!
    let refresh_token = tok_val
        .get("refresh_token")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if refresh_token.is_empty() {
        if !existing_token.is_empty() {
            return Ok(existing_token);
        }
        return Err("Colab token.json 缺少 refresh_token，请在设置中重新登录 Colab".into());
    }

    let (fallback_cid, fallback_csec) = fastcolab_bridge::load_colab_oauth_client_credentials()
        .unwrap_or_else(|_| (String::new(), None));
    let client_id = tok_val
        .get("client_id")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or(fallback_cid);
    let client_secret = tok_val
        .get("client_secret")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(ToOwned::to_owned)
        .or(fallback_csec)
        .unwrap_or_default();
    let token_uri = tok_val
        .get("token_uri")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(GOOGLE_TOKEN_URI)
        .to_string();

    let client = build_http_client(true, 20)?;
    let mut form = vec![
        ("grant_type", "refresh_token".to_string()),
        ("refresh_token", refresh_token),
        ("client_id", client_id),
    ];
    if !client_secret.is_empty() {
        form.push(("client_secret", client_secret));
    }

    let mut last_err = String::new();
    let mut refreshed_json: Option<Value> = None;
    for attempt in 0..3 {
        match client.post(&token_uri).form(&form).send().await {
            Ok(resp) => {
                let status = resp.status();
                let txt = resp.text().await.unwrap_or_default();
                if status.is_success()
                    && let Ok(v) = serde_json::from_str::<Value>(&txt)
                    && v.get("access_token").and_then(Value::as_str).is_some()
                {
                    refreshed_json = Some(v);
                    break;
                }
                last_err = format!("OAuth token refresh HTTP {status}");
            }
            Err(e) => {
                last_err = format!("OAuth token refresh transport error: {e}");
            }
        }
        tokio::time::sleep(Duration::from_millis(400 * (attempt + 1))).await;
    }

    let rj = refreshed_json.ok_or(last_err)?;
    let new_access = rj["access_token"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string();
    let expires_in = rj
        .get("expires_in")
        .and_then(Value::as_i64)
        .unwrap_or(3600)
        .clamp(120, 7200);
    let new_exp = Utc::now() + ChronoDuration::seconds(expires_in);

    if let Some(obj) = tok_val.as_object_mut() {
        obj.insert("token".into(), json!(new_access));
        obj.insert(
            "expiry".into(),
            json!(new_exp.to_rfc3339_opts(chrono::SecondsFormat::Micros, true)),
        );
    }
    if let Ok(serialized) = serde_json::to_string_pretty(&tok_val) {
        let _ = tokio::fs::write(&tok_path, &serialized).await;
    }

    *guard = Some(CachedColabBearer {
        access_token: new_access.clone(),
        valid_until: Instant::now()
            + Duration::from_secs((expires_in - 180).max(60) as u64),
    });
    Ok(new_access)
}

async fn colab_tunnel_request(
    method: reqwest::Method,
    path_and_query: &str,
    xsrf_token: Option<&str>,
    timeout_secs: u64,
) -> Result<(u16, Value), String> {
    let bearer = get_valid_colab_access_token().await?;
    let client = build_http_client(true, timeout_secs)?;
    let sep = if path_and_query.contains('?') { "&" } else { "?" };
    let url = format!("{TUN_PREFIX}{path_and_query}{sep}authuser=0");

    let is_post = method == reqwest::Method::POST;
    let mut req = client
        .request(method, &url)
        .timeout(Duration::from_secs(timeout_secs))
        .header("Authorization", format!("Bearer {bearer}"))
        .header("Accept", "application/json")
        .header("X-Colab-Client-Agent", "colab-cli");
    if is_post {
        // Google Front End (GFE) rejects empty POST requests without `Content-Length: 0` (HTTP 411)!
        req = req
            .header(reqwest::header::CONTENT_LENGTH, "0")
            .body(Vec::<u8>::new());
    }
    if let Some(xsrf) = xsrf_token {
        req = req.header("X-Goog-Colab-Token", xsrf);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("Colab tunnel transport error: {e}"))?;
    let code = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    if !(200..300).contains(&code) {
        return Err(format!("Colab tunnel HTTP {code}"));
    }
    let clean = strip_xssi(text.trim());
    if clean.is_empty() {
        return Ok((code, json!({})));
    }
    let val = serde_json::from_str::<Value>(clean)
        .unwrap_or_else(|_| json!({ "raw": clean }));
    Ok((code, val))
}

fn parse_assignment_item(item: &Value) -> Option<ColabAssignment> {
    let endpoint = item.get("endpoint")?.as_str()?.to_string();
    let accelerator = item
        .get("accelerator")
        .and_then(Value::as_str)
        .unwrap_or("NONE")
        .to_string();
    let (variant_code, variant_label) = match item.get("variant") {
        Some(Value::Number(n)) => {
            let c = n.as_i64().unwrap_or(0);
            let lbl = match c {
                1 => "GPU",
                2 => "TPU",
                _ => "DEFAULT",
            };
            (c, lbl.to_string())
        }
        Some(Value::String(s)) => {
            let up = s.to_ascii_uppercase();
            let c = match up.as_str() {
                "GPU" => 1,
                "TPU" => 2,
                _ => 0,
            };
            (c, up)
        }
        _ => (0, "DEFAULT".to_string()),
    };
    let machine_shape = match item.get("machineShape") {
        Some(Value::Number(n)) if n.as_i64() == Some(1) => "HIGH_RAM".to_string(),
        Some(Value::String(s)) if s.eq_ignore_ascii_case("HIGH_RAM") => "HIGH_RAM".to_string(),
        _ => "STANDARD".to_string(),
    };
    let rpi = item.get("runtimeProxyInfo")?;
    let runtime_url = rpi.get("url")?.as_str()?.to_string();
    let proxy_token = rpi.get("token")?.as_str()?.to_string();
    let token_expires_in_sec = rpi
        .get("tokenExpiresInSeconds")
        .and_then(Value::as_i64)
        .unwrap_or(3600);

    Some(ColabAssignment {
        endpoint,
        accelerator,
        variant_code,
        variant_label,
        machine_shape,
        runtime_url,
        proxy_token,
        token_expires_in_sec,
    })
}

pub async fn get_ccu_info() -> Result<ColabCcuSummary, String> {
    let (_, v) = colab_tunnel_request(reqwest::Method::GET, "/ccu-info", None, 15).await?;
    let balance = v
        .get("currentBalance")
        .or_else(|| v.get("paidComputeUnitsBalance"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let rate = v
        .get("consumptionRateHourly")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let count = v
        .get("assignmentsCount")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    Ok(ColabCcuSummary {
        paid_cu_balance: (balance * 100.0).round() / 100.0,
        burn_rate_hourly: (rate * 100.0).round() / 100.0,
        assignments_count: count,
    })
}

pub async fn list_assignments() -> Result<Vec<ColabAssignment>, String> {
    let (_, v) = colab_tunnel_request(reqwest::Method::GET, "/assignments", None, 15).await?;
    let out = v
        .get("assignments")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(parse_assignment_item).collect())
        .unwrap_or_default();
    Ok(out)
}

pub async fn unassign_runtime(endpoint: &str) -> Result<(), String> {
    let path = format!("/unassign/{endpoint}");
    let (_, get_v) = colab_tunnel_request(reqwest::Method::GET, &path, None, 15).await?;
    let xsrf = get_v
        .get("token")
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing XSRF token from /tun/m/unassign GET".to_string())?;
    let _ = colab_tunnel_request(reqwest::Method::POST, &path, Some(xsrf), 20).await?;
    Ok(())
}

pub async fn assign_single_tier(
    variant: &str,
    accelerator: Option<&str>,
    high_mem: bool,
) -> Result<Option<ColabAssignment>, String> {
    let nbh = uuid_to_colab_nbh(Uuid::new_v4());
    let mut query = format!("/assign?nbh={nbh}&variant={variant}");
    if let Some(acc) = accelerator
        && !acc.is_empty()
        && !acc.eq_ignore_ascii_case("NONE")
    {
        query.push_str(&format!("&accelerator={acc}"));
    }
    // Global Rule #3: ONLY pass `shape=hm` on `A100`! NEVER on `G4`, `H100`, `L4`, or `T4`!
    if high_mem && accelerator.is_some_and(|a| a.eq_ignore_ascii_case("A100")) {
        query.push_str("&shape=hm");
    }

    let (_, get_v) = colab_tunnel_request(reqwest::Method::GET, &query, None, 20).await?;
    if get_v.get("runtimeProxyInfo").is_some() {
        return Ok(parse_assignment_item(&get_v));
    }
    let Some(xsrf) = get_v.get("token").and_then(Value::as_str) else {
        return Err("Missing XSRF token from /tun/m/assign GET".into());
    };
    let (_, post_v) = colab_tunnel_request(reqwest::Method::POST, &query, Some(xsrf), 45).await?;
    Ok(parse_assignment_item(&post_v))
}

/// Queries live Colab CCU balance + active GPU / protected CPU session counts in ~300ms pure Rust (0 subprocesses!).
pub async fn query_colab_status_native() -> Value {
    match tokio::try_join!(get_ccu_info(), list_assignments()) {
        Ok((ccu, assigns)) => {
            let gpu_cnt = assigns.iter().filter(|a| a.is_gpu()).count();
            let cpu_cnt = assigns.len().saturating_sub(gpu_cnt);
            json!({
                "ok": true,
                "cli_available": true,
                "engine": "native_rust_fastcolab",
                "zero_host_python": true,
                "paid_cu_balance": ccu.paid_cu_balance,
                "burn_rate_hourly": ccu.burn_rate_hourly,
                "active_assignments": assigns.len(),
                "reported_assignments_count": ccu.assignments_count,
                "active_gpu_sessions": gpu_cnt,
                "protected_cpu_sessions": cpu_cnt,
            })
        }
        Err(e) => json!({
            "ok": false,
            "cli_available": true,
            "engine": "native_rust_fastcolab",
            "error": e,
        }),
    }
}

/// Releases ONLY `GPU` assignments in pure Rust while preserving ALL resident `DEFAULT` (CPU) watchdogs!
pub async fn emergency_release_all_gpus_native(workspace_root: &Path) -> Result<Value, String> {
    // Also clear any warm pool GPU lease first
    {
        let mut pool = warm_pool().lock().await;
        if let Some(mut warm) = pool.take() {
            if let Some(mut ws) = warm.ws_socket.take() {
                let _ = ws.close(None);
            }
            if !warm.protected_endpoints.contains(&warm.assignment.endpoint) {
                let _ = unassign_runtime(&warm.assignment.endpoint).await;
            }
        }
    }
    let lease_file = resolve_warm_lease_file(workspace_root);
    let _ = tokio::fs::remove_file(&lease_file).await;

    let assigns = list_assignments().await?;
    let mut released = Vec::new();
    let mut protected_cpu = 0usize;
    for a in assigns {
        if a.is_gpu() {
            if unassign_runtime(&a.endpoint).await.is_ok() {
                released.push(a.endpoint);
            }
        } else {
            protected_cpu += 1;
        }
    }
    let ccu = get_ccu_info().await?;
    Ok(json!({
        "released_gpu_endpoints": released,
        "protected_cpu_preserved": protected_cpu,
        "paid_cu_balance": ccu.paid_cu_balance,
        "burn_rate_hourly": ccu.burn_rate_hourly,
    }))
}

/// Syncs live online Colab assignments directly into `~/.config/colab-cli/sessions.json` in pure Rust
/// so `fastcolab` local commands work without ever spawning Python `colab.exe`!
pub async fn sync_online_sessions_to_fastcolab_json() -> Result<Vec<ColabAssignment>, String> {
    let assigns = list_assignments().await?;
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let sessions_dir = home.join(".config").join("colab-cli");
    if tokio::fs::create_dir_all(&sessions_dir).await.is_ok() {
        let sessions_path = sessions_dir.join("sessions.json");
        let existing: Value = tokio::fs::read_to_string(&sessions_path)
            .await
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| json!({}));

        let mut new_map = serde_json::Map::new();
        for (idx, a) in assigns.iter().enumerate() {
            // Preserve existing friendly session name if endpoint already exists
            let existing_name = existing.as_object().and_then(|obj| {
                obj.iter().find_map(|(k, v)| {
                    (v.get("endpoint").and_then(Value::as_str) == Some(a.endpoint.as_str()))
                        .then(|| k.clone())
                })
            });
            let name = existing_name.unwrap_or_else(|| {
                if a.is_gpu() {
                    format!("gpu-{}-{idx}", a.accelerator.to_ascii_lowercase())
                } else {
                    format!("cpu-{idx}")
                }
            });
            let exp_at = (Utc::now() + ChronoDuration::seconds(a.token_expires_in_sec))
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            new_map.insert(
                name.clone(),
                json!({
                    "name": name,
                    "endpoint": a.endpoint,
                    "accelerator": a.accelerator,
                    "variant": a.variant_label,
                    "machine_shape": a.machine_shape,
                    "url": a.runtime_url,
                    "token": a.proxy_token,
                    "token_expires_at": exp_at,
                }),
            );
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&Value::Object(new_map)) {
            let _ = tokio::fs::write(&sessions_path, bytes).await;
        }
    }
    Ok(assigns)
}

/// Pure-Rust zero-mount Google Drive OAuth credential reader (`?mode=ro` on `E:\gdirect\state.sqlite3`).
pub fn try_load_optional_gdrive_creds_rust() -> Option<GDriveOAuthCreds> {
    for prefix in ["OMNIRATTLE_GDRIVE", "GDRIVE"] {
        if let (Ok(cid), Ok(csec), Ok(rtok)) = (
            std::env::var(format!("{prefix}_CLIENT_ID")),
            std::env::var(format!("{prefix}_CLIENT_SECRET")),
            std::env::var(format!("{prefix}_REFRESH_TOKEN")),
        ) && !cid.trim().is_empty()
            && !csec.trim().is_empty()
            && !rtok.trim().is_empty()
        {
            return Some(GDriveOAuthCreds {
                client_id: cid.trim().to_string(),
                client_secret: csec.trim().to_string(),
                refresh_token: rtok.trim().to_string(),
            });
        }
    }

    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let skill_creds = home
        .join(".gemini")
        .join("config")
        .join("skills")
        .join("colab-gdrive-direct")
        .join("credentials");

    let json_candidates = [
        std::env::var("GDRIVE_OAUTH_JSON").ok().map(PathBuf::from),
        Some(skill_creds.join("gdrive_oauth_credentials.json")),
    ];
    for p in json_candidates.into_iter().flatten() {
        if let Ok(raw) = std::fs::read_to_string(&p)
            && let Ok(v) = serde_json::from_str::<Value>(&raw)
            && let (Some(cid), Some(csec), Some(rtok)) = (
                v.get("client_id").and_then(Value::as_str),
                v.get("client_secret").and_then(Value::as_str),
                v.get("refresh_token").and_then(Value::as_str),
            )
            && !cid.is_empty()
            && !rtok.is_empty()
        {
            return Some(GDriveOAuthCreds {
                client_id: cid.to_string(),
                client_secret: csec.to_string(),
                refresh_token: rtok.to_string(),
            });
        }
    }

    let sqlite_candidates = [
        PathBuf::from(r"E:\gdirect\state.sqlite3"),
        skill_creds.join("gdirect_state.sqlite3"),
    ];
    for db_path in sqlite_candidates {
        if db_path.exists()
            && let Ok(conn) = Connection::open_with_flags(
                &db_path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
            && let Ok(val_str) = conn.query_row(
                "SELECT value FROM settings WHERE key='oauth_credentials' LIMIT 1",
                [],
                |row| row.get::<_, String>(0),
            )
            && let Ok(v) = serde_json::from_str::<Value>(&val_str)
            && let (Some(cid), Some(csec), Some(rtok)) = (
                v.get("client_id").and_then(Value::as_str),
                v.get("client_secret").and_then(Value::as_str),
                v.get("refresh_token").and_then(Value::as_str),
            )
            && !cid.is_empty()
            && !rtok.is_empty()
        {
            return Some(GDriveOAuthCreds {
                client_id: cid.to_string(),
                client_secret: csec.to_string(),
                refresh_token: rtok.to_string(),
            });
        }
    }
    None
}

// ==================== `fastcolab` Native Rust Jupyter Kernel WebSocket Transport ====================

async fn start_or_reuse_jupyter_kernel(runtime_url: &str, proxy_token: &str) -> Result<String, String> {
    let client = build_http_client(false, 25)?;
    let base = runtime_url.trim_end_matches('/');
    let uri = format!("{base}/api/kernels");

    // 1. Check if an active Python3 kernel already exists on this runtime
    if let Ok(resp) = client
        .get(&uri)
        .header("X-Colab-Client-Agent", "colab-cli")
        .header("X-Colab-Runtime-Proxy-Token", proxy_token)
        .header("Authorization", format!("Bearer {proxy_token}"))
        .send()
        .await
        && resp.status().is_success()
        && let Ok(Value::Array(arr)) = resp.json::<Value>().await
        && let Some(id) = arr
            .first()
            .and_then(|k| k.get("id"))
            .and_then(Value::as_str)
    {
        return Ok(id.to_string());
    }

    // 2. Otherwise start a new Python3 kernel via Jupyter REST API
    let resp = client
        .post(&uri)
        .header("X-Colab-Client-Agent", "colab-cli")
        .header("X-Colab-Runtime-Proxy-Token", proxy_token)
        .header("Authorization", format!("Bearer {proxy_token}"))
        .json(&json!({ "name": "python3", "path": Value::Null }))
        .send()
        .await
        .map_err(|e| format!("Failed starting Colab Jupyter kernel: {e}"))?;
    let status = resp.status();
    let v: Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid kernel start JSON (HTTP {status}): {e}"))?;
    v.get("id")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("Kernel start HTTP {status} returned no id"))
}

fn connect_jupyter_websocket_blocking(
    runtime_url: &str,
    proxy_token: &str,
    kernel_id: &str,
    session_id: &str,
) -> Result<KernelSocket, String> {
    let mut url = Url::parse(runtime_url).map_err(|e| format!("Invalid runtime URL: {e}"))?;
    let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
    let origin = url.origin().ascii_serialization();
    url.set_scheme(scheme)
        .map_err(|_| "Invalid runtime scheme".to_string())?;
    url.path_segments_mut()
        .map_err(|_| "Invalid runtime path".to_string())?
        .pop_if_empty()
        .extend(["api", "kernels", kernel_id, "channels"]);
    url.query_pairs_mut()
        .append_pair("session_id", session_id)
        .append_pair("token", proxy_token)
        .append_pair("colab-runtime-proxy-token", proxy_token);

    let mut req = url
        .as_str()
        .into_client_request()
        .map_err(|e| format!("Invalid WebSocket request: {e}"))?;
    let headers = req.headers_mut();
    headers.insert(
        "X-Colab-Client-Agent",
        "colab-cli".parse().map_err(|e| format!("{e}"))?,
    );
    headers.insert(
        "X-Colab-Runtime-Proxy-Token",
        proxy_token
            .parse()
            .map_err(|_| "Invalid runtime proxy header".to_string())?,
    );
    headers.insert("Origin", origin.parse().map_err(|e| format!("{e}"))?);

    let host = url
        .host_str()
        .ok_or_else(|| "Missing runtime host".to_string())?
        .trim_matches(['[', ']']);
    let port = url.port_or_known_default().unwrap_or(443);
    let addresses = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS resolution failed for Colab runtime: {e}"))?;
    let tcp = addresses
        .filter_map(|addr| TcpStream::connect_timeout(&addr, Duration::from_secs(15)).ok())
        .next()
        .ok_or_else(|| "Could not TCP-connect to Colab runtime proxy".to_string())?;
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(45)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(30)));

    let (socket, _) = tungstenite::client_tls(req, tcp)
        .map_err(|e| format!("Colab Jupyter WebSocket TLS handshake failed: {e}"))?;
    Ok(socket)
}

fn parse_jupyter_binary_frame(bytes: &[u8]) -> Result<Value, String> {
    let word = |i: usize| -> Result<usize, String> {
        let slice = bytes
            .get(i..i + 4)
            .ok_or_else(|| "Short Jupyter binary frame".to_string())?;
        let arr: [u8; 4] = slice.try_into().map_err(|_| "Frame slice error")?;
        Ok(u32::from_be_bytes(arr) as usize)
    };
    let count = word(0)?;
    if count == 0 || count >= bytes.len() / 4 {
        return Err("Invalid Jupyter binary frame segment count".into());
    }
    let start = word(4)?;
    let end = if count > 1 { word(8)? } else { bytes.len() };
    if start < 4 * (count + 1) || end > bytes.len() || start > end {
        return Err("Invalid Jupyter binary frame offset".into());
    }
    serde_json::from_slice(&bytes[start..end])
        .map_err(|e| format!("Invalid Jupyter binary JSON: {e}"))
}

fn read_next_jupyter_msg(socket: &mut KernelSocket, timeout: Duration) -> Result<Value, String> {
    let deadline = Instant::now() + timeout;
    loop {
        let rem = deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| "Colab kernel idle timeout".to_string())?;
        match socket.get_ref() {
            MaybeTlsStream::Plain(tcp) => {
                let _ = tcp.set_read_timeout(Some(rem));
            }
            MaybeTlsStream::Rustls(tls) => {
                let _ = tls.sock.set_read_timeout(Some(rem));
            }
            _ => {}
        }
        match socket.read() {
            Ok(Message::Text(txt)) => {
                return serde_json::from_str(&txt)
                    .map_err(|e| format!("Invalid Jupyter JSON: {e}"));
            }
            Ok(Message::Binary(bin)) => return parse_jupyter_binary_frame(&bin),
            Ok(Message::Ping(p)) => {
                let _ = socket.send(Message::Pong(p));
            }
            Ok(Message::Close(_)) => return Err("Colab kernel WebSocket closed".into()),
            Ok(_) => continue,
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) =>
            {
                return Err("Colab kernel read timeout".into());
            }
            Err(e) => return Err(format!("Colab kernel WebSocket error: {e}")),
        }
    }
}

fn execute_jupyter_code_blocking(
    socket: &mut KernelSocket,
    session_id: &str,
    code: &str,
    per_msg_timeout: Duration,
) -> Result<(i32, String), String> {
    let msg_id = Uuid::new_v4().to_string();
    let req = json!({
        "header": {
            "msg_id": msg_id,
            "msg_type": "execute_request",
            "session": session_id,
            "version": "5.3",
            "username": "",
            "date": Utc::now().to_rfc3339(),
        },
        "metadata": {},
        "channel": "shell",
        "parent_header": {},
        "buffers": [],
        "content": {
            "code": code,
            "silent": false,
            "store_history": false,
            "user_expressions": {},
            "allow_stdin": false,
            "stop_on_error": true,
        }
    });
    socket
        .send(Message::Text(req.to_string().into()))
        .map_err(|e| format!("WebSocket send failed: {e}"))?;

    let mut captured = String::new();
    let mut idle = false;
    let mut got_reply = false;
    let mut rc = 0i32;

    while !idle || !got_reply {
        let msg = read_next_jupyter_msg(socket, per_msg_timeout)?;
        let kind = msg["header"]["msg_type"]
            .as_str()
            .or_else(|| msg["msg_type"].as_str())
            .unwrap_or("");
        let content = &msg["content"];
        if kind == "status"
            && matches!(
                content["execution_state"].as_str(),
                Some("dead" | "restarting")
            )
        {
            return Err("Colab kernel restarted or died during execution".into());
        }
        if msg["parent_header"]["msg_id"].as_str() != Some(msg_id.as_str()) {
            continue;
        }
        match kind {
            "status" if content["execution_state"].as_str() == Some("idle") => idle = true,
            "execute_reply" => {
                got_reply = true;
                if content["status"].as_str() == Some("error") && rc == 0 {
                    rc = 1;
                }
            }
            "stream" => {
                if let Some(t) = content["text"].as_str() {
                    captured.push_str(t);
                }
            }
            "execute_result" | "display_data" => {
                if let Some(t) = content["data"]["text/plain"].as_str() {
                    captured.push_str(t);
                    captured.push('\n');
                }
            }
            "error" => {
                let ename = content["ename"].as_str().unwrap_or("Error");
                let evalue = content["evalue"].as_str().unwrap_or("").trim();
                if ename == "SystemExit" {
                    rc = if evalue.is_empty() || evalue == "None" {
                        0
                    } else {
                        evalue.parse::<i32>().unwrap_or(1)
                    };
                } else {
                    rc = 1;
                    if let Some(tb) = content["traceback"].as_array() {
                        for line in tb.iter().filter_map(Value::as_str) {
                            captured.push_str(line);
                            captured.push('\n');
                        }
                    } else {
                        captured.push_str(&format!("{ename}: {evalue}\n"));
                    }
                }
            }
            _ => {}
        }
    }
    Ok((rc, captured))
}

/// Uploads raw bytes directly to `/content/<remote_rel_path>` via `fastcolab` Jupyter Contents PUT API!
pub async fn jupyter_upload_bytes(
    runtime_url: &str,
    proxy_token: &str,
    remote_rel_path: &str,
    bytes: &[u8],
) -> Result<(), String> {
    let client = build_http_client(false, 120)?;
    let clean_rel = remote_rel_path.trim_matches('/');
    let file_name = clean_rel.rsplit('/').next().unwrap_or("file.bin");
    let base = runtime_url.trim_end_matches('/');
    let token_enc = urlencoding::encode(proxy_token);
    let uri = format!(
        "{base}/api/contents/{clean_rel}?authuser=0&colab-runtime-proxy-token={token_enc}"
    );
    let body = json!({
        "name": file_name,
        "path": clean_rel,
        "type": "file",
        "format": "base64",
        "content": STANDARD.encode(bytes),
        "chunk": 1,
    });
    let resp = client
        .put(&uri)
        .header("X-Colab-Client-Agent", "colab-cli")
        .header("X-Colab-Runtime-Proxy-Token", proxy_token)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Jupyter Contents PUT error: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Jupyter Contents PUT HTTP {}", resp.status()));
    }
    Ok(())
}

// ==================== Warm Session Lease Manager & Zero-Process Tokio Auto-Reaper ====================

pub fn resolve_warm_lease_file(workspace_root: &Path) -> PathBuf {
    let dir = workspace_root.join("storage").join(".runtime");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("colab_rattle_warm_lease.json")
}

async fn persist_warm_lease_snapshot(workspace_root: &Path, warm: &WarmColabSession) {
    let path = resolve_warm_lease_file(workspace_root);
    let mut prot: Vec<String> = warm.protected_endpoints.iter().cloned().collect();
    prot.sort();
    let doc = json!({
        "endpoint": warm.assignment.endpoint,
        "accelerator": warm.assignment.accelerator,
        "protected_endpoints": prot,
        "in_flight": warm.in_flight > 0,
        "created_at_unix": warm.created_at_unix,
        "last_used_unix": warm.last_used_unix,
        "ttl_sec": warm.ttl_sec,
        "engine": "native_rust_in_memory_ws",
    });
    if let Ok(bytes) = serde_json::to_vec_pretty(&doc) {
        let _ = tokio::fs::write(&path, bytes).await;
    }
}

pub fn read_warm_lease_status_native(workspace_root: &Path) -> Value {
    if let Ok(guard) = warm_pool().try_lock()
        && let Some(w) = guard.as_ref()
    {
        let now = now_unix_f64();
        let rem = if w.in_flight > 0 {
            w.ttl_sec as f64
        } else {
            (w.last_used_unix + w.ttl_sec as f64 - now).max(0.0)
        };
        return json!({
            "ok": true,
            "engine": "native_rust_in_memory_ws",
            "warm_lease_active": w.in_flight > 0 || rem > 0.0,
            "in_flight": w.in_flight > 0,
            "websocket_cached": w.ws_socket.is_some(),
            "remaining_idle_ttl_sec": rem.round() as u64,
            "endpoint": w.assignment.endpoint,
            "accelerator": w.assignment.accelerator,
        });
    }
    let path = resolve_warm_lease_file(workspace_root);
    if let Ok(raw) = std::fs::read_to_string(&path)
        && let Ok(v) = serde_json::from_str::<Value>(&raw)
    {
        let now = now_unix_f64();
        let in_flight = v.get("in_flight").and_then(Value::as_bool).unwrap_or(false);
        let last_used = v.get("last_used_unix").and_then(Value::as_f64).unwrap_or(0.0);
        let ttl = v.get("ttl_sec").and_then(Value::as_f64).unwrap_or(240.0);
        let rem = if in_flight {
            ttl
        } else {
            (last_used + ttl - now).max(0.0)
        };
        return json!({
            "ok": true,
            "engine": "native_rust_in_memory_ws",
            "warm_lease_active": in_flight || rem > 0.0,
            "remaining_idle_ttl_sec": rem.round() as u64,
            "lease": v,
        });
    }
    json!({
        "ok": true,
        "engine": "native_rust_in_memory_ws",
        "warm_lease_active": false,
    })
}

pub async fn release_warm_lease_native(workspace_root: &Path) -> Result<Value, String> {
    let mut released_ep: Option<String> = None;
    {
        let mut guard = warm_pool().lock().await;
        if let Some(mut warm) = guard.take() {
            if let Some(mut ws) = warm.ws_socket.take() {
                let _ = ws.close(None);
            }
            if !warm.protected_endpoints.contains(&warm.assignment.endpoint) {
                let _ = unassign_runtime(&warm.assignment.endpoint).await;
                released_ep = Some(warm.assignment.endpoint);
            }
        }
    }
    let lease_path = resolve_warm_lease_file(workspace_root);
    if released_ep.is_none()
        && let Ok(raw) = tokio::fs::read_to_string(&lease_path).await
        && let Ok(v) = serde_json::from_str::<Value>(&raw)
        && let Some(ep) = v.get("endpoint").and_then(Value::as_str)
    {
        let protected: HashSet<String> = v
            .get("protected_endpoints")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(ToOwned::to_owned).collect())
            .unwrap_or_default();
        if !protected.contains(ep) {
            let _ = unassign_runtime(ep).await;
            released_ep = Some(ep.to_string());
        }
    }
    let _ = tokio::fs::remove_file(&lease_path).await;

    let (ccu, assigns) = tokio::try_join!(get_ccu_info(), list_assignments())?;
    let rem_gpus = assigns.iter().filter(|a| a.is_gpu()).count();
    Ok(json!({
        "ok": true,
        "engine": "native_rust_in_memory_ws",
        "released_endpoint": released_ep,
        "remaining_gpu_sessions": rem_gpus,
        "protected_cpu_sessions_intact": assigns.len().saturating_sub(rem_gpus),
        "paid_cu_balance": ccu.paid_cu_balance,
        "burn_rate_hourly_after_release": ccu.burn_rate_hourly,
    }))
}

/// Starts a single zero-process native Tokio idle-TTL reaper inside `omnirattle-studio.exe`!
pub fn ensure_native_lease_reaper_started(workspace_root: PathBuf) {
    if tokio::runtime::Handle::try_current().is_err() {
        return;
    }
    if REAPER_STARTED.set(()).is_err() {
        return;
    }
    tokio::spawn(async move {
        // 1. Crash-recovery sweep on startup: if a previous process crashed leaving an expired lease file, clean ONLY that leased endpoint!
        let lease_path = resolve_warm_lease_file(&workspace_root);
        if let Ok(raw) = tokio::fs::read_to_string(&lease_path).await
            && let Ok(v) = serde_json::from_str::<Value>(&raw)
            && let Some(ep) = v.get("endpoint").and_then(Value::as_str)
        {
            let protected: HashSet<String> = v
                .get("protected_endpoints")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(ToOwned::to_owned).collect())
                .unwrap_or_default();
            if !protected.contains(ep) {
                let _ = unassign_runtime(ep).await;
            }
            let _ = tokio::fs::remove_file(&lease_path).await;
        }

        // 2. Continuous 3-second in-memory idle-TTL check (0 external processes!)
        let mut interval = tokio::time::interval(Duration::from_secs(3));
        loop {
            interval.tick().await;
            let expired_session = {
                let mut guard = warm_pool().lock().await;
                let should_reap = guard.as_ref().is_some_and(|w| {
                    w.in_flight == 0
                        && w.ttl_sec > 0
                        && now_unix_f64() >= w.last_used_unix + (w.ttl_sec as f64)
                });
                if should_reap { guard.take() } else { None }
            };
            if let Some(mut warm) = expired_session {
                let ep = warm.assignment.endpoint.clone();
                let prot = warm.protected_endpoints.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    if let Some(mut ws) = warm.ws_socket.take() {
                        let _ = ws.close(None);
                    }
                })
                .await;
                if !prot.contains(&ep) {
                    let _ = unassign_runtime(&ep).await;
                }
                let _ = tokio::fs::remove_file(resolve_warm_lease_file(&workspace_root)).await;
            }
        }
    });
}

fn tier_chain(requested_tier: &str) -> Vec<(&'static str, Option<&'static str>, bool)> {
    let all = [
        ("T4", ("GPU", Some("T4"), false)),
        ("L4", ("GPU", Some("L4"), false)),
        ("G4", ("GPU", Some("G4"), false)),      // NEVER high_mem on G4!
        ("A100", ("GPU", Some("A100"), true)),   // ONLY A100 uses high_mem!
        ("H100", ("GPU", Some("H100"), false)),  // NEVER high_mem on H100!
        ("CPU", ("DEFAULT", None, false)),       // Isolated ephemeral CPU Linux VM fallback
    ];
    let req = requested_tier.trim().to_ascii_uppercase();
    let mut out = Vec::with_capacity(all.len());
    for (name, spec) in &all {
        if *name == req {
            out.push(*spec);
        }
    }
    for (name, spec) in &all {
        if *name != req {
            out.push(*spec);
        }
    }
    out
}

async fn allocate_fresh_colab_runtime(
    requested_tier: &str,
) -> Result<(ColabAssignment, HashSet<String>), String> {
    let initial = list_assignments().await?;
    let pre_existing: HashSet<String> = initial.iter().map(|a| a.endpoint.clone()).collect();

    let mut tier_errors = Vec::new();
    for (variant, acc, high_mem) in tier_chain(requested_tier) {
        let tier_lbl = acc.unwrap_or(variant);
        match assign_single_tier(variant, acc, high_mem).await {
            Ok(Some(assigned)) if !pre_existing.contains(&assigned.endpoint) => {
                return Ok((assigned, pre_existing));
            }
            Ok(_) => {
                tier_errors.push(format!("{tier_lbl}: empty/existing response"));
            }
            Err(err) => {
                let maybe_uncertain = err.contains("502")
                    || err.contains("503")
                    || err.contains("504")
                    || err.contains("transport error");
                tier_errors.push(format!("{tier_lbl}: {err}"));
                if maybe_uncertain {
                    // Reconcile 503/timeout allocations that completed server-side!
                    for delay_ms in [500u64, 2200u64] {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                        if let Ok(now_list) = list_assignments().await
                            && let Some(found) = now_list
                                .into_iter()
                                .find(|a| !pre_existing.contains(&a.endpoint))
                        {
                            return Ok((found, pre_existing));
                        }
                    }
                }
            }
        }
    }
    Err(format!(
        "Unable to allocate Google Colab runtime for tier='{requested_tier}' ({})",
        tier_errors.join("; ")
    ))
}

// ==================== Remote Linux Worker Script (Runs ONLY Inside Remote Colab Ubuntu Container!) ====================

const REMOTE_LINUX_RATTLE_SCRIPT: &str = r###"
import base64, concurrent.futures, json, os, re, shutil, stat, struct, subprocess, tarfile, time, urllib.error, urllib.parse, urllib.request, zlib
from pathlib import Path

t0 = time.time()
job_id = os.environ["OMNIRATTLE_RATTLE_JOB_ID"]
work = Path(f"/tmp/omnirattle_rattle_{job_id}")
work.mkdir(parents=True, exist_ok=True)
payload = json.loads((work / "job_payload.json").read_text(encoding="utf-8"))

antt_code = payload.get("antt_code", "")
rattle_code = payload.get("rattle_code", "")
nf_terms = payload.get("nf_terms", [])
run_tests = bool(payload.get("run_tests", True))
run_binary = bool(payload.get("run_binary", True))

UNIFIED_ARCHIVE_V3 = "omnirattle_rattle_tc_x86_64_v3.tar.zst"
LEGACY_ANTT_V2 = "antt_linux_x86_64_v2.tar.gz"
LEGACY_ANTT_V1 = "antt_linux_x86_64_v1.tar.gz"
TOOLCHAIN_FOLDER = "OmniRattle_Colab_Toolchain"

tc_dir = Path("/tmp/omnirattle_tc_v3")
antt_bin = tc_dir / "bin" / "antt"
antt_lib = tc_dir / "lib"
bundled_rustc = tc_dir / "rust" / "bin" / "rustc"
bundled_rust_lib = tc_dir / "rust" / "lib"
toolchain_source = "warm_vm_memory_cache"

def prepend_runtime_paths():
    cargo_bin = Path.home() / ".cargo" / "bin"
    os.environ["PATH"] = f"{tc_dir / 'rust' / 'bin'}:{cargo_bin}:{os.environ.get('PATH', '')}"
    if bundled_rust_lib.exists():
        prev_ld = os.environ.get("LD_LIBRARY_PATH", "")
        os.environ["LD_LIBRARY_PATH"] = f"{bundled_rust_lib}:{prev_ld}" if prev_ld else str(bundled_rust_lib)

def fast_tar_extract(tar_path: Path, dest_dir: Path):
    dest_dir.mkdir(parents=True, exist_ok=True)
    if tar_path.name.endswith(".zst"):
        if shutil.which("zstd") is None:
            subprocess.run(["apt-get", "update", "-qq"], check=False)
            subprocess.run(["apt-get", "install", "-y", "-qq", "zstd"], check=True)
        subprocess.run(["tar", "-I", "zstd", "-xf", str(tar_path), "-C", str(dest_dir)], check=True)
    else:
        r = subprocess.run(["tar", "-xzf", str(tar_path), "-C", str(dest_dir)], capture_output=True, text=True)
        if r.returncode != 0:
            with tarfile.open(tar_path, "r:gz") as tf:
                tf.extractall(dest_dir, filter="data")

def gdrive_mint_bearer() -> str:
    data = urllib.parse.urlencode({
        "client_id": os.environ["GDRIVE_CLIENT_ID"],
        "client_secret": os.environ["GDRIVE_CLIENT_SECRET"],
        "refresh_token": os.environ["GDRIVE_REFRESH_TOKEN"],
        "grant_type": "refresh_token",
    }).encode("utf-8")
    req = urllib.request.Request("https://oauth2.googleapis.com/token", data=data, method="POST")
    with urllib.request.urlopen(req, timeout=20) as resp:
        return json.loads(resp.read().decode("utf-8"))["access_token"]

def gdrive_find(bearer: str, parent_id: str, name: str):
    q = f"'{parent_id}' in parents and name = '{name}' and trashed = false"
    url = "https://www.googleapis.com/drive/v3/files?" + urllib.parse.urlencode({
        "q": q, "fields": "files(id,name,size)", "pageSize": "5", "supportsAllDrives": "true", "includeItemsFromAllDrives": "true"
    })
    req = urllib.request.Request(url, headers={"Authorization": f"Bearer {bearer}"})
    with urllib.request.urlopen(req, timeout=20) as resp:
        files = json.loads(resp.read().decode("utf-8")).get("files", [])
        return files[0] if files else None

def gdrive_download_parallel(bearer: str, file_id: str, total_size: int, dst: Path, n_threads: int = 4):
    url = f"https://www.googleapis.com/drive/v3/files/{file_id}?alt=media&supportsAllDrives=true"
    if total_size <= 8 * 1024 * 1024 or n_threads <= 1:
        req = urllib.request.Request(url, headers={"Authorization": f"Bearer {bearer}"})
        with urllib.request.urlopen(req, timeout=180) as r:
            dst.write_bytes(r.read())
        return
    with open(dst, "wb") as f:
        f.truncate(total_size)
    part = (total_size + n_threads - 1) // n_threads
    def _fetch(idx: int):
        s = idx * part
        e = min(total_size - 1, s + part - 1)
        if s > e:
            return
        rq = urllib.request.Request(url, headers={"Authorization": f"Bearer {bearer}", "Range": f"bytes={s}-{e}"})
        with urllib.request.urlopen(rq, timeout=180) as rp:
            chunk = rp.read()
        with open(dst, "r+b") as wf:
            wf.seek(s)
            wf.write(chunk)
    with concurrent.futures.ThreadPoolExecutor(max_workers=n_threads) as ex:
        list(ex.map(_fetch, range(n_threads)))

def ensure_rust_and_antt():
    global toolchain_source
    prepend_runtime_paths()

    if antt_bin.exists() and (antt_lib / "src" / "Path.antt").exists() and shutil.which("rustc"):
        try:
            if subprocess.run(["rustc", "--version"], capture_output=True).returncode == 0:
                toolchain_source = "warm_vm_memory_cache"
                return
        except OSError:
            pass

    has_gdrive = bool(
        os.environ.get("GDRIVE_CLIENT_ID")
        and os.environ.get("GDRIVE_CLIENT_SECRET")
        and os.environ.get("GDRIVE_REFRESH_TOKEN")
    )
    if has_gdrive:
        bearer = gdrive_mint_bearer()
        folder = gdrive_find(bearer, "root", TOOLCHAIN_FOLDER)
        if folder:
            cached_v3 = gdrive_find(bearer, folder["id"], UNIFIED_ARCHIVE_V3)
            if cached_v3:
                toolchain_source = "gdrive_v3_unified_antt_rustc_cache"
                tar_local = Path(f"/tmp/{job_id}_{UNIFIED_ARCHIVE_V3}")
                gdrive_download_parallel(bearer, cached_v3["id"], int(cached_v3.get("size", 0)), tar_local, n_threads=4)
                fast_tar_extract(tar_local, tc_dir)
                tar_local.unlink(missing_ok=True)
                antt_bin.chmod(0o755)
                if bundled_rustc.exists():
                    bundled_rustc.chmod(0o755)
                prepend_runtime_paths()
                return

    # Fallback HTTPS bootstrap if Drive OAuth is absent on another deployment host
    toolchain_source = "https_direct_bootstrap"
    tc_dir.mkdir(parents=True, exist_ok=True)
    if not (antt_bin.exists() and (antt_lib / "src" / "Path.antt").exists()):
        if shutil.which("rustup") is None:
            subprocess.run("curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --no-modify-path --profile minimal --default-toolchain none", shell=True, check=True)
        prepend_runtime_paths()
        repo_dir = Path("/tmp/anthropics_rattle_src")
        shutil.rmtree(repo_dir, ignore_errors=True)
        subprocess.run(["git", "clone", "--depth", "1", "--filter=blob:none", "--sparse", "https://github.com/anthropics/rattle.git", str(repo_dir)], check=True)
        subprocess.run(["git", "sparse-checkout", "set", "antt", "rattle"], cwd=str(repo_dir), check=True)
        tc_toml = repo_dir / "antt" / "rust-toolchain.toml"
        m = re.search(r'channel\s*=\s*"([^"]+)"', tc_toml.read_text(encoding="utf-8")) if tc_toml.exists() else None
        channel = m.group(1) if m else "nightly"
        subprocess.run(["rustup", "toolchain", "install", channel, "--profile", "minimal"], check=True)
        benv = os.environ.copy()
        benv["CARGO_PROFILE_DEV_OPT_LEVEL"] = "0"
        benv["CARGO_PROFILE_DEV_DEBUG"] = "0"
        benv["CARGO_INCREMENTAL"] = "0"
        subprocess.run(["cargo", f"+{channel}", "build", "-p", "antt"], cwd=str(repo_dir / "antt"), env=benv, check=True)
        built_bin = repo_dir / "antt" / "target" / "debug" / "antt"
        subprocess.run(["strip", "--strip-unneeded", str(built_bin)], check=False)
        (tc_dir / "bin").mkdir(parents=True, exist_ok=True)
        shutil.copyfile(built_bin, antt_bin)
        antt_bin.chmod(0o755)
        shutil.copytree(repo_dir / "antt" / "lib", antt_lib, symlinks=False, dirs_exist_ok=True, ignore_dangling_symlinks=True)
        overlay_tar = work / "antt_stdlib_overlay.tar.gz"
        if overlay_tar.exists():
            fast_tar_extract(overlay_tar, tc_dir)
        shutil.rmtree(repo_dir, ignore_errors=True)

    if not shutil.which("rustc"):
        subprocess.run("curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --no-modify-path --profile minimal --default-toolchain stable", shell=True, check=True)
        prepend_runtime_paths()

ensure_rust_and_antt()
t_toolchain = round(time.time() - t0, 3)

antt_result = {"executed": False, "passed": True, "stdout": "", "stderr": "", "nf_evaluations": []}
if antt_code.strip():
    if re.search(r"^\s*axiom\b", antt_code, flags=re.MULTILINE):
        raise RuntimeError("Anti-cheat refusal: unauthorized `axiom` in AnTT proof")
    proj_dir = Path("/tmp/omnirattle_antt_proj")
    (proj_dir / "src").mkdir(parents=True, exist_ok=True)
    proj_cfg = proj_dir / "antt-project.json"
    if not proj_cfg.exists():
        proj_cfg.write_text(json.dumps({
            "name": "omnirattle_verified",
            "mounts": {"std": str(antt_lib), "native": str(antt_lib / "native")},
            "native-extensions": ["nat"],
        }, indent=2), encoding="utf-8")
    for old_f in (proj_dir / "src").glob("*.antt"):
        if old_f.name != "Lib.antt":
            old_f.unlink(missing_ok=True)
    (proj_dir / "src" / "Lib.antt").write_text(antt_code, encoding="utf-8")
    t_a0 = time.time()
    proc_antt = subprocess.run([str(antt_bin), "check", "src"], cwd=str(proj_dir), capture_output=True, text=True)
    nf_evals = []
    if proc_antt.returncode == 0 and nf_terms:
        for term_name in nf_terms[:8]:
            nf_p = subprocess.run([str(antt_bin), "nf", "src/Lib.antt", str(term_name)], cwd=str(proj_dir), capture_output=True, text=True)
            nf_evals.append({"term": term_name, "ok": nf_p.returncode == 0, "normal_form": nf_p.stdout.strip() or nf_p.stderr.strip()})
    antt_result = {
        "executed": True,
        "passed": proc_antt.returncode == 0,
        "exit_code": proc_antt.returncode,
        "elapsed_ms": int((time.time() - t_a0) * 1000),
        "stdout": proc_antt.stdout.strip(),
        "stderr": proc_antt.stderr.strip(),
        "nf_evaluations": nf_evals,
    }

def lower_rattle_rt_to_rust(src: str):
    if re.search(r"\bproved\s*=\s*False\b|#\[\s*unproved\s*\]", src):
        raise RuntimeError("Anti-cheat refusal: `proved = False` / `#[unproved]` is forbidden")
    contracts_found = []
    out = re.sub(r"#!\[\s*targets\s*\([^\)]*\)\s*\]", "// [Rattle target: x86_64-linux]", src)
    out = re.sub(r"\bghost\s*\{[^}]*\}\s*;?", "// [Rattle ghost import verified by AnTT]", out)
    total_fns = len(re.findall(r"#\[\s*total\s*\]", out))
    out = re.sub(r"#\[\s*(?:total|unconfined)\s*\]", "", out)
    out = re.sub(r"\bprove!\s*\{[^}]*\}\s*;?", "", out)
    clause_pat = re.compile(r"\b(requires|ensures)(?:\s+([a-zA-Z_][a-zA-Z0-9_]*))?\s*\{([^{}]*)\}")
    while True:
        m = clause_pat.search(out)
        if not m:
            break
        contracts_found.append({"kind": m.group(1), "label": m.group(2) or "default", "clause": " ".join(m.group(3).split())})
        out = out[:m.start()] + out[m.end():]
    return out, {"total_annotated_functions": total_fns, "contracts_count": len(contracts_found), "contracts": contracts_found[:20]}

def encode_ppm_p6_to_png_bytes(ppm_bytes: bytes):
    idx, tokens, n = 0, [], len(ppm_bytes)
    while len(tokens) < 4 and idx < n:
        while idx < n and ppm_bytes[idx] in b" \t\r\n":
            idx += 1
        if idx < n and ppm_bytes[idx] == ord("#"):
            while idx < n and ppm_bytes[idx] != ord("\n"):
                idx += 1
            continue
        s = idx
        while idx < n and ppm_bytes[idx] not in b" \t\r\n":
            idx += 1
        if idx > s:
            tokens.append(ppm_bytes[s:idx].decode("ascii"))
    idx += 1
    w, h = int(tokens[1]), int(tokens[2])
    rgb = ppm_bytes[idx: idx + w * h * 3]
    raw_scanlines = bytearray()
    stride = w * 3
    for y in range(h):
        raw_scanlines.append(0)
        raw_scanlines.extend(rgb[y * stride: (y + 1) * stride])
    def png_chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)
    ihdr = struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)
    png = b"\x89PNG\r\n\x1a\n" + png_chunk(b"IHDR", ihdr) + png_chunk(b"IDAT", zlib.compress(bytes(raw_scanlines), 6)) + png_chunk(b"IEND", b"")
    return png, w, h

rattle_result = {"executed": False, "compiled": True, "tests_passed": True}
artifacts_b64 = {}
if rattle_code.strip():
    lowered_rs, contract_meta = lower_rattle_rt_to_rust(rattle_code)
    rt_dir = work / "rt_exec"
    rt_dir.mkdir(parents=True, exist_ok=True)
    rs_file = rt_dir / "main.rs"
    rs_file.write_text(lowered_rs, encoding="utf-8")
    has_main = bool(re.search(r"\bfn\s+main\s*\(", lowered_rs))
    has_tests = bool(re.search(r"#\[\s*test\s*\]", lowered_rs))
    rustc_exe = str(bundled_rustc) if bundled_rustc.exists() else "rustc"
    t_c0 = time.time()
    test_ok, test_stdout = True, "0 tests (skipped extra test binary build)"
    if run_tests and has_tests:
        test_bin = rt_dir / "rattle_tests"
        c_test = subprocess.run([rustc_exe, "--edition=2021", "--test", "-C", "opt-level=2", "-C", "overflow-checks=on", str(rs_file), "-o", str(test_bin)], cwd=str(rt_dir), capture_output=True, text=True)
        if c_test.returncode != 0:
            rattle_result = {"executed": True, "compiled": False, "compile_error": c_test.stderr.strip(), "contracts": contract_meta}
        else:
            r_test = subprocess.run([str(test_bin)], cwd=str(rt_dir), capture_output=True, text=True)
            test_ok = r_test.returncode == 0
            test_stdout = (r_test.stdout + "\n" + r_test.stderr).strip()
    if rattle_result.get("compiled", True):
        bin_path = rt_dir / "rattle_native_bin"
        cmd = [rustc_exe, "--edition=2021", "-C", "opt-level=3", "-C", "target-cpu=native", "-C", "overflow-checks=on"]
        if not has_main:
            cmd.append("--crate-type=rlib")
        cmd.extend([str(rs_file), "-o", str(bin_path)])
        c_bin = subprocess.run(cmd, cwd=str(rt_dir), capture_output=True, text=True)
        compile_ms = int((time.time() - t_c0) * 1000)
        if c_bin.returncode != 0:
            rattle_result = {"executed": True, "compiled": False, "compile_error": c_bin.stderr.strip(), "contracts": contract_meta}
        else:
            run_stdout, run_stderr, run_rc, run_ms = "", "", 0, 0
            if has_main and run_binary:
                t_r0 = time.time()
                r_bin = subprocess.run([str(bin_path)], cwd=str(rt_dir), capture_output=True, text=True)
                run_ms = int((time.time() - t_r0) * 1000)
                run_rc = r_bin.returncode
                run_stdout = r_bin.stdout.strip()
                run_stderr = r_bin.stderr.strip()
            for ppm_file in sorted(rt_dir.glob("*.ppm"))[:1]:
                png_bytes, pw, ph = encode_ppm_p6_to_png_bytes(ppm_file.read_bytes())
                artifacts_b64["raytrace_png_b64"] = base64.b64encode(png_bytes).decode("ascii")
                artifacts_b64["raytrace_dimensions"] = [pw, ph]
            for obj_file in sorted(rt_dir.glob("*.obj"))[:1]:
                raw_obj = obj_file.read_bytes()
                if len(raw_obj) <= 1_500_000:
                    artifacts_b64["manifold_obj_b64"] = base64.b64encode(raw_obj).decode("ascii")
            rattle_result = {
                "executed": True, "compiled": True, "binary_bytes": bin_path.stat().st_size if bin_path.exists() else 0,
                "compile_ms": compile_ms, "tests_passed": test_ok, "test_output": test_stdout,
                "has_main": has_main, "run_exit_code": run_rc, "run_ms": run_ms,
                "run_stdout": run_stdout, "run_stderr": run_stderr, "contracts": contract_meta,
            }

gpu_name = ""
try:
    nv = subprocess.run(["nvidia-smi", "--query-gpu=name,memory.total", "--format=csv,noheader"], capture_output=True, text=True)
    if nv.returncode == 0:
        gpu_name = nv.stdout.strip()
except Exception:
    pass
uname_s = subprocess.run(["uname", "-srm"], capture_output=True, text=True).stdout.strip()
shutil.rmtree(work, ignore_errors=True)

report = {
    "ok": bool(antt_result.get("passed", True)) and bool(rattle_result.get("compiled", True)) and bool(rattle_result.get("tests_passed", True)) and rattle_result.get("run_exit_code", 0) == 0,
    "job_id": job_id,
    "platform": uname_s,
    "colab_gpu_detected": gpu_name,
    "toolchain_source": toolchain_source,
    "toolchain_ready_sec": t_toolchain,
    "antt_verification": antt_result,
    "rattle_compilation": rattle_result,
    "artifacts": artifacts_b64,
    "total_remote_sec": round(time.time() - t0, 3),
}
print("OMNIRATTLE_RATTLE_JSON_BEGIN")
print(json.dumps(report))
print("OMNIRATTLE_RATTLE_JSON_END")
"###;

/// Executes Rattle (`.rt`) + Anthropic `antt` (`.antt`) verification on Google Colab
/// using **100% in-process native Rust** (persistent in-memory TLS `WebSocket` + Tokio auto-reaper,
/// **ZERO host `python.exe` processes spawned**!).
pub async fn execute_rattle_on_colab_native(
    workspace_root: &Path,
    rattle_src: &str,
    antt_src: &str,
    nf_terms: &[String],
    requested_tier: &str,
    keep_warm_sec: u64,
) -> Result<Value, String> {
    ensure_native_lease_reaper_started(workspace_root.to_path_buf());
    let t_start = Instant::now();
    let job_id = Uuid::new_v4().simple().to_string()[..10].to_string();
    let gdrive_creds = try_load_optional_gdrive_creds_rust();

    // 1. Check in-memory Warm Session & Persistent TLS WebSocket Pool first (0.000s HTTP calls on hit!)
    let mut was_warm_reused = false;
    let mut cached_ws: Option<KernelSocket> = None;
    let (assignment, protected_eps, kernel_id, session_id) = {
        let mut guard = warm_pool().lock().await;
        let req_up = requested_tier.trim().to_ascii_uppercase();
        let can_reuse = guard.as_ref().is_some_and(|w| {
            let cur_hw = w.assignment.accelerator.to_ascii_uppercase();
            req_up.is_empty()
                || matches!(req_up.as_str(), "AUTO" | "T4" | "CPU")
                || req_up == cur_hw
                || (req_up == "L4" && matches!(cur_hw.as_str(), "T4" | "L4" | "G4"))
        });

        if can_reuse && let Some(w) = guard.as_mut() {
            was_warm_reused = true;
            w.in_flight += 1;
            if w.ws_last_used.elapsed() < Duration::from_secs(180) {
                cached_ws = w.ws_socket.take();
            } else if let Some(mut stale) = w.ws_socket.take() {
                let _ = stale.close(None);
            }
            persist_warm_lease_snapshot(workspace_root, w).await;
            (
                w.assignment.clone(),
                w.protected_endpoints.clone(),
                w.kernel_id.clone(),
                w.session_id.clone(),
            )
        } else {
            drop(guard);
            let (fresh_assign, protected) = allocate_fresh_colab_runtime(requested_tier).await?;
            let kid = start_or_reuse_jupyter_kernel(
                &fresh_assign.runtime_url,
                &fresh_assign.proxy_token,
            )
            .await?;
            let sid = Uuid::new_v4().to_string();
            let now = now_unix_f64();
            let mut guard2 = warm_pool().lock().await;
            let warm_entry = WarmColabSession {
                assignment: fresh_assign.clone(),
                protected_endpoints: protected.clone(),
                kernel_id: kid.clone(),
                session_id: sid.clone(),
                ws_socket: None,
                ws_last_used: Instant::now(),
                created_at_unix: now,
                last_used_unix: now,
                ttl_sec: keep_warm_sec,
                in_flight: 1,
            };
            if keep_warm_sec > 0 {
                persist_warm_lease_snapshot(workspace_root, &warm_entry).await;
            }
            *guard2 = Some(warm_entry);
            (fresh_assign, protected, kid, sid)
        }
    };

    let alloc_or_reuse_sec = (t_start.elapsed().as_secs_f64() * 1000.0).round() / 1000.0;
    let payload_b64 = STANDARD.encode(
        serde_json::to_vec(&json!({
            "job_id": job_id,
            "rattle_code": rattle_src,
            "antt_code": antt_src,
            "nf_terms": nf_terms,
            "run_tests": true,
            "run_binary": true,
        }))
        .unwrap_or_default(),
    );
    let worker_b64 = STANDARD.encode(REMOTE_LINUX_RATTLE_SCRIPT.as_bytes());
    let overlay_b64 = if was_warm_reused {
        String::new()
    } else {
        STANDARD.encode(ANTT_STDLIB_OVERLAY_BYTES)
    };

    let (cid, csec, rtok) = match &gdrive_creds {
        Some(c) => (
            c.client_id.as_str(),
            c.client_secret.as_str(),
            c.refresh_token.as_str(),
        ),
        None => ("", "", ""),
    };

    let remote_cell = format!(
        concat!(
            "import base64, os, subprocess, warnings\n",
            "from pathlib import Path\n",
            "warnings.filterwarnings('ignore', message='To exit: use')\n",
            "work = Path('/tmp/omnirattle_rattle_{job_id}')\n",
            "work.mkdir(parents=True, exist_ok=True)\n",
            "(work / 'remote_rattle_worker.py').write_bytes(base64.b64decode({worker_b64}))\n",
            "(work / 'job_payload.json').write_bytes(base64.b64decode({payload_b64}))\n",
            "ov = {overlay_b64}\n",
            "if ov:\n",
            "    (work / 'antt_stdlib_overlay.tar.gz').write_bytes(base64.b64decode(ov))\n",
            "env = os.environ.copy()\n",
            "env['PYTHONUNBUFFERED'] = '1'\n",
            "env['OMNIRATTLE_RATTLE_JOB_ID'] = {job_id_q}\n",
            "if {has_gd}:\n",
            "    env['GDRIVE_CLIENT_ID'] = {cid_q}\n",
            "    env['GDRIVE_CLIENT_SECRET'] = {csec_q}\n",
            "    env['GDRIVE_REFRESH_TOKEN'] = {rtok_q}\n",
            "p = subprocess.Popen(['/usr/bin/python3', '-u', str(work / 'remote_rattle_worker.py')], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1)\n",
            "for line in p.stdout:\n",
            "    print(line, end='', flush=True)\n",
            "rc = p.wait()\n",
            "if rc != 0:\n",
            "    raise SystemExit(rc)\n"
        ),
        job_id = job_id,
        worker_b64 = json!(worker_b64),
        payload_b64 = json!(payload_b64),
        overlay_b64 = json!(overlay_b64),
        job_id_q = json!(job_id),
        has_gd = if gdrive_creds.is_some() { "True" } else { "False" },
        cid_q = json!(cid),
        csec_q = json!(csec),
        rtok_q = json!(rtok),
    );

    let rt_url = assignment.runtime_url.clone();
    let rt_tok = assignment.proxy_token.clone();
    let kid_cl = kernel_id.clone();
    let sid_cl = session_id.clone();
    let ws_reused_flag = cached_ws.is_some();

    let ws_exec = tokio::task::spawn_blocking(move || -> Result<(KernelSocket, i32, String, bool), String> {
        // Try cached open TLS WebSocket first; if stale/closed, transparently reconnect once!
        if let Some(mut sock) = cached_ws {
            match execute_jupyter_code_blocking(&mut sock, &sid_cl, &remote_cell, Duration::from_secs(300)) {
                Ok((rc, out)) => return Ok((sock, rc, out, true)),
                Err(_) => {
                    let _ = sock.close(None);
                }
            }
        }
        let mut fresh_sock = connect_jupyter_websocket_blocking(&rt_url, &rt_tok, &kid_cl, &sid_cl)?;
        let (rc, out) = execute_jupyter_code_blocking(
            &mut fresh_sock,
            &sid_cl,
            &remote_cell,
            Duration::from_secs(300),
        )?;
        Ok((fresh_sock, rc, out, false))
    })
    .await
    .map_err(|e| format!("WebSocket blocking task join error: {e}"))?;

    // 3. Finalize lease state or immediate release in `WarmColabSession`
    let mut gpu_released_now = false;
    let mut actual_ws_reused = ws_reused_flag;
    let mut remote_report: Value = match ws_exec {
        Ok((mut live_sock, _rc, joined, reused_ws)) => {
            actual_ws_reused = reused_ws;
            if keep_warm_sec > 0 {
                let mut guard = warm_pool().lock().await;
                if let Some(w) = guard.as_mut()
                    && w.assignment.endpoint == assignment.endpoint
                {
                    w.in_flight = w.in_flight.saturating_sub(1);
                    w.last_used_unix = now_unix_f64();
                    w.ttl_sec = keep_warm_sec;
                    w.ws_socket = Some(live_sock);
                    w.ws_last_used = Instant::now();
                    persist_warm_lease_snapshot(workspace_root, w).await;
                } else {
                    let _ = live_sock.close(None);
                }
            } else {
                let _ = live_sock.close(None);
                let mut guard = warm_pool().lock().await;
                if guard
                    .as_ref()
                    .is_some_and(|w| w.assignment.endpoint == assignment.endpoint)
                {
                    *guard = None;
                }
                drop(guard);
                if !protected_eps.contains(&assignment.endpoint) {
                    let _ = unassign_runtime(&assignment.endpoint).await;
                    gpu_released_now = true;
                }
                let _ = tokio::fs::remove_file(resolve_warm_lease_file(workspace_root)).await;
            }

            if let Some((_, after_begin)) = joined.split_once("OMNIRATTLE_RATTLE_JSON_BEGIN")
                && let Some((json_mid, _)) = after_begin.split_once("OMNIRATTLE_RATTLE_JSON_END")
            {
                serde_json::from_str::<Value>(json_mid.trim()).unwrap_or_else(|e| {
                    json!({
                        "ok": false,
                        "error": format!("Invalid worker JSON: {e}"),
                        "raw_output_tail": &joined[joined.len().saturating_sub(2500)..],
                    })
                })
            } else {
                json!({
                    "ok": false,
                    "error": "Remote Colab kernel did not emit structured report",
                    "raw_output_tail": &joined[joined.len().saturating_sub(2500)..],
                })
            }
        }
        Err(err) => {
            let mut guard = warm_pool().lock().await;
            if let Some(w) = guard.as_mut()
                && w.assignment.endpoint == assignment.endpoint
            {
                w.in_flight = w.in_flight.saturating_sub(1);
                w.last_used_unix = now_unix_f64();
            }
            if keep_warm_sec == 0 {
                *guard = None;
                drop(guard);
                if !protected_eps.contains(&assignment.endpoint) {
                    let _ = unassign_runtime(&assignment.endpoint).await;
                    gpu_released_now = true;
                }
            }
            json!({
                "ok": false,
                "error": err,
            })
        }
    };

    let (rem_gpus, prot_cpus, paid_cu, burn_rate) = if gpu_released_now {
        match tokio::try_join!(get_ccu_info(), list_assignments()) {
            Ok((ccu, list)) => {
                let g = list.iter().filter(|a| a.is_gpu()).count();
                (
                    g,
                    list.len().saturating_sub(g),
                    Some(ccu.paid_cu_balance),
                    Some(ccu.burn_rate_hourly),
                )
            }
            Err(_) => (0, protected_eps.len(), None, None),
        }
    } else {
        (
            usize::from(assignment.is_gpu()),
            protected_eps.len(),
            None,
            None,
        )
    };

    remote_report["colab_orchestration"] = json!({
        "engine": "native_rust_fastcolab_ws",
        "zero_host_python": true,
        "allocated_accelerator": assignment.accelerator,
        "allocated_endpoint": assignment.endpoint,
        "warm_session_reused": was_warm_reused,
        "warm_websocket_reused": actual_ws_reused,
        "warm_lease_ttl_sec": keep_warm_sec,
        "gpu_released_immediately": gpu_released_now,
        "gdrive_zero_mount_auth_active": gdrive_creds.is_some(),
        "alloc_or_reuse_sec": alloc_or_reuse_sec,
        "remaining_gpu_sessions": rem_gpus,
        "protected_cpu_sessions_intact": prot_cpus,
        "paid_cu_balance": paid_cu,
        "burn_rate_hourly_after_release": burn_rate,
        "wall_elapsed_sec": (t_start.elapsed().as_secs_f64() * 100.0).round() / 100.0,
    });

    Ok(remote_report)
}

/// Pure-Rust 3D OptiX Colab Staging & Cloud Render Dispatcher (replaces host `python colab_gpu_dispatcher.py`!).
pub async fn dispatch_bob_optix_render_native(
    workspace_root: &Path,
    vendor_bob_dir: &Path,
    artifacts_dir: &Path,
    job_id: &str,
    requested_tier: &str,
    pipe_script: &str,
    dry_run_only: bool,
) -> Result<(i64, bool), String> {
    let pipe_bytes = pipe_script.as_bytes();
    let bob_gpu = vendor_bob_dir.join("bob-gpu-linux-x86_64");
    let bob_cpu = vendor_bob_dir.join("bob-linux-x86_64");
    let bob_sz = std::fs::metadata(&bob_gpu)
        .or_else(|_| std::fs::metadata(&bob_cpu))
        .map(|m| m.len() as i64)
        .unwrap_or(0);
    let est_bundle_bytes = bob_sz + (pipe_bytes.len() as i64) + 512;

    if dry_run_only {
        let spec_path = artifacts_dir.join(format!("stage_{job_id}_spec.json"));
        let _ = tokio::fs::write(
            &spec_path,
            serde_json::to_vec_pretty(&json!({
                "job_id": job_id,
                "tier": requested_tier,
                "engine": "native_rust_fastcolab",
                "estimated_bundle_bytes": est_bundle_bytes,
            }))
            .unwrap_or_default(),
        )
        .await;
        return Ok((est_bundle_bytes, true));
    }

    // Live Cloud Dispatch via Pure-Rust `fastcolab` Contents PUT + WebSocket Kernel Execution!
    let (assign, protected) = allocate_fresh_colab_runtime(requested_tier).await?;
    let res = async {
        let bob_bin_path = if bob_gpu.exists() { &bob_gpu } else { &bob_cpu };
        let bob_bytes = tokio::fs::read(bob_bin_path)
            .await
            .map_err(|e| format!("Failed reading Linux bob binary: {e}"))?;
        jupyter_upload_bytes(
            &assign.runtime_url,
            &assign.proxy_token,
            &format!("omnirattle_{job_id}_bob"),
            &bob_bytes,
        )
        .await?;
        jupyter_upload_bytes(
            &assign.runtime_url,
            &assign.proxy_token,
            &format!("omnirattle_{job_id}.pipe"),
            pipe_bytes,
        )
        .await?;

        let kid = start_or_reuse_jupyter_kernel(&assign.runtime_url, &assign.proxy_token).await?;
        let sid = Uuid::new_v4().to_string();
        let rt_url = assign.runtime_url.clone();
        let rt_tok = assign.proxy_token.clone();
        let jid = job_id.to_string();
        let cell = format!(
            concat!(
                "import base64, json, shutil, subprocess\n",
                "from pathlib import Path\n",
                "w = Path('/tmp/omnirattle_optix_{jid}')\n",
                "w.mkdir(parents=True, exist_ok=True)\n",
                "shutil.move('/content/omnirattle_{jid}_bob', str(w / 'bob'))\n",
                "shutil.move('/content/omnirattle_{jid}.pipe', str(w / 'scene.pipe'))\n",
                "(w / 'bob').chmod(0o755)\n",
                "out_png = w / 'master.png'\n",
                "out_glb = w / 'master.glb'\n",
                "r = subprocess.run([str(w / 'bob'), 'eval', '--json', '--scene', '--out', str(out_glb), '--render', str(out_png), str(w / 'scene.pipe')], capture_output=True, text=True)\n",
                "if r.returncode != 0:\n",
                "    raise RuntimeError(r.stderr)\n",
                "print('OPTIX_PNG_B64:' + base64.b64encode(out_png.read_bytes()).decode('ascii'))\n",
                "shutil.rmtree(w, ignore_errors=True)\n"
            ),
            jid = jid
        );
        let (_, joined) = tokio::task::spawn_blocking(move || -> Result<(i32, String), String> {
            let mut sock = connect_jupyter_websocket_blocking(&rt_url, &rt_tok, &kid, &sid)?;
            let r = execute_jupyter_code_blocking(&mut sock, &sid, &cell, Duration::from_secs(300));
            let _ = sock.close(None);
            r
        })
        .await
        .map_err(|e| format!("Join error: {e}"))??;

        if let Some((_, b64_tail)) = joined.split_once("OPTIX_PNG_B64:")
            && let Some(b64_line) = b64_tail.lines().next()
            && let Ok(png) = STANDARD.decode(b64_line.trim())
        {
            let _ = tokio::fs::write(artifacts_dir.join(format!("master_{job_id}.png")), png).await;
        }
        let _ = workspace_root;
        Ok::<(i64, bool), String>((est_bundle_bytes, true))
    }
    .await;

    if !protected.contains(&assign.endpoint) {
        let _ = unassign_runtime(&assign.endpoint).await;
    }
    res
}
