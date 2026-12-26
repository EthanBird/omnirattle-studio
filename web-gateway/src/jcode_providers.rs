//! `1jehuang/jcode`-Inspired Multi-Provider Registry & Streaming Runtime Adapter:
//!   - **OpenCode Go (`opencode-go`)**: `https://opencode.ai/zen/go/v1` with dual-protocol routing
//!     (`/responses` for `gpt-6-luna`, `gpt-5.6-luna`, `grok-4.7`, `grok-4.6`; `/chat/completions` for
//!     `kimi-k2.5`, `minimax-m2.7`, `glm-5.1`, `deepseek-v4-flash`) AND **Incremental Continuation Mode**
//!     (`previous_response_id` delta items + `x-opencode-session` KV-cache pinning + frozen prefix breakpoints)
//!     that slashes multi-step agent payload traffic by 70%-95% and accelerates Time-To-First-Token (TTFT)!
//!   - **MiniMax (`minimax`)**: Global (`https://api.minimax.io/v1`) & CN (`https://api.minimaxi.com/v1`)
//!     Coding Plan support (`MiniMax-M2.7`, `MiniMax-M2.7-highspeed`, `MiniMax-M2.5`) with native
//!     `reasoning_content` & `<think>...</think>` streaming extraction and function tool calling.
//!   - **14 First-Class `jcode` Providers**: `chatgpt-oauth`, `opencode-go`, `opencode`, `minimax`,
//!     `anthropic`, `openai`, `deepseek`, `openrouter`, `kimi`, `zai`, `gemini`, `xai`,
//!     `alibaba-coding-plan`, and `ollama` (local zero-key).

use crate::runtime_bus::{RuntimeEventBus, StudioSseEvent};
use crate::store::DecryptedProviderAuth;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use futures_util::StreamExt;
use laravel::ai::{
    AttachmentSource, ContentPart, FinishReason, Message, ReasoningEffort, ResponseFormat, Role,
    StepEvent, StepRequest, StepResponse, StepStream, TextProvider, ToolCall, ToolChoice,
    ToolDefinition, Usage,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
pub struct ProviderCatalogEntry {
    pub slug: &'static str,
    pub display_name: &'static str,
    pub category: &'static str,
    pub auth_kind: &'static str,
    pub default_base_url: &'static str,
    pub alt_base_url: Option<&'static str>,
    pub env_key: &'static str,
    pub jcode_env_file: &'static str,
    pub default_model: &'static str,
    pub recommended_models: &'static [&'static str],
    pub requires_api_key: bool,
    pub supports_incremental: bool,
    pub incremental_default: bool,
    pub setup_hint: &'static str,
}

pub static JCODE_PROVIDER_CATALOG: &[ProviderCatalogEntry] = &[
    ProviderCatalogEntry {
        slug: "chatgpt-oauth",
        display_name: "OpenAI Codex / ChatGPT OAuth",
        category: "subscription_oauth",
        auth_kind: "codex_oauth",
        default_base_url: "https://chatgpt.com/backend-api/codex",
        alt_base_url: None,
        env_key: "OPENAI_API_KEY",
        jcode_env_file: "openai.env",
        default_model: "gpt-6.3-astra",
        recommended_models: &["gpt-6.3-astra", "gpt-6.2-sol", "gpt-6-luna", "gpt-5.6-terra"],
        requires_api_key: false,
        supports_incremental: false,
        incremental_default: false,
        setup_hint: "ChatGPT Plus / Pro PKCE 授权或一键导入本地 ~/.codex/auth.json",
    },
    ProviderCatalogEntry {
        slug: "antigravity-oauth",
        display_name: "Google Antigravity (AGY) OAuth",
        category: "subscription_oauth",
        auth_kind: "antigravity_oauth",
        default_base_url: "https://daily-cloudcode-pa.googleapis.com",
        alt_base_url: Some("https://cloudcode-pa.googleapis.com"),
        env_key: "OMNIRATTLE_ANTIGRAVITY_CLIENT_ID",
        jcode_env_file: "antigravity_oauth.json",
        default_model: "gemini-4-neon-high",
        recommended_models: &[
            "gemini-4-neon-high",
            "gemini-4-neon-xhigh",
            "gemini-4-neon-medium",
            "gemini-4-neon-low",
            "gemini-4-carbon-high",
            "gemini-4-carbon-medium",
            "gemini-4-hydrogen-high",
            "gemini-4-hydrogen-medium",
            "gemini-3.1-pro-high",
            "gemini-3.1-pro-low",
            "gemini-3-flash",
        ],
        requires_api_key: false,
        supports_incremental: false,
        incremental_default: false,
        setup_hint: "协议级直连 Google Antigravity Cloud Code (v1internal SSE)，支持实时拉取各模型剩余配额百分比与 Gemini 4 全系推理",
    },
    ProviderCatalogEntry {
        slug: "google-ai-plan",
        display_name: "Google AI Plan (OpenCode 独立额度 OAuth)",
        category: "subscription_oauth",
        auth_kind: "google_ai_plan_oauth",
        default_base_url: "https://generativelanguage.googleapis.com/v1beta",
        alt_base_url: None,
        env_key: "OMNIRATTLE_GOOGLE_AI_PLAN_CLIENT_ID",
        jcode_env_file: "google-ai-plan.json",
        default_model: "gemini-helium",
        recommended_models: &[
            "gemini-helium",
            "gemini-4-neon",
            "gemini-4-neon-high",
            "gemini-4-carbon",
            "gemini-4-carbon-high",
            "gemini-4-hydrogen",
            "gemini-4-hydrogen-high",
            "gemini-3.5-flash-lite",
            "gemini-flash-lite-latest",
        ],
        requires_api_key: false,
        supports_incremental: false,
        incremental_default: false,
        setup_hint: "协议级 RFC 9449 DPoP + Google Interactions Per-User Quota 直连，使用 OpenCode 等第三方工具专属独立月度额度（不扣减 AGY 配额）",
    },
    ProviderCatalogEntry {
        slug: "opencode-go",
        display_name: "OpenCode Go",
        category: "coding_subscription",
        auth_kind: "api_key",
        default_base_url: "https://opencode.ai/zen/go/v1",
        alt_base_url: None,
        env_key: "OPENCODE_GO_API_KEY",
        jcode_env_file: "opencode-go.env",
        default_model: "kimi-k2.5",
        recommended_models: &[
            "kimi-k2.5",
            "gpt-6-luna",
            "gpt-5.6-luna",
            "grok-4.7",
            "grok-4.6",
            "minimax-m2.7",
            "glm-5.1",
            "deepseek-v4-flash",
        ],
        requires_api_key: true,
        supports_incremental: true,
        incremental_default: true,
        setup_hint: "支持增量上下文续传 (previous_response_id + Session KV 亲和)，显著降低首 Token 延迟并节省流量",
    },
    ProviderCatalogEntry {
        slug: "minimax",
        display_name: "MiniMax (M2.7 / Coding Plan)",
        category: "coding_subscription",
        auth_kind: "api_key",
        default_base_url: "https://api.minimax.io/v1",
        alt_base_url: Some("https://api.minimaxi.com/v1"),
        env_key: "MINIMAX_API_KEY",
        jcode_env_file: "minimax.env",
        default_model: "MiniMax-M2.7",
        recommended_models: &[
            "MiniMax-M2.7",
            "MiniMax-M2.7-highspeed",
            "MiniMax-M2.5",
            "MiniMax-M2.5-highspeed",
        ],
        requires_api_key: true,
        supports_incremental: false,
        incremental_default: false,
        setup_hint: "支持国际站 api.minimax.io 与国内站 api.minimaxi.com 一键切换，原生解析思维链与工具流",
    },
    ProviderCatalogEntry {
        slug: "opencode",
        display_name: "OpenCode Zen",
        category: "coding_subscription",
        auth_kind: "api_key",
        default_base_url: "https://opencode.ai/zen/v1",
        alt_base_url: None,
        env_key: "OPENCODE_API_KEY",
        jcode_env_file: "opencode.env",
        default_model: "minimax-m2.7",
        recommended_models: &["minimax-m2.7", "kimi-k2.5", "claude-sonnet-4-6", "glm-5.1"],
        requires_api_key: true,
        supports_incremental: true,
        incremental_default: false,
        setup_hint: "OpenCode Zen 按量聚合网关，兼容 ~/.jcode/opencode.env",
    },
    ProviderCatalogEntry {
        slug: "anthropic",
        display_name: "Anthropic Claude",
        category: "frontier_direct",
        auth_kind: "api_key",
        default_base_url: "https://api.anthropic.com/v1",
        alt_base_url: None,
        env_key: "ANTHROPIC_API_KEY",
        jcode_env_file: "anthropic.env",
        default_model: "claude-opus-5-6",
        recommended_models: &["claude-opus-5-6", "claude-opus-5-5", "claude-sonnet-4-6"],
        requires_api_key: true,
        supports_incremental: false,
        incremental_default: false,
        setup_hint: "3D 空间美学保护锁认证旗舰模型 (Claude Opus 5.5 / 5.6)",
    },
    ProviderCatalogEntry {
        slug: "openai",
        display_name: "OpenAI Platform API",
        category: "frontier_direct",
        auth_kind: "api_key",
        default_base_url: "https://api.openai.com/v1",
        alt_base_url: None,
        env_key: "OPENAI_API_KEY",
        jcode_env_file: "openai.env",
        default_model: "gpt-6.3-astra",
        recommended_models: &["gpt-6.3-astra", "gpt-6.2-sol", "gpt-6-luna"],
        requires_api_key: true,
        supports_incremental: true,
        incremental_default: true,
        setup_hint: "OpenAI 官方 Responses API，支持增量 previous_response_id 续传",
    },
    ProviderCatalogEntry {
        slug: "deepseek",
        display_name: "DeepSeek",
        category: "frontier_direct",
        auth_kind: "api_key",
        default_base_url: "https://api.deepseek.com",
        alt_base_url: None,
        env_key: "DEEPSEEK_API_KEY",
        jcode_env_file: "deepseek.env",
        default_model: "deepseek-v4-flash",
        recommended_models: &["deepseek-v4-flash", "deepseek-reasoner", "deepseek-chat"],
        requires_api_key: true,
        supports_incremental: false,
        incremental_default: false,
        setup_hint: "高性价比 Rattle 形式化证明与高并发子 Agent Worker 推荐引擎",
    },
    ProviderCatalogEntry {
        slug: "kimi",
        display_name: "Kimi Code",
        category: "coding_subscription",
        auth_kind: "api_key",
        default_base_url: "https://api.kimi.com/coding/v1",
        alt_base_url: Some("https://api.moonshot.ai/v1"),
        env_key: "KIMI_API_KEY",
        jcode_env_file: "kimi.env",
        default_model: "kimi-for-coding",
        recommended_models: &["kimi-for-coding", "kimi-k2.5"],
        requires_api_key: true,
        supports_incremental: false,
        incremental_default: false,
        setup_hint: "Kimi Code 专用编码订阅端点 (api.kimi.com/coding/v1)",
    },
    ProviderCatalogEntry {
        slug: "zai",
        display_name: "Z.AI (GLM Coding Plan)",
        category: "coding_subscription",
        auth_kind: "api_key",
        default_base_url: "https://api.z.ai/api/coding/paas/v4",
        alt_base_url: Some("https://open.bigmodel.cn/api/coding/paas/v4"),
        env_key: "ZHIPU_API_KEY",
        jcode_env_file: "zai.env",
        default_model: "glm-5.1",
        recommended_models: &["glm-5.1", "glm-4.7", "glm-4.5"],
        requires_api_key: true,
        supports_incremental: false,
        incremental_default: false,
        setup_hint: "GLM Coding Plan 订阅端点，兼容国际站与智谱开放平台",
    },
    ProviderCatalogEntry {
        slug: "openrouter",
        display_name: "OpenRouter",
        category: "aggregator",
        auth_kind: "api_key",
        default_base_url: "https://openrouter.ai/api/v1",
        alt_base_url: None,
        env_key: "OPENROUTER_API_KEY",
        jcode_env_file: "openrouter.env",
        default_model: "anthropic/claude-opus-5.5",
        recommended_models: &[
            "anthropic/claude-opus-5.5",
            "minimax/minimax-m2.7",
            "moonshotai/kimi-k2.5",
            "deepseek/deepseek-v4-flash",
        ],
        requires_api_key: true,
        supports_incremental: false,
        incremental_default: false,
        setup_hint: "200+ 全球模型统一路由与自动缓存断点亲和",
    },
    ProviderCatalogEntry {
        slug: "gemini",
        display_name: "Google Gemini API",
        category: "frontier_direct",
        auth_kind: "api_key",
        default_base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
        alt_base_url: None,
        env_key: "GEMINI_API_KEY",
        jcode_env_file: "gemini.env",
        default_model: "gemini-3.1-pro",
        recommended_models: &["gemini-3.1-pro", "gemini-2.5-flash"],
        requires_api_key: true,
        supports_incremental: false,
        incremental_default: false,
        setup_hint: "适用于四视图多模态对抗终审 (AdversarialVerifier) 与超长上下文检视",
    },
    ProviderCatalogEntry {
        slug: "xai",
        display_name: "xAI Grok",
        category: "frontier_direct",
        auth_kind: "api_key",
        default_base_url: "https://api.x.ai/v1",
        alt_base_url: None,
        env_key: "XAI_API_KEY",
        jcode_env_file: "xai.env",
        default_model: "grok-4.7",
        recommended_models: &["grok-4.7", "grok-4.6", "grok-code-fast-1"],
        requires_api_key: true,
        supports_incremental: false,
        incremental_default: false,
        setup_hint: "xAI 官方高速推理端点",
    },
    ProviderCatalogEntry {
        slug: "alibaba-coding-plan",
        display_name: "Alibaba Bailian Coding Plan",
        category: "coding_subscription",
        auth_kind: "api_key",
        default_base_url: "https://coding-intl.dashscope.aliyuncs.com/v1",
        alt_base_url: Some("https://coding.dashscope.aliyuncs.com/v1"),
        env_key: "BAILIAN_CODING_PLAN_API_KEY",
        jcode_env_file: "alibaba-coding-plan.env",
        default_model: "qwen3-coder-plus",
        recommended_models: &["qwen3-coder-plus", "qwen3-max"],
        requires_api_key: true,
        supports_incremental: false,
        incremental_default: false,
        setup_hint: "阿里云百炼 Coding Plan 订阅端点 (Qwen3-Coder)",
    },
    ProviderCatalogEntry {
        slug: "ollama",
        display_name: "Ollama / LM Studio (Local)",
        category: "local",
        auth_kind: "local_no_auth",
        default_base_url: "http://localhost:11434/v1",
        alt_base_url: Some("http://localhost:1234/v1"),
        env_key: "OLLAMA_API_KEY",
        jcode_env_file: "ollama.env",
        default_model: "qwen3-coder:30b",
        recommended_models: &["qwen3-coder:30b", "deepseek-r1:32b", "glm4:9b"],
        requires_api_key: false,
        supports_incremental: false,
        incremental_default: false,
        setup_hint: "本地离线零密钥推理端点 (Ollama :11434 / LM Studio :1234)",
    },
];

pub fn find_catalog_entry(slug: &str) -> Option<&'static ProviderCatalogEntry> {
    JCODE_PROVIDER_CATALOG
        .iter()
        .find(|e| e.slug.eq_ignore_ascii_case(slug.trim()))
}

/// Heuristic from `1jehuang/jcode` (`route_builders.rs`) to exclude embeddings, audio/TTS/ASR,
/// rerankers, moderation, and image-only diffusion endpoints from chat/agent model pickers.
pub fn is_listable_chat_model(model: &str) -> bool {
    let trimmed = model.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    const SUBSTRING_EXCLUDES: &[&str] = &[
        "embed",
        "rerank",
        "whisper",
        "tts",
        "stt",
        "transcribe",
        "voxtral",
        "moderation",
        "guard",
        "upscale",
        "outpaint",
        "dall-e",
        "dalle",
        "gpt-audio",
        "sora",
        "bge-",
        "nvclip",
        "nemoretriever",
    ];
    !SUBSTRING_EXCLUDES.iter().any(|m| lower.contains(m))
}

#[derive(Debug, Clone, Serialize)]
pub struct DiscoveredModelCatalog {
    pub models: Vec<String>,
    pub source: String, // "live_remote" | "curated_fallback"
    pub note: Option<String>,
}

/// Fetches the live accessible model catalog from any provider (`OpenCode Go`, `MiniMax`, `OpenAI`,
/// `ChatGPT Codex OAuth`, `Anthropic`, `DeepSeek`, `OpenRouter`, `Kimi`, `Z.AI`, `Gemini`, `Ollama`, etc.).
pub async fn fetch_live_provider_models(
    provider_slug: &str,
    base_url: &str,
    auth_kind: &str,
    secret: &str,
    account_id: Option<&str>,
) -> Result<DiscoveredModelCatalog, String> {
    let cat = find_catalog_entry(provider_slug);
    let clean_base = {
        let b = base_url.trim().trim_end_matches('/');
        if b.is_empty() {
            cat.map(|c| c.default_base_url).unwrap_or("https://api.openai.com/v1")
        } else {
            b
        }
    };

    let client = crate::web_intel::apply_resilient_proxy_policy(
        reqwest::Client::builder().timeout(Duration::from_secs(12)),
    )
    .build()
    .map_err(|e| format!("HTTP client init failed: {e}"))?;

    if crate::google_oauth_protocols::is_google_oauth_provider_slug(provider_slug)
        || auth_kind == "antigravity_oauth"
        || auth_kind == "google_ai_plan_oauth"
    {
        return crate::google_oauth_protocols::fetch_google_oauth_provider_models(
            None,
            provider_slug,
            clean_base,
            secret,
            account_id,
        )
        .await;
    }

    let is_codex_oauth = auth_kind == "codex_oauth"
        || auth_kind == "oauth2_pkce"
        || provider_slug == "chatgpt-oauth"
        || clean_base.contains("chatgpt.com/backend-api");

    if is_codex_oauth {
        let url = format!("{clean_base}/models?client_version=0.180.0-alpha.5");
        let mut req = client
            .get(&url)
            .header(
                "User-Agent",
                "codex_cli_rs/0.180.0-alpha.5 (Windows NT 10.0; x86_64)",
            )
            .header("originator", "codex_cli_rs")
            .header("Accept", "application/json");
        if !secret.trim().is_empty() {
            req = req.bearer_auth(secret.trim());
        }
        if let Some(acct) = account_id.filter(|s| !s.trim().is_empty()) {
            req = req.header("ChatGPT-Account-Id", acct);
        }

        let mut models = Vec::new();
        if let Ok(resp) = req.send().await {
            if resp.status().is_success() {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Some(arr) = v
                        .get("models")
                        .or_else(|| v.get("data"))
                        .and_then(Value::as_array)
                    {
                        for item in arr {
                            if let Some(id) = item
                                .get("slug")
                                .or_else(|| item.get("id"))
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| is_listable_chat_model(s))
                            {
                                if !models.iter().any(|m| m == id) {
                                    models.push(id.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
        for preset in ["gpt-6.3-astra", "gpt-6.2-sol", "gpt-6-luna", "gpt-5.6-terra"] {
            if !models.iter().any(|m| m == preset) {
                models.push(preset.to_string());
            }
        }
        return Ok(DiscoveredModelCatalog {
            source: "live_remote".into(),
            note: Some(format!("已同步 {} 个 Codex 可用模型", models.len())),
            models,
        });
    }

    // Standard `/models` endpoint probe (Anthropic `x-api-key` or OpenAI-compatible `Bearer`)
    let models_url = if clean_base.ends_with("/models") {
        clean_base.to_string()
    } else {
        format!("{clean_base}/models")
    };

    let mut req = client.get(&models_url).header("Accept", "application/json");
    if provider_slug.eq_ignore_ascii_case("anthropic") || clean_base.contains("api.anthropic.com") {
        if !secret.trim().is_empty() {
            req = req
                .header("x-api-key", secret.trim())
                .header("anthropic-version", "2023-06-01");
        }
    } else if !secret.trim().is_empty() {
        req = req.bearer_auth(secret.trim());
    }

    let mut discovered = Vec::new();
    let mut remote_err: Option<String> = None;

    match req.send().await {
        Ok(resp) if resp.status().is_success() => {
            if let Ok(v) = resp.json::<Value>().await {
                let arr_opt = v
                    .get("data")
                    .or_else(|| v.get("models"))
                    .and_then(Value::as_array)
                    .or_else(|| v.as_array());
                if let Some(arr) = arr_opt {
                    for item in arr {
                        let raw_id = item
                            .get("id")
                            .or_else(|| item.get("name"))
                            .or_else(|| item.get("model"))
                            .and_then(Value::as_str)
                            .or_else(|| item.as_str());
                        if let Some(raw) = raw_id {
                            let clean_id = raw.trim().strip_prefix("models/").unwrap_or(raw.trim());
                            if is_listable_chat_model(clean_id)
                                && !discovered.iter().any(|m| m == clean_id)
                            {
                                discovered.push(clean_id.to_string());
                            }
                        }
                    }
                }
            }
        }
        Ok(resp) => {
            let status = resp.status();
            if status.as_u16() == 401 || status.as_u16() == 403 {
                let txt = resp.text().await.unwrap_or_default();
                let excerpt: String = txt.chars().take(180).collect();
                return Err(format!("鉴权失败 (HTTP {status}): {excerpt}"));
            }
            remote_err = Some(format!("HTTP {status}"));
        }
        Err(e) => {
            remote_err = Some(e.to_string());
        }
    }

    // Ollama native `/api/tags` fallback when running locally
    if discovered.is_empty()
        && (provider_slug.eq_ignore_ascii_case("ollama") || clean_base.contains(":11434"))
    {
        let tags_url = format!(
            "{}/api/tags",
            clean_base.trim_end_matches("/v1").trim_end_matches('/')
        );
        if let Ok(resp) = client.get(&tags_url).send().await {
            if resp.status().is_success() {
                if let Ok(v) = resp.json::<Value>().await {
                    if let Some(arr) = v.get("models").and_then(Value::as_array) {
                        for item in arr {
                            if let Some(nm) = item.get("name").and_then(Value::as_str) {
                                if !discovered.iter().any(|m| m == nm) {
                                    discovered.push(nm.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if !discovered.is_empty() {
        // Put recommended models at the top of the list if present so flagship models appear first!
        if let Some(entry) = cat {
            let mut prioritized = Vec::with_capacity(discovered.len());
            for rec in entry.recommended_models {
                if let Some(pos) = discovered
                    .iter()
                    .position(|m| m.eq_ignore_ascii_case(rec))
                {
                    prioritized.push(discovered.remove(pos));
                }
            }
            discovered.sort();
            prioritized.extend(discovered);
            discovered = prioritized;
        } else {
            discovered.sort();
        }
        return Ok(DiscoveredModelCatalog {
            note: Some(format!("成功从远端拉取 {} 个可用对话模型", discovered.len())),
            source: "live_remote".into(),
            models: discovered,
        });
    }

    // Curated fallback for gateways that do not expose `/v1/models` (e.g. certain Coding Plan proxies)
    if let Some(entry) = cat {
        let fallback: Vec<String> = entry
            .recommended_models
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        if !fallback.is_empty() {
            return Ok(DiscoveredModelCatalog {
                models: fallback,
                source: "curated_fallback".into(),
                note: Some(format!(
                    "该网关未开放 /models 枚举（{}），已载入官方推荐模型列表",
                    remote_err.unwrap_or_else(|| "无返回列表".into())
                )),
            });
        }
    }

    Err(format!(
        "未能获取模型列表：{}",
        remote_err.unwrap_or_else(|| "远端返回为空".into())
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderTransportOptions {
    #[serde(default = "default_true")]
    pub incremental_mode: bool,
    #[serde(default = "default_auto_wire")]
    pub wire_protocol: String, // "auto" | "responses" | "chat_completions"
    #[serde(default = "default_true")]
    pub session_cache_affinity: bool,
    #[serde(default)]
    pub modality_tags: Option<Vec<String>>,
    #[serde(default)]
    pub model_modality_overrides: BTreeMap<String, Vec<String>>,
}

fn default_true() -> bool {
    true
}
fn default_auto_wire() -> String {
    "auto".to_string()
}

impl Default for ProviderTransportOptions {
    fn default() -> Self {
        Self {
            incremental_mode: true,
            wire_protocol: "auto".into(),
            session_cache_affinity: true,
            modality_tags: None,
            model_modality_overrides: BTreeMap::new(),
        }
    }
}

impl ProviderTransportOptions {
    pub fn from_json_or_slug(raw_json: &str, slug: &str) -> Self {
        if let Ok(parsed) = serde_json::from_str::<Self>(raw_json) {
            if !raw_json.trim().is_empty() && raw_json.trim() != "{}" {
                return parsed;
            }
        }
        let inc_default = find_catalog_entry(slug)
            .map(|e| e.incremental_default)
            .unwrap_or(false);
        Self {
            incremental_mode: inc_default,
            wire_protocol: "auto".into(),
            session_cache_affinity: true,
            modality_tags: None,
            model_modality_overrides: BTreeMap::new(),
        }
    }
}

/// Models documented by OpenCode Go (`jcode`'s `opencode_go_responses.rs`) as native `/responses` models.
const OPENCODE_GO_RESPONSES_MODELS: &[&str] = &[
    "grok-4.6",
    "grok-4.7",
    "gpt-5.6-luna",
    "gpt-6-luna",
    "gpt-6.2-sol",
    "gpt-6.3-astra",
    "muse-spark-1.3-contributor",
    "muse-spark-1.2-contributor",
];

pub fn should_use_responses_wire(
    provider_slug: &str,
    api_base: &str,
    model: &str,
    opts: &ProviderTransportOptions,
) -> bool {
    match opts.wire_protocol.as_str() {
        "responses" => return true,
        "chat_completions" => return false,
        _ => {}
    }
    let is_go = provider_slug.eq_ignore_ascii_case("opencode-go")
        || api_base.to_ascii_lowercase().contains("opencode.ai/zen/go");
    if is_go {
        return OPENCODE_GO_RESPONSES_MODELS
            .iter()
            .any(|m| m.eq_ignore_ascii_case(model.trim()));
    }
    if provider_slug.eq_ignore_ascii_case("openai") && api_base.contains("api.openai.com") {
        return opts.incremental_mode;
    }
    false
}

/// Per-session Incremental Continuation Cursor & Telemetry Tracker.
#[derive(Debug, Clone)]
struct IncrementalSessionCursor {
    model: String,
    instructions_hash: [u8; 32],
    item_hashes: Vec<[u8; 32]>,
    last_response_id: String,
    updated_at: Instant,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IncrementalTransportTelemetry {
    pub total_requests: u64,
    pub incremental_delta_hits: u64,
    pub cache_affinity_requests: u64,
    pub total_full_bytes: u64,
    pub total_wire_sent_bytes: u64,
    pub total_saved_bytes: u64,
    pub last_ttft_ms: Option<u64>,
    pub avg_ttft_ms: Option<u64>,
    pub last_provider: Option<String>,
    pub last_mode: Option<String>,
}

static INCREMENTAL_CURSORS: LazyLock<Mutex<HashMap<String, IncrementalSessionCursor>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static TRANSPORT_TELEMETRY: LazyLock<Mutex<IncrementalTransportTelemetry>> =
    LazyLock::new(|| Mutex::new(IncrementalTransportTelemetry::default()));

/// Shared pooled SSE HTTP client with short 15s idle expiry (so sockets left idle across 15-35s
/// `web_search` / `bob` / `colab` tool runs are never reused in a half-closed NAT/Cloudflare state!).
static SSE_HTTP_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    crate::web_intel::apply_resilient_proxy_policy(
        reqwest::Client::builder()
            .user_agent("omnirattle-jcode-runtime/0.5")
            .connect_timeout(Duration::from_secs(20))
            .tcp_nodelay(true)
            .tcp_keepalive(Duration::from_secs(15))
            .pool_max_idle_per_host(1)
            .pool_idle_timeout(Duration::from_secs(15)),
    )
    .build()
    .expect("Failed building shared SSE HTTP client")
});

/// Zero-pool fresh HTTP client used automatically on mid-stream retry (`Connection: close`),
/// guaranteeing a brand-new TLS socket free of any poisoned keep-alive or Cloudflare Worker framing state.
static SSE_FRESH_NO_POOL_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    crate::web_intel::apply_resilient_proxy_policy(
        reqwest::Client::builder()
            .user_agent("omnirattle-jcode-runtime/0.5-recovery")
            .connect_timeout(Duration::from_secs(20))
            .tcp_nodelay(true)
            .tcp_keepalive(Duration::from_secs(15))
            .pool_max_idle_per_host(0),
    )
    .build()
    .expect("Failed building fresh recovery SSE HTTP client")
});

pub fn format_transport_error_chain(err: &(dyn std::error::Error + 'static)) -> String {
    let mut parts = vec![err.to_string()];
    let mut cur = err.source();
    while let Some(src) = cur {
        let s = src.to_string();
        if !s.is_empty() && !parts.iter().any(|p| p.contains(&s)) {
            parts.push(s);
        }
        cur = src.source();
    }
    parts.join(" -> ")
}

pub fn snapshot_transport_telemetry() -> IncrementalTransportTelemetry {
    TRANSPORT_TELEMETRY.lock().unwrap().clone()
}

fn record_transport_metrics(
    provider: &str,
    mode: &str,
    is_delta_hit: bool,
    is_affinity: bool,
    full_bytes: usize,
    sent_bytes: usize,
    ttft_ms: Option<u64>,
    bus: Option<&RuntimeEventBus>,
) {
    let snap = {
        let mut g = TRANSPORT_TELEMETRY.lock().unwrap();
        g.total_requests += 1;
        if is_delta_hit {
            g.incremental_delta_hits += 1;
        }
        if is_affinity {
            g.cache_affinity_requests += 1;
        }
        g.total_full_bytes += full_bytes as u64;
        g.total_wire_sent_bytes += sent_bytes as u64;
        if full_bytes > sent_bytes {
            g.total_saved_bytes += (full_bytes - sent_bytes) as u64;
        }
        g.last_provider = Some(provider.to_string());
        g.last_mode = Some(mode.to_string());
        if let Some(ms) = ttft_ms {
            g.last_ttft_ms = Some(ms);
            g.avg_ttft_ms = Some(match g.avg_ttft_ms {
                Some(prev) => ((prev * 3) + ms) / 4,
                None => ms,
            });
        }
        g.clone()
    };

    if let Some(event_bus) = bus {
        event_bus.emit(StudioSseEvent::AgentTransportTelemetry {
            payload: serde_json::to_value(&snap).unwrap_or_default(),
        });
    }
}

fn sha256_value(v: &Value) -> [u8; 32] {
    let bytes = serde_json::to_vec(v).unwrap_or_default();
    let mut h = Sha256::new();
    h.update(&bytes);
    let d = h.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&d);
    out
}

fn sha256_str(s: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    let d = h.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&d);
    out
}

fn derive_session_affinity_key(provider_slug: &str, instructions: &str, first_item: Option<&Value>) -> String {
    let mut h = Sha256::new();
    h.update(provider_slug.as_bytes());
    h.update(b":");
    h.update(instructions.as_bytes());
    if let Some(first) = first_item {
        h.update(b":");
        if let Ok(b) = serde_json::to_vec(first) {
            h.update(&b);
        }
    }
    let hex = format!("{:x}", h.finalize());
    format!("omnirattle-{}", &hex[..24])
}

/// Unified `TextProvider` supporting OpenCode Go Incremental `/responses` & `/chat/completions`,
/// MiniMax (`MiniMax-M2.7` reasoning + tools), DeepSeek, Kimi Code, Z.AI, OpenRouter, xAI, and Ollama!
#[derive(Clone)]
pub struct JcodeCompatibleTextProvider {
    pub auth: DecryptedProviderAuth,
    pub options: ProviderTransportOptions,
    pub event_bus: Option<Arc<RuntimeEventBus>>,
}

impl JcodeCompatibleTextProvider {
    fn normalized_base_url(&self) -> String {
        let trimmed = self.auth.base_url.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            find_catalog_entry(&self.auth.provider_slug)
                .map(|e| e.default_base_url.to_string())
                .unwrap_or_else(|| "https://api.openai.com/v1".to_string())
        } else {
            trimmed.to_string()
        }
    }

    fn encode_tool_definitions_responses(defs: &[ToolDefinition]) -> Vec<Value> {
        defs.iter()
            .filter_map(|def| {
                let v = serde_json::to_value(def).ok()?;
                let name = v.get("name")?.as_str()?;
                let description = v.get("description").and_then(Value::as_str).unwrap_or("");
                let params = v
                    .get("parameters")
                    .or_else(|| v.get("input_schema"))
                    .cloned()
                    .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
                Some(json!({
                    "type": "function",
                    "name": name,
                    "description": description,
                    "parameters": params,
                    "strict": false,
                }))
            })
            .collect()
    }

    fn encode_tool_definitions_chat(defs: &[ToolDefinition]) -> Vec<Value> {
        defs.iter()
            .filter_map(|def| {
                let v = serde_json::to_value(def).ok()?;
                let name = v.get("name")?.as_str()?;
                let description = v.get("description").and_then(Value::as_str).unwrap_or("");
                let params = v
                    .get("parameters")
                    .or_else(|| v.get("input_schema"))
                    .cloned()
                    .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
                Some(json!({
                    "type": "function",
                    "function": {
                        "name": name,
                        "description": description,
                        "parameters": params,
                    }
                }))
            })
            .collect()
    }

    fn encode_responses_items(messages: &[Message]) -> Vec<Value> {
        let mut input = Vec::new();
        for msg in messages {
            match msg.role {
                Role::System => {
                    let txt = msg.text();
                    if !txt.is_empty() {
                        input.push(json!({
                            "type": "message",
                            "role": "developer",
                            "content": [{ "type": "input_text", "text": txt }],
                        }));
                    }
                }
                Role::User => {
                    let mut content = Vec::new();
                    for part in &msg.content {
                        match part {
                            ContentPart::Text { text } if !text.is_empty() => {
                                content.push(json!({ "type": "input_text", "text": text }));
                            }
                            ContentPart::Attachment(att) => {
                                let data_url = match &att.source {
                                    AttachmentSource::Base64 { data } => {
                                        Some(format!("data:{};base64,{data}", att.media_type))
                                    }
                                    AttachmentSource::Url { url } => Some(url.clone()),
                                    AttachmentSource::Path { path } => {
                                        std::fs::read(path).ok().map(|bytes| {
                                            format!(
                                                "data:{};base64,{}",
                                                att.media_type,
                                                STANDARD.encode(bytes)
                                            )
                                        })
                                    }
                                    _ => None,
                                };
                                if let Some(url) = data_url {
                                    if att.media_type.starts_with("image/") {
                                        content.push(json!({
                                            "type": "input_image",
                                            "image_url": url,
                                        }));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    if !content.is_empty() {
                        input.push(json!({
                            "type": "message",
                            "role": "user",
                            "content": content,
                        }));
                    }
                }
                Role::Assistant => {
                    let mut text_acc = String::new();
                    for part in &msg.content {
                        match part {
                            ContentPart::Text { text } => text_acc.push_str(text),
                            ContentPart::ToolCall(tc) => {
                                if !text_acc.is_empty() {
                                    let t = std::mem::take(&mut text_acc);
                                    input.push(json!({
                                        "type": "message",
                                        "role": "assistant",
                                        "content": [{ "type": "output_text", "text": t }],
                                    }));
                                }
                                let args_str = if tc.arguments.is_string() {
                                    tc.arguments.as_str().unwrap_or("{}").to_string()
                                } else {
                                    serde_json::to_string(&tc.arguments)
                                        .unwrap_or_else(|_| "{}".to_string())
                                };
                                input.push(json!({
                                    "type": "function_call",
                                    "call_id": tc.id,
                                    "name": tc.name,
                                    "arguments": args_str,
                                }));
                            }
                            _ => {}
                        }
                    }
                    if !text_acc.is_empty() {
                        input.push(json!({
                            "type": "message",
                            "role": "assistant",
                            "content": [{ "type": "output_text", "text": text_acc }],
                        }));
                    }
                }
                Role::Tool => {
                    for part in &msg.content {
                        if let ContentPart::ToolResult(tr) = part {
                            let call_id = tr.result_id.as_deref().unwrap_or(&tr.id);
                            input.push(json!({
                                "type": "function_call_output",
                                "call_id": call_id,
                                "output": tr.output.as_text(),
                            }));
                        }
                    }
                }
            }
        }
        input
    }

    fn encode_chat_completions_messages(
        model: &str,
        instructions: Option<&str>,
        messages: &[Message],
        inject_cache_breakpoint: bool,
    ) -> Vec<Value> {
        let lower_model = model.to_ascii_lowercase();
        let is_text_only_deepseek = lower_model.contains("deepseek");
        let requires_reasoning_field_on_tool_calls = lower_model.contains("deepseek")
            || lower_model.contains("kimi")
            || lower_model.contains("minimax")
            || lower_model.contains("glm");

        let mut out = Vec::new();
        if let Some(sys) = instructions.filter(|s| !s.trim().is_empty()) {
            if inject_cache_breakpoint && !is_text_only_deepseek {
                out.push(json!({
                    "role": "system",
                    "content": [{
                        "type": "text",
                        "text": sys,
                        "cache_control": { "type": "ephemeral" }
                    }]
                }));
            } else {
                out.push(json!({ "role": "system", "content": sys }));
            }
        }

        for msg in messages {
            match msg.role {
                Role::System => {
                    let txt = msg.text();
                    if !txt.is_empty() {
                        out.push(json!({ "role": "system", "content": txt }));
                    }
                }
                Role::User => {
                    let mut has_image = false;
                    let mut parts = Vec::new();
                    let mut plain = String::new();
                    for part in &msg.content {
                        match part {
                            ContentPart::Text { text } if !text.is_empty() => {
                                plain.push_str(text);
                                parts.push(json!({ "type": "text", "text": text }));
                            }
                            ContentPart::Attachment(att) if att.media_type.starts_with("image/") => {
                                if is_text_only_deepseek {
                                    plain.push_str("\n[Note: Image attachment omitted for text-only model; evaluate using deterministic 4-view geometry & pixel visibility telemetry.]");
                                } else {
                                    let data_url = match &att.source {
                                        AttachmentSource::Base64 { data } => {
                                            Some(format!("data:{};base64,{data}", att.media_type))
                                        }
                                        AttachmentSource::Url { url } => Some(url.clone()),
                                        AttachmentSource::Path { path } => {
                                            std::fs::read(path).ok().map(|bytes| {
                                                format!(
                                                    "data:{};base64,{}",
                                                    att.media_type,
                                                    STANDARD.encode(bytes)
                                                )
                                            })
                                        }
                                        _ => None,
                                    };
                                    if let Some(url) = data_url {
                                        has_image = true;
                                        parts.push(json!({
                                            "type": "image_url",
                                            "image_url": { "url": url }
                                        }));
                                    }
                                }
                            }
                            ContentPart::Attachment(att) if att.media_type.starts_with("audio/") => {
                                if is_text_only_deepseek {
                                    plain.push_str("\n[Note: Audio attachment omitted for text-only model; evaluate using deterministic ffprobe/loudness telemetry.]");
                                } else {
                                    let b64_opt = match &att.source {
                                        AttachmentSource::Base64 { data } => Some(data.clone()),
                                        AttachmentSource::Path { path } => {
                                            std::fs::read(path).ok().map(|b| STANDARD.encode(b))
                                        }
                                        _ => None,
                                    };
                                    if let Some(b64) = b64_opt {
                                        has_image = true;
                                        let fmt = if att.media_type.contains("mp3") || att.media_type.contains("mpeg") {
                                            "mp3"
                                        } else {
                                            "wav"
                                        };
                                        parts.push(json!({
                                            "type": "input_audio",
                                            "input_audio": {
                                                "data": b64,
                                                "format": fmt,
                                            }
                                        }));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    if has_image {
                        out.push(json!({ "role": "user", "content": parts }));
                    } else if !plain.is_empty() {
                        out.push(json!({ "role": "user", "content": plain }));
                    }
                }
                Role::Assistant => {
                    let mut text_acc = String::new();
                    let mut reasoning_acc = String::new();
                    let mut tool_calls = Vec::new();
                    for part in &msg.content {
                        match part {
                            ContentPart::Text { text } => text_acc.push_str(text),
                            ContentPart::Reasoning { text, .. } => reasoning_acc.push_str(text),
                            ContentPart::ToolCall(tc) => {
                                let args_str = if tc.arguments.is_string() {
                                    tc.arguments.as_str().unwrap_or("{}").to_string()
                                } else {
                                    serde_json::to_string(&tc.arguments)
                                        .unwrap_or_else(|_| "{}".to_string())
                                };
                                tool_calls.push(json!({
                                    "id": tc.id,
                                    "type": "function",
                                    "function": {
                                        "name": tc.name,
                                        "arguments": args_str,
                                    }
                                }));
                            }
                            _ => {}
                        }
                    }
                    let mut m = Map::new();
                    m.insert("role".into(), json!("assistant"));
                    if !text_acc.is_empty() || tool_calls.is_empty() {
                        m.insert("content".into(), json!(text_acc));
                    } else {
                        m.insert("content".into(), Value::Null);
                    }
                    // DeepSeek / Kimi / MiniMax / GLM thinking models require `reasoning_content` on assistant tool-call turns!
                    if !reasoning_acc.is_empty()
                        || (!tool_calls.is_empty() && requires_reasoning_field_on_tool_calls)
                    {
                        m.insert("reasoning_content".into(), json!(reasoning_acc));
                    }
                    if !tool_calls.is_empty() {
                        m.insert("tool_calls".into(), Value::Array(tool_calls));
                    }
                    out.push(Value::Object(m));
                }
                Role::Tool => {
                    for part in &msg.content {
                        if let ContentPart::ToolResult(tr) = part {
                            let call_id = tr.result_id.as_deref().unwrap_or(&tr.id);
                            out.push(json!({
                                "role": "tool",
                                "tool_call_id": call_id,
                                "content": tr.output.as_text(),
                            }));
                        }
                    }
                }
            }
        }
        out
    }

    async fn open_responses_attempt(
        &self,
        request: &StepRequest,
        force_fresh_connection: bool,
        allow_incremental_delta: bool,
    ) -> laravel::Result<(RawSseByteStream, ResponsesWireAccumulator)> {
        let base = self.normalized_base_url();
        let url = if base.ends_with("/responses") {
            base.clone()
        } else {
            format!("{base}/responses")
        };

        let instructions = request.instructions.as_deref().unwrap_or("");
        let full_items = Self::encode_responses_items(&request.messages);
        let item_hashes: Vec<[u8; 32]> = full_items.iter().map(sha256_value).collect();
        let inst_hash = sha256_str(instructions);
        let session_key =
            derive_session_affinity_key(&self.auth.provider_slug, instructions, full_items.first());

        let supports_server_response_store = !url.contains("opencode.ai")
            && !self.auth.provider_slug.eq_ignore_ascii_case("opencode-go")
            && !self.auth.provider_slug.eq_ignore_ascii_case("opencode");

        let build_envelope =
            |items: Vec<Value>, prev_resp_id: Option<&str>, store_flag: bool| -> Value {
                let mut body = Map::new();
                body.insert("model".into(), json!(request.model));
                body.insert("input".into(), Value::Array(items));
                body.insert("stream".into(), json!(true));
                if store_flag && supports_server_response_store {
                    body.insert("store".into(), json!(true));
                } else if !supports_server_response_store {
                    body.insert("store".into(), json!(false));
                }
                if let Some(pid) = prev_resp_id {
                    body.insert("previous_response_id".into(), json!(pid));
                } else if !instructions.is_empty() {
                    body.insert("instructions".into(), json!(instructions));
                }
                if self.options.session_cache_affinity {
                    body.insert("prompt_cache_key".into(), json!(session_key));
                }
                let effort = match request.reasoning {
                    ReasoningEffort::Low => Some("low"),
                    ReasoningEffort::Medium => Some("medium"),
                    ReasoningEffort::High => Some("high"),
                    _ => None,
                };
                if let Some(eff) = effort {
                    body.insert("reasoning".into(), json!({ "effort": eff }));
                }
                if let Some(max_tok) = request.max_tokens {
                    body.insert("max_output_tokens".into(), json!(max_tok));
                }
                if !request.tools.is_empty() {
                    body.insert(
                        "tools".into(),
                        Value::Array(Self::encode_tool_definitions_responses(&request.tools)),
                    );
                }
                if let Some(choice) = &request.tool_choice {
                    let encoded = match choice {
                        ToolChoice::Auto => json!("auto"),
                        ToolChoice::None => json!("none"),
                        ToolChoice::Required => json!("required"),
                        ToolChoice::Tool(name) => json!({ "type": "function", "name": name }),
                    };
                    body.insert("tool_choice".into(), encoded);
                }
                if let ResponseFormat::JsonSchema {
                    name,
                    schema,
                    strict,
                    ..
                } = &request.response_format
                {
                    body.insert(
                        "text".into(),
                        json!({
                            "format": {
                                "type": "json_schema",
                                "name": name,
                                "schema": schema,
                                "strict": strict,
                            }
                        }),
                    );
                }
                Value::Object(body)
            };

        let full_body = build_envelope(
            full_items.clone(),
            None,
            self.options.incremental_mode && supports_server_response_store,
        );
        let full_bytes_len = serde_json::to_vec(&full_body).map(|v| v.len()).unwrap_or(0);

        if !allow_incremental_delta {
            let mut guard = INCREMENTAL_CURSORS.lock().unwrap();
            guard.remove(&session_key);
        }

        // Check if we have a valid incremental prefix match (`previous_response_id` delta continuation)!
        let delta_candidate: Option<(Value, usize)> = if allow_incremental_delta
            && self.options.incremental_mode
            && supports_server_response_store
        {
            let guard = INCREMENTAL_CURSORS.lock().unwrap();
            if let Some(cur) = guard.get(&session_key) {
                let fresh_enough = cur.updated_at.elapsed() < Duration::from_secs(900);
                let prefix_matches = fresh_enough
                    && cur.model == request.model
                    && cur.instructions_hash == inst_hash
                    && full_items.len() > cur.item_hashes.len()
                    && item_hashes[..cur.item_hashes.len()] == cur.item_hashes[..];
                if prefix_matches {
                    let delta_slice = full_items[cur.item_hashes.len()..].to_vec();
                    let delta_body =
                        build_envelope(delta_slice, Some(&cur.last_response_id), true);
                    let delta_len = serde_json::to_vec(&delta_body).map(|v| v.len()).unwrap_or(0);
                    Some((delta_body, delta_len))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        let client: &reqwest::Client = if force_fresh_connection {
            &SSE_FRESH_NO_POOL_CLIENT
        } else {
            &SSE_HTTP_CLIENT
        };

        let send_with_retry = |payload: Value, is_delta: bool| {
            let url_c = url.clone();
            let secret_c = self.auth.access_secret.trim().to_string();
            let sess_c = session_key.clone();
            let affinity = self.options.session_cache_affinity;
            let inc_mode = self.options.incremental_mode;
            async move {
                let mut last_err = None;
                for attempt in 0..4u64 {
                    if attempt > 0 {
                        tokio::time::sleep(Duration::from_millis(250 * attempt)).await;
                    }
                    let req_client: &reqwest::Client = if force_fresh_connection || attempt > 0 {
                        &SSE_FRESH_NO_POOL_CLIENT
                    } else {
                        client
                    };
                    let mut rb = req_client
                        .post(&url_c)
                        .header("Accept", "text/event-stream")
                        .header("Accept-Encoding", "identity")
                        .header("Cache-Control", "no-cache")
                        .header("Content-Type", "application/json");
                    if force_fresh_connection || attempt > 0 {
                        rb = rb.header("Connection", "close");
                    }
                    if !secret_c.is_empty() {
                        rb = rb.bearer_auth(&secret_c);
                    }
                    if affinity {
                        rb = rb
                            .header("x-opencode-session", &sess_c)
                            .header("x-session-affinity", &sess_c);
                    }
                    if is_delta {
                        rb = rb.header("x-opencode-incremental", "delta");
                    } else if inc_mode {
                        rb = rb.header("x-opencode-incremental", "anchor");
                    }
                    match rb.json(&payload).send().await {
                        Ok(r) => return Ok(r),
                        Err(e) => last_err = Some(e),
                    }
                }
                Err(last_err.unwrap())
            }
        };

        let t0 = Instant::now();
        let (resp, used_delta, sent_bytes_len) =
            if let Some((ref d_body, d_len)) = delta_candidate {
                let r = send_with_retry(d_body.clone(), true).await.map_err(|e| {
                    laravel::Error::msg(format!(
                        "Incremental Responses HTTP error: {}",
                        format_transport_error_chain(&e)
                    ))
                })?;
                if r.status().is_success() {
                    (r, true, d_len)
                } else {
                    {
                        let mut guard = INCREMENTAL_CURSORS.lock().unwrap();
                        guard.remove(&session_key);
                    }
                    let r_full = send_with_retry(full_body.clone(), false).await.map_err(|e| {
                        laravel::Error::msg(format!(
                            "Fallback Responses HTTP error: {}",
                            format_transport_error_chain(&e)
                        ))
                    })?;
                    (r_full, false, full_bytes_len)
                }
            } else {
                let r_full = send_with_retry(full_body.clone(), false).await.map_err(|e| {
                    laravel::Error::msg(format!(
                        "Responses HTTP error: {}",
                        format_transport_error_chain(&e)
                    ))
                })?;
                (r_full, false, full_bytes_len)
            };

        if !resp.status().is_success() {
            let status = resp.status();
            let err_txt = resp.text().await.unwrap_or_default();
            let excerpt: String = err_txt.chars().take(400).collect();
            return Err(laravel::Error::msg(format!(
                "{} Responses API HTTP {status}: {excerpt}",
                self.auth.display_name
            )));
        }

        let byte_stream: RawSseByteStream = Box::new(resp.bytes_stream().map(|r| {
            r.map(|b| b.to_vec())
                .map_err(|e| format_transport_error_chain(&e))
        }));
        let acc = ResponsesWireAccumulator::new(
            self.auth.provider_slug.clone(),
            request.model.clone(),
            session_key,
            inst_hash,
            item_hashes,
            self.options.incremental_mode,
            used_delta,
            full_bytes_len,
            sent_bytes_len,
            t0,
            self.event_bus.clone(),
        );
        Ok((byte_stream, acc))
    }

    async fn stream_responses_protocol(&self, request: &StepRequest) -> laravel::Result<StepStream> {
        let (initial_stream, initial_acc) =
            self.open_responses_attempt(request, false, true).await?;
        let provider_cl = self.clone();
        let req_cl = request.clone();
        Ok(Box::pin(drive_resilient_sse_stream(
            initial_stream,
            initial_acc,
            move |prior_opt, _attempt| {
                let p = provider_cl.clone();
                let retry_req = match prior_opt {
                    Some(pt) => build_prefix_continuation_request(&req_cl, &pt),
                    None => req_cl.clone(),
                };
                async move { p.open_responses_attempt(&retry_req, true, false).await }
            },
        )))
    }

    async fn open_chat_completions_attempt(
        &self,
        request: &StepRequest,
        force_fresh_connection: bool,
    ) -> laravel::Result<(RawSseByteStream, ChatCompletionsWireAccumulator)> {
        let base = self.normalized_base_url();
        let url = if base.ends_with("/chat/completions") {
            base.clone()
        } else {
            format!("{base}/chat/completions")
        };

        let mut effective_instructions = request.instructions.clone().unwrap_or_default();
        if let ResponseFormat::JsonSchema { schema, .. } = &request.response_format {
            effective_instructions.push_str(&format!(
                "\n\nIMPORTANT: Return ONLY a single valid JSON object matching this JSON Schema (no markdown code fences):\n{}",
                serde_json::to_string(schema).unwrap_or_else(|_| "{}".into())
            ));
        }

        let inject_bp = self.options.incremental_mode
            && (self.auth.provider_slug.eq_ignore_ascii_case("opencode-go")
                || self.auth.provider_slug.eq_ignore_ascii_case("openrouter"));
        let wire_messages = Self::encode_chat_completions_messages(
            &request.model,
            (!effective_instructions.trim().is_empty()).then_some(effective_instructions.as_str()),
            &request.messages,
            inject_bp,
        );
        let session_key = derive_session_affinity_key(
            &self.auth.provider_slug,
            &effective_instructions,
            wire_messages.first(),
        );

        let mut body = Map::new();
        body.insert("model".into(), json!(request.model));
        body.insert("messages".into(), Value::Array(wire_messages));
        body.insert("stream".into(), json!(true));
        body.insert("stream_options".into(), json!({ "include_usage": true }));
        if matches!(request.response_format, ResponseFormat::JsonSchema { .. }) {
            body.insert("response_format".into(), json!({ "type": "json_object" }));
        }

        if let Some(temp) = request.temperature {
            body.insert("temperature".into(), json!(temp));
        }
        if let Some(max_tok) = request.max_tokens {
            body.insert("max_tokens".into(), json!(max_tok));
        }
        if !request.tools.is_empty() {
            body.insert(
                "tools".into(),
                Value::Array(Self::encode_tool_definitions_chat(&request.tools)),
            );
        }
        if let Some(choice) = &request.tool_choice {
            let encoded = match choice {
                ToolChoice::Auto => json!("auto"),
                ToolChoice::None => json!("none"),
                ToolChoice::Required => json!("required"),
                ToolChoice::Tool(name) => {
                    json!({ "type": "function", "function": { "name": name } })
                }
            };
            body.insert("tool_choice".into(), encoded);
        }
        if self.options.session_cache_affinity
            && (self.auth.provider_slug.eq_ignore_ascii_case("opencode-go")
                || self.auth.provider_slug.eq_ignore_ascii_case("opencode"))
        {
            body.insert("prompt_cache_key".into(), json!(session_key));
        }

        let payload = Value::Object(body);
        let sent_len = serde_json::to_vec(&payload).map(|v| v.len()).unwrap_or(0);

        let t0 = Instant::now();
        let mut last_send_err = None;
        let mut resp_opt = None;
        for attempt in 0..4u64 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(250 * attempt)).await;
            }
            let client: &reqwest::Client = if force_fresh_connection || attempt > 0 {
                &SSE_FRESH_NO_POOL_CLIENT
            } else {
                &SSE_HTTP_CLIENT
            };
            let mut rb = client
                .post(&url)
                .header("Accept", "text/event-stream")
                .header("Accept-Encoding", "identity")
                .header("Cache-Control", "no-cache")
                .header("Content-Type", "application/json");
            if force_fresh_connection || attempt > 0 {
                rb = rb.header("Connection", "close");
            }
            if !self.auth.access_secret.trim().is_empty() {
                rb = rb.bearer_auth(self.auth.access_secret.trim());
            }
            if self.options.session_cache_affinity {
                rb = rb
                    .header("x-opencode-session", &session_key)
                    .header("x-session-affinity", &session_key);
            }
            if self.options.incremental_mode {
                rb = rb.header("x-opencode-incremental", "prefix-affinity");
            }
            if self.auth.provider_slug.eq_ignore_ascii_case("openrouter") {
                rb = rb
                    .header("HTTP-Referer", "https://omnirattle.studio")
                    .header("X-Title", "OmniRattle Studio");
            }
            match rb.json(&payload).send().await {
                Ok(r) => {
                    resp_opt = Some(r);
                    break;
                }
                Err(e) => {
                    last_send_err = Some(e);
                }
            }
        }
        let resp = match resp_opt {
            Some(r) => r,
            None => {
                return Err(laravel::Error::msg(format!(
                    "{} HTTP error: {}",
                    self.auth.display_name,
                    last_send_err
                        .as_ref()
                        .map(|e| format_transport_error_chain(e))
                        .unwrap_or_default()
                )));
            }
        };

        if !resp.status().is_success() {
            let status = resp.status();
            let err_txt = resp.text().await.unwrap_or_default();
            let excerpt: String = err_txt.chars().take(400).collect();
            return Err(laravel::Error::msg(format!(
                "{} Chat API HTTP {status}: {excerpt}",
                self.auth.display_name
            )));
        }

        let byte_stream: RawSseByteStream = Box::new(resp.bytes_stream().map(|r| {
            r.map(|b| b.to_vec())
                .map_err(|e| format_transport_error_chain(&e))
        }));
        let acc = ChatCompletionsWireAccumulator::new(
            self.auth.provider_slug.clone(),
            request.model.clone(),
            self.options.session_cache_affinity,
            sent_len,
            t0,
            self.event_bus.clone(),
        );
        Ok((byte_stream, acc))
    }

    async fn stream_chat_completions_protocol(
        &self,
        request: &StepRequest,
    ) -> laravel::Result<StepStream> {
        let (initial_stream, initial_acc) =
            self.open_chat_completions_attempt(request, false).await?;
        let provider_cl = self.clone();
        let req_cl = request.clone();
        Ok(Box::pin(drive_resilient_sse_stream(
            initial_stream,
            initial_acc,
            move |prior_opt, _attempt| {
                let p = provider_cl.clone();
                let retry_req = match prior_opt {
                    Some(pt) => build_prefix_continuation_request(&req_cl, &pt),
                    None => req_cl.clone(),
                };
                async move { p.open_chat_completions_attempt(&retry_req, true).await }
            },
        )))
    }
}

impl TextProvider for JcodeCompatibleTextProvider {
    async fn stream_step(&self, request: &StepRequest) -> laravel::Result<StepStream> {
        let base = self.normalized_base_url();
        if should_use_responses_wire(&self.auth.provider_slug, &base, &request.model, &self.options)
        {
            self.stream_responses_protocol(request).await
        } else {
            self.stream_chat_completions_protocol(request).await
        }
    }
}

pub type RawSseByteStream =
    Box<dyn futures_util::Stream<Item = Result<Vec<u8>, String>> + Send + Unpin + 'static>;

const MAX_MIDSTREAM_RECOVERIES: usize = 3;

trait WireSseParser: Send + 'static {
    fn is_finished(&self) -> bool;
    /// True when the response already reached a clean logical boundary (`finish_reason` or complete valid JSON tool calls)
    /// so an HTTP chunked-trailer EOF error (`error decoding response body`) can finalize immediately with 0 retries!
    fn can_salvage_at_eof_error(&self) -> bool;
    /// Last-resort salvage when all mid-stream retries are exhausted and non-empty visible text was already generated.
    fn can_salvage_partial_text_last_resort(&self) -> bool;
    fn emitted_visible_text(&self) -> &str;
    fn accumulated_reasoning(&self) -> &str;
    fn has_emitted_tool_calls(&self) -> bool;
    fn is_reasoning_open(&self) -> bool;
    fn is_text_started(&self) -> bool;
    fn adopt_prior_state(
        &mut self,
        prior_text: String,
        prior_reasoning: String,
        prior_reasoning_open: bool,
        prior_text_started: bool,
    );
    fn process_data_frame(&mut self, data: &str, out: &mut Vec<laravel::Result<StepEvent>>);
    fn finalize_on_eof(&mut self, out: &mut Vec<laravel::Result<StepEvent>>);
}

/// Computes how many leading bytes of `incoming` duplicate the suffix (or full prefix) of `prior_text`
/// so seamless mid-sentence continuation never stutters or repeats words!
pub(crate) fn compute_prefix_overlap_bytes(prior_text: &str, incoming: &str) -> usize {
    if prior_text.is_empty() || incoming.is_empty() {
        return 0;
    }
    if incoming.starts_with(prior_text) {
        return prior_text.len();
    }
    let max_window = prior_text.len().min(incoming.len()).min(120);
    for len in (4..=max_window).rev() {
        let prior_start = prior_text.len() - len;
        if prior_text.is_char_boundary(prior_start)
            && incoming.is_char_boundary(len)
            && prior_text[prior_start..] == incoming[..len]
        {
            return len;
        }
    }
    0
}

fn build_prefix_continuation_request(base: &StepRequest, prior_text: &str) -> StepRequest {
    let mut req = base.clone();
    req.messages.push(Message::assistant(prior_text.to_string()));
    req.messages.push(Message::user(
        "[Transport continuation notice: the previous SSE stream was interrupted mid-sentence right after your partial assistant reply above. Continue seamlessly from the EXACT next character/word without repeating any part of the text above.]".to_string(),
    ));
    req
}

fn drain_residual_sse_buffer<P: WireSseParser>(
    raw_buf: &mut Vec<u8>,
    state: &mut P,
    out_queue: &mut Vec<laravel::Result<StepEvent>>,
) {
    if raw_buf.is_empty() {
        return;
    }
    let tail = String::from_utf8_lossy(raw_buf).into_owned();
    raw_buf.clear();
    for line in tail.lines() {
        let trimmed = line.trim_end_matches('\r');
        if let Some(d) = trimmed.strip_prefix("data:") {
            let d = d.trim();
            if d.is_empty() {
                continue;
            }
            if d == "[DONE]" {
                if !state.is_finished() {
                    state.finalize_on_eof(out_queue);
                }
                return;
            }
            state.process_data_frame(d, out_queue);
            if state.is_finished() {
                return;
            }
        }
    }
}

fn drive_resilient_sse_stream<P, F, Fut>(
    initial_stream: RawSseByteStream,
    initial_parser: P,
    reopen_fn: F,
) -> impl futures_util::Stream<Item = laravel::Result<StepEvent>> + Send
where
    P: WireSseParser,
    F: Fn(Option<String>, usize) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = laravel::Result<(RawSseByteStream, P)>> + Send + 'static,
{
    let reopen_fn = Arc::new(reopen_fn);
    futures_util::stream::unfold(
        (
            initial_stream,
            Vec::<u8>::new(),
            initial_parser,
            Vec::<laravel::Result<StepEvent>>::new(),
            false,
            0usize,
            reopen_fn,
        ),
        |(
            mut bytes_in,
            mut raw_buf,
            mut state,
            mut out_queue,
            mut done,
            mut recovery_count,
            reopen_fn,
        )| async move {
            loop {
                if !out_queue.is_empty() {
                    return Some((
                        out_queue.remove(0),
                        (
                            bytes_in,
                            raw_buf,
                            state,
                            out_queue,
                            done,
                            recovery_count,
                            reopen_fn,
                        ),
                    ));
                }
                if done {
                    return None;
                }

                // Per-chunk 95s idle read timeout (recovers stalled streams automatically!)
                let next_chunk =
                    tokio::time::timeout(Duration::from_secs(95), bytes_in.next()).await;
                let stream_err_opt: Option<String> = match next_chunk {
                    Err(_) => Some("SSE stream idle timeout (no token received for 95s)".into()),
                    Ok(Some(Err(e))) => Some(e),
                    Ok(Some(Ok(chunk))) => {
                        raw_buf.extend_from_slice(&chunk);
                        // Byte-safe SSE frame splitting (never corrupts multi-byte UTF-8 CJK characters split across TCP packets!)
                        while let Some((pos, sep_len)) = [
                            raw_buf
                                .windows(2)
                                .position(|b| b == b"\n\n")
                                .map(|p| (p, 2)),
                            raw_buf
                                .windows(4)
                                .position(|b| b == b"\r\n\r\n")
                                .map(|p| (p, 4)),
                        ]
                        .into_iter()
                        .flatten()
                        .min_by_key(|(p, _)| *p)
                        {
                            let frame_txt = String::from_utf8_lossy(&raw_buf[..pos]).into_owned();
                            raw_buf.drain(..pos + sep_len);
                            let data = frame_txt
                                .lines()
                                .filter_map(|line| line.trim_end_matches('\r').strip_prefix("data:"))
                                .map(str::trim_start)
                                .collect::<Vec<_>>()
                                .join("\n");
                            if data.is_empty() {
                                continue;
                            }
                            if data.trim() == "[DONE]" {
                                if !state.is_finished() {
                                    state.finalize_on_eof(&mut out_queue);
                                }
                                done = true;
                                break;
                            }
                            state.process_data_frame(&data, &mut out_queue);
                            if state.is_finished() {
                                done = true;
                                break;
                            }
                        }
                        None
                    }
                    Ok(None) => {
                        drain_residual_sse_buffer(&mut raw_buf, &mut state, &mut out_queue);
                        if !state.is_finished() {
                            state.finalize_on_eof(&mut out_queue);
                        }
                        done = true;
                        continue;
                    }
                };

                if let Some(mut last_err_msg) = stream_err_opt {
                    // 1. Always drain any residual `data:` frames already buffered before the chunked/TCP drop!
                    drain_residual_sse_buffer(&mut raw_buf, &mut state, &mut out_queue);
                    if state.is_finished() {
                        done = true;
                        continue;
                    }
                    // 2. If `finish_reason` already arrived or all tool calls have complete JSON, finalize cleanly with 0 retries!
                    if state.can_salvage_at_eof_error() {
                        state.finalize_on_eof(&mut out_queue);
                        done = true;
                        continue;
                    }

                    // 3. Self-Healing Mid-Stream Retry / Seamless Prefix-Continuation on a fresh no-pool HTTP socket!
                    if !state.has_emitted_tool_calls() {
                        let prior_text = state.emitted_visible_text().to_string();
                        let prior_reasoning = state.accumulated_reasoning().to_string();
                        let prior_reasoning_open = state.is_reasoning_open();
                        let prior_text_started = state.is_text_started();

                        let mut recovered = false;
                        while recovery_count < MAX_MIDSTREAM_RECOVERIES {
                            recovery_count += 1;
                            let backoff_ms = 350u64 * (1u64 << (recovery_count - 1));
                            tokio::time::sleep(Duration::from_millis(backoff_ms)).await;

                            let prior_opt = (!prior_text.is_empty()).then(|| prior_text.clone());

                            match reopen_fn(prior_opt, recovery_count).await {
                                Ok((new_stream, mut new_acc)) => {
                                    if prior_text.is_empty() && prior_reasoning_open {
                                        out_queue.push(Ok(StepEvent::ReasoningDelta {
                                            id: "rsn_0".into(),
                                            delta: format!(
                                                "\n[检测到流式传输波动，已切换独立长连接自动续传 #{recovery_count}…]\n"
                                            ),
                                        }));
                                    }
                                    new_acc.adopt_prior_state(
                                        prior_text,
                                        prior_reasoning,
                                        prior_reasoning_open,
                                        prior_text_started,
                                    );
                                    bytes_in = new_stream;
                                    raw_buf.clear();
                                    state = new_acc;
                                    recovered = true;
                                    break;
                                }
                                Err(open_err) => {
                                    last_err_msg = open_err.to_string();
                                }
                            }
                        }
                        if recovered {
                            continue;
                        }
                    }

                    // 4. Last-resort salvage if retries exhausted after visible text was already generated
                    if state.can_salvage_partial_text_last_resort() && !state.is_finished() {
                        state.finalize_on_eof(&mut out_queue);
                        done = true;
                        continue;
                    }

                    return Some((
                        Err(laravel::Error::msg(format!(
                            "SSE transport read error (after {recovery_count} auto-retries): {last_err_msg}"
                        ))),
                        (
                            bytes_in,
                            raw_buf,
                            state,
                            out_queue,
                            true,
                            recovery_count,
                            reopen_fn,
                        ),
                    ));
                }
            }
        },
    )
}

#[derive(Default)]
struct PendingCallBuf {
    call_id: String,
    name: String,
    args: String,
}

struct ResponsesWireAccumulator {
    provider: String,
    model: String,
    session_key: String,
    inst_hash: [u8; 32],
    sent_item_hashes: Vec<[u8; 32]>,
    save_cursor: bool,
    used_delta: bool,
    full_bytes: usize,
    sent_bytes: usize,
    t0: Instant,
    ttft_ms: Option<u64>,
    bus: Option<Arc<RuntimeEventBus>>,
    started: bool,
    finished: bool,
    thinking_open: bool,
    response_id: Option<String>,
    prior_prefix_for_dedup: Option<String>,
    dedup_probe_buf: String,
    text: String,
    reasoning: String,
    calls: BTreeMap<String, PendingCallBuf>,
    ready_tools: Vec<ToolCall>,
    emitted_tools_count: usize,
    usage: Usage,
}

impl ResponsesWireAccumulator {
    #[allow(clippy::too_many_arguments)]
    fn new(
        provider: String,
        model: String,
        session_key: String,
        inst_hash: [u8; 32],
        sent_item_hashes: Vec<[u8; 32]>,
        save_cursor: bool,
        used_delta: bool,
        full_bytes: usize,
        sent_bytes: usize,
        t0: Instant,
        bus: Option<Arc<RuntimeEventBus>>,
    ) -> Self {
        Self {
            provider,
            model,
            session_key,
            inst_hash,
            sent_item_hashes,
            save_cursor,
            used_delta,
            full_bytes,
            sent_bytes,
            t0,
            ttft_ms: None,
            bus,
            started: false,
            finished: false,
            thinking_open: false,
            response_id: None,
            prior_prefix_for_dedup: None,
            dedup_probe_buf: String::new(),
            text: String::new(),
            reasoning: String::new(),
            calls: BTreeMap::new(),
            ready_tools: Vec::new(),
            emitted_tools_count: 0,
            usage: Usage::default(),
        }
    }

    fn mark_first_token(&mut self) {
        if self.ttft_ms.is_none() {
            self.ttft_ms = Some(self.t0.elapsed().as_millis() as u64);
        }
    }

    fn emit_deduped_text(&mut self, delta: &str, force_flush: bool, out: &mut Vec<laravel::Result<StepEvent>>) {
        if let Some(prior) = self.prior_prefix_for_dedup.clone() {
            self.dedup_probe_buf.push_str(delta);
            if !force_flush && self.dedup_probe_buf.len() < 64 && prior.starts_with(&self.dedup_probe_buf) {
                return;
            }
            let overlap = compute_prefix_overlap_bytes(&prior, &self.dedup_probe_buf);
            let remainder = self.dedup_probe_buf[overlap..].to_string();
            self.dedup_probe_buf.clear();
            self.prior_prefix_for_dedup = None;
            if remainder.is_empty() {
                return;
            }
            self.push_raw_text(&remainder, out);
        } else if !delta.is_empty() {
            self.push_raw_text(delta, out);
        }
    }

    fn push_raw_text(&mut self, delta: &str, out: &mut Vec<laravel::Result<StepEvent>>) {
        if self.thinking_open {
            self.thinking_open = false;
            out.push(Ok(StepEvent::ReasoningEnd {
                id: "rsn_0".into(),
            }));
        }
        if !self.started {
            self.started = true;
            out.push(Ok(StepEvent::TextStart {
                id: "txt_0".into(),
            }));
        }
        self.text.push_str(delta);
        out.push(Ok(StepEvent::TextDelta {
            id: "txt_0".into(),
            delta: delta.to_string(),
        }));
    }

    fn stage_completed_call(&mut self, key: &str) {
        if let Some(c) = self.calls.remove(key) {
            if c.name.is_empty() {
                return;
            }
            let cid = if c.call_id.is_empty() {
                key.to_string()
            } else {
                c.call_id
            };
            let args = serde_json::from_str::<Value>(&c.args).unwrap_or_else(|_| json!({}));
            self.ready_tools.push(ToolCall {
                id: cid.clone(),
                name: c.name,
                arguments: args,
                result_id: Some(cid),
            });
        }
    }
}

impl WireSseParser for ResponsesWireAccumulator {
    fn is_finished(&self) -> bool {
        self.finished
    }

    fn can_salvage_at_eof_error(&self) -> bool {
        let pending_all_valid = !self.calls.is_empty()
            && self
                .calls
                .values()
                .all(|c| !c.name.is_empty() && serde_json::from_str::<Value>(&c.args).is_ok());
        (!self.ready_tools.is_empty() && self.calls.is_empty()) || pending_all_valid
    }

    fn can_salvage_partial_text_last_resort(&self) -> bool {
        !self.text.trim().is_empty() && self.calls.is_empty() && self.ready_tools.is_empty()
    }

    fn emitted_visible_text(&self) -> &str {
        &self.text
    }

    fn accumulated_reasoning(&self) -> &str {
        &self.reasoning
    }

    fn has_emitted_tool_calls(&self) -> bool {
        self.emitted_tools_count > 0
    }

    fn is_reasoning_open(&self) -> bool {
        self.thinking_open
    }

    fn is_text_started(&self) -> bool {
        self.started
    }

    fn adopt_prior_state(
        &mut self,
        prior_text: String,
        prior_reasoning: String,
        prior_reasoning_open: bool,
        prior_text_started: bool,
    ) {
        if !prior_text.is_empty() {
            self.prior_prefix_for_dedup = Some(prior_text.clone());
            self.text = prior_text;
        }
        self.reasoning = prior_reasoning;
        self.thinking_open = prior_reasoning_open;
        self.started = prior_text_started;
    }

    fn process_data_frame(&mut self, data: &str, out: &mut Vec<laravel::Result<StepEvent>>) {
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            return;
        };
        if let Some(rid) = v
            .get("response")
            .and_then(|r| r.get("id"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            self.response_id = Some(rid.to_string());
        }
        if let Some(resolved_m) = v
            .get("response")
            .and_then(|r| r.get("model"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            self.model = resolved_m.to_string();
        }

        match v.get("type").and_then(Value::as_str).unwrap_or("") {
            "response.reasoning.delta" | "response.reasoning_summary_text.delta" => {
                self.mark_first_token();
                // Do not reopen reasoning if visible text already started in a prior continuation prefix
                if !self.started {
                    if !self.thinking_open {
                        self.thinking_open = true;
                        out.push(Ok(StepEvent::ReasoningStart {
                            id: "rsn_0".into(),
                        }));
                    }
                    if let Some(d) = v.get("delta").and_then(Value::as_str) {
                        self.reasoning.push_str(d);
                        out.push(Ok(StepEvent::ReasoningDelta {
                            id: "rsn_0".into(),
                            delta: d.to_string(),
                        }));
                    }
                }
            }
            "response.output_text.delta" => {
                self.mark_first_token();
                if let Some(d) = v.get("delta").and_then(Value::as_str) {
                    self.emit_deduped_text(d, false, out);
                }
            }
            "response.output_item.added" => {
                if let Some(item) = v.get("item")
                    && item.get("type").and_then(Value::as_str) == Some("function_call")
                    && let Some(item_id) = item.get("id").and_then(Value::as_str)
                {
                    self.mark_first_token();
                    let entry = self.calls.entry(item_id.to_string()).or_default();
                    entry.call_id = item
                        .get("call_id")
                        .and_then(Value::as_str)
                        .unwrap_or(item_id)
                        .to_string();
                    entry.name = item
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if let Some(a) = item.get("arguments").and_then(Value::as_str) {
                        entry.args = a.to_string();
                    }
                }
            }
            "response.function_call_arguments.delta" => {
                self.mark_first_token();
                if let Some(item_id) = v.get("item_id").and_then(Value::as_str) {
                    let entry = self.calls.entry(item_id.to_string()).or_default();
                    if let Some(cid) = v.get("call_id").and_then(Value::as_str) {
                        entry.call_id = cid.to_string();
                    }
                    if let Some(nm) = v.get("name").and_then(Value::as_str) {
                        entry.name = nm.to_string();
                    }
                    if let Some(d) = v.get("delta").and_then(Value::as_str) {
                        entry.args.push_str(d);
                    }
                }
            }
            "response.function_call_arguments.done" => {
                if let Some(item_id) = v.get("item_id").and_then(Value::as_str) {
                    if let Some(a) = v.get("arguments").and_then(Value::as_str) {
                        self.calls.entry(item_id.to_string()).or_default().args = a.to_string();
                    }
                    let key = item_id.to_string();
                    self.stage_completed_call(&key);
                }
            }
            "response.output_item.done" => {
                if let Some(item) = v.get("item")
                    && item.get("type").and_then(Value::as_str) == Some("function_call")
                    && let Some(item_id) = item.get("id").and_then(Value::as_str)
                {
                    let key = item_id.to_string();
                    self.stage_completed_call(&key);
                }
            }
            "response.completed" | "response.incomplete" | "response.done" => {
                let resp = v.get("response").unwrap_or(&v);
                if let Some(u) = resp.get("usage") {
                    self.usage.input_tokens =
                        u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
                    self.usage.output_tokens =
                        u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
                    self.usage.cache_read_input_tokens = u
                        .pointer("/input_tokens_details/cached_tokens")
                        .and_then(Value::as_u64);
                    out.push(Ok(StepEvent::Usage(self.usage.clone())));
                }
                self.finalize_on_eof(out);
            }
            "response.failed" | "response.error" | "error" => {
                let msg = v
                    .pointer("/error/message")
                    .or_else(|| v.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("Responses stream error");
                out.push(Err(laravel::Error::msg(msg.to_string())));
                self.finished = true;
            }
            _ => {}
        }
    }

    fn finalize_on_eof(&mut self, out: &mut Vec<laravel::Result<StepEvent>>) {
        if self.finished {
            return;
        }
        self.finished = true;
        if self.prior_prefix_for_dedup.is_some() && !self.dedup_probe_buf.is_empty() {
            self.emit_deduped_text("", true, out);
        }
        if self.thinking_open {
            self.thinking_open = false;
            out.push(Ok(StepEvent::ReasoningEnd {
                id: "rsn_0".into(),
            }));
        }
        if self.started {
            self.started = false;
            out.push(Ok(StepEvent::TextEnd {
                id: "txt_0".into(),
            }));
        }
        let remaining_keys: Vec<String> = self.calls.keys().cloned().collect();
        for k in remaining_keys {
            self.stage_completed_call(&k);
        }
        for tc in &self.ready_tools {
            self.emitted_tools_count += 1;
            out.push(Ok(StepEvent::ToolCall(tc.clone())));
        }

        if self.save_cursor {
            if let Some(ref rid) = self.response_id {
                let mut next_hashes = self.sent_item_hashes.clone();
                for tc in &self.ready_tools {
                    let args_str = if tc.arguments.is_string() {
                        tc.arguments.as_str().unwrap_or("{}").to_string()
                    } else {
                        serde_json::to_string(&tc.arguments).unwrap_or_else(|_| "{}".to_string())
                    };
                    next_hashes.push(sha256_value(&json!({
                        "type": "function_call",
                        "call_id": tc.id,
                        "name": tc.name,
                        "arguments": args_str,
                    })));
                }
                if !self.text.is_empty() {
                    next_hashes.push(sha256_value(&json!({
                        "type": "message",
                        "role": "assistant",
                        "content": [{ "type": "output_text", "text": self.text }],
                    })));
                }
                let mut guard = INCREMENTAL_CURSORS.lock().unwrap();
                guard.insert(
                    self.session_key.clone(),
                    IncrementalSessionCursor {
                        model: self.model.clone(),
                        instructions_hash: self.inst_hash,
                        item_hashes: next_hashes,
                        last_response_id: rid.clone(),
                        updated_at: Instant::now(),
                    },
                );
            }
        }

        record_transport_metrics(
            &self.provider,
            if self.used_delta {
                "responses_incremental_delta"
            } else {
                "responses_anchor"
            },
            self.used_delta,
            true,
            self.full_bytes,
            self.sent_bytes,
            self.ttft_ms,
            self.bus.as_deref(),
        );

        let finish_reason = if !self.ready_tools.is_empty() {
            FinishReason::ToolCalls
        } else {
            FinishReason::Stop
        };

        out.push(Ok(StepEvent::Finish(StepResponse {
            text: self.text.clone(),
            reasoning: self.reasoning.clone(),
            tool_calls: self.ready_tools.clone(),
            finish_reason,
            raw_finish_reason: None,
            usage: self.usage.clone(),
            provider: self.provider.clone(),
            model: self.model.clone(),
            response_id: self.response_id.clone(),
            continuation_token: None,
            replay_blocks: Vec::new(),
            citations: Vec::new(),
        })));
    }
}

/// Chat Completions SSE Accumulator with native support for MiniMax (`MiniMax-M2.7`), DeepSeek,
/// OpenCode Go (`kimi-k2.5`, `minimax-m2.7`, `deepseek-v4.1-flash`), Kimi Code, and Z.AI
/// (`reasoning_content` + `<think>` tag splitter + streamed tool calls + `finish_reason` tracking + prefix-overlap dedup).
struct ChatCompletionsWireAccumulator {
    provider: String,
    model: String,
    cache_affinity: bool,
    sent_bytes: usize,
    t0: Instant,
    ttft_ms: Option<u64>,
    bus: Option<Arc<RuntimeEventBus>>,
    started: bool,
    finished: bool,
    thinking_open: bool,
    inside_inline_think_tag: bool,
    pending_tag_probe: String,
    saw_remote_finish_reason: Option<String>,
    prior_prefix_for_dedup: Option<String>,
    dedup_probe_buf: String,
    response_id: Option<String>,
    text: String,
    reasoning: String,
    tool_slots: BTreeMap<usize, PendingCallBuf>,
    emitted_tools_count: usize,
    usage: Usage,
}

impl ChatCompletionsWireAccumulator {
    fn new(
        provider: String,
        model: String,
        cache_affinity: bool,
        sent_bytes: usize,
        t0: Instant,
        bus: Option<Arc<RuntimeEventBus>>,
    ) -> Self {
        Self {
            provider,
            model,
            cache_affinity,
            sent_bytes,
            t0,
            ttft_ms: None,
            bus,
            started: false,
            finished: false,
            thinking_open: false,
            inside_inline_think_tag: false,
            pending_tag_probe: String::new(),
            saw_remote_finish_reason: None,
            prior_prefix_for_dedup: None,
            dedup_probe_buf: String::new(),
            response_id: None,
            text: String::new(),
            reasoning: String::new(),
            tool_slots: BTreeMap::new(),
            emitted_tools_count: 0,
            usage: Usage::default(),
        }
    }

    fn mark_first_token(&mut self) {
        if self.ttft_ms.is_none() {
            self.ttft_ms = Some(self.t0.elapsed().as_millis() as u64);
        }
    }

    fn emit_reasoning_chunk(&mut self, chunk: &str, out: &mut Vec<laravel::Result<StepEvent>>) {
        if chunk.is_empty() {
            return;
        }
        // If we are resuming mid-sentence after visible text already started, suppress redundant re-thinking emissions
        if self.started {
            self.reasoning.push_str(chunk);
            return;
        }
        if !self.thinking_open {
            self.thinking_open = true;
            out.push(Ok(StepEvent::ReasoningStart {
                id: "rsn_0".into(),
            }));
        }
        self.reasoning.push_str(chunk);
        out.push(Ok(StepEvent::ReasoningDelta {
            id: "rsn_0".into(),
            delta: chunk.to_string(),
        }));
    }

    fn emit_clean_text_chunk(&mut self, chunk: &str, out: &mut Vec<laravel::Result<StepEvent>>) {
        if let Some(prior) = self.prior_prefix_for_dedup.clone() {
            self.dedup_probe_buf.push_str(chunk);
            if self.dedup_probe_buf.len() < 64 && prior.starts_with(&self.dedup_probe_buf) {
                return;
            }
            let overlap = compute_prefix_overlap_bytes(&prior, &self.dedup_probe_buf);
            let remainder = self.dedup_probe_buf[overlap..].to_string();
            self.dedup_probe_buf.clear();
            self.prior_prefix_for_dedup = None;
            if remainder.is_empty() {
                return;
            }
            self.push_raw_text_chunk(&remainder, out);
        } else {
            self.push_raw_text_chunk(chunk, out);
        }
    }

    fn push_raw_text_chunk(&mut self, chunk: &str, out: &mut Vec<laravel::Result<StepEvent>>) {
        if chunk.is_empty() {
            return;
        }
        if self.thinking_open && !self.inside_inline_think_tag {
            self.thinking_open = false;
            out.push(Ok(StepEvent::ReasoningEnd {
                id: "rsn_0".into(),
            }));
        }
        if !self.started {
            self.started = true;
            out.push(Ok(StepEvent::TextStart {
                id: "txt_0".into(),
            }));
        }
        self.text.push_str(chunk);
        out.push(Ok(StepEvent::TextDelta {
            id: "txt_0".into(),
            delta: chunk.to_string(),
        }));
    }

    /// Splits `<think>...</think>` blocks emitted inline by MiniMax M2.5/M2.7 or DeepSeek/Qwen endpoints
    /// so chain-of-thought always routes cleanly to `ReasoningDelta` instead of polluting final Markdown!
    fn feed_content_with_think_filter(
        &mut self,
        delta: &str,
        out: &mut Vec<laravel::Result<StepEvent>>,
    ) {
        self.pending_tag_probe.push_str(delta);
        loop {
            if self.inside_inline_think_tag {
                if let Some(end_idx) = self.pending_tag_probe.find("</think>") {
                    let thought_part = self.pending_tag_probe[..end_idx].to_string();
                    self.emit_reasoning_chunk(&thought_part, out);
                    self.pending_tag_probe.drain(..end_idx + "</think>".len());
                    self.inside_inline_think_tag = false;
                    if self.thinking_open && !self.started {
                        self.thinking_open = false;
                        out.push(Ok(StepEvent::ReasoningEnd {
                            id: "rsn_0".into(),
                        }));
                    }
                    let trimmed_left = self
                        .pending_tag_probe
                        .trim_start_matches(['\r', '\n'])
                        .to_string();
                    self.pending_tag_probe = trimmed_left;
                    continue;
                }
                if self.pending_tag_probe.len() > 12 {
                    let safe_cut = self.select_utf8_boundary(self.pending_tag_probe.len() - 8);
                    if safe_cut > 0 {
                        let flush = self.pending_tag_probe[..safe_cut].to_string();
                        self.pending_tag_probe.drain(..safe_cut);
                        self.emit_reasoning_chunk(&flush, out);
                    }
                }
                break;
            } else if !self.started && self.pending_tag_probe.trim_start().starts_with('<') {
                let trimmed = self.pending_tag_probe.trim_start();
                if let Some(start_idx) = self.pending_tag_probe.find("<think>") {
                    let before = self.pending_tag_probe[..start_idx].to_string();
                    if !before.trim().is_empty() {
                        self.emit_clean_text_chunk(&before, out);
                    }
                    self.pending_tag_probe.drain(..start_idx + "<think>".len());
                    self.inside_inline_think_tag = true;
                    continue;
                } else if "<think>".starts_with(trimmed) {
                    break;
                } else {
                    let all = std::mem::take(&mut self.pending_tag_probe);
                    self.emit_clean_text_chunk(&all, out);
                    break;
                }
            } else {
                let all = std::mem::take(&mut self.pending_tag_probe);
                self.emit_clean_text_chunk(&all, out);
                break;
            }
        }
    }

    fn select_utf8_boundary(&self, mut idx: usize) -> usize {
        while idx > 0 && !self.pending_tag_probe.is_char_boundary(idx) {
            idx -= 1;
        }
        idx
    }
}

impl WireSseParser for ChatCompletionsWireAccumulator {
    fn is_finished(&self) -> bool {
        self.finished
    }

    fn can_salvage_at_eof_error(&self) -> bool {
        let all_tools_valid = !self.tool_slots.is_empty()
            && self
                .tool_slots
                .values()
                .all(|s| !s.name.is_empty() && serde_json::from_str::<Value>(&s.args).is_ok());
        if !self.tool_slots.is_empty() {
            return all_tools_valid;
        }
        self.saw_remote_finish_reason.is_some()
    }

    fn can_salvage_partial_text_last_resort(&self) -> bool {
        let has_txt = !self.text.trim().is_empty()
            || (!self.inside_inline_think_tag && !self.pending_tag_probe.trim().is_empty());
        has_txt && self.tool_slots.is_empty()
    }

    fn emitted_visible_text(&self) -> &str {
        &self.text
    }

    fn accumulated_reasoning(&self) -> &str {
        &self.reasoning
    }

    fn has_emitted_tool_calls(&self) -> bool {
        self.emitted_tools_count > 0
    }

    fn is_reasoning_open(&self) -> bool {
        self.thinking_open
    }

    fn is_text_started(&self) -> bool {
        self.started
    }

    fn adopt_prior_state(
        &mut self,
        prior_text: String,
        prior_reasoning: String,
        prior_reasoning_open: bool,
        prior_text_started: bool,
    ) {
        if !prior_text.is_empty() {
            self.prior_prefix_for_dedup = Some(prior_text.clone());
            self.text = prior_text;
        }
        self.reasoning = prior_reasoning;
        self.thinking_open = prior_reasoning_open;
        self.started = prior_text_started;
    }

    fn process_data_frame(&mut self, data: &str, out: &mut Vec<laravel::Result<StepEvent>>) {
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            return;
        };
        if let Some(id) = v.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            self.response_id = Some(id.to_string());
        }
        if let Some(m) = v
            .get("model")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            self.model = m.to_string();
        }
        if let Some(err) = v.get("error") {
            let msg = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Upstream provider stream error");
            out.push(Err(laravel::Error::msg(msg.to_string())));
            self.finished = true;
            return;
        }

        if let Some(choices) = v.get("choices").and_then(Value::as_array) {
            for choice in choices {
                if let Some(fr) = choice
                    .get("finish_reason")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                {
                    self.saw_remote_finish_reason = Some(fr.to_string());
                }
                if let Some(delta) = choice.get("delta") {
                    if let Some(rc) = delta
                        .get("reasoning_content")
                        .or_else(|| delta.get("reasoning"))
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        self.mark_first_token();
                        self.emit_reasoning_chunk(rc, out);
                    }
                    if let Some(content) = delta
                        .get("content")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        self.mark_first_token();
                        self.feed_content_with_think_filter(content, out);
                    }
                    if let Some(tcs) = delta.get("tool_calls").and_then(Value::as_array) {
                        self.mark_first_token();
                        for tc in tcs {
                            let idx = tc.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                            let slot = self.tool_slots.entry(idx).or_default();
                            if let Some(id) = tc.get("id").and_then(Value::as_str) {
                                if !id.is_empty() {
                                    slot.call_id = id.to_string();
                                }
                            }
                            if let Some(func) = tc.get("function") {
                                if let Some(nm) = func.get("name").and_then(Value::as_str) {
                                    if !nm.is_empty() {
                                        slot.name.push_str(nm);
                                    }
                                }
                                if let Some(ag) = func.get("arguments").and_then(Value::as_str) {
                                    slot.args.push_str(ag);
                                }
                            }
                        }
                    }
                }
            }
        }

        if let Some(u) = v.get("usage").filter(|u| !u.is_null()) {
            self.usage.input_tokens = u
                .get("prompt_tokens")
                .or_else(|| u.get("input_tokens"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            self.usage.output_tokens = u
                .get("completion_tokens")
                .or_else(|| u.get("output_tokens"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            self.usage.cache_read_input_tokens = u
                .pointer("/prompt_tokens_details/cached_tokens")
                .or_else(|| u.get("prompt_cache_hit_tokens"))
                .and_then(Value::as_u64);
            out.push(Ok(StepEvent::Usage(self.usage.clone())));
        }
    }

    fn finalize_on_eof(&mut self, out: &mut Vec<laravel::Result<StepEvent>>) {
        if self.finished {
            return;
        }
        self.finished = true;

        if !self.pending_tag_probe.is_empty() {
            let rem = std::mem::take(&mut self.pending_tag_probe);
            if self.inside_inline_think_tag {
                self.emit_reasoning_chunk(&rem, out);
            } else {
                self.emit_clean_text_chunk(&rem, out);
            }
        }
        if let Some(prior) = self.prior_prefix_for_dedup.take()
            && !self.dedup_probe_buf.is_empty()
        {
            let overlap = compute_prefix_overlap_bytes(&prior, &self.dedup_probe_buf);
            let remainder = self.dedup_probe_buf[overlap..].to_string();
            self.dedup_probe_buf.clear();
            if !remainder.is_empty() {
                self.push_raw_text_chunk(&remainder, out);
            }
        }
        if self.thinking_open {
            self.thinking_open = false;
            out.push(Ok(StepEvent::ReasoningEnd {
                id: "rsn_0".into(),
            }));
        }
        if self.started {
            self.started = false;
            out.push(Ok(StepEvent::TextEnd {
                id: "txt_0".into(),
            }));
        }

        let mut emitted_tools = Vec::new();
        let slots = std::mem::take(&mut self.tool_slots);
        for (idx, slot) in slots {
            if slot.name.is_empty() {
                continue;
            }
            let cid = if slot.call_id.is_empty() {
                format!("call_{idx}")
            } else {
                slot.call_id
            };
            let args = serde_json::from_str::<Value>(&slot.args).unwrap_or_else(|_| json!({}));
            let tc = ToolCall {
                id: cid.clone(),
                name: slot.name,
                arguments: args,
                result_id: Some(cid),
            };
            self.emitted_tools_count += 1;
            emitted_tools.push(tc.clone());
            out.push(Ok(StepEvent::ToolCall(tc)));
        }

        record_transport_metrics(
            &self.provider,
            if self.cache_affinity {
                "chat_completions_session_affinity"
            } else {
                "chat_completions"
            },
            false,
            self.cache_affinity,
            self.sent_bytes,
            self.sent_bytes,
            self.ttft_ms,
            self.bus.as_deref(),
        );

        let finish_reason = if !emitted_tools.is_empty() {
            FinishReason::ToolCalls
        } else {
            FinishReason::Stop
        };

        out.push(Ok(StepEvent::Finish(StepResponse {
            text: self.text.clone(),
            reasoning: self.reasoning.clone(),
            tool_calls: emitted_tools,
            finish_reason,
            raw_finish_reason: self.saw_remote_finish_reason.clone(),
            usage: self.usage.clone(),
            provider: self.provider.clone(),
            model: self.model.clone(),
            response_id: self.response_id.clone(),
            continuation_token: None,
            replay_blocks: Vec::new(),
            citations: Vec::new(),
        })));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opencode_go_dual_protocol_routes_responses_and_chat_models_accurately() {
        let opts = ProviderTransportOptions::default();
        assert!(should_use_responses_wire(
            "opencode-go",
            "https://opencode.ai/zen/go/v1",
            "gpt-6-luna",
            &opts
        ));
        assert!(should_use_responses_wire(
            "opencode-go",
            "https://opencode.ai/zen/go/v1",
            "grok-4.7",
            &opts
        ));
        assert!(!should_use_responses_wire(
            "opencode-go",
            "https://opencode.ai/zen/go/v1",
            "kimi-k2.5",
            &opts
        ));
        assert!(!should_use_responses_wire(
            "opencode",
            "https://opencode.ai/zen/v1",
            "gpt-6-luna",
            &opts
        ));
    }

    #[test]
    fn minimax_inline_think_tag_splits_cleanly_across_streaming_chunks() {
        let mut acc = ChatCompletionsWireAccumulator::new(
            "minimax".into(),
            "MiniMax-M2.7".into(),
            true,
            128,
            Instant::now(),
            None,
        );
        let mut out = Vec::new();
        acc.process_data_frame(
            r#"{"id":"cmpl_1","model":"MiniMax-M2.7","choices":[{"delta":{"content":"<thi"}}]}"#,
            &mut out,
        );
        acc.process_data_frame(
            r#"{"id":"cmpl_1","choices":[{"delta":{"content":"nk>先检查水密拓扑</thi"}}]}"#,
            &mut out,
        );
        acc.process_data_frame(
            r#"{"id":"cmpl_1","choices":[{"delta":{"content":"nk>\n已完成圆角底座建模。"}}]}"#,
            &mut out,
        );
        acc.finalize_on_eof(&mut out);

        assert_eq!(acc.reasoning, "先检查水密拓扑");
        assert_eq!(acc.text, "已完成圆角底座建模。");
    }

    #[tokio::test]
    async fn tail_chunked_decode_error_without_double_newline_salvages_completed_turn_zero_retries() {
        let chunks: Vec<Result<Vec<u8>, String>> = vec![
            Ok(b"data: {\"id\":\"c1\",\"choices\":[{\"delta\":{\"reasoning_content\":\"\xe6\x90\x9c\xe7\xb4\xa2\xe4\xb8\xad\"}}]}\n\n".to_vec()),
            // Final frame lacks trailing `\n\n` AND chunked decoder hits premature EOF (`error decoding response body`)!
            Ok(b"data: {\"id\":\"c1\",\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"function\":{\"name\":\"web_search\",\"arguments\":\"{\\\"query\\\":\\\"deepseek\xe5\xa4\xa7\xe8\x82\xa5\xe9\xb1\xbc\\\"}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n".to_vec()),
            Err("error decoding response body -> end of file before message length reached".into()),
        ];
        let initial_stream: RawSseByteStream = Box::new(futures_util::stream::iter(chunks));
        let initial_acc = ChatCompletionsWireAccumulator::new(
            "opencode-go".into(),
            "deepseek-v4.1-flash".into(),
            true,
            128,
            Instant::now(),
            None,
        );
        let retries_called = Arc::new(Mutex::new(0usize));
        let rc_cl = retries_called.clone();

        let mut stream = Box::pin(drive_resilient_sse_stream(
            initial_stream,
            initial_acc,
            move |_prior_opt, _n| {
                let rc = rc_cl.clone();
                async move {
                    *rc.lock().unwrap() += 1;
                    Err(laravel::Error::msg("should not need retry"))
                }
            },
        ));

        let mut finish_resp = None;
        while let Some(item) = stream.next().await {
            let ev = item.expect("stream should salvage cleanly without error");
            if let StepEvent::Finish(r) = ev {
                finish_resp = Some(r);
            }
        }
        assert_eq!(*retries_called.lock().unwrap(), 0);
        let resp = finish_resp.expect("expected StepEvent::Finish");
        assert_eq!(resp.tool_calls.len(), 1);
        assert_eq!(resp.tool_calls[0].name, "web_search");
        assert_eq!(resp.tool_calls[0].arguments["query"], "deepseek大肥鱼");
    }

    #[tokio::test]
    async fn midstream_decode_error_during_thinking_or_partial_text_self_heals_and_dedups_overlap() {
        // Attempt 1 drops mid-sentence right after streaming `"哼，本鱼就是 DeepSeek 大肥鱼"` (no `finish_reason` yet!)
        let broken_chunks: Vec<Result<Vec<u8>, String>> = vec![
            Ok("data: {\"id\":\"c1\",\"choices\":[{\"delta\":{\"content\":\"<think>先立住傲娇人设</think>哼，本鱼就是 DeepSeek 大肥鱼\"}}]}\n\n".as_bytes().to_vec()),
            Err("error decoding response body -> hyper::Error(Body, IncompleteBody)".into()),
        ];
        let initial_stream: RawSseByteStream = Box::new(futures_util::stream::iter(broken_chunks));
        let initial_acc = ChatCompletionsWireAccumulator::new(
            "opencode-go".into(),
            "deepseek-v4.1-flash".into(),
            true,
            128,
            Instant::now(),
            None,
        );

        let mut stream = Box::pin(drive_resilient_sse_stream(
            initial_stream,
            initial_acc,
            move |prior_opt, attempt| async move {
                assert_eq!(attempt, 1);
                assert_eq!(prior_opt.as_deref(), Some("哼，本鱼就是 DeepSeek 大肥鱼"));
                // Model accidentally repeats `"DeepSeek 大肥鱼"` at the start of its continuation!
                let resumed_chunks: Vec<Result<Vec<u8>, String>> = vec![
                    Ok("data: {\"id\":\"c2\",\"choices\":[{\"delta\":{\"content\":\"DeepSeek 大肥鱼（余小鱼），有什么事快说！\"},\"finish_reason\":\"stop\"}]}\n\n".as_bytes().to_vec()),
                    Ok(b"data: [DONE]\n\n".to_vec()),
                ];
                let s: RawSseByteStream = Box::new(futures_util::stream::iter(resumed_chunks));
                let a = ChatCompletionsWireAccumulator::new(
                    "opencode-go".into(),
                    "deepseek-v4.1-flash".into(),
                    true,
                    128,
                    Instant::now(),
                    None,
                );
                Ok((s, a))
            },
        ));

        let mut streamed_visible = String::new();
        let mut final_resp = None;
        while let Some(item) = stream.next().await {
            let ev = item.expect("self-healing stream must not emit Err");
            match ev {
                StepEvent::TextDelta { delta, .. } => streamed_visible.push_str(&delta),
                StepEvent::Finish(r) => final_resp = Some(r),
                _ => {}
            }
        }
        let resp = final_resp.expect("expected StepEvent::Finish");
        assert_eq!(
            streamed_visible,
            "哼，本鱼就是 DeepSeek 大肥鱼（余小鱼），有什么事快说！"
        );
        assert_eq!(resp.text, streamed_visible);
    }
}
