//! Native ChatGPT / Codex OAuth Responses `TextProvider` & Unified Multi-Provider Resolver for Laravel Rust 0.5.
//!
//! Bridges:
//!   - `codex_oauth` / `oauth2_pkce` (`https://chatgpt.com/backend-api/codex/responses` with `Bearer`,
//!     `ChatGPT-Account-Id`, `store: false`, multimodal image attachments, tool definitions & results,
//!     live SSE reasoning/text/tool deltas, and automatic OAuth refresh_token renewal!)
//!   - `anthropic` (`laravel::config::ai::Anthropic`)
//!   - `gemini` (`laravel::config::ai::Gemini`)
//!   - `openai` (`laravel::config::ai::OpenAi` `/v1/responses`)
//!   - `deepseek` / custom OpenAI-compatible endpoints (`laravel::config::ai::OpenAiCompatible`)

use crate::store::{DecryptedProviderAuth, StudioStore};
use crate::vault::{
    CHATGPT_CODEX_RESPONSES_BASE_URL, OPENAI_CODEX_PUBLIC_CLIENT_ID, OPENAI_OAUTH_TOKEN_URL,
    refresh_oauth_access_token,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use futures_util::StreamExt;
use laravel::ai::{
    self, AttachmentSource, ContentPart, FinishReason, Message, ProviderTarget, ReasoningEffort,
    ResponseFormat, Role, StepEvent, StepRequest, StepResponse, StepStream, TextProvider, ToolCall,
    ToolChoice, ToolDefinition, Usage,
};
use laravel::config::ai::{Anthropic, Gemini, OpenAi};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone)]
pub struct CodexOAuthTextProvider {
    pub store: Arc<StudioStore>,
    pub auth: DecryptedProviderAuth,
}

impl CodexOAuthTextProvider {
    async fn resolve_fresh_token(&self) -> (String, Option<String>) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let needs_refresh = self
            .auth
            .token_expires_at
            .is_some_and(|exp| exp > 0 && exp <= now + 90);

        if needs_refresh {
            if let Some(rt) = &self.auth.refresh_token {
                if let Ok(refreshed) = refresh_oauth_access_token(
                    OPENAI_OAUTH_TOKEN_URL,
                    OPENAI_CODEX_PUBLIC_CLIENT_ID,
                    rt,
                )
                .await
                {
                    let acct = refreshed
                        .account_id
                        .clone()
                        .or_else(|| self.auth.account_id.clone());
                    let _ = self.store.upsert_provider_credential_full(
                        &self.auth.provider_slug,
                        &self.auth.display_name,
                        &self.auth.auth_kind,
                        &self.auth.base_url,
                        &self.auth.default_model,
                        &refreshed.access_token,
                        refreshed.refresh_token.as_deref(),
                        acct.as_deref(),
                        refreshed.expires_at_unix,
                    );
                    return (refreshed.access_token, acct);
                }
            }
        }
        (self.auth.access_secret.clone(), self.auth.account_id.clone())
    }

    fn endpoint(&self) -> String {
        let base = if self.auth.base_url.trim().is_empty()
            || self.auth.base_url.contains("api.openai.com")
        {
            CHATGPT_CODEX_RESPONSES_BASE_URL
        } else {
            self.auth.base_url.trim_end_matches('/')
        };
        if base.ends_with("/responses") {
            base.to_string()
        } else {
            format!("{base}/responses")
        }
    }

    fn build_responses_payload(&self, request: &StepRequest, model_override: Option<&str>) -> Value {
        let mut body = Map::new();
        body.insert("model".into(), json!(model_override.unwrap_or(&request.model)));
        body.insert("stream".into(), json!(true));
        body.insert("store".into(), json!(false));

        let instructions = request
            .instructions
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("You are OmniRattle DirectorBunny, a verifiable engineering AI agent.");
        body.insert("instructions".into(), json!(instructions));
        body.insert("input".into(), Value::Array(encode_responses_input(&request.messages)));

        let effort_str = match request.reasoning {
            ReasoningEffort::Low => Some("low"),
            ReasoningEffort::Medium => Some("medium"),
            ReasoningEffort::High => Some("high"),
            _ => Some("medium"),
        };
        if let Some(eff) = effort_str {
            body.insert(
                "reasoning".into(),
                json!({ "effort": eff, "summary": "auto" }),
            );
        }

        if !request.tools.is_empty() {
            let tools: Vec<Value> = request.tools.iter().filter_map(encode_tool_def).collect();
            if !tools.is_empty() {
                body.insert("tools".into(), Value::Array(tools));
            }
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
                        "schema": normalize_strict_json_schema(schema),
                        "strict": strict,
                    }
                }),
            );
        }

        Value::Object(body)
    }
}

fn normalize_strict_json_schema(schema: &Value) -> Value {
    match schema {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                out.insert(k.clone(), normalize_strict_json_schema(v));
            }
            if out.get("type").and_then(Value::as_str) == Some("object") {
                out.insert("additionalProperties".into(), json!(false));
                if let Some(props) = out.get("properties").and_then(Value::as_object) {
                    let all_keys: Vec<Value> = props.keys().map(|k| json!(k)).collect();
                    out.insert("required".into(), Value::Array(all_keys));
                }
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(normalize_strict_json_schema).collect()),
        other => other.clone(),
    }
}

fn encode_tool_def(def: &ToolDefinition) -> Option<Value> {
    // Serialize `ToolDefinition` via serde to extract name, description, parameters cleanly across versions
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
    }))
}

fn encode_responses_input(messages: &[Message]) -> Vec<Value> {
    let mut items = Vec::new();

    for msg in messages {
        match msg.role {
            Role::System => {
                let txt = msg.text();
                if !txt.is_empty() {
                    items.push(json!({
                        "role": "developer",
                        "content": [{ "type": "input_text", "text": txt }]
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
                    items.push(json!({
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
                        ContentPart::ToolCall(call) => {
                            if !text_acc.is_empty() {
                                items.push(json!({
                                    "role": "assistant",
                                    "content": [{ "type": "output_text", "text": text_acc.clone() }]
                                }));
                                text_acc.clear();
                            }
                            let call_id = call.result_id.as_deref().unwrap_or(&call.id);
                            let args_str = match &call.arguments {
                                Value::String(s) => s.clone(),
                                other => serde_json::to_string(other).unwrap_or_else(|_| "{}".into()),
                            };
                            items.push(json!({
                                "type": "function_call",
                                "call_id": call_id,
                                "name": call.name,
                                "arguments": args_str,
                            }));
                        }
                        _ => {}
                    }
                }
                if !text_acc.is_empty() {
                    items.push(json!({
                        "role": "assistant",
                        "content": [{ "type": "output_text", "text": text_acc }]
                    }));
                }
            }
            Role::Tool => {
                for part in &msg.content {
                    if let ContentPart::ToolResult(res) = part {
                        let call_id = res.result_id.as_deref().unwrap_or(&res.id);
                        items.push(json!({
                            "type": "function_call_output",
                            "call_id": call_id,
                            "output": res.output.as_text(),
                        }));
                    }
                }
            }
        }
    }

    items
}

struct CodexSseAccumulator {
    provider: String,
    model: String,
    response_id: Option<String>,
    text: String,
    reasoning: String,
    tool_calls: Vec<ToolCall>,
    usage: Usage,
    finish_reason: FinishReason,
    text_started: bool,
    reasoning_started: bool,
    pending_fn_calls: BTreeMap<String, (String, String, String)>, // item_id -> (call_id, name, args_buf)
    finished: bool,
}

impl CodexSseAccumulator {
    fn new(provider: String, model: String) -> Self {
        Self {
            provider,
            model,
            response_id: None,
            text: String::new(),
            reasoning: String::new(),
            tool_calls: Vec::new(),
            usage: Usage::default(),
            finish_reason: FinishReason::Stop,
            text_started: false,
            reasoning_started: false,
            pending_fn_calls: BTreeMap::new(),
            finished: false,
        }
    }

    fn process_json(&mut self, payload: &Value, events: &mut Vec<laravel::Result<StepEvent>>) {
        let kind = payload.get("type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "response.created" => {
                if let Some(r) = payload.get("response") {
                    if let Some(id) = r.get("id").and_then(Value::as_str) {
                        self.response_id = Some(id.to_string());
                    }
                    if let Some(m) = r.get("model").and_then(Value::as_str) {
                        self.model = m.to_string();
                    }
                }
            }
            "response.output_item.added" => {
                if let Some(item) = payload.get("item") {
                    if item.get("type").and_then(Value::as_str) == Some("function_call") {
                        let item_id = item
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("fc_0")
                            .to_string();
                        let call_id = item
                            .get("call_id")
                            .and_then(Value::as_str)
                            .unwrap_or(&item_id)
                            .to_string();
                        let name = item
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        events.push(Ok(StepEvent::ToolInputStart {
                            id: call_id.clone(),
                            tool_name: name.clone(),
                        }));
                        self.pending_fn_calls
                            .insert(item_id, (call_id, name, String::new()));
                    }
                }
            }
            "response.function_call_arguments.delta" => {
                let item_id = payload.get("item_id").and_then(Value::as_str).unwrap_or("fc_0");
                let delta = payload.get("delta").and_then(Value::as_str).unwrap_or("");
                if let Some((call_id, _, buf)) = self.pending_fn_calls.get_mut(item_id) {
                    buf.push_str(delta);
                    events.push(Ok(StepEvent::ToolInputDelta {
                        id: call_id.clone(),
                        delta: delta.to_string(),
                    }));
                }
            }
            "response.output_item.done" => {
                if let Some(item) = payload.get("item") {
                    if item.get("type").and_then(Value::as_str) == Some("function_call") {
                        let item_id = item.get("id").and_then(Value::as_str).unwrap_or("fc_0");
                        let removed = self.pending_fn_calls.remove(item_id);
                        let call_id = item
                            .get("call_id")
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned)
                            .or_else(|| removed.as_ref().map(|t| t.0.clone()))
                            .unwrap_or_else(|| item_id.to_string());
                        let name = item
                            .get("name")
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned)
                            .or_else(|| removed.as_ref().map(|t| t.1.clone()))
                            .unwrap_or_default();
                        let raw_args = item
                            .get("arguments")
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned)
                            .or_else(|| removed.map(|t| t.2))
                            .unwrap_or_else(|| "{}".into());
                        let parsed_args =
                            serde_json::from_str::<Value>(&raw_args).unwrap_or_else(|_| json!({}));
                        let tc = ToolCall {
                            id: call_id.clone(),
                            name,
                            arguments: parsed_args,
                            result_id: Some(call_id),
                        };
                        self.tool_calls.push(tc.clone());
                        self.finish_reason = FinishReason::ToolCalls;
                        events.push(Ok(StepEvent::ToolCall(tc)));
                    }
                }
            }
            "response.output_text.delta" => {
                let id = payload
                    .get("item_id")
                    .and_then(Value::as_str)
                    .unwrap_or("txt_0")
                    .to_string();
                if !self.text_started {
                    self.text_started = true;
                    events.push(Ok(StepEvent::TextStart { id: id.clone() }));
                }
                let delta = payload.get("delta").and_then(Value::as_str).unwrap_or("");
                self.text.push_str(delta);
                events.push(Ok(StepEvent::TextDelta {
                    id,
                    delta: delta.to_string(),
                }));
            }
            "response.output_text.done" => {
                if self.text_started {
                    let id = payload
                        .get("item_id")
                        .and_then(Value::as_str)
                        .unwrap_or("txt_0")
                        .to_string();
                    events.push(Ok(StepEvent::TextEnd { id }));
                    self.text_started = false;
                }
            }
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                let id = payload
                    .get("item_id")
                    .and_then(Value::as_str)
                    .unwrap_or("rsn_0")
                    .to_string();
                if !self.reasoning_started {
                    self.reasoning_started = true;
                    events.push(Ok(StepEvent::ReasoningStart { id: id.clone() }));
                }
                let delta = payload.get("delta").and_then(Value::as_str).unwrap_or("");
                self.reasoning.push_str(delta);
                events.push(Ok(StepEvent::ReasoningDelta {
                    id,
                    delta: delta.to_string(),
                }));
            }
            "response.reasoning_summary_text.done" | "response.reasoning_text.done" => {
                if self.reasoning_started {
                    let id = payload
                        .get("item_id")
                        .and_then(Value::as_str)
                        .unwrap_or("rsn_0")
                        .to_string();
                    events.push(Ok(StepEvent::ReasoningEnd { id }));
                    self.reasoning_started = false;
                }
            }
            "response.completed" | "response.done" => {
                if let Some(resp) = payload.get("response") {
                    if let Some(u) = resp.get("usage") {
                        self.usage.input_tokens =
                            u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
                        self.usage.output_tokens =
                            u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
                        self.usage.cache_read_input_tokens = u
                            .get("input_tokens_details")
                            .and_then(|d| d.get("cached_tokens"))
                            .and_then(Value::as_u64);
                        self.usage.reasoning_tokens = u
                            .get("output_tokens_details")
                            .and_then(|d| d.get("reasoning_tokens"))
                            .and_then(Value::as_u64);
                        events.push(Ok(StepEvent::Usage(self.usage.clone())));
                    }
                    // Fallback: if output items arrived only inside `response.output` without `output_item.done`
                    if self.tool_calls.is_empty() && self.text.is_empty() {
                        if let Some(arr) = resp.get("output").and_then(Value::as_array) {
                            for item in arr {
                                match item.get("type").and_then(Value::as_str) {
                                    Some("function_call") => {
                                        let cid = item
                                            .get("call_id")
                                            .or_else(|| item.get("id"))
                                            .and_then(Value::as_str)
                                            .unwrap_or("call_0")
                                            .to_string();
                                        let name = item
                                            .get("name")
                                            .and_then(Value::as_str)
                                            .unwrap_or("")
                                            .to_string();
                                        let args_s = item
                                            .get("arguments")
                                            .and_then(Value::as_str)
                                            .unwrap_or("{}");
                                        let args = serde_json::from_str(args_s)
                                            .unwrap_or_else(|_| json!({}));
                                        let tc = ToolCall {
                                            id: cid.clone(),
                                            name,
                                            arguments: args,
                                            result_id: Some(cid),
                                        };
                                        self.tool_calls.push(tc.clone());
                                        self.finish_reason = FinishReason::ToolCalls;
                                        events.push(Ok(StepEvent::ToolCall(tc)));
                                    }
                                    Some("message") => {
                                        if let Some(c_arr) =
                                            item.get("content").and_then(Value::as_array)
                                        {
                                            for c in c_arr {
                                                if let Some(t) =
                                                    c.get("text").and_then(Value::as_str)
                                                {
                                                    self.text.push_str(t);
                                                }
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
                self.emit_finish(events);
            }
            "error" | "response.failed" => {
                let msg = payload
                    .get("error")
                    .and_then(|e| e.get("message"))
                    .or_else(|| payload.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("Codex Responses stream error");
                events.push(Err(laravel::Error::msg(msg.to_string())));
                self.finished = true;
            }
            _ => {}
        }
    }

    fn emit_finish(&mut self, events: &mut Vec<laravel::Result<StepEvent>>) {
        if self.finished {
            return;
        }
        self.finished = true;
        if !self.tool_calls.is_empty() {
            self.finish_reason = FinishReason::ToolCalls;
        }
        events.push(Ok(StepEvent::Finish(StepResponse {
            text: self.text.clone(),
            reasoning: self.reasoning.clone(),
            tool_calls: self.tool_calls.clone(),
            finish_reason: self.finish_reason,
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

impl TextProvider for CodexOAuthTextProvider {
    async fn stream_step(&self, request: &StepRequest) -> laravel::Result<StepStream> {
        let (bearer, account_id) = self.resolve_fresh_token().await;
        let url = self.endpoint();

        let timeout = request.timeout.unwrap_or_else(|| Duration::from_secs(180));
        let client = crate::web_intel::apply_resilient_proxy_policy(
            reqwest::Client::builder()
                .user_agent("codex_cli_rs/0.180.0-alpha.5 (Windows NT 10.0; x86_64)")
                .timeout(timeout),
        )
        .build()
        .map_err(|e| laravel::Error::msg(format!("Codex HTTP client error: {e}")))?;

        let mut candidate_models = vec![request.model.clone()];
        for fallback_m in ["gpt-6.3-astra", "gpt-6.2-sol", "gpt-6-luna", "gpt-5.6-terra"] {
            if !candidate_models.iter().any(|m| m == fallback_m) {
                candidate_models.push(fallback_m.to_string());
            }
        }

        let mut last_err = String::new();
        let mut ok_resp = None;
        let mut resolved_model = request.model.clone();

        for cand_model in &candidate_models {
            let body = self.build_responses_payload(request, Some(cand_model));
            let mut send_res = None;
            let mut send_err = None;
            for attempt in 0..3u64 {
                if attempt > 0 {
                    tokio::time::sleep(Duration::from_millis(250 * attempt)).await;
                }
                let mut req = client
                    .post(&url)
                    .bearer_auth(&bearer)
                    .header("Accept", "text/event-stream")
                    .header("Content-Type", "application/json")
                    .header("originator", "codex_cli_rs")
                    .header("version", "0.180.0-alpha.5");
                if let Some(acct) = &account_id
                    && !acct.trim().is_empty()
                {
                    req = req.header("ChatGPT-Account-Id", acct);
                }
                match req.json(&body).send().await {
                    Ok(r) => {
                        send_res = Some(r);
                        break;
                    }
                    Err(e) => send_err = Some(e),
                }
            }
            let resp = send_res.ok_or_else(|| {
                laravel::Error::msg(format!(
                    "Codex HTTP request failed: {}",
                    send_err.map(|e| e.to_string()).unwrap_or_default()
                ))
            })?;

            if resp.status().is_success() {
                resolved_model = cand_model.clone();
                ok_resp = Some(resp);
                break;
            }

            let status = resp.status();
            let err_body = resp.text().await.unwrap_or_default();
            let excerpt: String = err_body.chars().take(360).collect();
            last_err = format!("Codex OAuth endpoint HTTP {status}: {excerpt}");
            if !err_body.contains("model_not_in_accessible_catalog")
                && !err_body.contains("model_not_found")
            {
                return Err(laravel::Error::msg(last_err));
            }
        }

        let Some(resp) = ok_resp else {
            return Err(laravel::Error::msg(last_err));
        };

        let byte_stream = resp.bytes_stream();
        let acc = CodexSseAccumulator::new(self.auth.provider_slug.clone(), resolved_model);

        let stream = futures_util::stream::unfold(
            (
                byte_stream,
                Vec::<u8>::new(),
                acc,
                Vec::<laravel::Result<StepEvent>>::new(),
                false,
            ),
            |(mut bytes_in, mut raw_buf, mut state, mut out_queue, done)| async move {
                loop {
                    if !out_queue.is_empty() {
                        return Some((
                            out_queue.remove(0),
                            (bytes_in, raw_buf, state, out_queue, done),
                        ));
                    }
                    if done {
                        return None;
                    }
                    match bytes_in.next().await {
                        Some(Ok(chunk)) => {
                            raw_buf.extend_from_slice(&chunk);
                            while let Some(nl) = raw_buf.iter().position(|&b| b == b'\n') {
                                let raw_line = String::from_utf8_lossy(&raw_buf[..nl])
                                    .trim_end_matches('\r')
                                    .to_string();
                                raw_buf.drain(..=nl);
                                if let Some(data) = raw_line.strip_prefix("data:") {
                                    let data = data.trim();
                                    if data.is_empty() {
                                        continue;
                                    }
                                    if data == "[DONE]" {
                                        if !state.finished {
                                            state.emit_finish(&mut out_queue);
                                        }
                                        return if !out_queue.is_empty() {
                                            Some((
                                                out_queue.remove(0),
                                                (bytes_in, raw_buf, state, out_queue, true),
                                            ))
                                        } else {
                                            None
                                        };
                                    }
                                    if let Ok(json_ev) = serde_json::from_str::<Value>(data) {
                                        state.process_json(&json_ev, &mut out_queue);
                                    }
                                }
                            }
                        }
                        Some(Err(e)) => {
                            if !raw_buf.is_empty() {
                                let tail = String::from_utf8_lossy(&raw_buf).into_owned();
                                raw_buf.clear();
                                for line in tail.lines() {
                                    if let Some(d) = line.trim_end_matches('\r').strip_prefix("data:") {
                                        let d = d.trim();
                                        if d == "[DONE]" && !state.finished {
                                            state.emit_finish(&mut out_queue);
                                        } else if let Ok(json_ev) = serde_json::from_str::<Value>(d) {
                                            state.process_json(&json_ev, &mut out_queue);
                                        }
                                    }
                                }
                            }
                            if state.finished || !state.tool_calls.is_empty() || !state.text.trim().is_empty() {
                                if !state.finished {
                                    state.emit_finish(&mut out_queue);
                                }
                                return if !out_queue.is_empty() {
                                    Some((
                                        out_queue.remove(0),
                                        (bytes_in, raw_buf, state, out_queue, true),
                                    ))
                                } else {
                                    None
                                };
                            }
                            return Some((
                                Err(laravel::Error::msg(format!(
                                    "Codex SSE read error: {}",
                                    crate::jcode_providers::format_transport_error_chain(&e)
                                ))),
                                (bytes_in, raw_buf, state, out_queue, true),
                            ));
                        }
                        None => {
                            if !raw_buf.is_empty() {
                                let tail = String::from_utf8_lossy(&raw_buf).into_owned();
                                raw_buf.clear();
                                for line in tail.lines() {
                                    if let Some(d) = line.trim_end_matches('\r').strip_prefix("data:") {
                                        let d = d.trim();
                                        if !d.is_empty() && d != "[DONE]"
                                            && let Ok(json_ev) = serde_json::from_str::<Value>(d)
                                        {
                                            state.process_json(&json_ev, &mut out_queue);
                                        }
                                    }
                                }
                            }
                            if !state.finished {
                                state.emit_finish(&mut out_queue);
                                if !out_queue.is_empty() {
                                    return Some((
                                        out_queue.remove(0),
                                        (bytes_in, raw_buf, state, out_queue, true),
                                    ));
                                }
                            }
                            return None;
                        }
                    }
                }
            },
        );

        Ok(Box::pin(stream))
    }
}

/// Builds the exact `laravel::ai::ProviderTarget` for any stored or environment-resolved credential!
pub fn build_provider_target(
    store: Arc<StudioStore>,
    auth: &DecryptedProviderAuth,
    model_id: &str,
) -> ProviderTarget {
    build_provider_target_with_bus(store, auth, model_id, None)
}

/// Extended builder attaching the live `RuntimeEventBus` so `opencode-go` incremental continuation
/// and `minimax` / `jcode` transports broadcast real-time TTFT & bandwidth-savings telemetry!
pub fn build_provider_target_with_bus(
    store: Arc<StudioStore>,
    auth: &DecryptedProviderAuth,
    model_id: &str,
    event_bus: Option<Arc<crate::runtime_bus::RuntimeEventBus>>,
) -> ProviderTarget {
    let event_bus =
        event_bus.or_else(|| crate::GLOBAL_CTX.get().map(|c| c.runtime.event_bus.clone()));
    let is_codex_oauth = auth.auth_kind == "codex_oauth"
        || auth.auth_kind == "oauth2_pkce"
        || auth.base_url.contains("chatgpt.com/backend-api");

    if is_codex_oauth {
        return ai::custom_provider(CodexOAuthTextProvider {
            store,
            auth: auth.clone(),
        });
    }

    if auth.auth_kind == "antigravity_oauth"
        || auth.auth_kind == "gemini_cli_oauth"
        || auth.provider_slug.eq_ignore_ascii_case("antigravity-oauth")
    {
        return ai::custom_provider(
            crate::google_oauth_protocols::GoogleCodeAssistTextProvider {
                store,
                auth: auth.clone(),
                event_bus,
            },
        );
    }

    if auth.auth_kind == "google_ai_plan_oauth"
        || auth.provider_slug.eq_ignore_ascii_case("google-ai-plan")
    {
        return ai::custom_provider(
            crate::google_oauth_protocols::GoogleAiPlanInteractionsProvider {
                store,
                auth: auth.clone(),
                event_bus,
            },
        );
    }

    let opts = crate::jcode_providers::ProviderTransportOptions::from_json_or_slug(
        &auth.extra_options_json,
        &auth.provider_slug,
    );

    match auth.provider_slug.as_str() {
        "anthropic" => Anthropic::with_api_key(&auth.access_secret)
            .base_url(&auth.base_url)
            .default_model(model_id)
            .into(),
        "gemini" if !auth.base_url.contains("/openai") => Gemini::with_api_key(&auth.access_secret)
            .default_model(model_id)
            .into(),
        "openai" if auth.base_url.contains("api.openai.com") && !opts.incremental_mode => {
            OpenAi::with_api_key(&auth.access_secret)
                .base_url(&auth.base_url)
                .default_model(model_id)
                .into()
        }
        "opencode-go"
        | "opencode"
        | "minimax"
        | "openai"
        | "deepseek"
        | "openrouter"
        | "kimi"
        | "zai"
        | "gemini"
        | "xai"
        | "alibaba-coding-plan"
        | "ollama" => ai::custom_provider(crate::jcode_providers::JcodeCompatibleTextProvider {
            auth: auth.clone(),
            options: opts,
            event_bus,
        }),
        _ => ai::custom_provider(crate::jcode_providers::JcodeCompatibleTextProvider {
            auth: auth.clone(),
            options: opts,
            event_bus,
        }),
    }
}
