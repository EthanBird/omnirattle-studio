//! Multi-Provider Encrypted Credential Vault, Real HTTP OAuth 2.0 PKCE Exchange/Refresh,
//! and `jcode`-style Local CLI Auth Discovery (`~/.codex/auth.json`, `~/.claude/`, Env Vars).
//!
//! Security Invariant: Raw tokens, API keys, and refresh tokens are NEVER printed to logs
//! or returned unmasked over HTTP endpoints; all stored secrets use AES-256-GCM at rest.

use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, KeyInit},
};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::Duration;

/// Official public OAuth client ID used by OpenAI Codex CLI PKCE flows.
pub const OPENAI_CODEX_PUBLIC_CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
pub const OPENAI_OAUTH_AUTHORIZE_URL: &str = "https://auth.openai.com/oauth/authorize";
pub const OPENAI_OAUTH_TOKEN_URL: &str = "https://auth.openai.com/oauth/token";
pub const CHATGPT_CODEX_RESPONSES_BASE_URL: &str = "https://chatgpt.com/backend-api/codex";

#[derive(Clone)]
pub struct SecretCipher {
    key_bytes: [u8; 32],
}

impl SecretCipher {
    pub fn from_master_phrase(phrase: &str) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(b"omnirattle-vault-v3:");
        hasher.update(phrase.as_bytes());
        let digest = hasher.finalize();
        let mut key_bytes = [0u8; 32];
        key_bytes.copy_from_slice(&digest);
        Self { key_bytes }
    }

    pub fn encrypt(&self, plaintext: &str) -> Result<Vec<u8>, String> {
        let cipher = Aes256Gcm::new_from_slice(&self.key_bytes)
            .map_err(|e| format!("Cipher init error: {e}"))?;
        let mut nonce_bytes = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let mut ciphertext = cipher
            .encrypt(nonce, plaintext.as_bytes())
            .map_err(|e| format!("AES-GCM encrypt failed: {e}"))?;
        let mut out = Vec::with_capacity(12 + ciphertext.len());
        out.extend_from_slice(&nonce_bytes);
        out.append(&mut ciphertext);
        Ok(out)
    }

    pub fn decrypt(&self, blob: &[u8]) -> Result<String, String> {
        if blob.len() < 13 {
            return Err("Encrypted secret blob too short".into());
        }
        let cipher = Aes256Gcm::new_from_slice(&self.key_bytes)
            .map_err(|e| format!("Cipher init error: {e}"))?;
        let nonce = Nonce::from_slice(&blob[..12]);
        let plain = cipher
            .decrypt(nonce, &blob[12..])
            .map_err(|_| "AES-GCM authentication tag mismatch".to_string())?;
        String::from_utf8(plain).map_err(|e| format!("UTF-8 decode error: {e}"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuthPkceChallenge {
    pub client_id: String,
    pub state: String,
    pub code_verifier: String,
    pub code_challenge: String,
    pub authorize_url: String,
    pub redirect_uri: String,
}

impl OAuthPkceChallenge {
    pub fn generate(client_id: &str, auth_endpoint: &str, redirect_uri: &str) -> Self {
        let mut verifier_raw = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut verifier_raw);
        let code_verifier = URL_SAFE_NO_PAD.encode(verifier_raw);

        let mut sha = Sha256::new();
        sha.update(code_verifier.as_bytes());
        let code_challenge = URL_SAFE_NO_PAD.encode(sha.finalize());

        let mut state_raw = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut state_raw);
        let state = URL_SAFE_NO_PAD.encode(state_raw);

        let authorize_url = format!(
            "{auth_endpoint}?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}&code_challenge={}&code_challenge_method=S256&codex_cli_simplified_flow=true&id_token_add_organizations=true",
            urlencoding::encode(client_id),
            urlencoding::encode(redirect_uri),
            urlencoding::encode("openid profile email offline_access"),
            urlencoding::encode(&state),
            urlencoding::encode(&code_challenge),
        );

        Self {
            client_id: client_id.to_string(),
            state,
            code_verifier,
            code_challenge,
            authorize_url,
            redirect_uri: redirect_uri.to_string(),
        }
    }

    pub fn parse_pasted_callback_or_code(raw_input: &str) -> Result<(String, Option<String>), String> {
        let trimmed = raw_input.trim();
        if trimmed.is_empty() {
            return Err("Empty OAuth callback input".into());
        }
        if trimmed.contains("code=") {
            let query = trimmed.split('?').nth(1).unwrap_or(trimmed);
            let query = query.split('#').next().unwrap_or(query);
            let mut code = None;
            let mut state = None;
            for pair in query.split('&') {
                let mut kv = pair.splitn(2, '=');
                let k = kv.next().unwrap_or("");
                let v = kv.next().unwrap_or("");
                let decoded = urlencoding::decode(v)
                    .map(|s| s.into_owned())
                    .unwrap_or_else(|_| v.to_string());
                match k {
                    "code" => code = Some(decoded),
                    "state" => state = Some(decoded),
                    _ => {}
                }
            }
            if let Some(c) = code {
                return Ok((c, state));
            }
        }
        Ok((trimmed.to_string(), None))
    }
}

#[derive(Debug, Clone)]
pub struct ExchangedOAuthTokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub account_id: Option<String>,
    pub expires_at_unix: Option<i64>,
}

/// Extracts `chatgpt_account_id` and `exp` from a JWT payload without logging raw token data.
pub fn extract_jwt_account_and_exp(jwt: &str) -> (Option<String>, Option<i64>) {
    let parts: Vec<&str> = jwt.split('.').collect();
    if parts.len() < 2 {
        return (None, None);
    }
    let mut b64 = parts[1].replace('-', "+").replace('_', "/");
    while b64.len() % 4 != 0 {
        b64.push('=');
    }
    let Ok(bytes) = STANDARD.decode(&b64) else {
        return (None, None);
    };
    let Ok(claims) = serde_json::from_slice::<Value>(&bytes) else {
        return (None, None);
    };
    let exp = claims.get("exp").and_then(Value::as_i64);
    let acct = claims
        .get("https://api.openai.com/auth")
        .and_then(|a| a.get("chatgpt_account_id"))
        .and_then(Value::as_str)
        .or_else(|| claims.get("chatgpt_account_id").and_then(Value::as_str))
        .map(ToOwned::to_owned);
    (acct, exp)
}

/// Performs real OAuth 2.0 PKCE `authorization_code` HTTP token exchange against `token_endpoint`.
/// Also supports direct pasted Bearer JWT access tokens if the user pastes an already-exchanged token.
pub async fn exchange_oauth_pkce_code(
    token_endpoint: &str,
    challenge: &OAuthPkceChallenge,
    code_or_jwt: &str,
) -> Result<ExchangedOAuthTokens, String> {
    // Allow direct JWT paste fallback (`eyJ...`) for air-gapped / pre-authenticated setups
    if code_or_jwt.starts_with("eyJ") && code_or_jwt.matches('.').count() >= 2 {
        let (acct, exp) = extract_jwt_account_and_exp(code_or_jwt);
        return Ok(ExchangedOAuthTokens {
            access_token: code_or_jwt.to_string(),
            refresh_token: None,
            account_id: acct,
            expires_at_unix: exp,
        });
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("HTTP client init failed: {e}"))?;

    let form = [
        ("grant_type", "authorization_code"),
        ("client_id", challenge.client_id.as_str()),
        ("code", code_or_jwt),
        ("redirect_uri", challenge.redirect_uri.as_str()),
        ("code_verifier", challenge.code_verifier.as_str()),
    ];

    let resp = client
        .post(token_endpoint)
        .form(&form)
        .send()
        .await
        .map_err(|e| format!("OAuth PKCE token HTTP request failed: {e}"))?;

    let status = resp.status();
    let payload: Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid OAuth token JSON (HTTP {status}): {e}"))?;

    if !status.is_success() {
        let err_desc = payload
            .get("error_description")
            .or_else(|| payload.get("error"))
            .and_then(Value::as_str)
            .unwrap_or("OAuth authorization_code exchange rejected");
        return Err(format!("OAuth HTTP {status}: {err_desc}"));
    }

    let access_token = payload
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "OAuth response missing `access_token`".to_string())?
        .to_string();
    let refresh_token = payload
        .get("refresh_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let (mut account_id, mut expires_at) = extract_jwt_account_and_exp(&access_token);
    if account_id.is_none() {
        if let Some(id_tok) = payload.get("id_token").and_then(Value::as_str) {
            let (id_acct, _) = extract_jwt_account_and_exp(id_tok);
            account_id = id_acct;
        }
    }
    if expires_at.is_none() {
        if let Some(secs) = payload.get("expires_in").and_then(Value::as_i64) {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            expires_at = Some(now + secs);
        }
    }

    Ok(ExchangedOAuthTokens {
        access_token,
        refresh_token,
        account_id,
        expires_at_unix: expires_at,
    })
}

/// Renews an expired OAuth 2.0 `access_token` using `grant_type=refresh_token`.
pub async fn refresh_oauth_access_token(
    token_endpoint: &str,
    client_id: &str,
    refresh_token: &str,
) -> Result<ExchangedOAuthTokens, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("HTTP client init failed: {e}"))?;

    let form = [
        ("grant_type", "refresh_token"),
        ("client_id", client_id),
        ("refresh_token", refresh_token),
    ];

    let resp = client
        .post(token_endpoint)
        .form(&form)
        .send()
        .await
        .map_err(|e| format!("OAuth refresh HTTP request failed: {e}"))?;

    let status = resp.status();
    let payload: Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid OAuth refresh JSON (HTTP {status}): {e}"))?;

    if !status.is_success() {
        let err_desc = payload
            .get("error_description")
            .or_else(|| payload.get("error"))
            .and_then(Value::as_str)
            .unwrap_or("OAuth refresh_token rejected");
        return Err(format!("OAuth refresh HTTP {status}: {err_desc}"));
    }

    let access_token = payload
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Refresh response missing `access_token`".to_string())?
        .to_string();
    let next_refresh = payload
        .get("refresh_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| Some(refresh_token.to_string()));
    let (account_id, mut expires_at) = extract_jwt_account_and_exp(&access_token);
    if expires_at.is_none() {
        if let Some(secs) = payload.get("expires_in").and_then(Value::as_i64) {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            expires_at = Some(now + secs);
        }
    }

    Ok(ExchangedOAuthTokens {
        access_token,
        refresh_token: next_refresh,
        account_id,
        expires_at_unix: expires_at,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderSummaryView {
    pub provider_slug: String,
    pub display_name: String,
    pub auth_kind: String,
    pub base_url: String,
    pub default_model: String,
    pub is_connected: bool,
    pub masked_credential: String,
    pub token_expires_at: Option<i64>,
    pub account_id: Option<String>,
    #[serde(default)]
    pub extra_options_json: String,
    #[serde(default)]
    pub discovered_models: Vec<String>,
}

/// Masked summary of a detected local CLI or environment credential (`jcode`-style zero-leak discovery).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedLocalCliAuth {
    pub source_id: String,
    pub source_label: String,
    pub provider_slug: String,
    pub display_name: String,
    pub auth_kind: String,
    pub base_url: String,
    pub detected_model: String,
    pub masked_preview: String,
    pub has_refresh_token: bool,
    pub has_account_id: bool,
}

pub struct ImportedLocalCliSecret {
    pub meta: DetectedLocalCliAuth,
    pub access_secret: String,
    pub refresh_token: Option<String>,
    pub account_id: Option<String>,
    pub expires_at: Option<i64>,
}

fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

fn read_codex_configured_model(codex_dir: &std::path::Path) -> Option<String> {
    let cfg_txt = std::fs::read_to_string(codex_dir.join("config.toml")).ok()?;
    for line in cfg_txt.lines() {
        let tr = line.trim();
        if let Some(rest) = tr.strip_prefix("model") {
            let rest = rest.trim_start();
            if let Some(val) = rest.strip_prefix('=') {
                let clean = val.trim().trim_matches('"').trim_matches('\'');
                if !clean.is_empty() {
                    return Some(clean.to_string());
                }
            }
        }
    }
    None
}

/// Discovers local CLI credentials (`~/.codex/auth.json`, `~/.claude/.credentials.json`, and standard
/// environment variables), returning ONLY masked summaries for explicit 1-click user import.
pub fn discover_local_cli_credentials() -> Vec<ImportedLocalCliSecret> {
    let mut found = Vec::new();

    if let Some(home) = user_home_dir() {
        // 1. OpenAI Codex CLI (`~/.codex/auth.json`)
        let codex_dir = home.join(".codex");
        let codex_auth_path = codex_dir.join("auth.json");
        if let Ok(raw) = std::fs::read_to_string(&codex_auth_path) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                let cfg_model = read_codex_configured_model(&codex_dir)
                    .unwrap_or_else(|| "gpt-6.3-astra".to_string());

                if let Some(tokens) = v.get("tokens") {
                    if let Some(acc) = tokens
                        .get("access_token")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        let refresh = tokens
                            .get("refresh_token")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .map(ToOwned::to_owned);
                        let (jwt_acct, exp) = extract_jwt_account_and_exp(acc);
                        let acct = tokens
                            .get("account_id")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .map(ToOwned::to_owned)
                            .or(jwt_acct);

                        found.push(ImportedLocalCliSecret {
                            meta: DetectedLocalCliAuth {
                                source_id: "codex_cli_oauth".into(),
                                source_label: "Local Codex CLI (~/.codex/auth.json OAuth)".into(),
                                provider_slug: "chatgpt-oauth".into(),
                                display_name: "ChatGPT / Codex OAuth (PKCE)".into(),
                                auth_kind: "codex_oauth".into(),
                                base_url: CHATGPT_CODEX_RESPONSES_BASE_URL.into(),
                                detected_model: cfg_model.clone(),
                                masked_preview: mask_secret(acc),
                                has_refresh_token: refresh.is_some(),
                                has_account_id: acct.is_some(),
                            },
                            access_secret: acc.to_string(),
                            refresh_token: refresh,
                            account_id: acct,
                            expires_at: exp,
                        });
                    }
                }

                if let Some(api_k) = v
                    .get("OPENAI_API_KEY")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    found.push(ImportedLocalCliSecret {
                        meta: DetectedLocalCliAuth {
                            source_id: "codex_cli_apikey".into(),
                            source_label: "Local Codex CLI (~/.codex/auth.json API Key)".into(),
                            provider_slug: "openai".into(),
                            display_name: "OpenAI Responses API".into(),
                            auth_kind: "api_key".into(),
                            base_url: "https://api.openai.com/v1".into(),
                            detected_model: cfg_model,
                            masked_preview: mask_secret(api_k),
                            has_refresh_token: false,
                            has_account_id: false,
                        },
                        access_secret: api_k.to_string(),
                        refresh_token: None,
                        account_id: None,
                        expires_at: None,
                    });
                }
            }
        }

        // 2. Claude Code CLI (`~/.claude/.credentials.json`)
        let claude_path = home.join(".claude").join(".credentials.json");
        if let Ok(raw) = std::fs::read_to_string(&claude_path) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                if let Some(tok) = v
                    .get("claudeAiOauth")
                    .and_then(|o| o.get("accessToken"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    let refresh = v
                        .get("claudeAiOauth")
                        .and_then(|o| o.get("refreshToken"))
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned);
                    found.push(ImportedLocalCliSecret {
                        meta: DetectedLocalCliAuth {
                            source_id: "claude_cli_oauth".into(),
                            source_label: "Local Claude Code (~/.claude/.credentials.json)".into(),
                            provider_slug: "anthropic".into(),
                            display_name: "Anthropic Claude".into(),
                            auth_kind: "api_key".into(),
                            base_url: "https://api.anthropic.com/v1".into(),
                            detected_model: "claude-opus-5-6".into(),
                            masked_preview: mask_secret(tok),
                            has_refresh_token: refresh.is_some(),
                            has_account_id: false,
                        },
                        access_secret: tok.to_string(),
                        refresh_token: refresh,
                        account_id: None,
                        expires_at: None,
                    });
                }
            }
        }

        // 3. `1jehuang/jcode` Provider Env Files (`~/.jcode/<provider>.env`)
        let jcode_dir = home.join(".jcode");
        if jcode_dir.is_dir() {
            for entry in crate::jcode_providers::JCODE_PROVIDER_CATALOG {
                if !entry.requires_api_key {
                    continue;
                }
                let env_path = jcode_dir.join(entry.jcode_env_file);
                if let Ok(raw) = std::fs::read_to_string(&env_path) {
                    let mut parsed_key: Option<String> = None;
                    for line in raw.lines() {
                        let tr = line.trim();
                        if tr.is_empty() || tr.starts_with('#') {
                            continue;
                        }
                        if let Some((k, v)) = tr.split_once('=') {
                            let k = k.trim().strip_prefix("export ").unwrap_or(k.trim());
                            let val = v.trim().trim_matches('"').trim_matches('\'');
                            if (k == entry.env_key || k.ends_with("_API_KEY") || k == "HF_TOKEN")
                                && !val.is_empty()
                            {
                                parsed_key = Some(val.to_string());
                                break;
                            }
                        } else if tr.len() >= 12 && !tr.contains(' ') {
                            parsed_key = Some(tr.to_string());
                            break;
                        }
                    }
                    if let Some(secret) = parsed_key {
                        found.push(ImportedLocalCliSecret {
                            meta: DetectedLocalCliAuth {
                                source_id: format!("jcode_env_{}", entry.slug),
                                source_label: format!(
                                    "Local jcode (~/.jcode/{})",
                                    entry.jcode_env_file
                                ),
                                provider_slug: entry.slug.into(),
                                display_name: entry.display_name.into(),
                                auth_kind: entry.auth_kind.into(),
                                base_url: entry.default_base_url.into(),
                                detected_model: entry.default_model.into(),
                                masked_preview: mask_secret(&secret),
                                has_refresh_token: false,
                                has_account_id: false,
                            },
                            access_secret: secret,
                            refresh_token: None,
                            account_id: None,
                            expires_at: None,
                        });
                    }
                }
            }

            // 3b. Local jcode Antigravity OAuth JSON (`~/.jcode/antigravity_oauth.json`)
            let jcode_agy_path = jcode_dir.join("antigravity_oauth.json");
            if let Ok(raw) = std::fs::read_to_string(&jcode_agy_path)
                && let Ok(v) = serde_json::from_str::<Value>(&raw)
                && let Some(acc) = v
                    .get("access_token")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
            {
                let refresh = v
                    .get("refresh_token")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(ToOwned::to_owned);
                let email = v.get("email").and_then(Value::as_str).unwrap_or("");
                let project_id = v.get("project_id").and_then(Value::as_str).unwrap_or("");
                let acct = if !email.is_empty() && !project_id.is_empty() {
                    Some(format!("{email}|{project_id}"))
                } else if !email.is_empty() {
                    Some(email.to_string())
                } else if !project_id.is_empty() {
                    Some(format!("|{project_id}"))
                } else {
                    None
                };
                let exp_unix = v.get("expires_at").and_then(Value::as_i64).map(|ms| {
                    if ms > 100_000_000_000 {
                        ms / 1000
                    } else {
                        ms
                    }
                });
                found.push(ImportedLocalCliSecret {
                    meta: DetectedLocalCliAuth {
                        source_id: "jcode_antigravity_oauth".into(),
                        source_label: "Local jcode (~/.jcode/antigravity_oauth.json)".into(),
                        provider_slug: "antigravity-oauth".into(),
                        display_name: "Google Antigravity (AGY) OAuth".into(),
                        auth_kind: "antigravity_oauth".into(),
                        base_url: "https://daily-cloudcode-pa.googleapis.com".into(),
                        detected_model: "gemini-4-neon-high".into(),
                        masked_preview: mask_secret(acc),
                        has_refresh_token: refresh.is_some(),
                        has_account_id: acct.is_some(),
                    },
                    access_secret: acc.trim().to_string(),
                    refresh_token: refresh,
                    account_id: acct,
                    expires_at: exp_unix,
                });
            }
        }

        // 4. OpenCode CLI Local Credential Store (`~/.local/share/opencode/auth.json`)
        let opencode_auth = home
            .join(".local")
            .join("share")
            .join("opencode")
            .join("auth.json");
        if let Ok(raw) = std::fs::read_to_string(&opencode_auth) {
            if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) {
                for (k, node) in map {
                    let key_val = node
                        .get("key")
                        .or_else(|| node.get("apiKey"))
                        .or_else(|| node.get("access"))
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty());
                    if let Some(sec) = key_val {
                        let mapped_slug = match k.as_str() {
                            "opencode-go" | "go" => "opencode-go",
                            "opencode" | "zen" => "opencode",
                            "minimax" | "minimaxi" => "minimax",
                            "deepseek" => "deepseek",
                            "openrouter" => "openrouter",
                            "kimi" | "moonshotai" => "kimi",
                            "zai" | "zhipu" => "zai",
                            other => other,
                        };
                        if let Some(cat) = crate::jcode_providers::find_catalog_entry(mapped_slug) {
                            let src_id = format!("opencode_cli_{}", cat.slug);
                            if !found.iter().any(|x| x.meta.source_id == src_id) {
                                found.push(ImportedLocalCliSecret {
                                    meta: DetectedLocalCliAuth {
                                        source_id: src_id,
                                        source_label: format!(
                                            "OpenCode CLI (auth.json · {})",
                                            cat.display_name
                                        ),
                                        provider_slug: cat.slug.into(),
                                        display_name: cat.display_name.into(),
                                        auth_kind: cat.auth_kind.into(),
                                        base_url: cat.default_base_url.into(),
                                        detected_model: cat.default_model.into(),
                                        masked_preview: mask_secret(sec),
                                        has_refresh_token: false,
                                        has_account_id: false,
                                    },
                                    access_secret: sec.trim().to_string(),
                                    refresh_token: None,
                                    account_id: None,
                                    expires_at: None,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // 5. Standard Process Environment Variables across all jcode-compatible providers
    for cat in crate::jcode_providers::JCODE_PROVIDER_CATALOG {
        if !cat.requires_api_key || cat.slug == "chatgpt-oauth" {
            continue;
        }
        if let Ok(val) = std::env::var(cat.env_key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                found.push(ImportedLocalCliSecret {
                    meta: DetectedLocalCliAuth {
                        source_id: format!("env_{}", cat.slug),
                        source_label: format!("Environment Variable (${})", cat.env_key),
                        provider_slug: cat.slug.into(),
                        display_name: format!("{} (Env)", cat.display_name),
                        auth_kind: cat.auth_kind.into(),
                        base_url: cat.default_base_url.into(),
                        detected_model: cat.default_model.into(),
                        masked_preview: mask_secret(trimmed),
                        has_refresh_token: false,
                        has_account_id: false,
                    },
                    access_secret: trimmed.to_string(),
                    refresh_token: None,
                    account_id: None,
                    expires_at: None,
                });
            }
        }
    }

    found
}

pub fn mask_secret(secret: &str) -> String {
    let chars: Vec<char> = secret.chars().collect();
    if chars.len() <= 10 {
        "••••••••".to_string()
    } else {
        let head: String = chars[..4].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}••••{tail}")
    }
}
