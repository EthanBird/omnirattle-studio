//! Protocol-Level Google OAuth 2.0 Gemini Channels for OmniRattle Studio:
//!
//! 1. **`antigravity-oauth` ("Google Antigravity (AGY) OAuth")**:
//!    - Pure-Rust OAuth 2.0 PKCE (`S256`) browser authorization with automatic `127.0.0.1` loopback
//!      callback listener (`/oauth-callback`) + headless callback-URL paste fallback.
//!    - Direct protocol-level `v1internal` Cloud Code Assist runtime (`https://daily-cloudcode-pa.googleapis.com`
//!      with `https://cloudcode-pa.googleapis.com` fallback):
//!      * `POST /v1internal:loadCodeAssist` (`cloudaicompanionProject` discovery)
//!      * `POST /v1internal:fetchAvailableModels` (live Gemini 4 Neon/Carbon/Hydrogen/3.1 catalog &
//!        per-model remaining quota `%` / reset-time discovery via `antigravity/hub/<ver>`)
//!      * `POST /v1internal:streamGenerateContent?alt=sse` (native `CodeAssistGenerateRequest` JSON/SSE,
//!        `thought: true` streaming reasoning, `inlineData` multimodal image/video/audio/PDF, OpenAPI-3.0
//!        tool schema sanitization, `thoughtSignature` session cache & HTTP 400 signature auto-recovery).
//!
//! 2. **`google-ai-plan` ("Google AI Ultra Plan · OpenCode 独立额度 OAuth")**:
//!    - Pure-Rust OAuth 2.0 PKCE (`S256`) + **RFC 9449 ES256 DPoP (`dpop+jwt`)** device-bound keypair
//!      (`ring::signature::ECDSA_P256_SHA256_FIXED_SIGNING`), matching `anomalyco/opencode`'s official
//!      `google-ai-plan` (`generative-language.peruserquota` independent monthly allowance!).
//!    - Automatic `127.0.0.1` loopback callback listener (`/oauth2callback`) + headless callback paste,
//!      `id_token` & scope validation, `use_dpop_nonce` / `invalid_dpop_proof` clock-skew handling,
//!      and immediate refresh verification.
//!    - Direct protocol-level **Google Interactions Per-User Quota** runtime
//!      (`POST https://generativelanguage.googleapis.com/v1beta/interactions:createPerUserQuota` with
//!      `Authorization: Bearer <token>`, `User-Agent: opencode/1.4.0`, streaming `step.start` / `step.delta` /
//!      `step.stop` / `interaction.completed`, `continuation_token` multi-hop resume, multimodal media,
//!      native function tools, and `thought_signature` / `skip_thought_signature_validator` replay).
//!
//! Security Invariant: Raw access tokens, refresh tokens, client secrets, and DPoP private keys are
//! NEVER printed to logs or exposed unencrypted over HTTP endpoints.

use crate::jcode_providers::DiscoveredModelCatalog;
use crate::runtime_bus::{RuntimeEventBus, StudioSseEvent};
use crate::store::{DecryptedProviderAuth, StudioStore};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use futures_util::StreamExt;
use laravel::ai::{
    AttachmentSource, ContentPart, FinishReason, ReasoningEffort, ResponseFormat, Role, StepEvent,
    StepRequest, StepResponse, StepStream, TextProvider, ToolCall, ToolChoice, Usage,
};
use rand::RngCore;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use uuid::Uuid;

// ============================================================================
// Constants & Upstream Endpoints
// ============================================================================

pub const GOOGLE_OAUTH_AUTHORIZE_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub const GOOGLE_OAUTH_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const GOOGLE_OAUTH_REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
pub const GOOGLE_USERINFO_V1_URL: &str = "https://www.googleapis.com/oauth2/v1/userinfo?alt=json";

// --- Channel 1: Google Antigravity (AGY) OAuth (`antigravity-oauth`) ---
pub const ANTIGRAVITY_PROVIDER_SLUG: &str = "antigravity-oauth";
pub const ANTIGRAVITY_AUTH_KIND: &str = "antigravity_oauth";
pub const ANTIGRAVITY_DISPLAY_NAME: &str = "Google Antigravity (AGY) OAuth";
pub const ANTIGRAVITY_DEFAULT_ENDPOINT: &str = "https://daily-cloudcode-pa.googleapis.com";
pub const ANTIGRAVITY_ALT_ENDPOINT: &str = "https://cloudcode-pa.googleapis.com";
pub const ANTIGRAVITY_DEFAULT_PORT: u16 = 51121;
pub const ANTIGRAVITY_REDIRECT_PATH: &str = "/oauth-callback";
pub const ANTIGRAVITY_HUB_VERSION: &str = "2.30.0";
pub const ANTIGRAVITY_DEFAULT_MODEL: &str = "gemini-4-neon-high";
pub const ANTIGRAVITY_RECOMMENDED_MODELS: &[&str] = &[
    "gemini-4-neon-high",
    "gemini-4-neon-xhigh",
    "gemini-4-neon-medium",
    "gemini-4-neon-low",
    "gemini-4-carbon-high",
    "gemini-4-carbon-medium",
    "gemini-4-carbon-low",
    "gemini-4-hydrogen-high",
    "gemini-4-hydrogen-medium",
    "gemini-4-hydrogen-low",
    "gemini-3.1-pro-high",
    "gemini-3.1-pro-low",
    "gemini-3-flash",
];
const ANTIGRAVITY_SCOPES: &[&str] = &[
    "https://www.googleapis.com/auth/cloud-platform",
    "https://www.googleapis.com/auth/userinfo.email",
    "https://www.googleapis.com/auth/userinfo.profile",
    "https://www.googleapis.com/auth/cclog",
    "https://www.googleapis.com/auth/experimentsandconfigs",
];
const ANTIGRAVITY_OAUTH_TOKEN_UA: &str = "google-api-nodejs-client/9.15.1";
const ANTIGRAVITY_API_CLIENT_HEADER: &str = "google-cloud-sdk vscode_cloudshelleditor/0.1";
const ANTIGRAVITY_CLIENT_METADATA_HEADER: &str =
    r#"{"ideType":"ANTIGRAVITY","platform":"PLATFORM_UNSPECIFIED","pluginType":"GEMINI"}"#;
const DEFAULT_FALLBACK_PROJECT_ID: &str = "rising-fact-p41fc";

// --- Channel 2: Google AI Ultra Plan · OpenCode Independent Quota (`google-ai-plan`) ---
pub const GOOGLE_AI_PLAN_PROVIDER_SLUG: &str = "google-ai-plan";
pub const GOOGLE_AI_PLAN_AUTH_KIND: &str = "google_ai_plan_oauth";
pub const GOOGLE_AI_PLAN_DISPLAY_NAME: &str = "Google AI Plan (OpenCode 独立额度 OAuth)";
pub const GOOGLE_AI_PLAN_DEFAULT_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";
pub const GOOGLE_AI_PLAN_REDIRECT_PATH: &str = "/oauth2callback";
pub const GOOGLE_AI_PLAN_QUOTA_SCOPE: &str =
    "https://www.googleapis.com/auth/generative-language.peruserquota";
pub const GOOGLE_AI_PLAN_DEFAULT_MODEL: &str = "gemini-helium";
pub const GOOGLE_AI_PLAN_OFFICIAL_MODELS: &[&str] = &[
    "gemini-helium",
    "gemini-4-neon",
    "gemini-4-carbon",
    "gemini-4-hydrogen",
    "gemini-3.5-flash-lite",
    "gemini-flash-lite-latest",
];
pub const GOOGLE_AI_PLAN_RECOMMENDED_MODELS: &[&str] = &[
    "gemini-helium",
    "gemini-4-neon",
    "gemini-4-neon-high",
    "gemini-4-carbon",
    "gemini-4-carbon-high",
    "gemini-4-hydrogen",
    "gemini-4-hydrogen-high",
    "gemini-3.5-flash-lite",
    "gemini-flash-lite-latest",
];
const GOOGLE_AI_PLAN_ATTRIBUTION_UA: &str = "opencode/1.4.0";
const SKIP_THOUGHT_SIGNATURE_VALIDATOR: &str = "skip_thought_signature_validator";

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn random_b64url(num_bytes: usize) -> String {
    let mut buf = vec![0u8; num_bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(&buf)
}

pub fn sha256_b64url(input: &str) -> String {
    let mut sha = Sha256::new();
    sha.update(input.as_bytes());
    URL_SAFE_NO_PAD.encode(sha.finalize())
}

fn oauth_clients_config_paths() -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();
    if let Ok(explicit) = std::env::var("OMNIRATTLE_GOOGLE_OAUTH_CONFIG")
        && !explicit.trim().is_empty()
    {
        paths.push(std::path::PathBuf::from(explicit.trim()));
    }
    if let Ok(cwd) = std::env::current_dir() {
        paths.push(cwd.join("storage").join("google_oauth_clients.json"));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        paths.push(dir.join("storage").join("google_oauth_clients.json"));
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        paths.push(
            std::path::PathBuf::from(home)
                .join(".omnirattle")
                .join("google_oauth_clients.json"),
        );
    }
    paths
}

/// Persists user-provided Desktop OAuth `(client_id, client_secret)` into local gitignored config
/// (`~/.omnirattle/google_oauth_clients.json`) so subsequent 1-click sign-ins & token refreshes work seamlessly.
pub fn save_local_google_oauth_client_pair(
    slug: &str,
    client_id: &str,
    client_secret: &str,
) -> Result<(), String> {
    let cid = client_id.trim();
    let csec = client_secret.trim();
    if cid.is_empty() || csec.is_empty() {
        return Err("OAuth Client ID 与 Client Secret 不能为空".into());
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let dir = home.join(".omnirattle");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("google_oauth_clients.json");
    let mut root: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({}));
    if let Some(obj) = root.as_object_mut() {
        obj.insert(
            slug.to_string(),
            json!({
                "client_id": cid,
                "client_secret": csec,
            }),
        );
    }
    let pretty = serde_json::to_string_pretty(&root)
        .map_err(|e| format!("Failed serializing OAuth client config: {e}"))?;
    std::fs::write(&path, pretty)
        .map_err(|e| format!("Failed saving OAuth client config {}: {e}", path.display()))
}

/// Resolves Google Desktop OAuth `(client_id, client_secret)` from environment variables or local
/// gitignored `~/.omnirattle/google_oauth_clients.json` / `storage/google_oauth_clients.json`.
pub fn resolve_google_oauth_client_pair(slug: &str) -> Result<(String, String), String> {
    let env_pair = match slug {
        ANTIGRAVITY_PROVIDER_SLUG => {
            let cid = std::env::var("OMNIRATTLE_ANTIGRAVITY_CLIENT_ID")
                .or_else(|_| std::env::var("JCODE_ANTIGRAVITY_CLIENT_ID"))
                .ok();
            let csec = std::env::var("OMNIRATTLE_ANTIGRAVITY_CLIENT_SECRET")
                .or_else(|_| std::env::var("JCODE_ANTIGRAVITY_CLIENT_SECRET"))
                .ok();
            (cid, csec)
        }
        GOOGLE_AI_PLAN_PROVIDER_SLUG => (
            std::env::var("OMNIRATTLE_GOOGLE_AI_PLAN_CLIENT_ID").ok(),
            std::env::var("OMNIRATTLE_GOOGLE_AI_PLAN_CLIENT_SECRET").ok(),
        ),
        _ => (
            std::env::var("GEMINI_CLIENT_ID").ok(),
            std::env::var("GEMINI_CLIENT_SECRET").ok(),
        ),
    };
    if let (Some(id), Some(sec)) = env_pair
        && !id.trim().is_empty()
        && !sec.trim().is_empty()
    {
        return Ok((id.trim().to_string(), sec.trim().to_string()));
    }

    for path in oauth_clients_config_paths() {
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let node = val
            .get(slug)
            .or_else(|| val.get("installed"))
            .or_else(|| val.get("web"));
        if let Some(n) = node
            && let (Some(cid), Some(csec)) = (
                n.get("client_id").and_then(Value::as_str),
                n.get("client_secret").and_then(Value::as_str),
            )
            && !cid.trim().is_empty()
            && !csec.trim().is_empty()
        {
            return Ok((cid.trim().to_string(), csec.trim().to_string()));
        }
    }

    Err(format!(
        "MISSING_OAUTH_CLIENT:未检测到 `{slug}` 的 Google Desktop OAuth Client 配置。请展开下方「配置 OAuth Client」填入 Client ID 与 Client Secret（或配置 ~/.omnirattle/google_oauth_clients.json）。"
    ))
}

pub fn antigravity_user_agent() -> String {
    let ver = std::env::var("OMNIRATTLE_ANTIGRAVITY_VERSION")
        .or_else(|_| std::env::var("JCODE_ANTIGRAVITY_VERSION"))
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| ANTIGRAVITY_HUB_VERSION.to_string());
    let platform = if cfg!(target_os = "windows") {
        "windows/amd64"
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            "darwin/arm64"
        } else {
            "darwin/amd64"
        }
    } else if cfg!(target_arch = "aarch64") {
        "linux/arm64"
    } else {
        "linux/amd64"
    };
    format!("antigravity/hub/{ver} {platform}")
}

fn shared_oauth_http_client() -> &'static reqwest::Client {
    static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
        crate::web_intel::apply_resilient_proxy_policy(
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(12))
                .timeout(Duration::from_secs(30))
                .pool_idle_timeout(Duration::from_secs(15))
                .pool_max_idle_per_host(2),
        )
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
    });
    &CLIENT
}

/// Streaming HTTP client matching Google's Interactions / Cloud Code guidance (long generation support,
/// short idle-pool TTL to prevent stale socket reuse across long 3D/Colab tool turns).
fn shared_google_stream_client() -> &'static reqwest::Client {
    static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
        crate::web_intel::apply_resilient_proxy_policy(
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(15))
                .pool_idle_timeout(Duration::from_secs(15))
                .pool_max_idle_per_host(1)
                .tcp_keepalive(Duration::from_secs(15)),
        )
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
    });
    &CLIENT
}

static REFRESH_SINGLE_FLIGHT: LazyLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn refresh_lock_for(slug: &str) -> Arc<tokio::sync::Mutex<()>> {
    let mut map = REFRESH_SINGLE_FLIGHT
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    map.entry(slug.to_string())
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

/// In-memory session cache of cryptographic `thoughtSignature` values for Gemini 3 / Gemini 4 tool loops.
#[derive(Default)]
struct ThoughtSignatureStore {
    by_call_id: HashMap<String, String>,
    latest_by_provider: HashMap<String, String>,
}

static THOUGHT_SIGNATURES: LazyLock<Mutex<ThoughtSignatureStore>> =
    LazyLock::new(|| Mutex::new(ThoughtSignatureStore::default()));

fn record_thought_signature(provider_slug: &str, call_id: Option<&str>, sig: &str) {
    let trimmed = sig.trim();
    if trimmed.is_empty() || trimmed == SKIP_THOUGHT_SIGNATURE_VALIDATOR {
        return;
    }
    if let Ok(mut guard) = THOUGHT_SIGNATURES.lock() {
        if guard.by_call_id.len() > 2048 {
            guard.by_call_id.clear();
        }
        if let Some(cid) = call_id.filter(|s| !s.is_empty()) {
            guard.by_call_id.insert(cid.to_string(), trimmed.to_string());
        }
        guard
            .latest_by_provider
            .insert(provider_slug.to_string(), trimmed.to_string());
    }
}

fn lookup_thought_signature(provider_slug: &str, call_id: &str) -> Option<String> {
    let guard = THOUGHT_SIGNATURES.lock().ok()?;
    guard
        .by_call_id
        .get(call_id)
        .cloned()
        .or_else(|| guard.latest_by_provider.get(provider_slug).cloned())
}

// ============================================================================
// RFC 9449 ES256 DPoP (`dpop+jwt`) Device Key & Proof Signer
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DpopDeviceKey {
    /// Base64url-encoded PKCS#8 v1 P-256 private+public key document for `ring::signature::EcdsaKeyPair`.
    #[serde(default)]
    pub pkcs8_b64: String,
    pub kty: String,
    pub crv: String,
    pub x: String,
    pub y: String,
    /// Optional JWK `d` scalar (for compatibility when importing an OpenCode JWK credential).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub d: Option<String>,
}

impl DpopDeviceKey {
    pub fn generate() -> Result<Self, String> {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
            .map_err(|e| format!("DPoP P-256 key generation failed: {e}"))?;
        let kp = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
            .map_err(|e| format!("DPoP P-256 key parse failed: {e}"))?;
        let pub_bytes = kp.public_key().as_ref();
        if pub_bytes.len() != 65 || pub_bytes[0] != 0x04 {
            return Err("Unexpected SEC1 P-256 public key format".into());
        }
        let x = URL_SAFE_NO_PAD.encode(&pub_bytes[1..33]);
        let y = URL_SAFE_NO_PAD.encode(&pub_bytes[33..65]);
        Ok(Self {
            pkcs8_b64: URL_SAFE_NO_PAD.encode(pkcs8.as_ref()),
            kty: "EC".into(),
            crv: "P-256".into(),
            x,
            y,
            d: None,
        })
    }

    /// Reconstructs fixed-length 138-byte RFC 5958 PKCS#8 v1 DER for P-256 from JWK `(d, x, y)` if `pkcs8_b64` is empty.
    fn resolve_pkcs8_bytes(&self) -> Result<Vec<u8>, String> {
        if !self.pkcs8_b64.trim().is_empty() {
            return URL_SAFE_NO_PAD
                .decode(self.pkcs8_b64.trim())
                .or_else(|_| STANDARD.decode(self.pkcs8_b64.trim()))
                .map_err(|e| format!("Invalid DPoP pkcs8_b64: {e}"));
        }
        let d_str = self
            .d
            .as_deref()
            .ok_or_else(|| "DPoP key missing both pkcs8_b64 and JWK d".to_string())?;
        let d_raw = URL_SAFE_NO_PAD
            .decode(d_str.trim())
            .map_err(|e| format!("Invalid JWK d: {e}"))?;
        let x_raw = URL_SAFE_NO_PAD
            .decode(self.x.trim())
            .map_err(|e| format!("Invalid JWK x: {e}"))?;
        let y_raw = URL_SAFE_NO_PAD
            .decode(self.y.trim())
            .map_err(|e| format!("Invalid JWK y: {e}"))?;
        if d_raw.len() != 32 || x_raw.len() != 32 || y_raw.len() != 32 {
            return Err("P-256 JWK coordinates must be 32 bytes each".into());
        }
        // RFC 5958 PKCS#8 v1 DER template accepted by `ring` for P-256 (`1.2.840.10045.2.1` + `1.2.840.10045.3.1.7`):
        const PREFIX: &[u8] = &[
            0x30, 0x81, 0x87, 0x02, 0x01, 0x00, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce,
            0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x04,
            0x6d, 0x30, 0x6b, 0x02, 0x01, 0x01, 0x04, 0x20,
        ];
        const MID: &[u8] = &[0xa1, 0x44, 0x03, 0x42, 0x00, 0x04];
        let mut der = Vec::with_capacity(138);
        der.extend_from_slice(PREFIX);
        der.extend_from_slice(&d_raw);
        der.extend_from_slice(MID);
        der.extend_from_slice(&x_raw);
        der.extend_from_slice(&y_raw);
        Ok(der)
    }

    /// Signs an RFC 9449 `dpop+jwt` ES256 proof for `POST <target_url>`.
    pub fn sign_proof(
        &self,
        target_url: &str,
        jti: &str,
        iat: i64,
        nonce: Option<&str>,
    ) -> Result<String, String> {
        let parsed = url::Url::parse(target_url)
            .map_err(|e| format!("Invalid DPoP target URL '{target_url}': {e}"))?;
        let htu = format!(
            "{}://{}{}",
            parsed.scheme(),
            parsed.host_str().unwrap_or(""),
            parsed.path()
        );
        // Only public JWK fields are allowed in the `dpop+jwt` header.
        let header = json!({
            "typ": "dpop+jwt",
            "alg": "ES256",
            "jwk": {
                "kty": "EC",
                "crv": "P-256",
                "x": self.x,
                "y": self.y,
            }
        });
        let mut claims = Map::new();
        claims.insert("jti".into(), json!(jti));
        claims.insert("htm".into(), json!("POST"));
        claims.insert("htu".into(), json!(htu));
        claims.insert("iat".into(), json!(iat));
        if let Some(n) = nonce.filter(|s| !s.trim().is_empty()) {
            claims.insert("nonce".into(), json!(n));
        }
        let header_b64 = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&header).unwrap_or_default());
        let claims_b64 =
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&Value::Object(claims)).unwrap_or_default());
        let signing_input = format!("{header_b64}.{claims_b64}");

        let rng = SystemRandom::new();
        let pkcs8 = self.resolve_pkcs8_bytes()?;
        let kp = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &pkcs8, &rng)
            .map_err(|e| format!("DPoP EcdsaKeyPair init failed: {e}"))?;
        let sig = kp
            .sign(&rng, signing_input.as_bytes())
            .map_err(|e| format!("DPoP ES256 sign failed: {e}"))?;
        let sig_b64 = URL_SAFE_NO_PAD.encode(sig.as_ref());
        Ok(format!("{signing_input}.{sig_b64}"))
    }
}

/// Encrypted vault metadata stored inside `refresh_secret_enc` for `google-ai-plan` so the DPoP
/// private key and `refresh_token` share the exact same AES-256-GCM encryption envelope at rest!
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoogleAiPlanRefreshEnvelope {
    pub refresh_token: String,
    pub dpop_key: DpopDeviceKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dpop_nonce: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
}

// ============================================================================
// Unified OAuth 2.0 PKCE + Loopback Auto-Callback Session Registry
// ============================================================================

#[derive(Debug, Clone)]
pub struct PendingGoogleOAuthSession {
    pub provider_slug: String,
    pub client_id: String,
    pub client_secret: String,
    pub state: String,
    pub code_verifier: String,
    pub code_challenge: String,
    pub redirect_uri: String,
    pub callback_port: u16,
    pub authorize_url: String,
    pub oidc_nonce: Option<String>,
    pub dpop_key: Option<DpopDeviceKey>,
    pub created_at: Instant,
}

static PENDING_GOOGLE_OAUTH: LazyLock<Mutex<HashMap<String, PendingGoogleOAuthSession>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn is_google_oauth_provider_slug(slug: &str) -> bool {
    matches!(
        normalize_google_oauth_slug(slug),
        Some(ANTIGRAVITY_PROVIDER_SLUG | GOOGLE_AI_PLAN_PROVIDER_SLUG)
    )
}

pub fn normalize_google_oauth_slug(slug: &str) -> Option<&'static str> {
    match slug.trim().to_ascii_lowercase().as_str() {
        "antigravity-oauth" | "antigravity" | "agy" | "agy-oauth" => {
            Some(ANTIGRAVITY_PROVIDER_SLUG)
        }
        "google-ai-plan" | "opencode-gemini-oauth" | "google-ai-ultra" | "gemini-oauth" => {
            Some(GOOGLE_AI_PLAN_PROVIDER_SLUG)
        }
        _ => None,
    }
}

/// Builds the PKCE authorization challenge & URL for `antigravity-oauth` or `google-ai-plan`
/// without binding a socket (used both by unit tests and by `start_google_oauth_flow`).
pub fn build_google_oauth_session_for_redirect(
    canonical_slug: &str,
    client_id: &str,
    client_secret: &str,
    redirect_uri: &str,
    callback_port: u16,
    force_consent: bool,
) -> Result<PendingGoogleOAuthSession, String> {
    let code_verifier = random_b64url(32);
    let code_challenge = sha256_b64url(&code_verifier);
    let state = random_b64url(24);

    match canonical_slug {
        ANTIGRAVITY_PROVIDER_SLUG => {
            let scope = ANTIGRAVITY_SCOPES.join(" ");
            let authorize_url = format!(
                "{GOOGLE_OAUTH_AUTHORIZE_URL}?client_id={}&response_type=code&redirect_uri={}&scope={}&code_challenge={}&code_challenge_method=S256&state={}&access_type=offline&prompt=consent",
                urlencoding::encode(client_id),
                urlencoding::encode(redirect_uri),
                urlencoding::encode(&scope),
                urlencoding::encode(&code_challenge),
                urlencoding::encode(&state),
            );
            Ok(PendingGoogleOAuthSession {
                provider_slug: ANTIGRAVITY_PROVIDER_SLUG.into(),
                client_id: client_id.to_string(),
                client_secret: client_secret.to_string(),
                state,
                code_verifier,
                code_challenge,
                redirect_uri: redirect_uri.to_string(),
                callback_port,
                authorize_url,
                oidc_nonce: None,
                dpop_key: None,
                created_at: Instant::now(),
            })
        }
        GOOGLE_AI_PLAN_PROVIDER_SLUG => {
            let nonce = random_b64url(24);
            let dpop_key = DpopDeviceKey::generate()?;
            let scope = format!("openid email profile {GOOGLE_AI_PLAN_QUOTA_SCOPE}");
            let prompt_q = if force_consent { "&prompt=consent" } else { "" };
            let authorize_url = format!(
                "{GOOGLE_OAUTH_AUTHORIZE_URL}?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&code_challenge={}&code_challenge_method=S256&state={}&nonce={}{prompt_q}",
                urlencoding::encode(client_id),
                urlencoding::encode(redirect_uri),
                urlencoding::encode(&scope),
                urlencoding::encode(&code_challenge),
                urlencoding::encode(&state),
                urlencoding::encode(&nonce),
            );
            Ok(PendingGoogleOAuthSession {
                provider_slug: GOOGLE_AI_PLAN_PROVIDER_SLUG.into(),
                client_id: client_id.to_string(),
                client_secret: client_secret.to_string(),
                state,
                code_verifier,
                code_challenge,
                redirect_uri: redirect_uri.to_string(),
                callback_port,
                authorize_url,
                oidc_nonce: Some(nonce),
                dpop_key: Some(dpop_key),
                created_at: Instant::now(),
            })
        }
        other => Err(format!("Unsupported Google OAuth provider slug '{other}'")),
    }
}

/// Starts a Google OAuth 2.0 PKCE login session, binding a local `127.0.0.1` loopback listener so
/// desktop browser sign-in completes 100% automatically (while still supporting pasted callback URLs
/// for remote headless Linux deployments!).
pub async fn start_google_oauth_flow(
    raw_slug: &str,
    explicit_client_id: Option<&str>,
    explicit_client_secret: Option<&str>,
    store: Arc<StudioStore>,
    event_bus: Arc<RuntimeEventBus>,
) -> Result<Value, String> {
    let canonical = normalize_google_oauth_slug(raw_slug)
        .ok_or_else(|| format!("Unknown Google OAuth provider '{raw_slug}'"))?;

    if let (Some(cid), Some(csec)) = (
        explicit_client_id.map(str::trim).filter(|s| !s.is_empty()),
        explicit_client_secret
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    ) {
        save_local_google_oauth_client_pair(canonical, cid, csec)?;
    }

    let (client_id, client_secret) = resolve_google_oauth_client_pair(canonical)?;

    let (listener, redirect_path) = if canonical == ANTIGRAVITY_PROVIDER_SLUG {
        let bound = match TcpListener::bind(("127.0.0.1", ANTIGRAVITY_DEFAULT_PORT)).await {
            Ok(l) => l,
            Err(_) => TcpListener::bind(("127.0.0.1", 0))
                .await
                .map_err(|e| format!("Failed binding local OAuth loopback socket: {e}"))?,
        };
        (bound, ANTIGRAVITY_REDIRECT_PATH)
    } else {
        let bound = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| format!("Failed binding local OAuth loopback socket: {e}"))?;
        (bound, GOOGLE_AI_PLAN_REDIRECT_PATH)
    };

    let port = listener
        .local_addr()
        .map_err(|e| format!("Loopback local_addr failed: {e}"))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}{redirect_path}");

    let session = build_google_oauth_session_for_redirect(
        canonical,
        &client_id,
        &client_secret,
        &redirect_uri,
        port,
        true,
    )?;

    if let Ok(mut guard) = PENDING_GOOGLE_OAUTH.lock() {
        guard.retain(|_, s| s.created_at.elapsed() < Duration::from_secs(900));
        guard.insert(canonical.to_string(), session.clone());
    }

    let expected_state = session.state.clone();
    let slug_owned = canonical.to_string();
    let path_owned = redirect_path.to_string();

    tokio::spawn(async move {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(360);
        loop {
            let accept_res = tokio::time::timeout_at(deadline, listener.accept()).await;
            let Ok(Ok((mut socket, _))) = accept_res else {
                break;
            };
            let mut buf = vec![0u8; 8192];
            let Ok(Ok(n)) =
                tokio::time::timeout(Duration::from_secs(5), socket.read(&mut buf)).await
            else {
                continue;
            };
            if n == 0 {
                continue;
            }
            let req_txt = String::from_utf8_lossy(&buf[..n]);
            let first_line = req_txt.lines().next().unwrap_or("");
            let Some(req_target) = first_line.split_whitespace().nth(1) else {
                continue;
            };
            if !req_target.starts_with(&path_owned) {
                let _ = socket
                    .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nNot Found")
                    .await;
                continue;
            }
            let full_cb = format!("http://127.0.0.1:{port}{req_target}");
            let parsed_url = match url::Url::parse(&full_cb) {
                Ok(u) => u,
                Err(_) => continue,
            };
            let mut code: Option<String> = None;
            let mut state: Option<String> = None;
            let mut oauth_err: Option<String> = None;
            for (k, v) in parsed_url.query_pairs() {
                match k.as_ref() {
                    "code" if !v.trim().is_empty() => code = Some(v.into_owned()),
                    "state" if !v.trim().is_empty() => state = Some(v.into_owned()),
                    "error" if !v.trim().is_empty() => oauth_err = Some(v.into_owned()),
                    _ => {}
                }
            }
            if state.as_deref() != Some(expected_state.as_str()) {
                let _ = socket
                    .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 19\r\nConnection: close\r\n\r\nInvalid OAuth state")
                    .await;
                continue;
            }
            if let Some(err_code) = oauth_err {
                let html = render_oauth_callback_html(false, &slug_owned, &format!("Google 授权已取消或失败 ({err_code})"));
                let resp = format!(
                    "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    html.len(),
                    html
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                break;
            }
            let Some(auth_code) = code else {
                continue;
            };

            match complete_google_oauth_code(&slug_owned, &auth_code, Some(&expected_state), &store)
                .await
            {
                Ok(done) => {
                    let acct = done
                        .get("account_label")
                        .and_then(Value::as_str)
                        .unwrap_or("Google Account");
                    let html = render_oauth_callback_html(
                        true,
                        &slug_owned,
                        &format!("已连接账号 {acct}，OmniRattle Studio 已自动同步，您现在可以关闭此页面。"),
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        html.len(),
                        html
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                    event_bus.emit(StudioSseEvent::ModelOAuthCompleted {
                        provider_slug: slug_owned.clone(),
                        display_name: done
                            .get("display_name")
                            .and_then(Value::as_str)
                            .unwrap_or(&slug_owned)
                            .to_string(),
                        account_label: Some(acct.to_string()),
                    });
                }
                Err(err_msg) => {
                    let html = render_oauth_callback_html(false, &slug_owned, &err_msg);
                    let resp = format!(
                        "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        html.len(),
                        html
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                }
            }
            break;
        }
    });

    let notice = if canonical == GOOGLE_AI_PLAN_PROVIDER_SLUG {
        Some("使用 Google AI Ultra 订阅针对第三方编码 Agent 提供的独立月度配额（不占用 Antigravity 与 Gemini 网页版配额）。")
    } else {
        Some("使用 Google Antigravity Cloud Code 协议直连，支持实时拉取各模型剩余配额百分比与 Gemini 4 Neon / Carbon / Hydrogen 全系推理。")
    };

    Ok(json!({
        "ok": true,
        "provider_slug": canonical,
        "authorize_url": session.authorize_url,
        "redirect_uri": session.redirect_uri,
        "callback_port": session.callback_port,
        "state": session.state,
        "code_challenge": session.code_challenge,
        "auto_loopback": true,
        "notice": notice,
    }))
}

fn render_oauth_callback_html(ok: bool, slug: &str, detail: &str) -> String {
    let title = if ok {
        "OmniRattle Studio · Google OAuth 授权成功"
    } else {
        "OmniRattle Studio · Google OAuth 授权未完成"
    };
    let badge_color = if ok { "#10b981" } else { "#ef4444" };
    let escaped = detail
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><title>{title}</title>
<style>body{{font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif;background:#0b0d10;color:#f3f4f6;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0}}
.card{{max-width:460px;padding:28px 30px;border-radius:14px;background:#141820;border:1px solid #262c38;box-shadow:0 18px 40px rgba(0,0,0,.45)}}
.dot{{display:inline-block;width:10px;height:10px;border-radius:999px;background:{badge_color};margin-right:8px}}
h2{{margin:0 0 10px;font-size:18px;display:flex;align-items:center}}p{{margin:0;color:#9ca3af;font-size:13.5px;line-height:1.6}}code{{color:#e5e7eb;background:#1f2430;padding:2px 6px;border-radius:5px}}</style>
</head><body><div class="card"><h2><span class="dot"></span>{title}</h2><p style="margin-bottom:8px">渠道：<code>{slug}</code></p><p>{escaped}</p></div></body></html>"#
    )
}

/// Completes a Google OAuth 2.0 PKCE flow from either the automatic loopback listener or a pasted
/// callback URL / authorization code (`http://127.0.0.1:<port>/oauth-callback?code=...&state=...`).
pub async fn complete_google_oauth_from_input(
    raw_slug: &str,
    callback_url_or_code: &str,
    store: &Arc<StudioStore>,
) -> Result<Value, String> {
    let canonical = normalize_google_oauth_slug(raw_slug)
        .ok_or_else(|| format!("Unknown Google OAuth provider '{raw_slug}'"))?;
    let (code, pasted_state) =
        crate::vault::OAuthPkceChallenge::parse_pasted_callback_or_code(callback_url_or_code)?;
    complete_google_oauth_code(canonical, &code, pasted_state.as_deref(), store).await
}

async fn complete_google_oauth_code(
    canonical_slug: &str,
    code: &str,
    state_opt: Option<&str>,
    store: &Arc<StudioStore>,
) -> Result<Value, String> {
    let session = {
        let mut guard = PENDING_GOOGLE_OAUTH
            .lock()
            .map_err(|_| "OAuth state lock poisoned".to_string())?;
        let Some(existing) = guard.get(canonical_slug).cloned() else {
            return Err("未找到待完成的 Google OAuth 会话，请先点击「授权登录」发起授权。".into());
        };
        if let Some(st) = state_opt
            && st != existing.state
        {
            return Err("OAuth state 校验不匹配，请重新点击「授权登录」。".into());
        }
        guard.remove(canonical_slug);
        existing
    };

    match canonical_slug {
        ANTIGRAVITY_PROVIDER_SLUG => complete_antigravity_exchange(&session, code, store).await,
        GOOGLE_AI_PLAN_PROVIDER_SLUG => {
            complete_google_ai_plan_exchange(&session, code, store).await
        }
        other => Err(format!("Unsupported Google OAuth provider '{other}'")),
    }
}

// ============================================================================
// Channel 1 OAuth Exchange, Refresh & Model/Quota Discovery (`antigravity-oauth`)
// ============================================================================

async fn complete_antigravity_exchange(
    session: &PendingGoogleOAuthSession,
    code: &str,
    store: &Arc<StudioStore>,
) -> Result<Value, String> {
    let client = shared_oauth_http_client();
    let client_id = &session.client_id;
    let client_secret = &session.client_secret;

    let resp = client
        .post(GOOGLE_OAUTH_TOKEN_URL)
        .header(reqwest::header::USER_AGENT, ANTIGRAVITY_OAUTH_TOKEN_UA)
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", client_id.as_str()),
            ("client_secret", client_secret.as_str()),
            ("code", code.trim()),
            ("redirect_uri", session.redirect_uri.as_str()),
            ("code_verifier", session.code_verifier.as_str()),
        ])
        .send()
        .await
        .map_err(|e| format!("Antigravity OAuth token HTTP error: {e}"))?;

    let status = resp.status();
    let payload: Value = resp
        .json()
        .await
        .map_err(|e| format!("Antigravity OAuth token invalid JSON (HTTP {status}): {e}"))?;
    if !status.is_success() {
        let msg = payload
            .get("error_description")
            .or_else(|| payload.get("error"))
            .and_then(Value::as_str)
            .unwrap_or("token exchange rejected");
        return Err(format!("Antigravity OAuth HTTP {status}: {msg}"));
    }

    let access_token = payload
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Antigravity OAuth response missing `access_token`".to_string())?
        .to_string();
    let refresh_token = payload
        .get("refresh_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "Google 未返回 refresh_token，请在 https://myaccount.google.com/permissions 移除旧授权后重试。".to_string()
        })?
        .to_string();
    let expires_in = payload
        .get("expires_in")
        .and_then(Value::as_i64)
        .unwrap_or(3600);
    let expires_at_unix = now_unix_secs() + expires_in;

    let email = fetch_google_userinfo_email(&access_token).await.ok();
    let project_id = discover_antigravity_project_id(&access_token, ANTIGRAVITY_DEFAULT_ENDPOINT)
        .await
        .ok()
        .flatten();

    let account_meta = encode_antigravity_account_meta(email.as_deref(), project_id.as_deref());

    // Discover live models & default model ID right on login!
    let (discovered_models, default_model, quota_map) =
        match fetch_antigravity_catalog_with_quotas(
            ANTIGRAVITY_DEFAULT_ENDPOINT,
            &access_token,
            project_id.as_deref(),
        )
        .await
        {
            Ok((cat, def_id, qmap)) => {
                let chosen_def = def_id
                    .filter(|d| cat.models.iter().any(|m| m == d))
                    .or_else(|| {
                        cat.models
                            .iter()
                            .find(|m| *m == ANTIGRAVITY_DEFAULT_MODEL)
                            .cloned()
                    })
                    .or_else(|| cat.models.first().cloned())
                    .unwrap_or_else(|| ANTIGRAVITY_DEFAULT_MODEL.to_string());
                (cat.models, chosen_def, qmap)
            }
            Err(_) => (
                ANTIGRAVITY_RECOMMENDED_MODELS
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
                ANTIGRAVITY_DEFAULT_MODEL.to_string(),
                BTreeMap::new(),
            ),
        };

    let extra_opts = json!({
        "incremental_mode": false,
        "wire_protocol": "google_code_assist",
        "session_cache_affinity": true,
        "model_quotas": quota_map,
    });
    let extra_opts_str = serde_json::to_string(&extra_opts).unwrap_or_else(|_| "{}".into());

    store.upsert_provider_credential_with_options(
        ANTIGRAVITY_PROVIDER_SLUG,
        ANTIGRAVITY_DISPLAY_NAME,
        ANTIGRAVITY_AUTH_KIND,
        ANTIGRAVITY_DEFAULT_ENDPOINT,
        &default_model,
        &access_token,
        Some(&refresh_token),
        Some(&account_meta),
        Some(expires_at_unix),
        Some(&extra_opts_str),
    )?;
    if !discovered_models.is_empty() {
        let _ = store.save_discovered_models(ANTIGRAVITY_PROVIDER_SLUG, &discovered_models);
    }

    Ok(json!({
        "ok": true,
        "provider_slug": ANTIGRAVITY_PROVIDER_SLUG,
        "display_name": ANTIGRAVITY_DISPLAY_NAME,
        "account_label": email.unwrap_or_else(|| "Antigravity OAuth".into()),
        "project_id": project_id,
        "default_model": default_model,
        "discovered_count": discovered_models.len(),
        "has_refresh_token": true,
    }))
}

fn encode_antigravity_account_meta(email: Option<&str>, project_id: Option<&str>) -> String {
    match (
        email.map(str::trim).filter(|s| !s.is_empty()),
        project_id.map(str::trim).filter(|s| !s.is_empty()),
    ) {
        (Some(e), Some(p)) => format!("{e}|{p}"),
        (Some(e), None) => e.to_string(),
        (None, Some(p)) => format!("|{p}"),
        (None, None) => String::new(),
    }
}

pub fn decode_antigravity_account_meta(raw: Option<&str>) -> (Option<String>, Option<String>) {
    let Some(txt) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return (None, None);
    };
    if let Some((e, p)) = txt.split_once('|') {
        let email = (!e.trim().is_empty()).then(|| e.trim().to_string());
        let proj = (!p.trim().is_empty()).then(|| p.trim().to_string());
        (email, proj)
    } else if txt.contains('@') {
        (Some(txt.to_string()), None)
    } else {
        (None, Some(txt.to_string()))
    }
}

async fn fetch_google_userinfo_email(access_token: &str) -> Result<String, String> {
    let resp = shared_oauth_http_client()
        .get(GOOGLE_USERINFO_V1_URL)
        .bearer_auth(access_token)
        .send()
        .await
        .map_err(|e| format!("Google userinfo fetch failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Google userinfo HTTP {}", resp.status()));
    }
    let val: Value = resp
        .json()
        .await
        .map_err(|e| format!("Google userinfo JSON error: {e}"))?;
    val.get("email")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| "Google userinfo missing email".into())
}

pub async fn discover_antigravity_project_id(
    access_token: &str,
    preferred_endpoint: &str,
) -> Result<Option<String>, String> {
    let clean_pref = preferred_endpoint.trim().trim_end_matches('/');
    let mut endpoints = Vec::new();
    if !clean_pref.is_empty() {
        endpoints.push(clean_pref.to_string());
    }
    for fallback in [ANTIGRAVITY_DEFAULT_ENDPOINT, ANTIGRAVITY_ALT_ENDPOINT] {
        if !endpoints.iter().any(|e| e == fallback) {
            endpoints.push(fallback.to_string());
        }
    }

    let body = json!({
        "metadata": {
            "ideType": "ANTIGRAVITY",
            "platform": "PLATFORM_UNSPECIFIED",
            "pluginType": "GEMINI"
        }
    });

    for base in endpoints {
        let url = format!("{base}/v1internal:loadCodeAssist");
        let Ok(resp) = shared_oauth_http_client()
            .post(&url)
            .bearer_auth(access_token)
            .header(reqwest::header::USER_AGENT, antigravity_user_agent())
            .header("x-goog-api-client", ANTIGRAVITY_API_CLIENT_HEADER)
            .header("client-metadata", ANTIGRAVITY_CLIENT_METADATA_HEADER)
            .json(&body)
            .send()
            .await
        else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(val) = resp.json::<Value>().await else {
            continue;
        };
        if let Some(proj) = extract_cloudaicompanion_project(&val) {
            return Ok(Some(proj));
        }
    }
    Ok(None)
}

fn extract_cloudaicompanion_project(val: &Value) -> Option<String> {
    match val.get("cloudaicompanionProject")? {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Object(map) => map
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AntigravityModelQuotaInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remaining_pct: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reset_time: Option<String>,
    pub available: bool,
}

/// Calls `POST {endpoint}/v1internal:fetchAvailableModels` using `antigravity/hub/<ver>` User-Agent
/// to retrieve the live Gemini 4 / 3.1 catalog AND per-model remaining quota percentages!
pub async fn fetch_antigravity_catalog_with_quotas(
    base_url: &str,
    access_token: &str,
    project_id: Option<&str>,
) -> Result<
    (
        DiscoveredModelCatalog,
        Option<String>,
        BTreeMap<String, AntigravityModelQuotaInfo>,
    ),
    String,
> {
    let endpoint = normalize_code_assist_base_url(base_url, ANTIGRAVITY_DEFAULT_ENDPOINT);
    let url = format!("{endpoint}/v1internal:fetchAvailableModels");
    let body = match project_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(pid) => json!({ "project": pid }),
        None => json!({}),
    };

    let resp = shared_oauth_http_client()
        .post(&url)
        .bearer_auth(access_token.trim())
        .header(reqwest::header::USER_AGENT, antigravity_user_agent())
        .header("x-goog-api-client", ANTIGRAVITY_API_CLIENT_HEADER)
        .header("client-metadata", ANTIGRAVITY_CLIENT_METADATA_HEADER)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Antigravity fetchAvailableModels HTTP error: {e}"))?;

    let status = resp.status();
    if !status.is_success() {
        let txt = resp.text().await.unwrap_or_default();
        let excerpt: String = txt.chars().take(220).collect();
        return Err(format!(
            "Antigravity fetchAvailableModels HTTP {status}: {excerpt}"
        ));
    }

    let val: Value = resp
        .json()
        .await
        .map_err(|e| format!("Antigravity fetchAvailableModels JSON decode error: {e}"))?;

    parse_antigravity_available_models_payload(&val)
}

pub fn parse_antigravity_available_models_payload(
    val: &Value,
) -> Result<
    (
        DiscoveredModelCatalog,
        Option<String>,
        BTreeMap<String, AntigravityModelQuotaInfo>,
    ),
    String,
> {
    let default_model_id = val
        .get("defaultAgentModelId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let Some(models_obj) = val.get("models").and_then(Value::as_object) else {
        return Err("fetchAvailableModels response missing `models` object".into());
    };

    let mut quota_map: BTreeMap<String, AntigravityModelQuotaInfo> = BTreeMap::new();
    let mut entries: Vec<(String, bool, bool)> = Vec::new(); // (id, recommended, is_gemini4)

    for (raw_id, info) in models_obj {
        let id = raw_id.trim();
        if id.is_empty()
            || id.starts_with("chat_")
            || id.starts_with("tab_")
            || id == "gemini-2.5-pro"
            || id == "gemini-2.5-flash-thinking"
        {
            continue;
        }
        let quota_obj = info.get("quotaInfo");
        let rem_frac = quota_obj
            .and_then(|q| q.get("remainingFraction"))
            .and_then(Value::as_f64);
        let reset_time = quota_obj
            .and_then(|q| q.get("resetTime"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let available = match rem_frac {
            Some(f) => f > 0.0,
            None => quota_obj.is_some() || info.get("recommended").and_then(Value::as_bool) == Some(true),
        };
        let remaining_pct = rem_frac.map(|f| (f.clamp(0.0, 1.0) * 100.0).round() as u8);
        let display_name = info
            .get("displayName")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let recommended = info
            .get("recommended")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        quota_map.insert(
            id.to_string(),
            AntigravityModelQuotaInfo {
                display_name,
                remaining_pct,
                reset_time,
                available,
            },
        );
        entries.push((id.to_string(), recommended, id.starts_with("gemini-4-")));
    }

    // Sort: recommended & Gemini 4 models first, matching ANTIGRAVITY_RECOMMENDED_MODELS priority order
    entries.sort_by(|a, b| {
        let rank_a = ANTIGRAVITY_RECOMMENDED_MODELS
            .iter()
            .position(|m| m.eq_ignore_ascii_case(&a.0))
            .unwrap_or(999);
        let rank_b = ANTIGRAVITY_RECOMMENDED_MODELS
            .iter()
            .position(|m| m.eq_ignore_ascii_case(&b.0))
            .unwrap_or(999);
        rank_a
            .cmp(&rank_b)
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.0.cmp(&b.0))
    });

    let models: Vec<String> = entries.into_iter().map(|(id, _, _)| id).collect();
    let quota_preview: Vec<String> = models
        .iter()
        .take(4)
        .filter_map(|m| {
            let q = quota_map.get(m)?;
            q.remaining_pct.map(|pct| format!("{m}: {pct}%"))
        })
        .collect();
    let note = if quota_preview.is_empty() {
        format!("已从 Antigravity Cloud Code 实时同步 {} 个模型", models.len())
    } else {
        format!(
            "已同步 {} 个 AGY 模型（剩余配额 {}）",
            models.len(),
            quota_preview.join(" · ")
        )
    };

    Ok((
        DiscoveredModelCatalog {
            models,
            source: "antigravity_cloud_code".into(),
            note: Some(note),
        },
        default_model_id,
        quota_map,
    ))
}

fn normalize_code_assist_base_url(raw: &str, default_url: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty()
        || (!trimmed.starts_with("https://") && !trimmed.starts_with("http://"))
    {
        return default_url.to_string();
    }
    trimmed.to_string()
}

// ============================================================================
// Channel 2 OAuth + DPoP Exchange & Refresh (`google-ai-plan`)
// ============================================================================

#[derive(Debug)]
struct DpopTokenResult {
    status: u16,
    tokens: Option<Value>,
    error_code: Option<String>,
    error_detail: Option<String>,
    dpop_nonce: Option<String>,
    server_time_unix: Option<i64>,
}

async fn post_google_ai_plan_token_with_dpop(
    client_id: &str,
    client_secret: &str,
    form_pairs: &[(&str, &str)],
    dpop_key: &DpopDeviceKey,
    jti: &str,
    nonce: Option<&str>,
    iat_override: Option<i64>,
) -> Result<DpopTokenResult, String> {
    let iat = iat_override.unwrap_or_else(now_unix_secs);
    let dpop_proof = dpop_key.sign_proof(GOOGLE_OAUTH_TOKEN_URL, jti, iat, nonce)?;

    let mut full_form: Vec<(&str, &str)> = Vec::with_capacity(form_pairs.len() + 2);
    full_form.extend_from_slice(form_pairs);
    full_form.push(("client_id", client_id));
    full_form.push(("client_secret", client_secret));

    let resp = shared_oauth_http_client()
        .post(GOOGLE_OAUTH_TOKEN_URL)
        .header("DPoP", dpop_proof)
        .form(&full_form)
        .send()
        .await
        .map_err(|e| format!("无法连接 Google OAuth 令牌端点: {e}"))?;

    let status = resp.status().as_u16();
    let dpop_nonce = resp
        .headers()
        .get("dpop-nonce")
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);
    let server_time_unix = resp
        .headers()
        .get(reqwest::header::DATE)
        .and_then(|v| v.to_str().ok())
        .and_then(|d| chrono::DateTime::parse_from_rfc2822(d).ok())
        .map(|dt| dt.timestamp());

    let body_txt = resp.text().await.unwrap_or_default();
    let parsed_json: Option<Value> = serde_json::from_str(&body_txt).ok();

    let error_code = parsed_json
        .as_ref()
        .and_then(|v| v.get("error"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let error_detail = parsed_json
        .as_ref()
        .and_then(|v| {
            v.get("error_description")
                .and_then(Value::as_str)
                .or_else(|| {
                    v.get("error")
                        .and_then(|e| e.get("message"))
                        .and_then(Value::as_str)
                })
        })
        .map(ToOwned::to_owned);

    Ok(DpopTokenResult {
        status,
        tokens: (status == 200).then_some(parsed_json).flatten(),
        error_code,
        error_detail,
        dpop_nonce,
        server_time_unix,
    })
}

fn decode_jwt_claims_unverified(jwt: &str) -> Option<Value> {
    let payload_part = jwt.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD
        .decode(payload_part)
        .or_else(|_| {
            let mut padded = payload_part.replace('-', "+").replace('_', "/");
            while padded.len() % 4 != 0 {
                padded.push('=');
            }
            STANDARD.decode(&padded)
        })
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

async fn complete_google_ai_plan_exchange(
    session: &PendingGoogleOAuthSession,
    code: &str,
    store: &Arc<StudioStore>,
) -> Result<Value, String> {
    let dpop_key = session
        .dpop_key
        .as_ref()
        .ok_or_else(|| "Google AI Plan session missing DPoP device key".to_string())?;
    let trimmed_code = code.trim();
    // Single-use authorization_code proof uses `jti = sha256_b64url(code)` per OpenCode `google-ai-plan.ts`.
    let code_jti = sha256_b64url(trimmed_code);

    let mut ex = post_google_ai_plan_token_with_dpop(
        &session.client_id,
        &session.client_secret,
        &[
            ("grant_type", "authorization_code"),
            ("code", trimmed_code),
            ("code_verifier", session.code_verifier.as_str()),
            ("redirect_uri", session.redirect_uri.as_str()),
        ],
        dpop_key,
        &code_jti,
        None,
        None,
    )
    .await?;

    // Handle `use_dpop_nonce` or `invalid_dpop_proof` clock skew if challenged on initial code exchange
    if ex.tokens.is_none()
        && (ex.error_code.as_deref() == Some("use_dpop_nonce")
            || ex.error_code.as_deref() == Some("invalid_dpop_proof"))
    {
        ex = post_google_ai_plan_token_with_dpop(
            &session.client_id,
            &session.client_secret,
            &[
                ("grant_type", "authorization_code"),
                ("code", trimmed_code),
                ("code_verifier", session.code_verifier.as_str()),
                ("redirect_uri", session.redirect_uri.as_str()),
            ],
            dpop_key,
            &code_jti,
            ex.dpop_nonce.as_deref(),
            ex.server_time_unix,
        )
        .await?;
    }

    let Some(tokens) = ex.tokens else {
        let detail = ex
            .error_detail
            .or(ex.error_code)
            .unwrap_or_else(|| format!("HTTP {}", ex.status));
        return Err(format!("Google AI Plan 授权失败: {detail}"));
    };

    let access_token = tokens
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Google 未返回 access_token".to_string())?
        .to_string();
    let refresh_token = tokens
        .get("refresh_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "Google 未返回 refresh_token，请重新点击授权并在同意页勾选授予访问权限。".to_string()
        })?
        .to_string();
    let id_token = tokens
        .get("id_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Google 未返回 id_token，请重新登录。".to_string())?;
    let granted_scope = tokens.get("scope").and_then(Value::as_str).unwrap_or("");
    if !granted_scope
        .split_whitespace()
        .any(|s| s == GOOGLE_AI_PLAN_QUOTA_SCOPE)
    {
        return Err(
            "Google 未授予第三方独立配额权限 (generative-language.peruserquota)，请重新登录并勾选同意该权限。"
                .into(),
        );
    }

    let claims = decode_jwt_claims_unverified(id_token)
        .ok_or_else(|| "无法解析 Google id_token 身份声明".to_string())?;
    let iss = claims.get("iss").and_then(Value::as_str).unwrap_or("");
    let aud = claims.get("aud").and_then(Value::as_str).unwrap_or("");
    let exp = claims.get("exp").and_then(Value::as_i64).unwrap_or(0);
    let nonce_claim = claims.get("nonce").and_then(Value::as_str);
    let expected_client = &session.client_id;
    if !matches!(iss, "https://accounts.google.com" | "accounts.google.com")
        || aud != expected_client
        || (session.oidc_nonce.is_some() && nonce_claim != session.oidc_nonce.as_deref())
        || exp < now_unix_secs() - 60
    {
        return Err("Google id_token 身份校验未通过 (iss/aud/nonce/exp)，请重新发起登录。".into());
    }

    let email = claims
        .get("email")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let sub = claims
        .get("sub")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let expires_in = tokens
        .get("expires_in")
        .and_then(Value::as_i64)
        .unwrap_or(3600);

    let initial_env = GoogleAiPlanRefreshEnvelope {
        refresh_token,
        dpop_key: dpop_key.clone(),
        dpop_nonce: ex.dpop_nonce,
        email: email.clone(),
        sub,
    };

    // Google's partner guidance (`google-ai-plan.ts` line 336): refresh once immediately so any DPoP
    // proof / device-key issue surfaces now rather than an hour later.
    let (final_access, final_expires_at, final_env) =
        match refresh_google_ai_plan_envelope(&initial_env).await {
            Ok(tuple) => tuple,
            Err(_) => (access_token, now_unix_secs() + expires_in, initial_env),
        };

    let env_json = serde_json::to_string(&final_env)
        .map_err(|e| format!("Failed serializing DPoP refresh envelope: {e}"))?;
    let extra_opts = json!({
        "incremental_mode": false,
        "wire_protocol": "google_interactions_per_user_quota",
        "session_cache_affinity": true,
    });
    let extra_opts_str = serde_json::to_string(&extra_opts).unwrap_or_else(|_| "{}".into());

    let discovered_models: Vec<String> = GOOGLE_AI_PLAN_RECOMMENDED_MODELS
        .iter()
        .map(|s| (*s).to_string())
        .collect();

    store.upsert_provider_credential_with_options(
        GOOGLE_AI_PLAN_PROVIDER_SLUG,
        GOOGLE_AI_PLAN_DISPLAY_NAME,
        GOOGLE_AI_PLAN_AUTH_KIND,
        GOOGLE_AI_PLAN_DEFAULT_BASE_URL,
        GOOGLE_AI_PLAN_DEFAULT_MODEL,
        &final_access,
        Some(&env_json),
        email.as_deref(),
        Some(final_expires_at),
        Some(&extra_opts_str),
    )?;
    let _ = store.save_discovered_models(GOOGLE_AI_PLAN_PROVIDER_SLUG, &discovered_models);

    Ok(json!({
        "ok": true,
        "provider_slug": GOOGLE_AI_PLAN_PROVIDER_SLUG,
        "display_name": GOOGLE_AI_PLAN_DISPLAY_NAME,
        "account_label": email.unwrap_or_else(|| "Google AI Ultra Plan".into()),
        "default_model": GOOGLE_AI_PLAN_DEFAULT_MODEL,
        "discovered_count": discovered_models.len(),
        "has_refresh_token": true,
    }))
}

async fn refresh_google_ai_plan_envelope(
    env: &GoogleAiPlanRefreshEnvelope,
) -> Result<(String, i64, GoogleAiPlanRefreshEnvelope), String> {
    let (client_id, client_secret) = resolve_google_oauth_client_pair(GOOGLE_AI_PLAN_PROVIDER_SLUG)?;
    let mut nonce = env.dpop_nonce.clone();
    let mut iat_override: Option<i64> = None;

    let mut res = post_google_ai_plan_token_with_dpop(
        &client_id,
        &client_secret,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", env.refresh_token.as_str()),
        ],
        &env.dpop_key,
        &random_b64url(24),
        nonce.as_deref(),
        iat_override,
    )
    .await?;

    // Retry up to twice for `use_dpop_nonce` and `invalid_dpop_proof` (clock skew), in either order.
    for _ in 0..2 {
        if res.error_code.as_deref() == Some("use_dpop_nonce")
            && res.dpop_nonce.is_some()
            && res.dpop_nonce != nonce
        {
            nonce = res.dpop_nonce.clone();
        } else if res.error_code.as_deref() == Some("invalid_dpop_proof")
            && iat_override.is_none()
            && res.server_time_unix.is_some()
        {
            iat_override = res.server_time_unix;
        } else {
            break;
        }
        res = post_google_ai_plan_token_with_dpop(
            &client_id,
            &client_secret,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", env.refresh_token.as_str()),
            ],
            &env.dpop_key,
            &random_b64url(24),
            nonce.as_deref(),
            iat_override,
        )
        .await?;
    }

    if matches!(
        res.error_code.as_deref(),
        Some("invalid_grant" | "unauthorized_client")
    ) {
        return Err(
            "Google AI Plan 登录授权已过期或被撤销，请在「模型设置」中重新点击 Google 授权登录。"
                .into(),
        );
    }

    let Some(tokens) = res.tokens else {
        let detail = res
            .error_detail
            .or(res.error_code)
            .unwrap_or_else(|| format!("HTTP {}", res.status));
        return Err(format!("Google AI Plan DPoP 令牌刷新失败: {detail}"));
    };

    let access_token = tokens
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "DPoP refresh missing access_token".to_string())?
        .to_string();
    let next_refresh = tokens
        .get("refresh_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| env.refresh_token.clone());
    let expires_in = tokens
        .get("expires_in")
        .and_then(Value::as_i64)
        .unwrap_or(3600);
    let mut updated = env.clone();
    updated.refresh_token = next_refresh;
    updated.dpop_nonce = res.dpop_nonce.or(nonce);
    Ok((access_token, now_unix_secs() + expires_in, updated))
}

/// Best-effort revocation against `https://oauth2.googleapis.com/revoke` when user disconnects a Google OAuth channel.
pub async fn revoke_google_oauth_if_applicable(auth: &DecryptedProviderAuth) {
    let Some(raw_rt) = auth.refresh_token.as_deref().filter(|s| !s.is_empty()) else {
        return;
    };
    let token = if let Ok(env) = serde_json::from_str::<GoogleAiPlanRefreshEnvelope>(raw_rt) {
        env.refresh_token
    } else {
        raw_rt.to_string()
    };
    let _ = tokio::time::timeout(
        Duration::from_secs(4),
        shared_oauth_http_client()
            .post(GOOGLE_OAUTH_REVOKE_URL)
            .form(&[("token", token.as_str())])
            .send(),
    )
    .await;
}

// ============================================================================
// Live Model Catalog Entry Point for `/api/models/fetch-models`
// ============================================================================

pub async fn fetch_google_oauth_provider_models(
    store: Option<&Arc<StudioStore>>,
    provider_slug: &str,
    base_url: &str,
    access_secret: &str,
    account_id: Option<&str>,
) -> Result<DiscoveredModelCatalog, String> {
    if provider_slug.eq_ignore_ascii_case(GOOGLE_AI_PLAN_PROVIDER_SLUG) {
        let models: Vec<String> = GOOGLE_AI_PLAN_RECOMMENDED_MODELS
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        return Ok(DiscoveredModelCatalog {
            note: Some(format!(
                "已载入 Google AI Plan (OpenCode 独立额度) 官方允许列表 {} 个模型与思考档位",
                models.len()
            )),
            source: "google_ai_plan_allowlist".into(),
            models,
        });
    }

    // Antigravity Cloud Code `fetchAvailableModels` (auto-refreshing token first if store is available!)
    let mut token = access_secret.trim().to_string();
    let (_, mut project_id) = decode_antigravity_account_meta(account_id);

    if let Some(st) = store
        && let Ok(Some(saved)) = st.decrypt_provider_full(provider_slug)
    {
        let helper = GoogleCodeAssistTextProvider {
            store: st.clone(),
            auth: saved,
            event_bus: None,
        };
        if let Ok((fresh_tok, fresh_proj)) = helper.resolve_fresh_token_and_project(false).await {
            token = fresh_tok;
            if fresh_proj.is_some() {
                project_id = fresh_proj;
            }
        }
    }

    if token.is_empty() {
        return Err("请先完成 Google Antigravity OAuth 授权登录再拉取模型与配额列表。".into());
    }

    let (catalog, _, quota_map) =
        fetch_antigravity_catalog_with_quotas(base_url, &token, project_id.as_deref()).await?;

    // Persist updated per-model quota percentages into `extra_options_json` so UI renders live quota badges!
    if let Some(st) = store
        && let Ok(Some(saved)) = st.decrypt_provider_full(provider_slug)
    {
        let mut opts_val: Value =
            serde_json::from_str(&saved.extra_options_json).unwrap_or_else(|_| json!({}));
        if let Some(obj) = opts_val.as_object_mut() {
            obj.insert("model_quotas".into(), json!(quota_map));
        }
        if let Ok(s) = serde_json::to_string(&opts_val) {
            let _ = st.update_provider_options(provider_slug, &s, None, None);
        }
    }

    Ok(catalog)
}

// ============================================================================
// Shared Gemini Tool Schema Sanitizer (OpenAPI 3.0 Subset + Interactions 2020-12)
// ============================================================================

const GEMINI_ALLOWED_SCHEMA_KEYS: &[&str] = &[
    "type",
    "format",
    "title",
    "description",
    "nullable",
    "enum",
    "maxItems",
    "minItems",
    "properties",
    "required",
    "minProperties",
    "maxProperties",
    "minLength",
    "maxLength",
    "pattern",
    "example",
    "anyOf",
    "propertyOrdering",
    "default",
    "items",
    "minimum",
    "maximum",
];

const NUMERIC_SCHEMA_BOUND_KEYS: &[&str] = &[
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "minItems",
    "maxItems",
    "minLength",
    "maxLength",
    "minProperties",
    "maxProperties",
    "multipleOf",
];

/// Flattens `anyOf`/`oneOf`/`allOf` combiners and strips JSON Schema draft keywords unsupported by
/// Cloud Code Assist `v1internal` (including numeric bounds rejected by Claude-bridged routes).
pub fn sanitize_code_assist_tool_schema(schema: &Value) -> Value {
    let flattened = flatten_schema_combiners(schema);
    let cleaned = clean_gemini_openapi_schema(&flattened);
    strip_numeric_schema_bounds(&cleaned)
}

fn flatten_schema_combiners(schema: &Value) -> Value {
    match schema {
        Value::Object(map) => {
            for combiner in ["anyOf", "oneOf", "allOf"] {
                if let Some(Value::Array(branches)) = map.get(combiner) {
                    let chosen = branches
                        .iter()
                        .find(|b| b.get("type").and_then(Value::as_str) != Some("null"))
                        .or_else(|| branches.first());
                    if let Some(first) = chosen {
                        let mut flattened = match flatten_schema_combiners(first) {
                            Value::Object(branch_map) => branch_map,
                            other => return other,
                        };
                        for (k, v) in map {
                            if k == combiner {
                                continue;
                            }
                            flattened
                                .entry(k.clone())
                                .or_insert_with(|| flatten_schema_combiners(v));
                        }
                        return Value::Object(flattened);
                    }
                }
            }
            let mut out = Map::new();
            for (k, v) in map {
                out.insert(k.clone(), flatten_schema_combiners(v));
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(flatten_schema_combiners).collect()),
        other => other.clone(),
    }
}

fn clean_gemini_openapi_schema(schema: &Value) -> Value {
    let Value::Object(map) = schema else {
        return schema.clone();
    };
    let mut cleaned = Map::new();
    let mut nullable_from_type = false;

    for (key, value) in map {
        if key == "const" {
            cleaned.insert("enum".into(), Value::Array(vec![value.clone()]));
            continue;
        }
        if !GEMINI_ALLOWED_SCHEMA_KEYS.contains(&key.as_str()) {
            continue;
        }
        match key.as_str() {
            "type" => match value {
                Value::Array(types) => {
                    let mut non_null = Vec::new();
                    for item in types {
                        if item.as_str() == Some("null") {
                            nullable_from_type = true;
                        } else if let Some(t) = item.as_str() {
                            non_null.push(t.to_string());
                        }
                    }
                    if let Some(primary) = non_null.first() {
                        cleaned.insert("type".into(), Value::String(primary.clone()));
                    }
                }
                _ => {
                    cleaned.insert("type".into(), value.clone());
                }
            },
            "properties" => {
                if let Value::Object(props) = value {
                    let next_props = props
                        .iter()
                        .map(|(k, v)| (k.clone(), clean_gemini_openapi_schema(v)))
                        .collect();
                    cleaned.insert("properties".into(), Value::Object(next_props));
                }
            }
            "items" => match value {
                Value::Object(_) => {
                    cleaned.insert("items".into(), clean_gemini_openapi_schema(value));
                }
                Value::Array(items) => {
                    if let Some(first) = items.first() {
                        cleaned.insert("items".into(), clean_gemini_openapi_schema(first));
                    }
                }
                _ => {}
            },
            _ => {
                cleaned.insert(key.clone(), value.clone());
            }
        }
    }

    if nullable_from_type {
        cleaned.insert("nullable".into(), Value::Bool(true));
    }
    if let Some(Value::Array(req)) = cleaned.get("required").cloned() {
        let valid_props: Option<Vec<String>> = cleaned
            .get("properties")
            .and_then(Value::as_object)
            .map(|p| p.keys().cloned().collect());
        let filtered: Vec<Value> = req
            .into_iter()
            .filter(|item| {
                item.as_str()
                    .map(|name| {
                        valid_props
                            .as_ref()
                            .map(|p| p.iter().any(|k| k == name))
                            .unwrap_or(false)
                    })
                    .unwrap_or(false)
            })
            .collect();
        if filtered.is_empty() {
            cleaned.remove("required");
        } else {
            cleaned.insert("required".into(), Value::Array(filtered));
        }
    }
    Value::Object(cleaned)
}

fn strip_numeric_schema_bounds(schema: &Value) -> Value {
    match schema {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                if NUMERIC_SCHEMA_BOUND_KEYS.contains(&k.as_str()) {
                    continue;
                }
                out.insert(k.clone(), strip_numeric_schema_bounds(v));
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(strip_numeric_schema_bounds).collect()),
        other => other.clone(),
    }
}

/// Normalizes JSON Schema for Google Interactions (`/v1beta/interactions:createPerUserQuota`),
/// matching OpenCode's `gemini-json-schema.ts` (filtering dangling `required` keys and draft-04 bounds).
pub fn sanitize_interactions_tool_schema(schema: &Value) -> Value {
    match schema {
        Value::Array(arr) => Value::Array(arr.iter().map(sanitize_interactions_tool_schema).collect()),
        Value::Object(map) => {
            let props_obj = map.get("properties").and_then(Value::as_object);
            let mut out = Map::new();
            for (k, v) in map {
                if matches!(k.as_str(), "const" | "default" | "enum" | "examples") {
                    out.insert(k.clone(), v.clone());
                    continue;
                }
                if k == "$schema" {
                    continue;
                }
                if matches!(
                    k.as_str(),
                    "properties" | "patternProperties" | "$defs" | "definitions"
                ) && let Some(sub) = v.as_object()
                {
                    let mapped: Map<String, Value> = sub
                        .iter()
                        .map(|(sk, sv)| (sk.clone(), sanitize_interactions_tool_schema(sv)))
                        .collect();
                    out.insert(k.clone(), Value::Object(mapped));
                    continue;
                }
                if k == "required"
                    && let Some(props) = props_obj
                    && let Some(arr) = v.as_array()
                {
                    let filtered: Vec<Value> = arr
                        .iter()
                        .filter(|item| {
                            item.as_str()
                                .is_some_and(|name| props.contains_key(name))
                        })
                        .cloned()
                        .collect();
                    out.insert(k.clone(), Value::Array(filtered));
                    continue;
                }
                if k == "exclusiveMinimum" && v.is_boolean() {
                    if v.as_bool() == Some(true)
                        && let Some(min_v) = map.get("minimum")
                    {
                        out.insert(k.clone(), min_v.clone());
                    }
                    continue;
                }
                if k == "exclusiveMaximum" && v.is_boolean() {
                    if v.as_bool() == Some(true)
                        && let Some(max_v) = map.get("maximum")
                    {
                        out.insert(k.clone(), max_v.clone());
                    }
                    continue;
                }
                if k == "minimum" && map.get("exclusiveMinimum") == Some(&Value::Bool(true)) {
                    continue;
                }
                if k == "maximum" && map.get("exclusiveMaximum") == Some(&Value::Bool(true)) {
                    continue;
                }
                if k == "items" && v.is_array() {
                    out.insert("prefixItems".into(), sanitize_interactions_tool_schema(v));
                    continue;
                }
                out.insert(k.clone(), sanitize_interactions_tool_schema(v));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

fn read_attachment_base64(att: &laravel::ai::Attachment) -> Option<(String, String)> {
    let mime = att.media_type.trim().to_string();
    match &att.source {
        AttachmentSource::Base64 { data } if !data.is_empty() => Some((mime, data.clone())),
        AttachmentSource::Path { path } => {
            std::fs::read(path).ok().map(|b| (mime, STANDARD.encode(b)))
        }
        AttachmentSource::Url { url } if url.starts_with("data:") => {
            let (_, rest) = url.split_once(";base64,")?;
            Some((mime, rest.to_string()))
        }
        _ => None,
    }
}

// ============================================================================
// Runtime Provider 1: `GoogleCodeAssistTextProvider` (`antigravity-oauth`)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeAssistThinkingMode {
    Full,
    IncludeThoughtsOnly,
    Disabled,
}

impl CodeAssistThinkingMode {
    pub fn downgrade_for_error(self, error_body: &str) -> Option<Self> {
        let low = error_body.to_ascii_lowercase();
        let rejected = low.contains("thinking_config")
            || low.contains("thinkingconfig")
            || low.contains("include_thoughts")
            || low.contains("includethoughts")
            || low.contains("thinking_budget")
            || low.contains("thinkingbudget")
            || low.contains("thinking_level")
            || low.contains("thinkinglevel")
            || low.contains("thinking is not supported")
            || low.contains("thinking mode is not supported");
        if !rejected {
            return None;
        }
        let budget_or_level_only = (low.contains("thinking_budget")
            || low.contains("thinkingbudget")
            || low.contains("thinking_level")
            || low.contains("thinkinglevel"))
            && !low.contains("thinking_config")
            && !low.contains("thinkingconfig")
            && !low.contains("include_thoughts")
            && !low.contains("includethoughts")
            && !low.contains("thinking is not supported");
        match self {
            Self::Full if budget_or_level_only => Some(Self::IncludeThoughtsOnly),
            Self::Full | Self::IncludeThoughtsOnly => Some(Self::Disabled),
            Self::Disabled => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolHistoryEncoding {
    NativeSigned,
    DowngradeUnsignedToText,
}

/// Remaps broken upstream Cloud Code aliases (e.g. `gemini-3.1-pro-high` -> `gemini-pro-agent`).
pub fn effective_antigravity_model(raw_model: &str) -> String {
    let trimmed = raw_model
        .trim()
        .trim_start_matches("antigravity:")
        .trim_start_matches("models/");
    if trimmed.is_empty() || trimmed == "default" {
        return ANTIGRAVITY_DEFAULT_MODEL.to_string();
    }
    if trimmed.eq_ignore_ascii_case("gemini-3.1-pro-high") {
        return "gemini-pro-agent".to_string();
    }
    trimmed.to_string()
}

pub fn build_code_assist_thinking_config(
    model: &str,
    effort: ReasoningEffort,
    mode: CodeAssistThinkingMode,
) -> Option<Value> {
    if mode == CodeAssistThinkingMode::Disabled {
        return None;
    }
    let lower = model.trim().to_ascii_lowercase();
    if lower.contains("embedding")
        || lower.contains("-image")
        || lower.contains("-tts")
        || lower.starts_with("gemini-1.")
        || lower.starts_with("gemini-2.0")
    {
        return None;
    }
    if mode == CodeAssistThinkingMode::IncludeThoughtsOnly || !lower.starts_with("gemini-") {
        return Some(json!({ "includeThoughts": true }));
    }
    // Check explicit tier suffix (`-minimal`, `-low`, `-medium`, `-high`; note `-xhigh` uses dynamic budget `-1`!).
    let explicit_level = if lower.ends_with("-minimal") {
        Some("MINIMAL")
    } else if lower.ends_with("-low") {
        Some("LOW")
    } else if lower.ends_with("-medium") {
        Some("MEDIUM")
    } else if lower.ends_with("-high") {
        Some("HIGH")
    } else {
        None
    };

    if let Some(lvl) = explicit_level {
        Some(json!({
            "includeThoughts": true,
            "thinkingLevel": lvl,
        }))
    } else {
        let budget = match effort {
            ReasoningEffort::Low => 4096,
            _ => -1, // Dynamic full thinking budget (also required for `-xhigh` and `gemini-3-flash`)
        };
        Some(json!({
            "includeThoughts": true,
            "thinkingBudget": budget,
        }))
    }
}

#[derive(Clone)]
pub struct GoogleCodeAssistTextProvider {
    pub store: Arc<StudioStore>,
    pub auth: DecryptedProviderAuth,
    pub event_bus: Option<Arc<RuntimeEventBus>>,
}

impl GoogleCodeAssistTextProvider {
    fn endpoint(&self) -> String {
        normalize_code_assist_base_url(&self.auth.base_url, ANTIGRAVITY_DEFAULT_ENDPOINT)
    }

    async fn resolve_fresh_token_and_project(
        &self,
        force_refresh: bool,
    ) -> Result<(String, Option<String>), String> {
        let lock = refresh_lock_for(&self.auth.provider_slug);
        let _guard = lock.lock().await;

        let latest = self
            .store
            .decrypt_provider_full(&self.auth.provider_slug)
            .ok()
            .flatten()
            .unwrap_or_else(|| self.auth.clone());

        let (mut email, mut project_id) =
            decode_antigravity_account_meta(latest.account_id.as_deref());
        let now = now_unix_secs();
        let expired = latest
            .token_expires_at
            .is_some_and(|exp| exp > 0 && exp <= now + 90);

        if (force_refresh || expired || latest.access_secret.trim().is_empty())
            && let Some(rt) = latest.refresh_token.as_deref().filter(|s| !s.is_empty())
        {
            let is_legacy_gemini_cli = latest.auth_kind == "gemini_cli_oauth";
            let lookup_slug = if is_legacy_gemini_cli {
                "gemini-cli-oauth"
            } else {
                ANTIGRAVITY_PROVIDER_SLUG
            };
            let (cid, csec) = resolve_google_oauth_client_pair(lookup_slug)?;
            let ua = (!is_legacy_gemini_cli).then_some(ANTIGRAVITY_OAUTH_TOKEN_UA);

            let mut req = shared_oauth_http_client()
                .post(GOOGLE_OAUTH_TOKEN_URL)
                .form(&[
                    ("grant_type", "refresh_token"),
                    ("client_id", cid.as_str()),
                    ("client_secret", csec.as_str()),
                    ("refresh_token", rt),
                ]);
            if let Some(u) = ua {
                req = req.header(reqwest::header::USER_AGENT, u);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| format!("Google OAuth token refresh failed: {e}"))?;
            let status = resp.status();
            let payload: Value = resp
                .json()
                .await
                .map_err(|e| format!("Google OAuth refresh invalid JSON (HTTP {status}): {e}"))?;
            if !status.is_success() {
                let err_msg = payload
                    .get("error_description")
                    .or_else(|| payload.get("error"))
                    .and_then(Value::as_str)
                    .unwrap_or("refresh_token rejected");
                return Err(format!(
                    "Google Antigravity OAuth 令牌刷新失败 (HTTP {status}): {err_msg}。请在模型设置中重新授权登录。"
                ));
            }
            let new_access = payload
                .get("access_token")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Google refresh response missing access_token".to_string())?
                .to_string();
            let next_rt = payload
                .get("refresh_token")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(rt)
                .to_string();
            let expires_in = payload
                .get("expires_in")
                .and_then(Value::as_i64)
                .unwrap_or(3600);
            if email.is_none() {
                email = fetch_google_userinfo_email(&new_access).await.ok();
            }
            if project_id.is_none() {
                project_id = discover_antigravity_project_id(&new_access, &self.endpoint())
                    .await
                    .ok()
                    .flatten();
            }
            let acct_meta =
                encode_antigravity_account_meta(email.as_deref(), project_id.as_deref());
            let _ = self.store.upsert_provider_credential_with_options(
                &latest.provider_slug,
                &latest.display_name,
                &latest.auth_kind,
                &latest.base_url,
                &latest.default_model,
                &new_access,
                Some(&next_rt),
                Some(&acct_meta),
                Some(now + expires_in),
                Some(&latest.extra_options_json),
            );
            return Ok((new_access, project_id));
        }

        if project_id.is_none() && !latest.access_secret.trim().is_empty() {
            if let Ok(Some(pid)) =
                discover_antigravity_project_id(&latest.access_secret, &self.endpoint()).await
            {
                project_id = Some(pid);
                let acct_meta =
                    encode_antigravity_account_meta(email.as_deref(), project_id.as_deref());
                let _ = self.store.upsert_provider_credential_with_options(
                    &latest.provider_slug,
                    &latest.display_name,
                    &latest.auth_kind,
                    &latest.base_url,
                    &latest.default_model,
                    &latest.access_secret,
                    latest.refresh_token.as_deref(),
                    Some(&acct_meta),
                    latest.token_expires_at,
                    Some(&latest.extra_options_json),
                );
            }
        }

        Ok((latest.access_secret, project_id))
    }

    fn build_code_assist_payload(
        &self,
        request: &StepRequest,
        wire_model: &str,
        project_id: &str,
        thinking_mode: CodeAssistThinkingMode,
        history_mode: ToolHistoryEncoding,
    ) -> Value {
        let mut system_parts: Vec<Value> = Vec::new();
        if let Some(inst) = request
            .instructions
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            system_parts.push(json!({ "text": inst }));
        }

        let mut call_name_by_id: HashMap<String, String> = HashMap::new();
        for m in &request.messages {
            for p in &m.content {
                if let ContentPart::ToolCall(tc) = p {
                    call_name_by_id.insert(tc.id.clone(), tc.name.clone());
                }
            }
        }

        let mut contents: Vec<Value> = Vec::new();
        for msg in &request.messages {
            match msg.role {
                Role::System => {
                    let t = msg.text();
                    if !t.trim().is_empty() {
                        system_parts.push(json!({ "text": t }));
                    }
                }
                Role::User => {
                    let mut parts: Vec<Value> = Vec::new();
                    for part in &msg.content {
                        match part {
                            ContentPart::Text { text } if !text.is_empty() => {
                                parts.push(json!({ "text": text }));
                            }
                            ContentPart::Attachment(att) => {
                                if let Some((mime, b64)) = read_attachment_base64(att) {
                                    parts.push(json!({
                                        "inlineData": {
                                            "mimeType": mime,
                                            "data": b64,
                                        }
                                    }));
                                }
                            }
                            _ => {}
                        }
                    }
                    if !parts.is_empty() {
                        push_or_merge_gemini_content(&mut contents, "user", parts);
                    }
                }
                Role::Assistant => {
                    let mut parts: Vec<Value> = Vec::new();
                    let mut carry_sig: Option<String> = None;
                    for part in &msg.content {
                        match part {
                            ContentPart::Reasoning { text, signature } => {
                                if let Some(sig) = signature.as_deref().filter(|s| !s.is_empty()) {
                                    carry_sig = Some(sig.to_string());
                                }
                                if !text.trim().is_empty() {
                                    parts.push(json!({
                                        "text": text,
                                        "thought": true,
                                    }));
                                }
                            }
                            ContentPart::Text { text } if !text.is_empty() => {
                                parts.push(json!({ "text": text }));
                            }
                            ContentPart::ToolCall(tc) => {
                                let call_id = tc.result_id.as_deref().unwrap_or(&tc.id);
                                let found_sig =
                                    lookup_thought_signature(&self.auth.provider_slug, call_id)
                                        .or_else(|| {
                                            lookup_thought_signature(
                                                &self.auth.provider_slug,
                                                &tc.id,
                                            )
                                        })
                                        .or_else(|| carry_sig.clone());
                                if found_sig.is_some() {
                                    carry_sig = found_sig.clone();
                                }
                                if history_mode == ToolHistoryEncoding::DowngradeUnsignedToText
                                    || found_sig.is_none()
                                {
                                    parts.push(json!({
                                        "text": format!("[previous tool call] {}({})", tc.name, tc.arguments)
                                    }));
                                } else {
                                    let args_obj = if tc.arguments.is_object() {
                                        tc.arguments.clone()
                                    } else {
                                        json!({ "value": tc.arguments })
                                    };
                                    let mut fc_part = Map::new();
                                    fc_part.insert(
                                        "functionCall".into(),
                                        json!({
                                            "id": call_id,
                                            "name": tc.name,
                                            "args": args_obj,
                                        }),
                                    );
                                    if let Some(sig) = found_sig {
                                        fc_part.insert("thoughtSignature".into(), json!(sig));
                                    }
                                    parts.push(Value::Object(fc_part));
                                }
                            }
                            _ => {}
                        }
                    }
                    if !parts.is_empty() {
                        push_or_merge_gemini_content(&mut contents, "model", parts);
                    }
                }
                Role::Tool => {
                    let mut parts: Vec<Value> = Vec::new();
                    for part in &msg.content {
                        if let ContentPart::ToolResult(tr) = part {
                            let call_id = tr.result_id.as_deref().unwrap_or(&tr.id);
                            let fn_name = if !tr.name.trim().is_empty() {
                                tr.name.clone()
                            } else {
                                call_name_by_id
                                    .get(call_id)
                                    .or_else(|| call_name_by_id.get(&tr.id))
                                    .cloned()
                                    .unwrap_or_else(|| "tool".to_string())
                            };
                            let out_txt = tr.output.as_text();
                            let has_sig =
                                lookup_thought_signature(&self.auth.provider_slug, call_id)
                                    .or_else(|| {
                                        lookup_thought_signature(&self.auth.provider_slug, &tr.id)
                                    })
                                    .is_some();
                            if history_mode == ToolHistoryEncoding::DowngradeUnsignedToText
                                || !has_sig
                            {
                                parts.push(json!({
                                    "text": format!("[previous tool result] {fn_name}: {out_txt}")
                                }));
                            } else {
                                parts.push(json!({
                                    "functionResponse": {
                                        "id": call_id,
                                        "name": fn_name,
                                        "response": { "output": out_txt },
                                    }
                                }));
                            }
                        }
                    }
                    if !parts.is_empty() {
                        push_or_merge_gemini_content(&mut contents, "user", parts);
                    }
                }
            }
        }

        if contents.is_empty() {
            contents.push(json!({
                "role": "user",
                "parts": [{ "text": "Hello" }]
            }));
        }

        let mut inner_req = Map::new();
        inner_req.insert("contents".into(), Value::Array(contents));
        if !system_parts.is_empty() {
            inner_req.insert(
                "systemInstruction".into(),
                json!({ "role": "user", "parts": system_parts }),
            );
        }

        if !request.tools.is_empty() {
            let decls: Vec<Value> = request
                .tools
                .iter()
                .filter_map(|def| {
                    let v = serde_json::to_value(def).ok()?;
                    let name = v.get("name")?.as_str()?;
                    let desc = v.get("description").and_then(Value::as_str).unwrap_or("");
                    let raw_params = v
                        .get("parameters")
                        .or_else(|| v.get("input_schema"))
                        .cloned()
                        .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
                    Some(json!({
                        "name": name,
                        "description": desc,
                        "parameters": sanitize_code_assist_tool_schema(&raw_params),
                    }))
                })
                .collect();
            if !decls.is_empty() {
                inner_req.insert(
                    "tools".into(),
                    json!([{ "functionDeclarations": decls }]),
                );
            }
        }

        if let Some(choice) = &request.tool_choice {
            let cfg = match choice {
                ToolChoice::Auto => json!({ "mode": "AUTO" }),
                ToolChoice::None => json!({ "mode": "NONE" }),
                ToolChoice::Required => json!({ "mode": "ANY" }),
                ToolChoice::Tool(name) => json!({
                    "mode": "ANY",
                    "allowedFunctionNames": [name],
                }),
            };
            inner_req.insert(
                "toolConfig".into(),
                json!({ "functionCallingConfig": cfg }),
            );
        }

        let mut gen_cfg = Map::new();
        if let Some(max_tok) = request.max_tokens {
            gen_cfg.insert("maxOutputTokens".into(), json!(max_tok));
        }
        if let Some(temp) = request.temperature {
            gen_cfg.insert("temperature".into(), json!(temp));
        }
        if let Some(top_p) = request.top_p {
            gen_cfg.insert("topP".into(), json!(top_p));
        }
        if let ResponseFormat::JsonSchema { schema, .. } = &request.response_format {
            gen_cfg.insert("responseMimeType".into(), json!("application/json"));
            gen_cfg.insert(
                "responseSchema".into(),
                sanitize_code_assist_tool_schema(schema),
            );
        }
        if let Some(tc) =
            build_code_assist_thinking_config(&request.model, request.reasoning, thinking_mode)
        {
            gen_cfg.insert("thinkingConfig".into(), tc);
        }
        if !gen_cfg.is_empty() {
            inner_req.insert("generationConfig".into(), Value::Object(gen_cfg));
        }

        json!({
            "model": wire_model,
            "project": project_id,
            "user_prompt_id": Uuid::new_v4().to_string(),
            "request": Value::Object(inner_req),
        })
    }
}

fn push_or_merge_gemini_content(contents: &mut Vec<Value>, role: &str, mut new_parts: Vec<Value>) {
    if let Some(last) = contents.last_mut()
        && last.get("role").and_then(Value::as_str) == Some(role)
        && let Some(existing) = last.get_mut("parts").and_then(Value::as_array_mut)
    {
        existing.append(&mut new_parts);
        return;
    }
    contents.push(json!({
        "role": role,
        "parts": new_parts,
    }));
}

struct CodeAssistSseState {
    provider_slug: String,
    resolved_model: String,
    text_acc: String,
    reasoning_acc: String,
    tool_calls: Vec<ToolCall>,
    reasoning_open: bool,
    text_open: bool,
    pending_signature: Option<String>,
    finish_reason: FinishReason,
    raw_finish_reason: Option<String>,
    usage: Usage,
    finished: bool,
}

impl CodeAssistSseState {
    fn new(provider_slug: String, requested_model: String) -> Self {
        Self {
            provider_slug,
            resolved_model: requested_model,
            text_acc: String::new(),
            reasoning_acc: String::new(),
            tool_calls: Vec::new(),
            reasoning_open: false,
            text_open: false,
            pending_signature: None,
            finish_reason: FinishReason::Stop,
            raw_finish_reason: None,
            usage: Usage::default(),
            finished: false,
        }
    }

    fn close_open_blocks(&mut self, out: &mut Vec<laravel::Result<StepEvent>>) {
        if self.reasoning_open {
            self.reasoning_open = false;
            out.push(Ok(StepEvent::ReasoningEnd {
                id: "agy_think_0".into(),
            }));
        }
        if self.text_open {
            self.text_open = false;
            out.push(Ok(StepEvent::TextEnd {
                id: "agy_txt_0".into(),
            }));
        }
    }

    fn process_frame(
        &mut self,
        data: &str,
        call_seq: &mut usize,
        out: &mut Vec<laravel::Result<StepEvent>>,
    ) {
        let Ok(val) = serde_json::from_str::<Value>(data) else {
            return;
        };
        if let Some(err_obj) = val
            .pointer("/error")
            .or_else(|| val.pointer("/response/error"))
            .filter(|v| !v.is_null())
        {
            let msg = err_obj
                .get("message")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| err_obj.to_string());
            self.close_open_blocks(out);
            self.finished = true;
            out.push(Err(laravel::Error::msg(format!(
                "Google Cloud Code stream error: {msg}"
            ))));
            return;
        }

        let resp_node = val.get("response").unwrap_or(&val);
        if let Some(mv) = resp_node
            .get("modelVersion")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            self.resolved_model = mv.trim().to_string();
        }

        if let Some(um) = resp_node.get("usageMetadata") {
            let prompt = um
                .get("promptTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let tool_prompt = um
                .get("toolUsePromptTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let cand = um
                .get("candidatesTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let thoughts = um
                .get("thoughtsTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let cached = um
                .get("cachedContentTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            self.usage.input_tokens = prompt.saturating_add(tool_prompt);
            self.usage.output_tokens = cand.saturating_add(thoughts);
            if thoughts > 0 {
                self.usage.reasoning_tokens = Some(thoughts);
            }
            if cached > 0 {
                self.usage.cache_read_input_tokens = Some(cached);
            }
        }

        let Some(candidate) = resp_node
            .get("candidates")
            .and_then(Value::as_array)
            .and_then(|c| c.first())
        else {
            return;
        };

        if let Some(fr) = candidate.get("finishReason").and_then(Value::as_str) {
            self.raw_finish_reason = Some(fr.to_string());
            self.finish_reason = match fr.to_ascii_uppercase().as_str() {
                "MAX_TOKENS" => FinishReason::Length,
                "SAFETY" | "BLOCKLIST" | "PROHIBITED_CONTENT" | "SPII" | "RECITATION" => {
                    FinishReason::ContentFilter
                }
                _ => FinishReason::Stop,
            };
        }

        if let Some(parts) = candidate
            .get("content")
            .and_then(|c| c.get("parts"))
            .and_then(Value::as_array)
        {
            for part in parts {
                let part_sig = part
                    .get("thoughtSignature")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned);
                let is_thought = part
                    .get("thought")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);

                if is_thought {
                    if let Some(txt) = part
                        .get("text")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        if self.text_open {
                            self.text_open = false;
                            out.push(Ok(StepEvent::TextEnd {
                                id: "agy_txt_0".into(),
                            }));
                        }
                        if !self.reasoning_open {
                            self.reasoning_open = true;
                            out.push(Ok(StepEvent::ReasoningStart {
                                id: "agy_think_0".into(),
                            }));
                        }
                        self.reasoning_acc.push_str(txt);
                        out.push(Ok(StepEvent::ReasoningDelta {
                            id: "agy_think_0".into(),
                            delta: txt.to_string(),
                        }));
                    }
                    if let Some(sig) = part_sig {
                        record_thought_signature(&self.provider_slug, None, &sig);
                        self.pending_signature = Some(sig);
                    }
                    continue;
                }

                if let Some(txt) = part
                    .get("text")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    if self.reasoning_open {
                        self.reasoning_open = false;
                        out.push(Ok(StepEvent::ReasoningEnd {
                            id: "agy_think_0".into(),
                        }));
                    }
                    if !self.text_open {
                        self.text_open = true;
                        out.push(Ok(StepEvent::TextStart {
                            id: "agy_txt_0".into(),
                        }));
                    }
                    self.text_acc.push_str(txt);
                    out.push(Ok(StepEvent::TextDelta {
                        id: "agy_txt_0".into(),
                        delta: txt.to_string(),
                    }));
                }

                if let Some(fc) = part.get("functionCall") {
                    self.close_open_blocks(out);
                    *call_seq += 1;
                    let call_id = fc
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned)
                        .unwrap_or_else(|| format!("agy_call_{}", *call_seq));
                    let name = fc
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown_tool")
                        .to_string();
                    let args = fc.get("args").cloned().unwrap_or_else(|| json!({}));
                    let sig = part_sig.or_else(|| self.pending_signature.take());
                    if let Some(s) = sig.as_deref() {
                        record_thought_signature(&self.provider_slug, Some(&call_id), s);
                    }
                    let tc = ToolCall {
                        id: call_id.clone(),
                        name,
                        arguments: args,
                        result_id: Some(call_id),
                    };
                    self.tool_calls.push(tc.clone());
                    out.push(Ok(StepEvent::ToolCall(tc)));
                } else if let Some(sig) = part_sig {
                    record_thought_signature(&self.provider_slug, None, &sig);
                    self.pending_signature = Some(sig);
                }
            }
        }
    }

    fn emit_finish(&mut self, out: &mut Vec<laravel::Result<StepEvent>>) {
        if self.finished {
            return;
        }
        self.finished = true;
        self.close_open_blocks(out);
        let reason = if !self.tool_calls.is_empty() {
            FinishReason::ToolCalls
        } else {
            self.finish_reason
        };
        out.push(Ok(StepEvent::Usage(self.usage.clone())));
        out.push(Ok(StepEvent::Finish(StepResponse {
            text: self.text_acc.clone(),
            reasoning: self.reasoning_acc.clone(),
            tool_calls: self.tool_calls.clone(),
            finish_reason: reason,
            raw_finish_reason: self.raw_finish_reason.clone(),
            usage: self.usage.clone(),
            provider: self.provider_slug.clone(),
            model: self.resolved_model.clone(),
            response_id: None,
            continuation_token: None,
            replay_blocks: Vec::new(),
            citations: Vec::new(),
        })));
    }
}

const ANTIGRAVITY_PRIMARY_ENDPOINT: &str = "https://daily-cloudcode-pa.googleapis.com";
const ANTIGRAVITY_FALLBACK_ENDPOINT: &str = "https://cloudcode-pa.googleapis.com";

pub fn alternate_antigravity_endpoint(current: &str) -> &'static str {
    if current.contains("daily-cloudcode-pa.googleapis.com") {
        ANTIGRAVITY_FALLBACK_ENDPOINT
    } else {
        ANTIGRAVITY_PRIMARY_ENDPOINT
    }
}

/// Determines whether a Google Cloud Code / Interactions HTTP error is transient and safe to retry.
pub fn is_retryable_google_http_status(status: u16, err_body: &str) -> bool {
    match status {
        408 | 425 | 500 | 502 | 503 | 504 | 529 => true,
        429 => {
            let low = err_body.to_ascii_lowercase();
            // Do not spin on hard monthly/daily quota depletion with long resets; DO retry short RPM/burst throttles!
            let hard_exhausted = low.contains("monthly")
                || low.contains("billing")
                || low.contains("plan quota exhausted")
                || low.contains("per_day");
            if hard_exhausted {
                return false;
            }
            if let Some(explicit_ms) = extract_google_rpc_retry_delay_ms(err_body) {
                return explicit_ms <= 25_000;
            }
            true
        }
        _ => false,
    }
}

fn extract_google_rpc_retry_delay_ms(err_body: &str) -> Option<u64> {
    let parsed: Value = serde_json::from_str(err_body).ok()?;
    let details = parsed
        .pointer("/error/details")
        .and_then(Value::as_array)?;
    for item in details {
        if let Some(delay_str) = item.get("retryDelay").and_then(Value::as_str) {
            let trimmed = delay_str.trim().trim_end_matches('s');
            if let Ok(secs) = trimmed.parse::<f64>()
                && secs >= 0.0
            {
                return Some((secs * 1000.0).round() as u64);
            }
        }
    }
    None
}

/// Computes retry backoff delay in milliseconds honoring HTTP `Retry-After` or Google RPC `RetryInfo`,
/// falling back to capped exponential backoff with deterministic pseudo-jitter.
pub fn compute_google_retry_delay_ms(
    attempt: usize,
    retry_after_header: Option<&str>,
    err_body: &str,
) -> u64 {
    if let Some(ra) = retry_after_header
        && let Ok(secs) = ra.trim().parse::<f64>()
        && secs > 0.0
    {
        return ((secs * 1000.0).round() as u64).clamp(400, 18_000);
    }
    if let Some(rpc_ms) = extract_google_rpc_retry_delay_ms(err_body) {
        return rpc_ms.clamp(400, 18_000);
    }
    let base = 900u64.saturating_mul(1u64 << attempt.min(4));
    let jitter = (now_unix_secs().unsigned_abs() % 350) + (attempt as u64 * 110);
    (base + jitter).min(12_000)
}

impl TextProvider for GoogleCodeAssistTextProvider {
    async fn stream_step(&self, request: &StepRequest) -> laravel::Result<StepStream> {
        let wire_model = effective_antigravity_model(&request.model);
        let (mut token, mut project_opt) = self
            .resolve_fresh_token_and_project(false)
            .await
            .map_err(laravel::Error::msg)?;
        let mut active_endpoint = self.endpoint();

        let mut thinking_mode = CodeAssistThinkingMode::Full;
        let mut history_mode = ToolHistoryEncoding::NativeSigned;
        let mut refreshed_on_401 = false;
        let mut transient_attempt = 0usize;
        const MAX_TRANSIENT_RETRIES: usize = 3;

        let resp = loop {
            let url = format!("{active_endpoint}/v1internal:streamGenerateContent?alt=sse");
            let project_id = project_opt
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(DEFAULT_FALLBACK_PROJECT_ID);
            let payload = self.build_code_assist_payload(
                request,
                &wire_model,
                project_id,
                thinking_mode,
                history_mode,
            );

            let send_res = shared_google_stream_client()
                .post(&url)
                .bearer_auth(token.trim())
                .header(reqwest::header::USER_AGENT, antigravity_user_agent())
                .header("x-goog-api-client", ANTIGRAVITY_API_CLIENT_HEADER)
                .header("client-metadata", ANTIGRAVITY_CLIENT_METADATA_HEADER)
                .header(reqwest::header::ACCEPT, "text/event-stream")
                .json(&payload)
                .send()
                .await;

            let http_res = match send_res {
                Ok(r) => r,
                Err(net_err) => {
                    if transient_attempt < MAX_TRANSIENT_RETRIES {
                        let delay_ms = compute_google_retry_delay_ms(transient_attempt, None, "");
                        transient_attempt += 1;
                        active_endpoint = alternate_antigravity_endpoint(&active_endpoint).to_string();
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                        continue;
                    }
                    return Err(laravel::Error::msg(format!(
                        "Antigravity HTTP transport failed after {} retries: {}",
                        transient_attempt,
                        crate::jcode_providers::format_transport_error_chain(&net_err)
                    )));
                }
            };

            let status = http_res.status();
            if status.is_success() {
                break http_res;
            }

            let retry_after_hdr = http_res
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .map(ToOwned::to_owned);
            let err_body = http_res.text().await.unwrap_or_default();
            if status.as_u16() == 401 && !refreshed_on_401 {
                refreshed_on_401 = true;
                let (new_tok, new_proj) = self
                    .resolve_fresh_token_and_project(true)
                    .await
                    .map_err(laravel::Error::msg)?;
                token = new_tok;
                if new_proj.is_some() {
                    project_opt = new_proj;
                }
                continue;
            }
            if status.as_u16() == 400 {
                if let Some(next_think) = thinking_mode.downgrade_for_error(&err_body) {
                    thinking_mode = next_think;
                    continue;
                }
                let low = err_body.to_ascii_lowercase();
                if history_mode == ToolHistoryEncoding::NativeSigned
                    && (low.contains("thought_signature") || low.contains("thoughtsignature"))
                {
                    history_mode = ToolHistoryEncoding::DowngradeUnsignedToText;
                    continue;
                }
            }
            if is_retryable_google_http_status(status.as_u16(), &err_body)
                && transient_attempt < MAX_TRANSIENT_RETRIES
            {
                let delay_ms = compute_google_retry_delay_ms(
                    transient_attempt,
                    retry_after_hdr.as_deref(),
                    &err_body,
                );
                transient_attempt += 1;
                if status.is_server_error() {
                    active_endpoint = alternate_antigravity_endpoint(&active_endpoint).to_string();
                }
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                continue;
            }

            let excerpt: String = err_body.chars().take(420).collect();
            return Err(laravel::Error::msg(format!(
                "Antigravity Cloud Code HTTP {status} (model `{wire_model}`): {excerpt}"
            )));
        };

        let provider_clone = self.clone();
        let req_clone = request.clone();
        let wire_model_clone = wire_model.clone();
        let chosen_project = project_opt
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_FALLBACK_PROJECT_ID)
            .to_string();
        let (tx, rx) = tokio::sync::mpsc::channel::<laravel::Result<StepEvent>>(96);

        tokio::spawn(async move {
            let mut current_resp = resp;
            let mut midstream_replays = 0usize;
            let mut endpoint_for_replay = active_endpoint;

            loop {
                let mut state = CodeAssistSseState::new(
                    provider_clone.auth.provider_slug.clone(),
                    req_clone.model.clone(),
                );
                let mut byte_stream = current_resp.bytes_stream();
                let mut raw_buf = Vec::<u8>::new();
                let mut event_lines = Vec::<String>::new();
                let mut call_seq = 0usize;
                let mut out_queue = Vec::<laravel::Result<StepEvent>>::new();
                let mut transport_err: Option<String> = None;

                while let Some(chunk_res) = byte_stream.next().await {
                    match chunk_res {
                        Ok(chunk) => {
                            raw_buf.extend_from_slice(&chunk);
                            while let Some(nl) = raw_buf.iter().position(|&b| b == b'\n') {
                                let line = String::from_utf8_lossy(&raw_buf[..nl])
                                    .trim_end_matches('\r')
                                    .to_string();
                                raw_buf.drain(..=nl);
                                if line.is_empty() {
                                    if !event_lines.is_empty() {
                                        let joined = event_lines.join("\n");
                                        event_lines.clear();
                                        let trimmed = joined.trim();
                                        if !trimmed.is_empty() && trimmed != "[DONE]" {
                                            state.process_frame(
                                                trimmed,
                                                &mut call_seq,
                                                &mut out_queue,
                                            );
                                        }
                                    }
                                } else if let Some(rest) = line.strip_prefix("data:") {
                                    event_lines
                                        .push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
                                }
                            }
                            for ev in out_queue.drain(..) {
                                if tx.send(ev).await.is_err() {
                                    return;
                                }
                            }
                            if state.finished {
                                return;
                            }
                        }
                        Err(e) => {
                            transport_err =
                                Some(crate::jcode_providers::format_transport_error_chain(&e));
                            break;
                        }
                    }
                }

                // Drain any residual lines in buffer before deciding salvage vs replay
                if !raw_buf.is_empty() {
                    let tail = String::from_utf8_lossy(&raw_buf).into_owned();
                    raw_buf.clear();
                    for l in tail.lines() {
                        if let Some(rest) = l.trim_end_matches('\r').strip_prefix("data:") {
                            event_lines.push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
                        }
                    }
                }
                if !event_lines.is_empty() {
                    let joined = event_lines.join("\n");
                    event_lines.clear();
                    let trimmed = joined.trim();
                    if !trimmed.is_empty() && trimmed != "[DONE]" {
                        state.process_frame(trimmed, &mut call_seq, &mut out_queue);
                    }
                }
                for ev in out_queue.drain(..) {
                    if tx.send(ev).await.is_err() {
                        return;
                    }
                }
                if state.finished {
                    return;
                }

                if let Some(err_str) = transport_err {
                    // 1. If valid tool calls or deliverable text already arrived, salvage cleanly!
                    if !state.tool_calls.is_empty() || !state.text_acc.trim().is_empty() {
                        state.emit_finish(&mut out_queue);
                        for ev in out_queue {
                            let _ = tx.send(ev).await;
                        }
                        return;
                    }
                    // 2. If TCP/TLS reset occurred BEFORE any text/tool output (e.g. early stream setup
                    //    or reasoning tokens), close any open reasoning block and transparently replay!
                    if midstream_replays < 2 {
                        let delay_ms = compute_google_retry_delay_ms(midstream_replays, None, "");
                        midstream_replays += 1;
                        state.close_open_blocks(&mut out_queue);
                        for ev in out_queue.drain(..) {
                            if tx.send(ev).await.is_err() {
                                return;
                            }
                        }
                        endpoint_for_replay =
                            alternate_antigravity_endpoint(&endpoint_for_replay).to_string();
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;

                        let replay_url = format!(
                            "{endpoint_for_replay}/v1internal:streamGenerateContent?alt=sse"
                        );
                        let replay_payload = provider_clone.build_code_assist_payload(
                            &req_clone,
                            &wire_model_clone,
                            &chosen_project,
                            thinking_mode,
                            history_mode,
                        );
                        if let Ok((fresh_tok, _)) =
                            provider_clone.resolve_fresh_token_and_project(false).await
                            && let Ok(next_resp) = shared_google_stream_client()
                                .post(&replay_url)
                                .bearer_auth(fresh_tok.trim())
                                .header(reqwest::header::USER_AGENT, antigravity_user_agent())
                                .header("x-goog-api-client", ANTIGRAVITY_API_CLIENT_HEADER)
                                .header("client-metadata", ANTIGRAVITY_CLIENT_METADATA_HEADER)
                                .header(reqwest::header::ACCEPT, "text/event-stream")
                                .json(&replay_payload)
                                .send()
                                .await
                            && next_resp.status().is_success()
                        {
                            current_resp = next_resp;
                            continue;
                        }
                    }

                    state.close_open_blocks(&mut out_queue);
                    for ev in out_queue {
                        let _ = tx.send(ev).await;
                    }
                    let _ = tx
                        .send(Err(laravel::Error::msg(format!(
                            "Antigravity SSE transport error: {err_str}"
                        ))))
                        .await;
                    return;
                }

                state.emit_finish(&mut out_queue);
                for ev in out_queue {
                    if tx.send(ev).await.is_err() {
                        return;
                    }
                }
                return;
            }
        });

        let stream = futures_util::stream::unfold(rx, |mut r| async move {
            r.recv().await.map(|item| (item, r))
        });
        Ok(Box::pin(stream))
    }
}

// ============================================================================
// Runtime Provider 2: `GoogleAiPlanInteractionsProvider` (`google-ai-plan`)
// Protocol: `POST /v1beta/interactions:createPerUserQuota` (OpenCode Independent Quota)
// ============================================================================

/// Normalizes a user-selected model ID into `(official_per_user_quota_model, optional_thinking_level)`.
/// Because `/v1beta/interactions:createPerUserQuota` strictly allowlists the 6 official bare IDs
/// (`gemini-helium`, `gemini-4-neon`, `gemini-4-carbon`, `gemini-4-hydrogen`, `gemini-3.5-flash-lite`,
/// `gemini-flash-lite-latest`), tier suffixes like `gemini-4-neon-high` are cleanly split into
/// `("gemini-4-neon", Some("high"))`!
pub fn resolve_google_ai_plan_model_and_effort(
    raw_model: &str,
    fallback_effort: ReasoningEffort,
) -> (String, Option<&'static str>) {
    let trimmed = raw_model
        .trim()
        .trim_start_matches("google-ai-plan:")
        .trim_start_matches("models/")
        .to_ascii_lowercase();

    let (base_candidate, explicit_level) = if let Some(b) = trimmed.strip_suffix("-xhigh") {
        (b, Some("high"))
    } else if let Some(b) = trimmed.strip_suffix("-high") {
        (b, Some("high"))
    } else if let Some(b) = trimmed.strip_suffix("-medium") {
        (b, Some("medium"))
    } else if let Some(b) = trimmed.strip_suffix("-low") {
        (b, Some("low"))
    } else if let Some(b) = trimmed.strip_suffix("-minimal") {
        (b, Some("minimal"))
    } else {
        (trimmed.as_str(), None)
    };

    let wire_model = if GOOGLE_AI_PLAN_OFFICIAL_MODELS.contains(&base_candidate) {
        base_candidate.to_string()
    } else if base_candidate.is_empty() || base_candidate == "default" {
        GOOGLE_AI_PLAN_DEFAULT_MODEL.to_string()
    } else {
        base_candidate.to_string()
    };

    let level = explicit_level.or(match fallback_effort {
        ReasoningEffort::Low => Some("low"),
        ReasoningEffort::Medium => Some("medium"),
        ReasoningEffort::High => Some("high"),
        _ => None,
    });

    (wire_model, level)
}

/// Translates `HTTP 400 / 402 / 403 / 429` error bodies from `interactions:createPerUserQuota`
/// into clear user-facing diagnostics matching Google's partner guide (`google-ai-plan.ts`).
pub fn describe_google_ai_plan_http_error(status: u16, raw_body: &str) -> String {
    let parsed: Option<Value> = serde_json::from_str(raw_body).ok();
    let msg = parsed
        .as_ref()
        .and_then(|v| {
            v.pointer("/error/message")
                .and_then(Value::as_str)
                .or_else(|| v.get("error").and_then(Value::as_str))
        })
        .unwrap_or(raw_body);
    let low = msg.to_ascii_lowercase();

    if status == 429 {
        if low.contains("monthly")
            || low.contains("allowance")
            || raw_body.contains("Month")
            || raw_body.contains("Per30Days")
        {
            return "Google AI Ultra 第三方独立月度配额已用尽（不影响 Antigravity 与 Gemini 网页版额度），请等待周期重置或切换至 AGY / Gemini API Key 渠道。".into();
        }
        return format!("Google AI Plan 请求触发分钟级速率限制 (HTTP 429): {msg}");
    }
    if status == 400 {
        if low.contains("not supported for per-user quota") {
            return format!(
                "当前模型不在 Google AI Plan 独立配额允许列表中（仅支持 gemini-helium / gemini-4-neon / gemini-4-carbon / gemini-4-hydrogen / gemini-3.5-flash-lite）: {msg}"
            );
        }
        if low.contains("location is not supported") {
            return "当前网络出口地区暂不支持 Gemini API 访问。".into();
        }
    }
    if matches!(status, 402 | 403)
        && !raw_body.contains("SERVICE_DISABLED")
        && !low.contains("scope")
    {
        return format!(
            "当前 Google 账号未开通符合条件的 Google AI Ultra 计划 (https://ai.dev/ultra)，或未激活第三方编码工具独立配额 (HTTP {status}): {msg}"
        );
    }
    let excerpt: String = msg.chars().take(360).collect();
    format!("Google AI Plan HTTP {status}: {excerpt}")
}

#[derive(Clone)]
pub struct GoogleAiPlanInteractionsProvider {
    pub store: Arc<StudioStore>,
    pub auth: DecryptedProviderAuth,
    pub event_bus: Option<Arc<RuntimeEventBus>>,
}

impl GoogleAiPlanInteractionsProvider {
    fn endpoint(&self) -> String {
        let base = self.auth.base_url.trim().trim_end_matches('/');
        let root = if base.is_empty() {
            GOOGLE_AI_PLAN_DEFAULT_BASE_URL
        } else {
            base
        };
        if root.ends_with(":createPerUserQuota") {
            root.to_string()
        } else if root.ends_with("/interactions") {
            format!("{root}:createPerUserQuota")
        } else {
            format!("{root}/interactions:createPerUserQuota")
        }
    }

    async fn resolve_fresh_token(&self, force_refresh: bool) -> Result<String, String> {
        let lock = refresh_lock_for(&self.auth.provider_slug);
        let _guard = lock.lock().await;

        let latest = self
            .store
            .decrypt_provider_full(&self.auth.provider_slug)
            .ok()
            .flatten()
            .unwrap_or_else(|| self.auth.clone());

        let now = now_unix_secs();
        let expired = latest
            .token_expires_at
            .is_some_and(|exp| exp > 0 && exp <= now + 90);

        if (force_refresh || expired || latest.access_secret.trim().is_empty())
            && let Some(raw_rt) = latest.refresh_token.as_deref().filter(|s| !s.is_empty())
        {
            let env: GoogleAiPlanRefreshEnvelope = serde_json::from_str(raw_rt).map_err(|_| {
                "Google AI Plan 缺少 DPoP 设备密钥元数据，请在模型设置中重新点击 Google 授权登录。"
                    .to_string()
            })?;
            let (new_access, new_exp, updated_env) = refresh_google_ai_plan_envelope(&env).await?;
            let env_json = serde_json::to_string(&updated_env)
                .map_err(|e| format!("Serialize DPoP envelope error: {e}"))?;
            let _ = self.store.upsert_provider_credential_with_options(
                &latest.provider_slug,
                &latest.display_name,
                &latest.auth_kind,
                &latest.base_url,
                &latest.default_model,
                &new_access,
                Some(&env_json),
                updated_env.email.as_deref().or(latest.account_id.as_deref()),
                Some(new_exp),
                Some(&latest.extra_options_json),
            );
            return Ok(new_access);
        }

        Ok(latest.access_secret)
    }

    pub fn build_interactions_payload(
        &self,
        request: &StepRequest,
        continuation_token: Option<&str>,
    ) -> Value {
        let (wire_model, thinking_level) =
            resolve_google_ai_plan_model_and_effort(&request.model, request.reasoning);

        let mut system_chunks: Vec<String> = Vec::new();
        if let Some(inst) = request
            .instructions
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            system_chunks.push(inst.to_string());
        }

        let mut call_name_by_id: HashMap<String, String> = HashMap::new();
        for m in &request.messages {
            for p in &m.content {
                if let ContentPart::ToolCall(tc) = p {
                    call_name_by_id.insert(tc.id.clone(), tc.name.clone());
                }
            }
        }

        let mut input_steps: Vec<Value> = Vec::new();
        for msg in &request.messages {
            match msg.role {
                Role::System => {
                    let t = msg.text();
                    if !t.trim().is_empty() {
                        system_chunks.push(t);
                    }
                }
                Role::User => {
                    let mut content: Vec<Value> = Vec::new();
                    for part in &msg.content {
                        match part {
                            ContentPart::Text { text } if !text.is_empty() => {
                                content.push(json!({ "type": "text", "text": text }));
                            }
                            ContentPart::Attachment(att) => {
                                if let Some((mime, b64)) = read_attachment_base64(att) {
                                    let kind = if mime.starts_with("image/") {
                                        "image"
                                    } else if mime.starts_with("video/") {
                                        "video"
                                    } else if mime.starts_with("audio/") {
                                        "audio"
                                    } else {
                                        "document"
                                    };
                                    content.push(json!({
                                        "type": kind,
                                        "data": b64,
                                        "mime_type": mime,
                                    }));
                                }
                            }
                            _ => {}
                        }
                    }
                    if !content.is_empty() {
                        input_steps.push(json!({
                            "type": "user_input",
                            "content": content,
                        }));
                    }
                }
                Role::Assistant => {
                    let mut text_content: Vec<Value> = Vec::new();
                    let mut has_signed_step = false;
                    let flush_model_text = |steps: &mut Vec<Value>, buf: &mut Vec<Value>| {
                        if !buf.is_empty() {
                            steps.push(json!({
                                "type": "model_output",
                                "content": std::mem::take(buf),
                            }));
                        }
                    };

                    for part in &msg.content {
                        match part {
                            ContentPart::Reasoning { text, signature } => {
                                flush_model_text(&mut input_steps, &mut text_content);
                                let mut th_obj = Map::new();
                                th_obj.insert("type".into(), json!("thought"));
                                if let Some(sig) = signature.as_deref().filter(|s| !s.is_empty()) {
                                    th_obj.insert("signature".into(), json!(sig));
                                    has_signed_step = true;
                                }
                                if !text.trim().is_empty() {
                                    th_obj.insert(
                                        "summary".into(),
                                        json!([{ "type": "text", "text": text }]),
                                    );
                                    input_steps.push(Value::Object(th_obj));
                                }
                            }
                            ContentPart::Text { text } if !text.is_empty() => {
                                text_content.push(json!({ "type": "text", "text": text }));
                            }
                            ContentPart::ToolCall(tc) => {
                                flush_model_text(&mut input_steps, &mut text_content);
                                let call_id = tc.result_id.as_deref().unwrap_or(&tc.id);
                                let cached_sig =
                                    lookup_thought_signature(&self.auth.provider_slug, call_id)
                                        .or_else(|| {
                                            lookup_thought_signature(
                                                &self.auth.provider_slug,
                                                &tc.id,
                                            )
                                        });
                                let sig_val = match cached_sig {
                                    Some(sig) => {
                                        has_signed_step = true;
                                        Some(sig)
                                    }
                                    None if !has_signed_step => {
                                        Some(SKIP_THOUGHT_SIGNATURE_VALIDATOR.to_string())
                                    }
                                    None => None,
                                };
                                let mut fc_obj = Map::new();
                                fc_obj.insert("type".into(), json!("function_call"));
                                fc_obj.insert("id".into(), json!(call_id));
                                fc_obj.insert("name".into(), json!(tc.name));
                                fc_obj.insert("arguments".into(), tc.arguments.clone());
                                if let Some(s) = sig_val {
                                    fc_obj.insert("signature".into(), json!(s));
                                }
                                input_steps.push(Value::Object(fc_obj));
                            }
                            _ => {}
                        }
                    }
                    flush_model_text(&mut input_steps, &mut text_content);
                }
                Role::Tool => {
                    for part in &msg.content {
                        if let ContentPart::ToolResult(tr) = part {
                            let call_id = tr.result_id.as_deref().unwrap_or(&tr.id);
                            let fn_name = if !tr.name.trim().is_empty() {
                                tr.name.clone()
                            } else {
                                call_name_by_id
                                    .get(call_id)
                                    .or_else(|| call_name_by_id.get(&tr.id))
                                    .cloned()
                                    .unwrap_or_else(|| "tool".to_string())
                            };
                            let out_txt = tr.output.as_text();
                            let mut res_obj = Map::new();
                            res_obj.insert("type".into(), json!("function_result"));
                            res_obj.insert("call_id".into(), json!(call_id));
                            res_obj.insert("name".into(), json!(fn_name));
                            if let Ok(parsed_json) = serde_json::from_str::<Value>(&out_txt)
                                && parsed_json.is_object()
                            {
                                res_obj.insert("result".into(), parsed_json);
                            } else {
                                res_obj.insert("result".into(), json!(out_txt));
                            }
                            input_steps.push(Value::Object(res_obj));
                        }
                    }
                }
            }
        }

        if input_steps.is_empty() {
            input_steps.push(json!({
                "type": "user_input",
                "content": [{ "type": "text", "text": "Hello" }],
            }));
        }

        let mut body = Map::new();
        body.insert("model".into(), json!(wire_model));
        body.insert("input".into(), Value::Array(input_steps));
        body.insert("stream".into(), json!(true));
        body.insert("store".into(), json!(false));
        if let Some(ct) = continuation_token.filter(|s| !s.is_empty()) {
            body.insert("continuation_token".into(), json!(ct));
        }
        if !system_chunks.is_empty() {
            body.insert(
                "system_instruction".into(),
                json!(system_chunks.join("\n\n")),
            );
        }

        if !request.tools.is_empty() {
            let tools: Vec<Value> = request
                .tools
                .iter()
                .filter_map(|def| {
                    let v = serde_json::to_value(def).ok()?;
                    let name = v.get("name")?.as_str()?;
                    let desc = v.get("description").and_then(Value::as_str).unwrap_or("");
                    let raw_params = v
                        .get("parameters")
                        .or_else(|| v.get("input_schema"))
                        .cloned()
                        .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
                    Some(json!({
                        "type": "function",
                        "name": name,
                        "description": desc,
                        "parameters": sanitize_interactions_tool_schema(&raw_params),
                    }))
                })
                .collect();
            if !tools.is_empty() {
                body.insert("tools".into(), Value::Array(tools));
            }
        }

        let mut gen_cfg = Map::new();
        if let Some(max_tok) = request.max_tokens {
            gen_cfg.insert("max_output_tokens".into(), json!(max_tok));
        }
        if let Some(temp) = request.temperature {
            gen_cfg.insert("temperature".into(), json!(temp));
        }
        if let Some(top_p) = request.top_p {
            gen_cfg.insert("top_p".into(), json!(top_p));
        }
        if let Some(lvl) = thinking_level {
            gen_cfg.insert("thinking_level".into(), json!(lvl));
        }
        gen_cfg.insert("thinking_summaries".into(), json!("auto"));

        if let Some(choice) = &request.tool_choice {
            let tc_val = match choice {
                ToolChoice::Auto => json!("auto"),
                ToolChoice::None => json!("none"),
                ToolChoice::Required => json!("any"),
                ToolChoice::Tool(name) => json!({
                    "allowed_tools": {
                        "mode": "any",
                        "tools": [name],
                    }
                }),
            };
            gen_cfg.insert("tool_choice".into(), tc_val);
        }
        body.insert("generation_config".into(), Value::Object(gen_cfg));

        Value::Object(body)
    }
}

struct InteractionsStepSlot {
    step_type: String, // "thought" | "model_output" | "function_call"
    id: String,
    name: String,
    args_buf: String,
    signature: Option<String>,
}

struct InteractionsSseState {
    provider_slug: String,
    model_id: String,
    interaction_id: Option<String>,
    text_acc: String,
    reasoning_acc: String,
    tool_calls: Vec<ToolCall>,
    steps: HashMap<u64, InteractionsStepSlot>,
    usage: Usage,
    continuation_token: Option<String>,
    requires_continuation: bool,
    finished: bool,
}

impl InteractionsSseState {
    fn new(provider_slug: String, model_id: String) -> Self {
        Self {
            provider_slug,
            model_id,
            interaction_id: None,
            text_acc: String::new(),
            reasoning_acc: String::new(),
            tool_calls: Vec::new(),
            steps: HashMap::new(),
            usage: Usage::default(),
            continuation_token: None,
            requires_continuation: false,
            finished: false,
        }
    }

    fn update_usage(&mut self, raw_usage: &Value) {
        if let Some(inp) = raw_usage.get("total_input_tokens").and_then(Value::as_u64) {
            self.usage.input_tokens = inp;
        }
        if let Some(cached) = raw_usage.get("total_cached_tokens").and_then(Value::as_u64) {
            self.usage.cache_read_input_tokens = Some(cached);
        }
        let text_out = raw_usage
            .get("total_output_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let thought_out = raw_usage
            .get("total_thought_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if text_out > 0 || thought_out > 0 {
            self.usage.output_tokens = text_out.saturating_add(thought_out);
        }
        if thought_out > 0 {
            self.usage.reasoning_tokens = Some(thought_out);
        }
    }

    fn process_frame(&mut self, data: &str, out: &mut Vec<laravel::Result<StepEvent>>) {
        let Ok(ev) = serde_json::from_str::<Value>(data) else {
            return;
        };
        let Some(ev_type) = ev.get("event_type").and_then(Value::as_str) else {
            return;
        };

        match ev_type {
            "step.start" => {
                let Some(idx) = ev.get("index").and_then(Value::as_u64) else {
                    return;
                };
                let Some(step) = ev.get("step") else {
                    return;
                };
                let st_type = step
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let sig = step
                    .get("signature")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned);
                let block_id = format!("gplan_{idx}");

                match st_type.as_str() {
                    "thought" => {
                        if let Some(s) = sig.as_deref() {
                            record_thought_signature(&self.provider_slug, None, s);
                        }
                        out.push(Ok(StepEvent::ReasoningStart {
                            id: block_id.clone(),
                        }));
                        if let Some(arr) = step.get("summary").and_then(Value::as_array) {
                            for item in arr {
                                if let Some(t) = item
                                    .get("text")
                                    .and_then(Value::as_str)
                                    .filter(|s| !s.is_empty())
                                {
                                    self.reasoning_acc.push_str(t);
                                    out.push(Ok(StepEvent::ReasoningDelta {
                                        id: block_id.clone(),
                                        delta: t.to_string(),
                                    }));
                                }
                            }
                        }
                        self.steps.insert(
                            idx,
                            InteractionsStepSlot {
                                step_type: st_type,
                                id: block_id,
                                name: String::new(),
                                args_buf: String::new(),
                                signature: sig,
                            },
                        );
                    }
                    "model_output" => {
                        out.push(Ok(StepEvent::TextStart {
                            id: block_id.clone(),
                        }));
                        if let Some(arr) = step.get("content").and_then(Value::as_array) {
                            for item in arr {
                                if let Some(t) = item
                                    .get("text")
                                    .and_then(Value::as_str)
                                    .filter(|s| !s.is_empty())
                                {
                                    self.text_acc.push_str(t);
                                    out.push(Ok(StepEvent::TextDelta {
                                        id: block_id.clone(),
                                        delta: t.to_string(),
                                    }));
                                }
                            }
                        }
                        self.steps.insert(
                            idx,
                            InteractionsStepSlot {
                                step_type: st_type,
                                id: block_id,
                                name: String::new(),
                                args_buf: String::new(),
                                signature: sig,
                            },
                        );
                    }
                    "function_call" => {
                        let call_id = step
                            .get("id")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .map(ToOwned::to_owned)
                            .unwrap_or_else(|| format!("gplan_call_{idx}"));
                        let fn_name = step
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown_tool")
                            .to_string();
                        let initial_args = step
                            .get("arguments")
                            .filter(|a| a.is_object() && !a.as_object().unwrap().is_empty())
                            .and_then(|a| serde_json::to_string(a).ok())
                            .unwrap_or_default();
                        if let Some(s) = sig.as_deref() {
                            record_thought_signature(&self.provider_slug, Some(&call_id), s);
                        }
                        self.steps.insert(
                            idx,
                            InteractionsStepSlot {
                                step_type: st_type,
                                id: call_id,
                                name: fn_name,
                                args_buf: initial_args,
                                signature: sig,
                            },
                        );
                    }
                    _ => {}
                }
            }
            "step.delta" => {
                let Some(idx) = ev.get("index").and_then(Value::as_u64) else {
                    return;
                };
                let Some(delta) = ev.get("delta") else {
                    return;
                };
                let d_type = delta.get("type").and_then(Value::as_str).unwrap_or("");
                let Some(slot) = self.steps.get_mut(&idx) else {
                    return;
                };

                match (d_type, slot.step_type.as_str()) {
                    ("text", "model_output") => {
                        if let Some(t) = delta
                            .get("text")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                        {
                            self.text_acc.push_str(t);
                            out.push(Ok(StepEvent::TextDelta {
                                id: slot.id.clone(),
                                delta: t.to_string(),
                            }));
                        }
                    }
                    ("thought_summary", "thought") => {
                        if let Some(t) = delta
                            .pointer("/content/text")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                        {
                            self.reasoning_acc.push_str(t);
                            out.push(Ok(StepEvent::ReasoningDelta {
                                id: slot.id.clone(),
                                delta: t.to_string(),
                            }));
                        }
                    }
                    ("arguments_delta", "function_call") => {
                        if let Some(a) = delta.get("arguments").and_then(Value::as_str) {
                            slot.args_buf.push_str(a);
                        }
                    }
                    ("thought_signature", _) => {
                        if let Some(sig) = delta
                            .get("signature")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                        {
                            slot.signature = Some(sig.to_string());
                            let cid = (slot.step_type == "function_call")
                                .then_some(slot.id.as_str());
                            record_thought_signature(&self.provider_slug, cid, sig);
                        }
                    }
                    _ => {}
                }
            }
            "step.stop" => {
                let Some(idx) = ev.get("index").and_then(Value::as_u64) else {
                    return;
                };
                let Some(slot) = self.steps.remove(&idx) else {
                    return;
                };
                match slot.step_type.as_str() {
                    "thought" => {
                        out.push(Ok(StepEvent::ReasoningEnd { id: slot.id }));
                    }
                    "model_output" => {
                        out.push(Ok(StepEvent::TextEnd { id: slot.id }));
                    }
                    "function_call" => {
                        if let Some(s) = slot.signature.as_deref() {
                            record_thought_signature(&self.provider_slug, Some(&slot.id), s);
                        }
                        let args_val = if slot.args_buf.trim().is_empty() {
                            json!({})
                        } else {
                            serde_json::from_str::<Value>(&slot.args_buf)
                                .unwrap_or_else(|_| json!({ "_raw": slot.args_buf }))
                        };
                        let tc = ToolCall {
                            id: slot.id.clone(),
                            name: slot.name,
                            arguments: args_val,
                            result_id: Some(slot.id),
                        };
                        self.tool_calls.push(tc.clone());
                        out.push(Ok(StepEvent::ToolCall(tc)));
                    }
                    _ => {}
                }
            }
            "interaction.created" => {
                if let Some(id) = ev.pointer("/interaction/id").and_then(Value::as_str) {
                    self.interaction_id = Some(id.to_string());
                }
            }
            "interaction.status_update" => {
                if let Some(u) = ev.get("usage") {
                    self.update_usage(u);
                }
                if let Some(ct) = ev
                    .get("continuation_token")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    self.continuation_token = Some(ct.to_string());
                }
            }
            "interaction.completed" => {
                let Some(inter) = ev.get("interaction") else {
                    return;
                };
                if let Some(id) = inter.get("id").and_then(Value::as_str) {
                    self.interaction_id = Some(id.to_string());
                }
                if let Some(u) = inter.get("usage") {
                    self.update_usage(u);
                }
                if let Some(ct) = inter
                    .get("continuation_token")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    self.continuation_token = Some(ct.to_string());
                }
                let status = inter
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("completed");
                if status == "requires_continuation" {
                    self.requires_continuation = true;
                    return;
                }
                if matches!(status, "failed" | "cancelled") {
                    let msg = inter
                        .get("errors")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|e| e.get("message").and_then(Value::as_str))
                                .collect::<Vec<_>>()
                                .join("; ")
                        })
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| format!("Google Interactions {status}"));
                    self.finished = true;
                    out.push(Err(laravel::Error::msg(msg)));
                    return;
                }

                let finish_reason = if status == "requires_action" || !self.tool_calls.is_empty() {
                    FinishReason::ToolCalls
                } else if status == "incomplete" {
                    FinishReason::Length
                } else {
                    FinishReason::Stop
                };
                self.finished = true;
                out.push(Ok(StepEvent::Usage(self.usage.clone())));
                out.push(Ok(StepEvent::Finish(StepResponse {
                    text: self.text_acc.clone(),
                    reasoning: self.reasoning_acc.clone(),
                    tool_calls: self.tool_calls.clone(),
                    finish_reason,
                    raw_finish_reason: Some(status.to_string()),
                    usage: self.usage.clone(),
                    provider: self.provider_slug.clone(),
                    model: self.model_id.clone(),
                    response_id: self.interaction_id.clone(),
                    continuation_token: self.continuation_token.clone(),
                    replay_blocks: Vec::new(),
                    citations: Vec::new(),
                })));
            }
            "error" => {
                let msg = ev
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| ev.to_string());
                self.finished = true;
                out.push(Err(laravel::Error::msg(format!(
                    "Google AI Plan stream error: {msg}"
                ))));
            }
            _ => {}
        }
    }

    fn flush_eof(&mut self, out: &mut Vec<laravel::Result<StepEvent>>) {
        if self.finished {
            return;
        }
        let remaining: Vec<(u64, InteractionsStepSlot)> = self.steps.drain().collect();
        for (_, slot) in remaining {
            match slot.step_type.as_str() {
                "thought" => out.push(Ok(StepEvent::ReasoningEnd { id: slot.id })),
                "model_output" => out.push(Ok(StepEvent::TextEnd { id: slot.id })),
                "function_call" => {
                    let args_val = serde_json::from_str::<Value>(&slot.args_buf)
                        .unwrap_or_else(|_| json!({}));
                    let tc = ToolCall {
                        id: slot.id.clone(),
                        name: slot.name,
                        arguments: args_val,
                        result_id: Some(slot.id),
                    };
                    self.tool_calls.push(tc.clone());
                    out.push(Ok(StepEvent::ToolCall(tc)));
                }
                _ => {}
            }
        }
        self.finished = true;
        let finish_reason = if !self.tool_calls.is_empty() {
            FinishReason::ToolCalls
        } else {
            FinishReason::Stop
        };
        out.push(Ok(StepEvent::Usage(self.usage.clone())));
        out.push(Ok(StepEvent::Finish(StepResponse {
            text: self.text_acc.clone(),
            reasoning: self.reasoning_acc.clone(),
            tool_calls: self.tool_calls.clone(),
            finish_reason,
            raw_finish_reason: None,
            usage: self.usage.clone(),
            provider: self.provider_slug.clone(),
            model: self.model_id.clone(),
            response_id: self.interaction_id.clone(),
            continuation_token: self.continuation_token.clone(),
            replay_blocks: Vec::new(),
            citations: Vec::new(),
        })));
    }
}

impl TextProvider for GoogleAiPlanInteractionsProvider {
    async fn stream_step(&self, request: &StepRequest) -> laravel::Result<StepStream> {
        let url = self.endpoint();
        let mut token = self
            .resolve_fresh_token(false)
            .await
            .map_err(laravel::Error::msg)?;
        let payload = self.build_interactions_payload(request, request.continuation_token.as_deref());

        // Google's partner retry rules (`google-ai-plan.ts` lines 225-255):
        // - 401 -> DPoP refresh once and replay immediately
        // - 503 / 504 -> 2 retries with 2s then 4s backoff
        let mut refreshed_401 = false;
        let mut transient_attempt = 0usize;
        const MAX_INTERACTIONS_RETRIES: usize = 3;

        let resp = loop {
            let send_res = shared_google_stream_client()
                .post(&url)
                .bearer_auth(token.trim())
                .header(reqwest::header::USER_AGENT, GOOGLE_AI_PLAN_ATTRIBUTION_UA)
                .header(reqwest::header::ACCEPT, "text/event-stream")
                .json(&payload)
                .send()
                .await;

            let http_res = match send_res {
                Ok(r) => r,
                Err(net_err) => {
                    if transient_attempt < MAX_INTERACTIONS_RETRIES {
                        let delay_ms = compute_google_retry_delay_ms(transient_attempt, None, "");
                        transient_attempt += 1;
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                        continue;
                    }
                    return Err(laravel::Error::msg(format!(
                        "Google AI Plan HTTP transport failed after {} retries: {}",
                        transient_attempt,
                        crate::jcode_providers::format_transport_error_chain(&net_err)
                    )));
                }
            };

            let status = http_res.status().as_u16();
            if (200..300).contains(&status) {
                break http_res;
            }
            if status == 401 && !refreshed_401 {
                refreshed_401 = true;
                token = self
                    .resolve_fresh_token(true)
                    .await
                    .map_err(laravel::Error::msg)?;
                continue;
            }
            let retry_after_hdr = http_res
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .map(ToOwned::to_owned);
            let err_body = http_res.text().await.unwrap_or_default();
            if is_retryable_google_http_status(status, &err_body)
                && transient_attempt < MAX_INTERACTIONS_RETRIES
            {
                let delay_ms = compute_google_retry_delay_ms(
                    transient_attempt,
                    retry_after_hdr.as_deref(),
                    &err_body,
                );
                transient_attempt += 1;
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                continue;
            }

            return Err(laravel::Error::msg(describe_google_ai_plan_http_error(
                status, &err_body,
            )));
        };

        let (wire_model, _) =
            resolve_google_ai_plan_model_and_effort(&request.model, request.reasoning);
        let provider_clone = self.clone();
        let req_clone = request.clone();
        let sse_state = InteractionsSseState::new(self.auth.provider_slug.clone(), wire_model);
        let (tx, rx) = tokio::sync::mpsc::channel::<laravel::Result<StepEvent>>(96);

        tokio::spawn(async move {
            let mut current_resp = resp;
            let mut state = sse_state;
            let mut hop_count = 0usize;

            loop {
                let mut byte_stream = current_resp.bytes_stream();
                let mut raw_buf = Vec::<u8>::new();
                let mut event_lines = Vec::<String>::new();
                let mut out_events = Vec::<laravel::Result<StepEvent>>::new();
                let mut transport_err: Option<String> = None;

                while let Some(chunk_res) = byte_stream.next().await {
                    match chunk_res {
                        Ok(chunk) => {
                            raw_buf.extend_from_slice(&chunk);
                            while let Some(nl) = raw_buf.iter().position(|&b| b == b'\n') {
                                let line = String::from_utf8_lossy(&raw_buf[..nl])
                                    .trim_end_matches('\r')
                                    .to_string();
                                raw_buf.drain(..=nl);
                                if line.is_empty() {
                                    if !event_lines.is_empty() {
                                        let joined = event_lines.join("\n");
                                        event_lines.clear();
                                        let tr = joined.trim();
                                        if !tr.is_empty() && tr != "[DONE]" {
                                            state.process_frame(tr, &mut out_events);
                                        }
                                    }
                                } else if let Some(rest) = line.strip_prefix("data:") {
                                    event_lines
                                        .push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
                                }
                            }
                            for ev in out_events.drain(..) {
                                if tx.send(ev).await.is_err() {
                                    return;
                                }
                            }
                            if state.finished {
                                break;
                            }
                        }
                        Err(e) => {
                            transport_err =
                                Some(crate::jcode_providers::format_transport_error_chain(&e));
                            break;
                        }
                    }
                }

                // Drain any residual SSE lines at EOF
                if !raw_buf.is_empty() {
                    let tail = String::from_utf8_lossy(&raw_buf).into_owned();
                    for l in tail.lines() {
                        if let Some(rest) = l.trim_end_matches('\r').strip_prefix("data:") {
                            event_lines.push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
                        }
                    }
                }
                if !event_lines.is_empty() {
                    let joined = event_lines.join("\n");
                    let tr = joined.trim();
                    if !tr.is_empty() && tr != "[DONE]" {
                        state.process_frame(tr, &mut out_events);
                    }
                }
                for ev in out_events.drain(..) {
                    if tx.send(ev).await.is_err() {
                        return;
                    }
                }
                if state.finished {
                    return;
                }

                // Multi-hop `continuation_token` resume (`requires_continuation` or mid-stream network drop!)
                if (state.requires_continuation || transport_err.is_some())
                    && hop_count < 3
                    && let Some(cont_tok) = state.continuation_token.clone()
                {
                    hop_count += 1;
                    state.requires_continuation = false;
                    let next_payload =
                        provider_clone.build_interactions_payload(&req_clone, Some(&cont_tok));
                    if let Ok(fresh_tok) = provider_clone.resolve_fresh_token(false).await
                        && let Ok(next_resp) = shared_google_stream_client()
                            .post(&provider_clone.endpoint())
                            .bearer_auth(fresh_tok.trim())
                            .header(reqwest::header::USER_AGENT, GOOGLE_AI_PLAN_ATTRIBUTION_UA)
                            .header(reqwest::header::ACCEPT, "text/event-stream")
                            .json(&next_payload)
                            .send()
                            .await
                        && next_resp.status().is_success()
                    {
                        current_resp = next_resp;
                        continue;
                    }
                }

                if let Some(err_str) = transport_err {
                    if !state.tool_calls.is_empty() || !state.text_acc.trim().is_empty() {
                        state.flush_eof(&mut out_events);
                        for ev in out_events {
                            let _ = tx.send(ev).await;
                        }
                    } else {
                        let _ = tx
                            .send(Err(laravel::Error::msg(format!(
                                "Google AI Plan SSE transport error: {err_str}"
                            ))))
                            .await;
                    }
                    return;
                }

                state.flush_eof(&mut out_events);
                for ev in out_events {
                    if tx.send(ev).await.is_err() {
                        return;
                    }
                }
                return;
            }
        });

        let stream = futures_util::stream::unfold(rx, |mut r| async move {
            r.recv().await.map(|item| (item, r))
        });
        Ok(Box::pin(stream))
    }
}

// ============================================================================
// Comprehensive Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use laravel::ai::Message;
    use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};

    #[test]
    fn test_dpop_es256_proof_generation_and_jwk_roundtrip() {
        let key = DpopDeviceKey::generate().expect("generate P-256 DPoP key");
        assert_eq!(key.kty, "EC");
        assert_eq!(key.crv, "P-256");

        let proof = key
            .sign_proof(
                "https://oauth2.googleapis.com/token?foo=bar",
                "jti-123",
                1_760_000_000,
                Some("server-nonce-1"),
            )
            .expect("sign DPoP proof");

        let parts: Vec<&str> = proof.split('.').collect();
        assert_eq!(parts.len(), 3);

        let header: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[0]).unwrap()).unwrap();
        assert_eq!(header["typ"], "dpop+jwt");
        assert_eq!(header["alg"], "ES256");
        assert!(header["jwk"].get("d").is_none(), "public JWK must not leak d");

        let claims: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
        assert_eq!(claims["htm"], "POST");
        assert_eq!(
            claims["htu"],
            "https://oauth2.googleapis.com/token",
            "RFC 9449 htu must strip query/fragment"
        );
        assert_eq!(claims["jti"], "jti-123");
        assert_eq!(claims["nonce"], "server-nonce-1");

        // Cryptographically verify the 64-byte raw R||S ES256 signature using SEC1 `0x04 || x || y`!
        let x_bytes = URL_SAFE_NO_PAD.decode(&key.x).unwrap();
        let y_bytes = URL_SAFE_NO_PAD.decode(&key.y).unwrap();
        let mut sec1 = vec![0x04];
        sec1.extend_from_slice(&x_bytes);
        sec1.extend_from_slice(&y_bytes);
        let sig_bytes = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
        assert_eq!(sig_bytes.len(), 64);

        let signing_input = format!("{}.{}", parts[0], parts[1]);
        let verifier = UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, &sec1);
        verifier
            .verify(signing_input.as_bytes(), &sig_bytes)
            .expect("ES256 raw R||S signature must verify cleanly");
    }

    #[test]
    fn test_oauth_authorize_urls_for_antigravity_and_google_ai_plan() {
        let agy = build_google_oauth_session_for_redirect(
            ANTIGRAVITY_PROVIDER_SLUG,
            "mock-agy-desktop-client-id",
            "mock-agy-desktop-secret",
            "http://127.0.0.1:51121/oauth-callback",
            51121,
            true,
        )
        .unwrap();
        assert!(agy.authorize_url.contains("mock-agy-desktop-client-id"));
        assert!(agy.authorize_url.contains("code_challenge_method=S256"));
        assert!(agy.authorize_url.contains("experimentsandconfigs"));

        let gplan = build_google_oauth_session_for_redirect(
            GOOGLE_AI_PLAN_PROVIDER_SLUG,
            "mock-gplan-desktop-client-id",
            "mock-gplan-desktop-secret",
            "http://127.0.0.1:54321/oauth2callback",
            54321,
            true,
        )
        .unwrap();
        assert!(gplan.authorize_url.contains("mock-gplan-desktop-client-id"));
        assert!(
            gplan
                .authorize_url
                .contains("generative-language.peruserquota")
        );
        assert!(gplan.dpop_key.is_some());
        assert!(gplan.oidc_nonce.is_some());
    }

    #[test]
    fn test_antigravity_model_remap_thinking_config_and_quota_parser() {
        assert_eq!(
            effective_antigravity_model("gemini-3.1-pro-high"),
            "gemini-pro-agent"
        );
        assert_eq!(
            effective_antigravity_model("gemini-4-neon-xhigh"),
            "gemini-4-neon-xhigh"
        );

        let neon_high = build_code_assist_thinking_config(
            "gemini-4-neon-high",
            ReasoningEffort::High,
            CodeAssistThinkingMode::Full,
        )
        .unwrap();
        assert_eq!(neon_high["includeThoughts"], true);
        assert_eq!(neon_high["thinkingLevel"], "HIGH");

        let neon_xhigh = build_code_assist_thinking_config(
            "gemini-4-neon-xhigh",
            ReasoningEffort::High,
            CodeAssistThinkingMode::Full,
        )
        .unwrap();
        assert_eq!(neon_xhigh["includeThoughts"], true);
        assert_eq!(neon_xhigh["thinkingBudget"], -1);
        assert!(neon_xhigh.get("thinkingLevel").is_none());

        let sample = json!({
            "defaultAgentModelId": "gemini-4-neon-high",
            "models": {
                "gemini-4-neon-high": {
                    "displayName": "Gemini 4 Neon (High)",
                    "recommended": true,
                    "quotaInfo": { "remainingFraction": 0.84, "resetTime": "2026-12-26T08:00:00Z" }
                },
                "gemini-3-flash": {
                    "displayName": "Gemini 3 Flash",
                    "recommended": true,
                    "quotaInfo": { "remainingFraction": 1.0 }
                },
                "chat_internal": {}
            }
        });
        let (cat, def_id, qmap) = parse_antigravity_available_models_payload(&sample).unwrap();
        assert_eq!(def_id.as_deref(), Some("gemini-4-neon-high"));
        assert_eq!(cat.models[0], "gemini-4-neon-high");
        assert_eq!(qmap["gemini-4-neon-high"].remaining_pct, Some(84));
        assert!(!cat.models.iter().any(|m| m == "chat_internal"));
    }

    #[test]
    fn test_google_ai_plan_model_normalization_and_schema_sanitizers() {
        let (m1, lvl1) =
            resolve_google_ai_plan_model_and_effort("gemini-4-neon-high", ReasoningEffort::Medium);
        assert_eq!(m1, "gemini-4-neon");
        assert_eq!(lvl1, Some("high"));

        let (m2, lvl2) =
            resolve_google_ai_plan_model_and_effort("gemini-helium", ReasoningEffort::High);
        assert_eq!(m2, "gemini-helium");
        assert_eq!(lvl2, Some("high"));

        let raw_schema = json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "radius": { "type": "number", "minimum": 0.1, "maximum": 100.0 },
                "mode": { "anyOf": [{ "type": "string" }, { "type": "null" }] }
            },
            "required": ["radius", "nonexistent_ghost_field"]
        });
        let ca_clean = sanitize_code_assist_tool_schema(&raw_schema);
        assert!(ca_clean.get("additionalProperties").is_none());
        assert!(ca_clean["properties"]["radius"].get("minimum").is_none());
        assert_eq!(ca_clean["required"], json!(["radius"]));

        let inter_clean = sanitize_interactions_tool_schema(&raw_schema);
        assert!(inter_clean.get("$schema").is_none());
        assert_eq!(inter_clean["required"], json!(["radius"]));
    }

    #[tokio::test]
    async fn test_code_assist_and_google_ai_plan_sse_streaming_end_to_end() {
        let tmp = std::env::temp_dir().join(format!("omnirattle_google_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let store = Arc::new(StudioStore::open(&tmp.join("test.sqlite3"), "unit-key").unwrap());

        // 1. Mock Antigravity Cloud Code `v1internal:streamGenerateContent?alt=sse` server
        let agy_listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let agy_port = agy_listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut sock, _) = agy_listener.accept().await.unwrap();
            let mut buf = vec![0u8; 8192];
            let n = sock.read(&mut buf).await.unwrap();
            let req_str = String::from_utf8_lossy(&buf[..n]);
            assert!(req_str.contains("/v1internal:streamGenerateContent?alt=sse"));
            assert!(req_str.contains("antigravity/hub/"));
            let sse_body = concat!(
                "data: {\"response\":{\"modelVersion\":\"gemini-4-neon-high\",\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"Analyzing Rattle manifold...\",\"thought\":true}]}}]}}\r\n\r\n",
                "data: {\"response\":{\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"functionCall\":{\"id\":\"c_agy_1\",\"name\":\"evaluate_workspace_script\",\"args\":{\"render\":true}},\"thoughtSignature\":\"sig_agy_99\"}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":20,\"candidatesTokenCount\":8,\"thoughtsTokenCount\":14}}}\r\n\r\n"
            );
            let http = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse_body.len(),
                sse_body
            );
            sock.write_all(http.as_bytes()).await.unwrap();
        });

        let agy_provider = GoogleCodeAssistTextProvider {
            store: store.clone(),
            auth: DecryptedProviderAuth {
                provider_slug: ANTIGRAVITY_PROVIDER_SLUG.into(),
                display_name: ANTIGRAVITY_DISPLAY_NAME.into(),
                auth_kind: ANTIGRAVITY_AUTH_KIND.into(),
                base_url: format!("http://127.0.0.1:{agy_port}"),
                default_model: "gemini-4-neon-high".into(),
                access_secret: "ya29.mock_agy_token".into(),
                refresh_token: None,
                account_id: Some("tester@gmail.com|mock-proj-123".into()),
                token_expires_at: Some(now_unix_secs() + 3600),
                extra_options_json: "{}".into(),
            },
            event_bus: None,
        };

        let make_req = |prov: &str, model: &str, prompt: &str, effort: ReasoningEffort| StepRequest {
            provider: prov.to_string(),
            model: model.to_string(),
            instructions: Some("You are OmniRattle DirectorBunny.".into()),
            messages: vec![Message::user(prompt)],
            tools: Vec::new(),
            tool_choice: None,
            response_format: ResponseFormat::Text,
            max_tokens: Some(1024),
            temperature: Some(0.2),
            top_p: None,
            stop_sequences: Vec::new(),
            reasoning: effort,
            cache_instructions: false,
            cache_tool_definitions: false,
            continuation_token: None,
            timeout: Some(Duration::from_secs(15)),
            provider_options: Default::default(),
        };

        let req = make_req(
            ANTIGRAVITY_PROVIDER_SLUG,
            "gemini-4-neon-high",
            "Build a celadon cup",
            ReasoningEffort::High,
        );
        let agy_resp = agy_provider
            .generate_step(&req)
            .await
            .expect("AGY stream generate_step");
        assert_eq!(agy_resp.finish_reason, FinishReason::ToolCalls);
        assert_eq!(agy_resp.reasoning, "Analyzing Rattle manifold...");
        assert_eq!(agy_resp.tool_calls.len(), 1);
        assert_eq!(agy_resp.tool_calls[0].name, "evaluate_workspace_script");
        assert_eq!(agy_resp.usage.input_tokens, 20);
        assert_eq!(agy_resp.usage.output_tokens, 22);
        assert_eq!(
            lookup_thought_signature(ANTIGRAVITY_PROVIDER_SLUG, "c_agy_1").as_deref(),
            Some("sig_agy_99")
        );

        // 2. Mock OpenCode Google AI Plan `/v1beta/interactions:createPerUserQuota` SSE server
        let gplan_listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let gplan_port = gplan_listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut sock, _) = gplan_listener.accept().await.unwrap();
            let mut buf = vec![0u8; 8192];
            let n = sock.read(&mut buf).await.unwrap();
            let req_str = String::from_utf8_lossy(&buf[..n]);
            assert!(req_str.contains("/v1beta/interactions:createPerUserQuota"));
            assert!(req_str.contains("opencode/"));
            assert!(req_str.contains("\"model\":\"gemini-4-neon\""));
            let sse_body = concat!(
                "data: {\"event_type\":\"step.start\",\"index\":0,\"step\":{\"type\":\"thought\"}}\n\n",
                "data: {\"event_type\":\"step.delta\",\"index\":0,\"delta\":{\"type\":\"thought_summary\",\"content\":{\"type\":\"text\",\"text\":\"Checking per-user quota scene...\"}}}\n\n",
                "data: {\"event_type\":\"step.stop\",\"index\":0}\n\n",
                "data: {\"event_type\":\"step.start\",\"index\":1,\"step\":{\"type\":\"model_output\"}}\n\n",
                "data: {\"event_type\":\"step.delta\",\"index\":1,\"delta\":{\"type\":\"text\",\"text\":\"READY_FROM_GOOGLE_AI_PLAN\"}}\n\n",
                "data: {\"event_type\":\"step.stop\",\"index\":1}\n\n",
                "data: {\"event_type\":\"interaction.completed\",\"interaction\":{\"id\":\"int_1\",\"status\":\"completed\",\"usage\":{\"total_input_tokens\":12,\"total_output_tokens\":6,\"total_thought_tokens\":9}}}\n\n"
            );
            let http = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse_body.len(),
                sse_body
            );
            sock.write_all(http.as_bytes()).await.unwrap();
        });

        let gplan_provider = GoogleAiPlanInteractionsProvider {
            store: store.clone(),
            auth: DecryptedProviderAuth {
                provider_slug: GOOGLE_AI_PLAN_PROVIDER_SLUG.into(),
                display_name: GOOGLE_AI_PLAN_DISPLAY_NAME.into(),
                auth_kind: GOOGLE_AI_PLAN_AUTH_KIND.into(),
                base_url: format!("http://127.0.0.1:{gplan_port}/v1beta"),
                default_model: "gemini-4-neon-high".into(),
                access_secret: "ya29.mock_gplan_token".into(),
                refresh_token: None,
                account_id: Some("ultra@gmail.com".into()),
                token_expires_at: Some(now_unix_secs() + 3600),
                extra_options_json: "{}".into(),
            },
            event_bus: None,
        };

        let gplan_req = make_req(
            GOOGLE_AI_PLAN_PROVIDER_SLUG,
            "gemini-4-neon-high",
            "Ping",
            ReasoningEffort::High,
        );
        let gplan_resp = gplan_provider
            .generate_step(&gplan_req)
            .await
            .expect("Google AI Plan stream generate_step");
        assert_eq!(gplan_resp.finish_reason, FinishReason::Stop);
        assert_eq!(gplan_resp.text, "READY_FROM_GOOGLE_AI_PLAN");
        assert_eq!(gplan_resp.reasoning, "Checking per-user quota scene...");
        assert_eq!(gplan_resp.usage.input_tokens, 12);
        assert_eq!(gplan_resp.usage.output_tokens, 15);
        assert_eq!(gplan_resp.usage.reasoning_tokens, Some(9));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_google_retry_classification_backoff_and_endpoint_failover() {
        assert_eq!(
            alternate_antigravity_endpoint("https://daily-cloudcode-pa.googleapis.com"),
            "https://cloudcode-pa.googleapis.com"
        );
        assert_eq!(
            alternate_antigravity_endpoint("https://cloudcode-pa.googleapis.com"),
            "https://daily-cloudcode-pa.googleapis.com"
        );

        assert!(is_retryable_google_http_status(503, "Service Unavailable"));
        assert!(is_retryable_google_http_status(504, "Gateway Timeout"));
        let burst_429 = r#"{"error":{"code":429,"status":"RESOURCE_EXHAUSTED","details":[{"retryDelay":"2.5s"}]}}"#;
        assert!(is_retryable_google_http_status(429, burst_429));
        assert_eq!(compute_google_retry_delay_ms(0, None, burst_429), 2500);
        assert_eq!(compute_google_retry_delay_ms(0, Some("4"), ""), 4000);

        let monthly_exhausted = r#"{"error":{"code":429,"message":"Google AI plan monthly quota exhausted"}}"#;
        assert!(!is_retryable_google_http_status(429, monthly_exhausted));
        assert!(!is_retryable_google_http_status(401, "Unauthorized"));
    }
}
