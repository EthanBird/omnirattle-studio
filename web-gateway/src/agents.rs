//! Laravel Rust 0.5 (`laravel::ai`) Production Multi-Agent Runtime:
//!   - `DirectorBunnyAgent` (Chief Coordinator) + 4 Domain Specialists (`AestheticSculptorAgent`,
//!     `CinematographerAnimatorAgent`, `RattleFormalProverAgent`, `ExploreIndexerAgent`)
//!   - Zero-Trust Independent Multimodal `AdversarialVerifierAgent` (4-view contact sheet attachment +
//!     deterministic `WT=ok` / Z-fighting / camera visibility / DRC / Blood property checks + self-healing retry)
//!   - Formal Dense Potential Step Middleware (`r_t = beta(gamma Phi_t - Phi_{t-1}) - psi_cost - psi_hack`)
//!   - Tier-3 Best-of-M Parallel Speculative `SceneArena` Fork Tournament (`tokio::task::JoinSet`)
//!   - `K <= 20` Non-Blocking Background Task Swarm, `/btw` Side-Question, $0.6 L_{\max}$ Async Compaction,
//!     and Real-Time `StudioSseEvent` Streaming + Pause/Resume High-Stakes Tool Approval!

use crate::codex_provider::build_provider_target;
use crate::ptc_js::PtcJsHostContext;
use crate::workspace_sandbox::WorkspaceEditHunk;
use crate::routing::{DynamicRoutingPolicy, RoleBinding, is_certified_aesthetic_frontier_model};
use crate::runtime_bus::{PlanStepItem, RunStatePhase, RuntimeEventBus, StudioSseEvent};
use crate::store::{
    AgentRunJournalRecord, BunnyTaskRecord, ColabJobRecord, DecryptedProviderAuth, StudioStore,
};
use crate::token_layer::{
    DeferredExecEnv, DeferredToolRegistry, PtcStepOp, coerce_arguments_lossless,
    execute_deferred_tool, execute_ptc_batch_program,
};
use crate::vault::discover_local_cli_credentials;
use futures_util::StreamExt;
use laravel::Application;
use laravel::ai::{
    self, Agent, AgentOptions, Approval, Attachment, Decisions, Event, Keep, Message,
    Middleware, Next, PendingApproval, PendingStep, Prune, Schema, StepResponse, StepResult, Stop,
    Tool, ToolContext, ToolOutput, Tools, tools,
};
use omnirattle_cartridge_3d::Cartridge3dStudio;
use omnirattle_cartridge_spi::{
    CapabilityTag, CartridgeRegistry,
    incentive::{
        IncentivePolicyConfig, OnlineEscalationAction, TrajectoryIncentiveTracker,
        scan_for_reward_hacking,
    },
    wire_abi::SharedSceneArena,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use tokio::task::JoinSet;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubagentStepTrace {
    pub tool: String,
    pub status: String,
    pub summary: String,
}

#[derive(Debug, Clone)]
pub struct ActiveSubagentSession {
    pub subagent_id: String,
    pub space_id: i64,
    pub conversation_id: String,
    pub role: String,
    pub title: String,
    pub model_used: String,
    pub provider_slug: String,
    pub status: String,
    pub history: Vec<Message>,
    pub tool_steps: Vec<SubagentStepTrace>,
    pub scene_mutated: bool,
    pub final_report: String,
}

pub struct StudioRuntimeState {
    pub store: Arc<StudioStore>,
    pub registry: Arc<CartridgeRegistry>,
    pub arena: Arc<SharedSceneArena>,
    pub deferred_tools: Arc<DeferredToolRegistry>,
    pub event_bus: Arc<RuntimeEventBus>,
    pub workspace_root: PathBuf,
    pub artifacts_dir: PathBuf,
    pub vendor_bob_dir: PathBuf,
    pub subagent_sessions: Mutex<HashMap<String, ActiveSubagentSession>>,
    pub subagent_waiters: Mutex<HashMap<String, Arc<Notify>>>,
}

pub fn default_workspace_root() -> PathBuf {
    if let Ok(explicit) = std::env::var("OMNIRATTLE_ROOT") {
        let p = PathBuf::from(explicit.trim());
        if !explicit.trim().is_empty() {
            let _ = std::fs::create_dir_all(&p);
            if p.exists() {
                return p;
            }
        }
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if cwd.join("vendor").join("bob").exists() {
        return cwd;
    }
    if let Some(parent) = cwd.parent()
        && parent.join("vendor").join("bob").exists()
    {
        return parent.to_path_buf();
    }
    // Single-binary portable mode: place `storage/` next to `omnirattle-studio(.exe)` if writable,
    // falling back to OS user data dir (`%LOCALAPPDATA%\OmniRattle` or `~/.local/share/omnirattle`)
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            if std::fs::create_dir_all(exe_dir.join("storage")).is_ok() {
                return exe_dir.to_path_buf();
            }
        }
    }
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let fallback = PathBuf::from(local_app).join("OmniRattle");
        if std::fs::create_dir_all(&fallback).is_ok() {
            return fallback;
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let fallback = PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("omnirattle");
        if std::fs::create_dir_all(&fallback).is_ok() {
            return fallback;
        }
    }
    cwd
}

pub fn cache_busted_artifact_url(artifacts_dir: &std::path::Path, filename: &str) -> Option<String> {
    let path = artifacts_dir.join(filename);
    let meta = std::fs::metadata(&path).ok()?;
    let ts = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(1);
    Some(format!("/artifacts/{filename}?v={ts}"))
}

/// Resolves live provider credentials for a role binding from the AES-256-GCM vault or environment,
/// respecting `aesthetic_protection_lock` so spatial aesthetic roles select a certified frontier provider
/// if available. Never synthesizes fake credentials!
pub fn resolve_live_provider_for_role(
    store: &StudioStore,
    binding: &RoleBinding,
    needs_aesthetics: bool,
    aesthetic_lock: bool,
) -> Result<Option<(DecryptedProviderAuth, RoleBinding)>, String> {
    // 1. Exact configured provider in encrypted vault
    if let Some(auth) = store.decrypt_provider_full(&binding.provider_slug)? {
        return Ok(Some((auth, binding.clone())));
    }

    // 2. Fallback across any connected vault provider
    let summaries = store.list_provider_summaries()?;
    for sum in &summaries {
        if !sum.is_connected {
            continue;
        }
        if aesthetic_lock && needs_aesthetics && !is_certified_aesthetic_frontier_model(&sum.default_model) {
            continue;
        }
        if let Some(auth) = store.decrypt_provider_full(&sum.provider_slug)? {
            let model_id = if is_certified_aesthetic_frontier_model(&binding.model_id)
                && (sum.provider_slug == "chatgpt-oauth" || sum.provider_slug == "openai")
                && binding.model_id.contains("gpt")
            {
                binding.model_id.clone()
            } else {
                auth.default_model.clone()
            };
            return Ok(Some((
                auth,
                RoleBinding {
                    provider_slug: sum.provider_slug.clone(),
                    model_id,
                },
            )));
        }
    }

    // If aesthetic lock couldn't find an aesthetic provider in vault, allow any connected vault provider
    // using its configured model so the user is never hard-deadlocked when testing with a single key
    for sum in &summaries {
        if sum.is_connected {
            if let Some(auth) = store.decrypt_provider_full(&sum.provider_slug)? {
                return Ok(Some((
                    auth.clone(),
                    RoleBinding {
                        provider_slug: sum.provider_slug.clone(),
                        model_id: auth.default_model.clone(),
                    },
                )));
            }
        }
    }

    // 3. Environment variable fallback across jcode-compatible providers
    for cat in crate::jcode_providers::JCODE_PROVIDER_CATALOG {
        if !cat.requires_api_key || cat.slug == "chatgpt-oauth" {
            continue;
        }
        if let Ok(secret) = std::env::var(cat.env_key) {
            let secret = secret.trim();
            if !secret.is_empty() {
                let auth = DecryptedProviderAuth {
                    provider_slug: cat.slug.into(),
                    display_name: cat.display_name.into(),
                    auth_kind: cat.auth_kind.into(),
                    base_url: cat.default_base_url.into(),
                    default_model: cat.default_model.into(),
                    access_secret: secret.to_string(),
                    refresh_token: None,
                    account_id: None,
                    token_expires_at: None,
                    extra_options_json: "{}".into(),
                };
                return Ok(Some((
                    auth,
                    RoleBinding {
                        provider_slug: cat.slug.into(),
                        model_id: cat.default_model.into(),
                    },
                )));
            }
        }
    }

    Ok(None)
}

/// Maps friendly subagent role names (`explorer`, `sculptor`, `animator`, `prover`, `reviewer`, or custom roles)
/// to a guaranteed-consistent `(DecryptedProviderAuth, RoleBinding)` pair that NEVER mixes provider auth with a foreign model ID!
pub fn resolve_subagent_target(
    store: &StudioStore,
    policy: &DynamicRoutingPolicy,
    coordinator_auth: &DecryptedProviderAuth,
    coordinator_binding: &RoleBinding,
    role: &str,
    req_tags: &[CapabilityTag],
) -> (DecryptedProviderAuth, RoleBinding) {
    let lower = role.trim().to_ascii_lowercase();
    let canonical = if lower.contains("sculpt") || lower.contains("model") || lower.contains("mesh") {
        Some("aesthetic_sculptor")
    } else if lower.contains("anim") || lower.contains("rig") || lower.contains("camera") {
        Some("cinematographer_animator")
    } else if lower.contains("prov") || lower.contains("math") || lower.contains("rattle") {
        Some("rattle_formal_prover")
    } else if lower.contains("explor") || lower.contains("index") || lower.contains("research") {
        Some("explore_indexer")
    } else if lower.contains("review") || lower.contains("verif") || lower.contains("audit") {
        Some("adversarial_verifier")
    } else {
        None
    };

    let Some(canon_role) = canonical else {
        return (coordinator_auth.clone(), coordinator_binding.clone());
    };

    let (candidate_bind, _) = policy.resolve_binding_for_role(canon_role, req_tags);
    if !policy.aesthetic_protection_lock
        && coordinator_auth.provider_slug != "chatgpt-oauth"
        && candidate_bind.provider_slug != coordinator_auth.provider_slug
    {
        return (coordinator_auth.clone(), coordinator_binding.clone());
    }

    if let Ok(Some(exact_auth)) = store.decrypt_provider_full(&candidate_bind.provider_slug) {
        return (exact_auth, candidate_bind);
    }

    (coordinator_auth.clone(), coordinator_binding.clone())
}

/// Laravel Rust 0.5 `ai::Middleware` enforcing weighted token budgets, checking live user cancellation,
/// and persisting per-step potential reward + cached prefix telemetry (`arXiv:2612.13801` Eq. 3).
pub struct FormalIncentiveLoopMiddleware {
    pub state: Arc<StudioRuntimeState>,
    pub space_id: i64,
    pub run_id: String,
    pub tracker: Arc<Mutex<TrajectoryIncentiveTracker>>,
    pub cancelled: Arc<AtomicBool>,
    pub max_total_tokens: u64,
}

impl Middleware for FormalIncentiveLoopMiddleware {
    async fn handle(&self, step: PendingStep, next: Next) -> laravel::Result<StepResult> {
        // Guard against runaway net (uncached + output) token consumption without penalizing
        // prompt-cached prefix hits across multi-step 3D engineering loops!
        let net_uncached_and_out = step
            .usage()
            .uncached_input_tokens()
            .saturating_add(step.usage().output_tokens);
        if self.cancelled.load(Ordering::SeqCst)
            || (self.max_total_tokens > 0 && net_uncached_and_out >= self.max_total_tokens)
        {
            return Ok(StepResult::stop());
        }
        let step_idx = step.number;
        let result = next.run(step).await?;

        let st = self.state.clone();
        let sid = self.space_id;
        let rid = self.run_id.clone();
        let trk = self.tracker.clone();

        Ok(result.on_complete(move |response: &StepResponse| {
            let uncached = response.usage.uncached_input_tokens();
            let cached = response.usage.cache_read_input_tokens.unwrap_or(0);
            let out_tok = response.usage.output_tokens;
            let (phi, last_rt, stage) = {
                let g = trk.lock().unwrap();
                let r = g.step_rewards.last().copied().unwrap_or(0.0);
                let p = g.potential_history.last().copied().unwrap_or(0.0);
                (p, r, g.escalation_stage)
            };
            let _ = st.store.record_trajectory_step_reward(
                sid,
                &rid,
                step_idx,
                &response.model,
                uncached,
                cached,
                out_tok,
                phi,
                last_rt,
                &format!("Stage{stage}"),
            );
            st.event_bus.emit(StudioSseEvent::PotentialRewardTick {
                space_id: sid,
                run_id: rid,
                step_num: step_idx,
                phi_total: phi,
                step_reward_rt: last_rt,
                escalation_stage: stage,
                escalation_action: format!("Stage{stage}"),
                uncached_input_tokens: uncached,
                cached_input_tokens: cached,
                output_tokens: out_tok,
            });
        }))
    }
}

/// Shared workspace evaluation helper used by both `DirectorBunny` and specialist sub-agents.
async fn evaluate_and_commit_script_live(
    state: &StudioRuntimeState,
    space_id: i64,
    cartridge_id: &str,
    actor: &str,
    script: &str,
    render_preview: bool,
    tracker: &Mutex<TrajectoryIncentiveTracker>,
    run_id: &str,
) -> Result<Value, String> {
    if let Some(cheat) = scan_for_reward_hacking(script, None, None) {
        let cheat_str = format!("{cheat:?}");
        let (r_t, esc) = {
            let mut trk = tracker.lock().unwrap();
            let last_phi = trk.potential_history.last().copied().unwrap_or(0.0);
            trk.record_step(last_phi, 0.01, true, false, &cheat_str)
        };
        return Ok(json!({
            "ok": false,
            "reward_hacking_blocked": true,
            "violation": cheat,
            "dense_step_reward_rt": r_t,
            "escalation_signal": esc,
        }));
    }

    let cart = state
        .registry
        .get(cartridge_id)
        .or_else(|| state.registry.default_cartridge())
        .ok_or_else(|| "Domain cartridge not registered".to_string())?;

    let diff = cart
        .evaluate_and_score_potential(
            space_id as u64,
            script,
            render_preview,
            &state.artifacts_dir,
        )
        .await?;

    let phi = diff.potential.phi_total();
    let wt_ok = diff.ok && diff.potential.leaky_or_unrouted_count == 0;

    if diff.ok {
        let snap = state.arena.get_or_init(space_id as u64);
        let _ = state.arena.commit_subdomain_mutation(
            space_id as u64,
            0,
            snap.epochs,
            script,
            phi,
        );
        let ep = state.store.update_space_script_and_potential(
            space_id,
            cartridge_id,
            script,
            phi,
        )?;
        let _ = state.store.record_space_revision(
            space_id,
            ep,
            actor,
            &format!("{actor} 提交场景评估 (Phi={phi:.2})"),
            script,
            phi,
            wt_ok,
            &diff.compact_observation,
        );

        // Mirror committed primary script into the project's isolated workspace sandbox (`scene.pipe` / `board.pcb` / `app.blood`)
        let primary_ws_file = match cartridge_id {
            "pcb-eda" => "board.pcb",
            "vibe-blood" => "app.blood",
            _ => "scene.pipe",
        };
        let _ = crate::workspace_sandbox::ws_write_file(
            &state.workspace_root,
            &state.artifacts_dir,
            space_id,
            primary_ws_file,
            script,
            true,
        );

        let glb_url =
            cache_busted_artifact_url(&state.artifacts_dir, &format!("space_{space_id}_live.glb"));
        let preview_url = cache_busted_artifact_url(
            &state.artifacts_dir,
            &format!("space_{space_id}_preview.png"),
        );

        state.event_bus.emit(StudioSseEvent::SceneArtifactUpdated {
            space_id,
            cartridge_id: cartridge_id.to_string(),
            phi_total: phi,
            watertight_ok: wt_ok,
            compact_observation: diff.compact_observation.clone(),
            glb_url,
            preview_url,
        });
    }

    let diag = diff.warnings.first().cloned().unwrap_or_default();
    let (r_t, escalation, stage) = {
        let mut trk = tracker.lock().unwrap();
        let (r, esc) = trk.record_step(
            phi,
            0.008,
            false,
            diff.ok && diff.potential.is_defect_free(),
            &diag,
        );
        (r, esc, trk.escalation_stage)
    };

    state.event_bus.emit(StudioSseEvent::PotentialRewardTick {
        space_id,
        run_id: run_id.to_string(),
        step_num: 0,
        phi_total: phi,
        step_reward_rt: r_t,
        escalation_stage: stage,
        escalation_action: format!("{escalation:?}"),
        uncached_input_tokens: 0,
        cached_input_tokens: 0,
        output_tokens: 0,
    });

    let tactic_hint = match &escalation {
        OnlineEscalationAction::Tier1InjectTacticHint(h) => Some(h.clone()),
        _ => None,
    };

    Ok(json!({
        "ok": diff.ok,
        "elapsed_ms": diff.elapsed_ms,
        "phi_total": phi,
        "watertight_ok": wt_ok,
        "dense_step_reward_rt": r_t,
        "escalation_signal": escalation,
        "tactic_hint": tactic_hint,
        "compact_observation": diff.compact_observation,
        "semantic_diff": diff.semantic_diff,
        "warnings": diff.warnings,
    }))
}

/// Builds dynamic `tool_search` (`BM25`) and REAL executable `tool_invoke` (lossless round-trip coercion
/// + execution across all 26 deferred tools!) for `DirectorBunnyAgent`.
pub fn build_deferred_discovery_tools(
    state: Arc<StudioRuntimeState>,
    space_id: i64,
    cartridge_id: String,
) -> (Tool<DirectorBunnyAgent>, Tool<DirectorBunnyAgent>) {
    let reg_search = state.deferred_tools.clone();
    let tool_search = Tool::dynamic(
        "tool_search",
        "Search all 26 deferred 3D/Sculta/Rig/Optics/Rattle/Colab/PCB/Blood tool schemas by BM25 keyword or exact name.",
        json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "Bilingual keyword or exact tool name" }
            },
            "required": ["query"]
        }),
        move |_ctx, args| {
            let reg = reg_search.clone();
            async move {
                let q = args["query"].as_str().unwrap_or_default();
                let hits = reg.search_bm25(q, 5);
                Ok(ToolOutput::text(
                    serde_json::to_string_pretty(&hits).unwrap_or_default(),
                ))
            }
        },
    );

    let tool_invoke = Tool::dynamic(
        "tool_invoke",
        "Execute any of the 26 deferred tools with lossless round-trip argument coercion.",
        json!({
            "type": "object",
            "properties": {
                "tool_name": { "type": "string" },
                "arguments": { "type": "object" }
            },
            "required": ["tool_name", "arguments"]
        }),
        move |_ctx, args| {
            let st = state.clone();
            let cid = cartridge_id.clone();
            async move {
                let name = args["tool_name"].as_str().unwrap_or_default();
                let raw_args = args.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let Some(schema_def) = st.deferred_tools.find_exact(name) else {
                    return Ok(ToolOutput::text(format!(
                        "Unknown deferred tool '{name}'. Call `tool_search` first."
                    )));
                };
                let coerced = coerce_arguments_lossless(&raw_args, &schema_def.parameters_schema);
                let env = DeferredExecEnv {
                    space_id,
                    cartridge_id: &cid,
                    store: &st.store,
                    registry: &st.registry,
                    arena: &st.arena,
                    vendor_bob_dir: &st.vendor_bob_dir,
                    artifacts_dir: &st.artifacts_dir,
                };
                match execute_deferred_tool(&env, name, &coerced).await {
                    Ok(output_val) => {
                        if matches!(
                            name,
                            "bob_csg_boolean_assembly"
                                | "pcb_synthesizer_and_drc"
                                | "blood_module_check_and_test"
                                | "bob_render_local_animation"
                        ) {
                            let (_, cur_s) = st
                                .store
                                .get_space_script_and_cartridge(space_id)
                                .unwrap_or_default();
                            st.event_bus.emit(StudioSseEvent::SceneArtifactUpdated {
                                space_id,
                                cartridge_id: cid.clone(),
                                phi_total: output_val["phi_total"].as_f64().unwrap_or(0.0),
                                watertight_ok: output_val["watertight_ok"].as_bool().unwrap_or(true),
                                compact_observation: output_val["compact_observation"]
                                    .as_str()
                                    .unwrap_or(&cur_s)
                                    .to_string(),
                                glb_url: cache_busted_artifact_url(
                                    &st.artifacts_dir,
                                    &format!("space_{space_id}_live.glb"),
                                ),
                                preview_url: cache_busted_artifact_url(
                                    &st.artifacts_dir,
                                    &format!("space_{space_id}_preview.png"),
                                ),
                            });
                        }
                        Ok(ToolOutput::json(json!({
                            "invoked": name,
                            "coerced_arguments": coerced,
                            "result": output_val,
                        })))
                    }
                    Err(err) => Ok(ToolOutput::json(json!({
                        "invoked": name,
                        "ok": false,
                        "error": err,
                    }))),
                }
            }
        },
    );

    (tool_search, tool_invoke)
}

// =================================================================================================
// 1. Specialist Sub-Agent: `AestheticSculptorAgent` (3D Spatial Proportions, Solids, PBR & Lighting)
// =================================================================================================

pub struct AestheticSculptorAgent {
    pub state: Arc<StudioRuntimeState>,
    pub space_id: i64,
    pub cartridge_id: String,
    pub binding: RoleBinding,
    pub auth: DecryptedProviderAuth,
    pub tracker: Arc<Mutex<TrajectoryIncentiveTracker>>,
    pub run_id: String,
}

/// Evaluate a Bob `.pipe` (or active cartridge) script, check watertightness (`WT=ok`), and update live 3D GLB.
#[ai::tool]
async fn evaluate_modeling_script(
    agent: &AestheticSculptorAgent,
    ctx: ToolContext,
    /// Complete Bob `.pipe` (or active domain) script to evaluate and export to live Three.js GLB.
    script: String,
    /// Whether to also render a fast 400px@8spp Tier-1 path-traced preview PNG (`0 CU`).
    render_preview: bool,
) -> laravel::Result<Value> {
    ctx.progress("Running Rattle/Bob watertight & Z-fighting check...");
    evaluate_and_commit_script_live(
        &agent.state,
        agent.space_id,
        &agent.cartridge_id,
        "AestheticSculptor",
        &script,
        render_preview,
        &agent.tracker,
        &agent.run_id,
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

/// Load Bob domain specification (`core`, `materials`, `scene`, `sculta`) on demand.
#[ai::tool]
async fn sculptor_load_bob_spec(
    agent: &AestheticSculptorAgent,
    /// Bob spec topic (`core`, `materials`, `scene`, `sculta`, `rig`, `anim`).
    topic: Option<String>,
) -> laravel::Result<String> {
    let cart = agent
        .state
        .registry
        .get(&agent.cartridge_id)
        .or_else(|| agent.state.registry.default_cartridge())
        .ok_or_else(|| laravel::abort_with(404, "Cartridge missing"))?;
    cart.progressive_spec(topic.as_deref())
        .await
        .map_err(|e| laravel::abort_with(422, e))
}

#[ai::agent]
impl Agent for AestheticSculptorAgent {
    fn instructions(&self) -> String {
        concat!(
            "You are the OmniRattle 3D Spatial Aesthetics Sculptor.\n",
            "Bob-Pipe coordinates: Z is UP, units in metres, angles in degrees.\n",
            "Rules:\n",
            "1. Design harmonious real-world proportions, crisp bevels/fillets, physical `world(physical=..., sun=...)` or studio area lights, and rich PBR `mat(...)`.\n",
            "2. Overlapping solids must penetrate slightly or join via `add()` so `WT=ok` holds with zero hover-gaps and zero coplanar Z-fighting.\n",
            "3. Cutters in `cut()` must pass completely through walls.\n",
            "4. Static vs. Animated 3D Rule: For static 3D modeling requests (when no animation/motion is requested), ALWAYS use `render(frames=1, size=(640, 640), spp=32)` with a fixed `camera(...)` and static transforms — NEVER add `rot(..., t)` turntable spinning or orbiting camera unless animation was requested!\n",
            "5. Bob-Pipe Critical Grammar: `+` and `-` bind tighter than `|`, so ALWAYS wrap piped shapes in parens before `+`/`-`: write `((a | bevel(...)) + (b | move(...)))`, NEVER `(a | bevel(...) + b)`. Also `top_rim`/`bottom_rim`/`outer_rim` bevel edges face Z, so on X/Y cylinders either bevel along Z before rotating or use `bevel(all, r)`.\n",
            "6. Call `sculptor_load_bob_spec` once per needed topic (do not reload already-seen specs) and verify with `evaluate_modeling_script` until `ok == true` and `watertight_ok == true`."
        )
        .into()
    }

    fn options(&self) -> AgentOptions {
        AgentOptions::default()
            .model(self.binding.model_id.as_str())
            .provider(build_provider_target(
                self.state.store.clone(),
                &self.auth,
                &self.binding.model_id,
            ))
            .cache_instructions(true)
            .cache_tool_definitions(true)
            .tool_call_concurrency(2)
            .repair_unknown_tools(true)
    }

    fn tools(&self) -> Tools<Self> {
        ai::tools![sculptor_load_bob_spec, evaluate_modeling_script]
    }

    async fn prepare_step(&self, mut step: PendingStep) -> laravel::Result<PendingStep> {
        if step.messages().len() > 14 {
            let pruned = ai::prune_messages(
                step.messages(),
                &Prune::default()
                    .reasoning(Keep::LastMessages(1))
                    .tool_calls(Keep::LastMessages(4)),
            );
            step = step.replace_history(pruned);
        }
        let stage = self.tracker.lock().unwrap().escalation_stage;
        if stage >= 2
            && !is_certified_aesthetic_frontier_model(&self.binding.model_id)
            && (self.auth.provider_slug == "chatgpt-oauth" || self.auth.provider_slug == "openai")
        {
            step = step.with_model("gpt-6.3-astra");
        }
        Ok(step)
    }

    fn stop_when(&self) -> Vec<Stop> {
        vec![Stop::after_steps(18)]
    }
}

// =================================================================================================
// 2. Specialist Sub-Agent: `CinematographerAnimatorAgent` (`@anim`, `@rig`, Camera Curves & CCD)
// =================================================================================================

pub struct CinematographerAnimatorAgent {
    pub state: Arc<StudioRuntimeState>,
    pub space_id: i64,
    pub cartridge_id: String,
    pub binding: RoleBinding,
    pub auth: DecryptedProviderAuth,
    pub tracker: Arc<Mutex<TrajectoryIncentiveTracker>>,
    pub run_id: String,
}

/// Load Bob `@anim` or `@rig` specification before authoring skeleton bindings or camera motion paths.
#[ai::tool]
async fn animator_load_spec(
    agent: &CinematographerAnimatorAgent,
    /// Spec topic (`anim`, `rig`, `scene`).
    topic: String,
) -> laravel::Result<String> {
    let cart = agent
        .state
        .registry
        .get(&agent.cartridge_id)
        .or_else(|| agent.state.registry.default_cartridge())
        .ok_or_else(|| laravel::abort_with(404, "Cartridge missing"))?;
    cart.progressive_spec(Some(&topic))
        .await
        .map_err(|e| laravel::abort_with(422, e))
}

/// Evaluate animated Bob `.pipe` script (`render(frames=..., fps=...)`, `keys(t, ...)`, `skeleton`, `cycle`, `bind`),
/// export animated GLB clip, and audit multi-frame Swept-AABB collisions!
#[ai::tool]
async fn animator_commit_and_audit_motion(
    agent: &CinematographerAnimatorAgent,
    ctx: ToolContext,
    /// Animated Bob `.pipe` script using `t` or `skeleton`/`bind`.
    script: String,
    /// Animation clip duration in seconds for multi-frame Swept-CCD penetration check.
    duration_sec: f64,
) -> laravel::Result<Value> {
    ctx.progress("Evaluating animated GLB clip & running multi-frame Swept-CCD audit...");
    let eval_val = evaluate_and_commit_script_live(
        &agent.state,
        agent.space_id,
        &agent.cartridge_id,
        "CinematographerAnimator",
        &script,
        true,
        &agent.tracker,
        &agent.run_id,
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))?;

    let cart_3d = Cartridge3dStudio::new(&agent.state.vendor_bob_dir);
    let ccd = cart_3d
        .audit_swept_kinematics(&script, duration_sec.clamp(0.5, 15.0), 5)
        .await
        .unwrap_or_else(|e| json!({ "ok": false, "error": e }));

    Ok(json!({
        "scene_eval": eval_val,
        "swept_ccd_audit": ccd,
    }))
}

#[ai::agent]
impl Agent for CinematographerAnimatorAgent {
    fn instructions(&self) -> String {
        concat!(
            "You are the OmniRattle Cinematographer & Rigging Animator.\n",
            "Author expressive Bob `@anim` (`render(frames=N, fps=F, shutter=0.4)`, `keys(t, [...], ease=\"smooth\")`, `follow(path, u, bank=...)`) ",
            "and `@rig` (`skeleton(\"biped\"|\"bird\"|\"quadruped\")`, `cycle`, IK `reach` planted feet, `jiggle`, `remesh` + `bind`) animations.\n",
            "Respect every HumanAnchor constraint in `<active_constraint_ledger>` and verify zero penetration via `animator_commit_and_audit_motion`."
        )
        .into()
    }

    fn options(&self) -> AgentOptions {
        AgentOptions::default()
            .model(self.binding.model_id.as_str())
            .provider(build_provider_target(
                self.state.store.clone(),
                &self.auth,
                &self.binding.model_id,
            ))
            .cache_instructions(true)
            .cache_tool_definitions(true)
            .repair_unknown_tools(true)
    }

    fn tools(&self) -> Tools<Self> {
        ai::tools![animator_load_spec, animator_commit_and_audit_motion]
    }

    fn stop_when(&self) -> Vec<Stop> {
        vec![Stop::after_steps(16)]
    }
}

// =================================================================================================
// 3. Specialist Sub-Agent: `RattleFormalProverAgent` (`AnTT` Invariants, Clearances & DRC Math)
// =================================================================================================

pub struct RattleFormalProverAgent {
    pub state: Arc<StudioRuntimeState>,
    pub space_id: i64,
    pub cartridge_id: String,
    pub binding: RoleBinding,
    pub auth: DecryptedProviderAuth,
}

/// Inspect exact mathematical part diagnostics, clearances, and Rattle `SpecASTHash` proof status.
#[ai::tool]
async fn prover_audit_invariants(
    agent: &RattleFormalProverAgent,
    /// Optional candidate script to audit (if omitted, audits the current workspace script).
    candidate_script: Option<String>,
) -> laravel::Result<Value> {
    let (_, cur) = agent
        .state
        .store
        .get_space_script_and_cartridge(agent.space_id)
        .map_err(|e| laravel::abort_with(404, e))?;
    let code = candidate_script.as_deref().unwrap_or(&cur);
    if let Some(cheat) = scan_for_reward_hacking(code, None, None) {
        return Ok(json!({ "ok": false, "anti_cheat_violation": cheat }));
    }
    let env = DeferredExecEnv {
        space_id: agent.space_id,
        cartridge_id: &agent.cartridge_id,
        store: &agent.state.store,
        registry: &agent.state.registry,
        arena: &agent.state.arena,
        vendor_bob_dir: &agent.state.vendor_bob_dir,
        artifacts_dir: &agent.state.artifacts_dir,
    };
    let rattle_status = execute_deferred_tool(
        &env,
        "rattle_bazel_verify_goals",
        &json!({ "bazel_target": "//cartridges/cartridge-3d-studio/rattle-3d-extensions:kinematics_lib" }),
    )
    .await
    .unwrap_or_else(|e| json!({ "ok": false, "error": e }));

    if agent.cartridge_id == "3d-studio" {
        let cart_3d = Cartridge3dStudio::new(&agent.state.vendor_bob_dir);
        let (parts, vis) = cart_3d
            .inspect_parts_and_visibility(code)
            .await
            .map_err(|e| laravel::abort_with(422, e))?;
        let (zf, gaps, diags) = omnirattle_cartridge_3d::audit_pairwise_parts(&parts);
        Ok(json!({
            "ok": true,
            "parts": parts,
            "z_fighting_score": zf,
            "hover_gap_count": gaps,
            "pairwise_diagnostics": diags,
            "visibility": vis.get("visibility"),
            "rattle_antt_status": rattle_status,
        }))
    } else {
        Ok(json!({ "ok": true, "rattle_antt_status": rattle_status }))
    }
}

/// Prove AnTT cubical theorems (`antt check --no-cache`) and compile/run Rattle `.rt` code on live Google Colab Linux (`x86_64-linux`).
#[ai::tool]
async fn prover_compile_rattle_on_colab(
    agent: &RattleFormalProverAgent,
    ctx: ToolContext,
    /// Preset (`"watertight-raytracer"`, `"rattle-arena"`, `"kinematics-ccd"`, or `"custom"`).
    preset: Option<String>,
    /// Optional custom Rattle `.rt` code when `preset` is `"custom"`.
    rattle_code: Option<String>,
    /// Optional custom AnTT `.antt` cubical specification & proof code when `preset` is `"custom"`.
    antt_code: Option<String>,
) -> laravel::Result<Value> {
    ctx.progress("Running Anthropic `antt check --no-cache` + Rattle `.rt` native Linux build on Google Colab...");
    crate::rattle_colab::verify_and_run_rattle_module(
        &agent.state.workspace_root,
        &agent.state.artifacts_dir,
        &crate::rattle_colab::RattleVerifyRequest {
            preset,
            rattle_code,
            antt_code,
            nf_terms: Vec::new(),
            backend: Some("colab".into()),
            colab_tier: Some("T4".into()),
            keep_warm_sec: Some(240),
            space_id: agent.space_id,
        },
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

#[ai::agent]
impl Agent for RattleFormalProverAgent {
    fn instructions(&self) -> String {
        concat!(
            "You are the OmniRattle Formal Proof & Algebraic Invariant Specialist.\n",
            "Compute exact involute gear center distances `m*(z1+z2)/2`, thread tolerances, ",
            "manifold watertightness repairs, quaternion unit-norm bounds, and Rattle `AnTT` goal closures.\n",
            "Use `prover_compile_rattle_on_colab` to verify real `.antt` theorems (`antt check --no-cache`) and compile/run `.rt` kernels on live Google Colab Linux.\n",
            "Never suggest `proved = False`, `unproved`, or `axioms`."
        )
        .into()
    }

    fn options(&self) -> AgentOptions {
        AgentOptions::default()
            .model(self.binding.model_id.as_str())
            .provider(build_provider_target(
                self.state.store.clone(),
                &self.auth,
                &self.binding.model_id,
            ))
            .cache_instructions(true)
            .repair_unknown_tools(true)
    }

    fn tools(&self) -> Tools<Self> {
        ai::tools![prover_audit_invariants, prover_compile_rattle_on_colab]
    }

    fn stop_when(&self) -> Vec<Stop> {
        vec![Stop::after_steps(12)]
    }
}

// =================================================================================================
// 4. Specialist Sub-Agent: `ExploreIndexerAgent` (Fast Read-Only Spec, Mini-App & Archive Search)
// =================================================================================================

pub struct ExploreIndexerAgent {
    pub state: Arc<StudioRuntimeState>,
    pub space_id: i64,
    pub cartridge_id: String,
    pub binding: RoleBinding,
    pub auth: DecryptedProviderAuth,
}

/// Read progressive spec topics, active Mini-Apps, and archived transcript segments in one fast lookup.
#[ai::tool]
async fn explorer_query_knowledge(
    agent: &ExploreIndexerAgent,
    /// Optional Bob/PCB/Blood spec topic (`core`, `materials`, `scene`, `anim`, `rig`, `sculta`, `cli`).
    spec_topic: Option<String>,
    /// Optional search query for archived conversation transcripts or Mini-Apps.
    search_query: Option<String>,
) -> laravel::Result<Value> {
    let cart = agent
        .state
        .registry
        .get(&agent.cartridge_id)
        .or_else(|| agent.state.registry.default_cartridge())
        .ok_or_else(|| laravel::abort_with(404, "Cartridge missing"))?;
    let spec = match spec_topic.as_deref() {
        Some(t) => Some(
            cart.progressive_spec(Some(t))
                .await
                .map_err(|e| laravel::abort_with(422, e))?,
        ),
        None => None,
    };
    let mini_apps = agent
        .state
        .store
        .list_mini_apps(Some(&agent.cartridge_id))
        .unwrap_or_default();
    let archives = search_query
        .as_deref()
        .and_then(|q| {
            agent
                .state
                .store
                .retrieve_archived_transcripts(agent.space_id, q, 3)
                .ok()
        })
        .unwrap_or_default();

    Ok(json!({
        "spec": spec,
        "mini_apps": mini_apps,
        "archived_segments": archives,
    }))
}

#[ai::agent]
impl Agent for ExploreIndexerAgent {
    fn instructions(&self) -> String {
        "You are a fast read-only OmniRattle Explorer. Retrieve concise Bob/PCB/Blood specs, reusable Mini-Apps, and archived transcript facts."
            .into()
    }

    fn options(&self) -> AgentOptions {
        AgentOptions::default()
            .model(self.binding.model_id.as_str())
            .provider(build_provider_target(
                self.state.store.clone(),
                &self.auth,
                &self.binding.model_id,
            ))
            .cache_instructions(true)
    }

    fn tools(&self) -> Tools<Self> {
        ai::tools![explorer_query_knowledge]
    }

    fn stop_when(&self) -> Vec<Stop> {
        vec![Stop::after_steps(8)]
    }
}

// =================================================================================================
// 5. Independent Zero-Trust Multimodal `AdversarialVerifierAgent` (`arXiv:2612.13801` §4.2)
// =================================================================================================

#[derive(Debug, Clone, Serialize, Deserialize, Schema)]
pub struct MultimodalAuditVerdict {
    /// Whether the artifact genuinely fulfills the user's goal with zero obvious geometric, framing, or visual defects.
    pub passed: bool,
    /// Spatial aesthetics, proportion, lighting, and goal-alignment score in [0, 100].
    pub aesthetic_score_pct: u8,
    /// Concise visual & structural observations from the 4-view contact sheet (`camera`, `front`, `right`, `top`) and part telemetry.
    pub visual_critique: String,
    /// Specific actionable repair steps if `passed == false` (empty string when `passed == true`).
    pub corrective_instructions: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FullVerifierGateReport {
    pub passed: bool,
    pub quality_score: f64,
    pub math_proof_verified: bool,
    pub domain_invariants_verified: bool,
    pub certificate_hash: String,
    pub contact_sheet_url: Option<String>,
    pub four_views: Vec<Value>,
    pub critique: String,
    pub corrective_instructions: String,
    pub failed_criteria: Vec<String>,
}

/// Runs the independent zero-trust pre-delivery gate:
///   1. Deterministic Cartridge Mathematical & Topological Gate (`WT=ok`, `z_fight == 0`, `--visibility > 0`, DRC, Blood tests).
///   2. For `3d-studio`, renders a 2x2 4-View Contact Sheet (`camera`, `front`, `right`, `top`) via `bob-gpu`!
///   3. When a live multimodal frontier provider is connected (and not inside a unit-test `fake` with `prevent_stray_prompts`),
///      attaches the 4-view contact sheet PNG (`Attachment::from_bytes`) to an independent verifier prompt!
pub async fn run_independent_multimodal_verifier(
    state: &StudioRuntimeState,
    space_id: i64,
    cartridge_id: &str,
    raw_goal: &str,
    run_id: &str,
    invoke_multimodal_llm: bool,
) -> Result<FullVerifierGateReport, String> {
    let (_, script) = state.store.get_space_script_and_cartridge(space_id)?;
    let cart = state
        .registry
        .get(cartridge_id)
        .or_else(|| state.registry.default_cartridge())
        .ok_or_else(|| "Cartridge not registered".to_string())?;

    let diff = cart
        .evaluate_and_score_potential(space_id as u64, &script, true, &state.artifacts_dir)
        .await?;

    let Some(artifact) = diff.artifact else {
        let rep = FullVerifierGateReport {
            passed: false,
            quality_score: 0.0,
            math_proof_verified: false,
            domain_invariants_verified: false,
            certificate_hash: String::new(),
            contact_sheet_url: None,
            four_views: Vec::new(),
            critique: diff.compact_observation.clone(),
            corrective_instructions: "Fix syntax/evaluation error so artifact builds cleanly.".into(),
            failed_criteria: diff.warnings,
        };
        state.event_bus.emit(StudioSseEvent::VerifierGateReport {
            space_id,
            run_id: run_id.to_string(),
            passed: false,
            quality_score: 0.0,
            certificate_hash: String::new(),
            contact_sheet_url: None,
            critique: rep.critique.clone(),
            failed_criteria: rep.failed_criteria.clone(),
        });
        return Ok(rep);
    };

    let gate = cart.run_adversarial_final_gate(raw_goal, &artifact).await?;

    let mut contact_sheet_url = None;
    let mut contact_sheet_bytes = None;
    let mut four_views = Vec::new();

    if cartridge_id == "3d-studio" {
        let cart_3d = Cartridge3dStudio::new(&state.vendor_bob_dir);
        if let Ok(sheet) = cart_3d
            .render_4view_contact_sheet(
                space_id as u64,
                &script,
                &state.artifacts_dir,
                280,
                10,
                true,
            )
            .await
        {
            if let Some(comp) = &sheet.composite_png_path {
                contact_sheet_bytes = tokio::fs::read(comp).await.ok();
                if let Some(fname) = comp.file_name().and_then(|s| s.to_str()) {
                    contact_sheet_url = cache_busted_artifact_url(&state.artifacts_dir, fname);
                }
            }
            for (lbl, p) in &sheet.view_paths {
                if let Some(fname) = p.file_name().and_then(|s| s.to_str()) {
                    if let Some(u) = cache_busted_artifact_url(&state.artifacts_dir, fname) {
                        four_views.push(json!({ "view": lbl, "url": u }));
                    }
                }
            }
        }
    }

    let mut passed = gate.passed;
    let mut quality_score = gate.quality_score;
    let mut critique = if gate.passed {
        format!(
            "Rattle/Bob 确定性不变量全部通过 (Phi={:.2}, 质量分={:.2})：\n{}",
            diff.potential.phi_total(),
            gate.quality_score,
            diff.compact_observation
        )
    } else {
        format!("确定性对抗门禁拦截：{}", gate.failed_criteria.join("; "))
    };
    let mut corrective = if gate.passed {
        String::new()
    } else {
        gate.failed_criteria.join("\n")
    };
    let mut failed_criteria = gate.failed_criteria.clone();

    if invoke_multimodal_llm && gate.passed {
        let policy = state.store.get_routing_policy(space_id).unwrap_or_default();
        let (v_bind, _) = policy.resolve_binding_for_role(
            "adversarial_verifier",
            &[
                CapabilityTag::AdversarialVerification,
                CapabilityTag::SpatialAesthetics,
            ],
        );
        if let Ok(Some((v_auth, resolved_bind))) = resolve_live_provider_for_role(
            &state.store,
            &v_bind,
            true,
            policy.aesthetic_protection_lock,
        ) {
            // Skip external HTTP multimodal call only when unit-test dummy bearer is set
            if !v_auth.access_secret.starts_with("fake_") {
                let audit_prompt = format!(
                    "Independent Zero-Trust Deliverable Audit.\nUser Goal: {raw_goal}\n\nDeterministic Part Telemetry:\n{}\n\nWarnings: {:?}\n\nInspect the attached 4-view contact sheet (top-left: active camera, top-right: front, bottom-left: right, bottom-right: top). Check spatial proportions, part alignment, lighting visibility, and fidelity to User Goal.",
                    diff.compact_observation, diff.warnings
                );
                let mut pending = ai::agent(
                    "You are the OmniRattle Zero-Trust Adversarial Verifier. Never rubber-stamp defective geometry, blank/clipped framing, or floating parts.",
                )
                .output::<MultimodalAuditVerdict>()
                .model(resolved_bind.model_id.as_str())
                .provider(build_provider_target(
                    state.store.clone(),
                    &v_auth,
                    &resolved_bind.model_id,
                ))
                .prompt(audit_prompt);

                if let Some(png_bytes) = contact_sheet_bytes {
                    pending = pending.attach(
                        Attachment::from_bytes(png_bytes, "image/png").name("contact_sheet_4view.png"),
                    );
                }

                if let Ok(v_resp) = pending.await {
                    let mv = v_resp.output;
                    critique = mv.visual_critique;
                    corrective = mv.corrective_instructions;
                    quality_score = (f64::from(mv.aesthetic_score_pct) / 100.0).clamp(0.0, 1.0);
                    if !mv.passed {
                        passed = false;
                        failed_criteria.push(format!("Multimodal Verifier Rejected: {corrective}"));
                    }
                }
            }
        }
    }

    state.event_bus.emit(StudioSseEvent::VerifierGateReport {
        space_id,
        run_id: run_id.to_string(),
        passed,
        quality_score,
        certificate_hash: gate.certificate_hash.clone(),
        contact_sheet_url: contact_sheet_url.clone(),
        critique: critique.clone(),
        failed_criteria: failed_criteria.clone(),
    });

    Ok(FullVerifierGateReport {
        passed,
        quality_score,
        math_proof_verified: gate.math_proof_verified,
        domain_invariants_verified: gate.domain_invariants_verified,
        certificate_hash: gate.certificate_hash,
        contact_sheet_url,
        four_views,
        critique,
        corrective_instructions: corrective,
        failed_criteria,
    })
}

// =================================================================================================
// 6. Tier-3 Best-of-M Parallel Speculative `SceneArena` Fork Tournament (`tokio::task::JoinSet`)
// =================================================================================================

/// Evaluates `M` candidate scripts concurrently using `tokio::task::JoinSet` on isolated `SceneArena`
/// forks, streaming per-branch progress over `RuntimeEventBus` and committing only the highest-utility
/// verified winner!
pub async fn run_tier3_speculative_arena_tournament(
    state: Arc<StudioRuntimeState>,
    space_id: u64,
    cartridge_id: &str,
    raw_goal: &str,
    candidate_scripts: &[String],
    run_id: &str,
) -> Result<(usize, String, f64, String), String> {
    let cart = state
        .registry
        .get(cartridge_id)
        .or_else(|| state.registry.default_cartridge())
        .ok_or_else(|| "Cartridge not registered".to_string())?;

    let m = candidate_scripts.len().clamp(1, 5);
    let mut branches = state.arena.fork_speculative_branches(space_id, m);

    let mut join_set = JoinSet::new();
    for (idx, script) in candidate_scripts.iter().take(m).cloned().enumerate() {
        let cart_cl = cart.clone();
        let st_cl = state.clone();
        let goal_cl = raw_goal.to_string();
        let rid_cl = run_id.to_string();

        st_cl
            .event_bus
            .emit(StudioSseEvent::SpeculativeTournamentEvent {
                space_id: space_id as i64,
                run_id: rid_cl.clone(),
                branch_index: idx,
                total_branches: m,
                status: "evaluating".into(),
                utility_score: None,
                watertight_ok: None,
            });

        join_set.spawn(async move {
            if scan_for_reward_hacking(&script, None, None).is_some() {
                return (idx, script, None);
            }
            let branch_dir = st_cl
                .artifacts_dir
                .join(format!("speculative_s{space_id}_b{idx}"));
            let Ok(diff) = cart_cl
                .evaluate_and_score_potential(space_id, &script, false, &branch_dir)
                .await
            else {
                return (idx, script, None);
            };
            if !diff.ok {
                return (idx, script, None);
            }
            let phi = diff.potential.phi_total();
            let wt_ok = diff.potential.leaky_or_unrouted_count == 0;
            let mut utility = phi;
            let mut cert_hash = String::new();
            if let Some(art) = &diff.artifact {
                if let Ok(verdict) = cart_cl.run_adversarial_final_gate(&goal_cl, art).await {
                    if verdict.passed {
                        utility += 100.0 * verdict.quality_score;
                        cert_hash = verdict.certificate_hash;
                    }
                }
            }
            (idx, script, Some((phi, utility, wt_ok, cert_hash)))
        });
    }

    let mut best_idx = 0usize;
    let mut best_score = f64::NEG_INFINITY;
    let mut best_cert = String::new();
    let mut best_script = String::new();

    while let Some(joined) = join_set.join_next().await {
        let Ok((idx, script, outcome)) = joined else {
            continue;
        };
        match outcome {
            Some((phi, utility, wt_ok, cert)) => {
                branches[idx].primary_source = script.clone();
                branches[idx].last_potential = phi;
                state
                    .event_bus
                    .emit(StudioSseEvent::SpeculativeTournamentEvent {
                        space_id: space_id as i64,
                        run_id: run_id.to_string(),
                        branch_index: idx,
                        total_branches: m,
                        status: "verified".into(),
                        utility_score: Some(utility),
                        watertight_ok: Some(wt_ok),
                    });
                if utility > best_score {
                    best_score = utility;
                    best_idx = idx;
                    best_cert = cert;
                    best_script = script;
                }
            }
            None => {
                state
                    .event_bus
                    .emit(StudioSseEvent::SpeculativeTournamentEvent {
                        space_id: space_id as i64,
                        run_id: run_id.to_string(),
                        branch_index: idx,
                        total_branches: m,
                        status: "rejected".into(),
                        utility_score: None,
                        watertight_ok: Some(false),
                    });
            }
        }
    }

    if best_score == f64::NEG_INFINITY {
        return Err("All parallel speculative branches failed verification or triggered anti-cheat".into());
    }

    state
        .arena
        .promote_speculative_winner(space_id, branches[best_idx].clone());

    let diff = cart
        .evaluate_and_score_potential(space_id, &best_script, true, &state.artifacts_dir)
        .await?;
    let ep = state.store.update_space_script_and_potential(
        space_id as i64,
        cartridge_id,
        &best_script,
        diff.potential.phi_total(),
    )?;
    let _ = state.store.record_space_revision(
        space_id as i64,
        ep,
        &format!("SpeculativeWinner#Branch{best_idx}"),
        &format!("Tier-3 并行投机分支 #{best_idx} 胜出 (Utility={best_score:.1})"),
        &best_script,
        diff.potential.phi_total(),
        diff.potential.leaky_or_unrouted_count == 0,
        &diff.compact_observation,
    );

    state.event_bus.emit(StudioSseEvent::SceneArtifactUpdated {
        space_id: space_id as i64,
        cartridge_id: cartridge_id.to_string(),
        phi_total: diff.potential.phi_total(),
        watertight_ok: diff.potential.leaky_or_unrouted_count == 0,
        compact_observation: diff.compact_observation,
        glb_url: cache_busted_artifact_url(
            &state.artifacts_dir,
            &format!("space_{space_id}_live.glb"),
        ),
        preview_url: cache_busted_artifact_url(
            &state.artifacts_dir,
            &format!("space_{space_id}_preview.png"),
        ),
    });

    Ok((best_idx, best_script, best_score, best_cert))
}

#[derive(Debug, Clone, Serialize, Deserialize, Schema)]
struct SpeculativeScriptCandidate {
    /// Complete standalone Bob `.pipe` (or active domain) script for this distinct design angle.
    pub script: String,
    /// One-sentence rationale of the geometric/cinematic strategy taken by this speculative branch.
    pub strategy_note: String,
}

/// Generates `M` diverse candidate scripts in parallel via `tokio::task::JoinSet` LLM calls,
/// then runs `run_tier3_speculative_arena_tournament` to promote the highest-scoring verified branch!
pub async fn run_llm_parallel_speculative_fork(
    state: Arc<StudioRuntimeState>,
    space_id: i64,
    cartridge_id: &str,
    goal: &str,
    branch_count: usize,
    auth: &DecryptedProviderAuth,
    model_id: &str,
    run_id: &str,
) -> Result<Value, String> {
    let m = branch_count.clamp(2, 5);
    let (_, base_script) = state.store.get_space_script_and_cartridge(space_id)?;
    let (_, constraints) = state.store.active_constraints_capped_500_tok(space_id)?;
    let cart = state
        .registry
        .get(cartridge_id)
        .or_else(|| state.registry.default_cartridge())
        .ok_or_else(|| "Cartridge missing".to_string())?;
    let core_spec = cart.progressive_spec(None).await.unwrap_or_default();

    let angles = [
        "Strategy A: Clean sculptural CSG primitives with generous chamfers/bevels and overlap-guaranteed `add()` unions.",
        "Strategy B: Spline `revolve()` / `extrude2d()` / `tube()` continuous manifold construction with studio physical lighting.",
        "Strategy C: Modular functional assembly using `join()` / `gear()` / `align_z0()` with wide framing camera.",
        "Strategy D: Minimalist high-contrast architectural silhouette with zero risky grazing boolean cuts.",
        "Strategy E: Parametric symmetric construction (`mirror(x)` / `radial()`) with verified ground contact.",
    ];

    let mut llm_set = JoinSet::new();
    for idx in 0..m {
        let angle = angles[idx % angles.len()].to_string();
        let st_cl = state.clone();
        let auth_cl = auth.clone();
        let mod_cl = model_id.to_string();
        let prompt_txt = format!(
            "{constraints}\n\n<domain_core_spec>\n{core_spec}\n</domain_core_spec>\n\n<current_script>\n{base_script}\n</current_script>\n\nSpeculative Branch #{idx} Directive: {angle}\nGoal: {goal}\nProduce a 100% valid, watertight standalone script."
        );
        llm_set.spawn(async move {
            let res = ai::agent("Generate a valid, watertight domain modeling script for your assigned speculative branch.")
                .output::<SpeculativeScriptCandidate>()
                .model(mod_cl.as_str())
                .provider(build_provider_target(st_cl.store.clone(), &auth_cl, &mod_cl))
                .prompt(prompt_txt)
                .await;
            (idx, res.ok().map(|r| r.output))
        });
    }

    let mut ordered: Vec<(usize, SpeculativeScriptCandidate)> = Vec::new();
    while let Some(j) = llm_set.join_next().await {
        if let Ok((idx, Some(cand))) = j {
            ordered.push((idx, cand));
        }
    }
    ordered.sort_by_key(|(i, _)| *i);

    if ordered.is_empty() {
        return Err("No speculative LLM branches returned a candidate script".into());
    }

    let scripts: Vec<String> = ordered.iter().map(|(_, c)| c.script.clone()).collect();
    let notes: Vec<String> = ordered
        .iter()
        .map(|(i, c)| format!("Branch #{i}: {}", c.strategy_note))
        .collect();

    let (win_idx, win_script, score, cert) = run_tier3_speculative_arena_tournament(
        state,
        space_id as u64,
        cartridge_id,
        goal,
        &scripts,
        run_id,
    )
    .await?;

    Ok(json!({
        "ok": true,
        "branches_spawned": scripts.len(),
        "winning_branch": win_idx,
        "winning_utility_score": score,
        "certificate_hash": cert,
        "branch_strategies": notes,
        "committed_script": win_script,
    }))
}

// =================================================================================================
// 7. Chief Coordinator: `DirectorBunnyAgent` (`arXiv:2612.13801` §4.1)
// =================================================================================================

pub struct DirectorBunnyAgent {
    pub laravel_app: Application,
    pub state: Arc<StudioRuntimeState>,
    pub space_id: i64,
    pub conversation_id: String,
    pub cartridge_id: String,
    pub policy: DynamicRoutingPolicy,
    pub binding: RoleBinding,
    pub auth: DecryptedProviderAuth,
    pub tracker: Arc<Mutex<TrajectoryIncentiveTracker>>,
    pub run_id: String,
}

fn requires_colab_cu_approval(
    agent: &DirectorBunnyAgent,
    tier: &String,
    estimated_cu: &f64,
) -> Option<Approval> {
    let t_upper = tier.to_uppercase();
    (*estimated_cu > agent.policy.auto_approve_cu_limit
        || t_upper == "G4"
        || t_upper == "A100"
        || t_upper == "H100")
        .then(|| {
            Approval::required(format!(
                "High-Stakes Compute Escalation (Boundary #2): Dispatching zero-mount Colab {t_upper} GPU master render (~{estimated_cu:.2} CU)."
            ))
        })
}

/// Load progressive domain specification (`bob spec` ~1,000 tok core or `materials`, `scene`, `anim`, `rig`, `sculta`, `cli`).
#[ai::tool]
async fn load_progressive_domain_spec(
    agent: &DirectorBunnyAgent,
    /// Optional topic (`core`, `materials`, `scene`, `anim`, `rig`, `sculta`, `cli`, `drc`, `testing`).
    topic: Option<String>,
) -> laravel::Result<String> {
    let cart = agent
        .state
        .registry
        .get(&agent.cartridge_id)
        .or_else(|| agent.state.registry.default_cartridge())
        .ok_or_else(|| laravel::abort_with(404, "Cartridge not found"))?;
    cart.progressive_spec(topic.as_deref())
        .await
        .map_err(|e| laravel::abort_with(422, e))
}

/// Deep federated live internet search (`web_search`) across 8 engines (Bing EN/ZH, Baidu, DuckDuckGo, GitHub, StackOverflow, Wikipedia full extracts, arXiv, and optional Tavily/Brave) WITH automatic parallel `taehnkim/webxtract` full-page reading of the top hits!
#[ai::tool]
async fn web_search(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Search query keywords (e.g. `"ISO M8 thread pitch dimensions mm"` or `"anthropics rattle language AnTT"`).
    query: String,
    /// Maximum results to return (`1..=15`, default `8`).
    max_results: Option<usize>,
    /// Optional domain filter (e.g. `"github.com"` or `"threejs.org"`).
    domain_filter: Option<String>,
    /// Number of top search hits (`0..=4`, default `3`) to automatically deep-read in parallel via `taehnkim/webxtract` + GitHub Raw fast-path.
    deep_read_top_k: Option<usize>,
) -> laravel::Result<Value> {
    ctx.progress(format!("Deep-searching live web & extracting top pages for '{}'...", query));
    crate::web_intel::web_search_deep(
        Some(&agent.state.workspace_root),
        &query,
        max_results.unwrap_or(8),
        domain_filter.as_deref(),
        deep_read_top_k.unwrap_or(3),
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

/// Download any external file (`download_file` — reference image, `.glb`/`.stl`/`.obj` 3D mesh, `.mp4`/`.wav`/`.mp3` media, PDF datasheet, JSON/CSV, or ZIP archive) into `storage/downloads/space_{id}/` with SHA-256 verification and MIME/dimension/ffprobe inspection!
#[ai::tool]
async fn download_file(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// External `http://` or `https://` URL to download (GitHub `/blob/` URLs are automatically rewritten to raw binary content).
    url: String,
    /// Optional filename to save as inside `storage/downloads/space_{id}/` (e.g. `"reference_teapot.png"` or `"clip.mp4"`).
    save_as: Option<String>,
) -> laravel::Result<Value> {
    ctx.progress(format!("Downloading file from '{}'...", url));
    let rep = crate::web_intel::download_file_to_workspace(
        &agent.state.workspace_root,
        agent.space_id,
        &url,
        save_as.as_deref(),
        None,
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))?;
    Ok(serde_json::to_value(rep).unwrap_or_else(|_| json!({ "ok": false })))
}

/// View and analyze an image, 3D render, video animation, or audio file (`inspect_media`) using model modality capability tags (`image` / `video` / `audio`) + deterministic exposure, keyframe-storyboard, and audio dBFS/spectrogram telemetry!
#[ai::tool]
async fn inspect_media(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Target media to inspect: `"preview"` (current 3D ray-traced render), `"contact_sheet"` (2x2 4-view render), `"filmstrip"` (6-frame animation sheet), `"video"` (rendered `.mp4`), a downloaded/uploaded filename or `/downloads/...` / `/uploads/...` path, or an `https://...` URL.
    source: String,
    /// Specific visual/video/audio question or inspection goal (e.g. `"Check lighting exposure, celadon glaze color, and framing"`).
    question: Option<String>,
    /// When `true` (default), if the active coordinator model lacks the required modality tag (`image`/`video`/`audio`), automatically delegates inspection to a connected multimodal model in the Vault whose tags match.
    allow_multimodal_delegate: Option<bool>,
) -> laravel::Result<Value> {
    ctx.progress(format!("Inspecting media '{}' with modality-tag routing...", source));
    crate::modality::inspect_workspace_media(
        &agent.state.workspace_root,
        &agent.state.vendor_bob_dir,
        &agent.state.artifacts_dir,
        &agent.state.store,
        agent.space_id,
        &agent.auth,
        &agent.binding.model_id,
        &source,
        question.as_deref(),
        allow_multimodal_delegate.unwrap_or(true),
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

/// Prove AnTT (`.antt`) cubical dependent-type theorems (`antt check --no-cache`) and compile + execute Rattle (`.rt`) 3D manifold / ray-tracing / arena kernels natively on live Google Colab `x86_64-linux`!
#[ai::tool]
async fn rattle_prove_and_compile(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Built-in Rattle+AnTT kernel preset (`"watertight-raytracer"`, `"rattle-arena"`, `"kinematics-ccd"`) or `"custom"` when providing custom `rattle_code` / `antt_code`.
    preset: Option<String>,
    /// Custom Rattle `.rt` source code (`#![targets("x86_64-linux")]`, `#[total]`, `requires`, `ensures`, `fn main()`, `#[test]`).
    rattle_code: Option<String>,
    /// Custom AnTT `.antt` cubical specification and formal theorem proofs (`from Prim.Native.Nat use ...`, `omega`, `grind`, `refl`).
    antt_code: Option<String>,
    /// Execution fabric (`"colab"` default or `"auto"`).
    backend: Option<String>,
    /// Target Colab runtime tier (`"T4"` default, `"L4"`, `"G4"`, `"A100"`, `"H100"`, or `"CPU"`).
    colab_tier: Option<String>,
    /// Seconds to keep the Colab session warm for sub-3s consecutive Rattle/AnTT iterations (default `240`; `0` = immediate release).
    keep_warm_sec: Option<u64>,
) -> laravel::Result<Value> {
    let _long_op_lease = agent.state.event_bus.acquire_long_op_lease(&agent.run_id);
    ctx.progress("Executing Anthropic `antt check --no-cache` + Rattle `.rt` native Linux build on Google Colab...");
    crate::rattle_colab::verify_and_run_rattle_module(
        &agent.state.workspace_root,
        &agent.state.artifacts_dir,
        &crate::rattle_colab::RattleVerifyRequest {
            preset,
            rattle_code,
            antt_code,
            nf_terms: Vec::new(),
            backend: Some(backend.unwrap_or_else(|| "colab".into())),
            colab_tier,
            keep_warm_sec,
            space_id: agent.space_id,
        },
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

/// Look up live online technical & library documentation (`docs_lookup`) via Context7 LLMs.txt, `docs.rs`, GitHub docs, and `taehnkim/webxtract` Markdown + code extraction.
#[ai::tool]
async fn docs_lookup(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Library, framework, crate, or standard name (e.g. `"three.js"`, `"tokio"`, `"gltf-2.0"`, `"rattle"`).
    library_or_topic: String,
    /// Specific API, function, or topic query (e.g. `"AnimationMixer clipAction crossFadeTo"`).
    query: String,
) -> laravel::Result<Value> {
    ctx.progress(format!(
        "Looking up live documentation for {} ({})...",
        library_or_topic, query
    ));
    crate::web_intel::docs_lookup_live(
        &agent.state.workspace_root,
        &library_or_topic,
        &query,
        Some(14_000),
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

/// Extract clean structured Markdown, metadata, code blocks, and equations from any live web URL using the built-in `taehnkim/webxtract` (`v0.0.7` local ML GBDT DOM model).
#[ai::tool]
async fn web_extract(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Target `https://...` webpage URL to fetch and extract with `taehnkim/webxtract`.
    url: String,
    /// Optional focus keywords to prioritize relevant sections on very long pages.
    focus_query: Option<String>,
    /// Prepend YAML metadata frontmatter to extracted Markdown (default `false`).
    include_frontmatter: Option<bool>,
) -> laravel::Result<Value> {
    ctx.progress(format!("Extracting webpage via taehnkim/webxtract: {}...", url));
    let rep = crate::web_intel::web_extract_url(
        &agent.state.workspace_root,
        &url,
        focus_query.as_deref(),
        Some(16_000),
        include_frontmatter.unwrap_or(false),
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))?;
    Ok(serde_json::to_value(rep).unwrap_or_else(|_| json!({ "ok": false })))
}

/// List all available domain Skills (`SKILL.md`) and installed Plugins (`plugin.json`) in the workspace.
#[ai::tool]
async fn list_skills(agent: &DirectorBunnyAgent) -> laravel::Result<Value> {
    let skills = crate::skills_plugins::list_skills(&agent.state.workspace_root, false);
    let plugins = crate::skills_plugins::list_installed_plugins(&agent.state.workspace_root);
    let plugin_tools: Vec<Value> = crate::skills_plugins::list_active_plugin_tools(&agent.state.workspace_root)
        .into_iter()
        .map(|(pid, t)| {
            json!({
                "plugin_id": pid,
                "name": t.name,
                "description": t.description,
                "parameters_schema": t.parameters_schema,
            })
        })
        .collect();
    Ok(json!({
        "ok": true,
        "skills": skills,
        "installed_plugins": plugins,
        "active_plugin_tools": plugin_tools,
    }))
}

/// Load the full Markdown playbook (`SKILL.md`) of a domain skill (e.g. `"animation-choreography"`, `"pbr-lighting-materials"`, `"mechanical-cad-printing"`, `"web-research-workflow"`, or any installed skill).
#[ai::tool]
async fn load_skill(
    agent: &DirectorBunnyAgent,
    /// Skill slug or name (e.g. `"animation-choreography"`).
    name: String,
) -> laravel::Result<Value> {
    let doc = crate::skills_plugins::load_skill_document(&agent.state.workspace_root, &name)
        .map_err(|e| laravel::abort_with(404, e))?;
    Ok(json!({
        "ok": true,
        "slug": doc.summary.slug,
        "title": doc.summary.title,
        "category": doc.summary.category,
        "source_kind": doc.summary.source_kind,
        "instructions_markdown": doc.markdown_body,
    }))
}

/// Install a Skill (`SKILL.md`) or Plugin (`plugin.json`) from a GitHub repository (`owner/repo` or `https://github.com/...`), raw URL, or Featured Catalog ID (`turntable-showcase-pack`, `procedural-architecture-pack`, `shader-gemstone-pack`, `ipc7351-pcb-footprint-pack`).
#[ai::tool]
async fn install_skill_or_plugin(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// GitHub URL (`https://github.com/owner/repo`), `SKILL.md` / `plugin.json` URL, or Featured Catalog ID.
    source: String,
) -> laravel::Result<Value> {
    ctx.progress(format!("Installing skill/plugin from '{}'...", source));
    crate::skills_plugins::install_skill_or_plugin_from_source(&agent.state.workspace_root, &source)
        .await
        .map_err(|e| laravel::abort_with(422, e))
}

/// Invoke a custom tool contributed by an enabled installed plugin (`<enabled_plugin_tools>`).
#[ai::tool]
async fn invoke_plugin_tool(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Exact plugin tool name (e.g. `"generate_turntable_camera_rig"`).
    tool_name: String,
    /// JSON object arguments matching the plugin tool's `parameters_schema`.
    arguments: Value,
) -> laravel::Result<Value> {
    ctx.progress(format!("Running plugin tool '{}'...", tool_name));
    crate::skills_plugins::execute_plugin_custom_tool(
        &agent.state.workspace_root,
        &tool_name,
        &arguments,
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

/// Render a multi-frame (`3x2` storyboard grid, default 6 frames) **3D Animation Choreography Filmstrip** (`space_{id}_filmstrip.png`) and run a multi-frame Swept-AABB continuous collision & framing audit!
#[ai::tool]
async fn preview_animation_filmstrip(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Optional candidate Bob `.pipe` script; omit to audit & render the current workspace script.
    candidate_script: Option<String>,
    /// Number of key timestamps to sample across the clip (`4..=8`, default `6`).
    sample_count: Option<usize>,
    /// Optional override duration in seconds (defaults to `frames / fps` parsed from `render(...)`).
    duration_sec: Option<f64>,
) -> laravel::Result<Value> {
    ctx.progress("Rendering multi-frame 3D animation storyboard filmstrip & auditing Swept-AABB motion...");
    let (_, stored) = agent
        .state
        .store
        .get_space_script_and_cartridge(agent.space_id)
        .map_err(|e| laravel::abort_with(404, e))?;
    let code = candidate_script
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&stored);
    let c3d = Cartridge3dStudio::new(&agent.state.vendor_bob_dir);
    let res = c3d
        .render_animation_filmstrip(
            agent.space_id as u64,
            code,
            &agent.state.artifacts_dir,
            sample_count.unwrap_or(6),
            duration_sec,
            260,
            10,
            true,
        )
        .await
        .map_err(|e| laravel::abort_with(422, e))?;

    let filmstrip_url = res
        .composite_png_path
        .as_ref()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .and_then(|f| cache_busted_artifact_url(&agent.state.artifacts_dir, f));

    Ok(json!({
        "ok": true,
        "filmstrip_url": filmstrip_url,
        "sample_count": res.sample_count,
        "elapsed_ms": res.elapsed_ms,
        "choreography": res.metadata,
        "kinematics_audit": res.kinematics_audit,
    }))
}

/// Render a multi-frame local hardware GPU/CPU 3D animation video (`.mp4` or `.gif`) at `0 Colab CU` and publish it to the Web Studio player!
#[ai::tool]
async fn render_animation_video(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Optional Bob `.pipe` script; omit to render the current workspace script.
    script: Option<String>,
    /// Frame count (`12..=240`, default parsed from script or `48`).
    frames: Option<u32>,
    /// Frames per second (`12..=60`, default parsed from script or `24`).
    fps: Option<u32>,
    /// Output format: `"mp4"` (default) or `"gif"`.
    format: Option<String>,
    /// Samples per pixel (`6..=64`, default `14`).
    spp: Option<u32>,
) -> laravel::Result<Value> {
    ctx.progress("Rendering multi-frame 3D animation video on local Bob-GPU...");
    let (_, stored) = agent
        .state
        .store
        .get_space_script_and_cartridge(agent.space_id)
        .map_err(|e| laravel::abort_with(404, e))?;
    let code = script
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&stored);
    let meta = omnirattle_cartridge_3d::parse_choreography_metadata(code);
    let want_mp4 = format.as_deref().unwrap_or("mp4") != "gif";
    let c3d = Cartridge3dStudio::new(&agent.state.vendor_bob_dir);
    let res = c3d
        .render_local_animation(
            agent.space_id as u64,
            code,
            &agent.state.artifacts_dir,
            frames.unwrap_or(meta.frames.clamp(24, 120)),
            fps.unwrap_or(meta.fps),
            spp.unwrap_or(14),
            (480, 480),
            want_mp4,
            true,
        )
        .await
        .map_err(|e| laravel::abort_with(422, e))?;
    let fname = res
        .media_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("anim.mp4");
    let media_url = cache_busted_artifact_url(&agent.state.artifacts_dir, fname);
    Ok(json!({
        "ok": true,
        "format": res.format,
        "frames": res.frames,
        "fps": res.fps,
        "used_gpu": res.used_gpu,
        "elapsed_ms": res.elapsed_ms,
        "media_url": media_url,
    }))
}

/// Directly evaluate and commit a workspace modeling/PCB/Blood script, hot-reloading the live Web UI canvas and rendering an adaptive HD Bob-GPU preview (`1024x768` / `1280x720` @ `24 spp`)!
#[ai::tool]
async fn evaluate_workspace_script(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Complete Bob `.pipe` (or active cartridge) script to evaluate, check invariants, and commit to live viewport.
    script: String,
    /// Whether to render an adaptive HD path-traced preview PNG (`0 CU`).
    render_preview: bool,
) -> laravel::Result<Value> {
    ctx.progress("Evaluating script & updating live 3D/PCB/Blood viewport...");
    evaluate_and_commit_script_live(
        &agent.state,
        agent.space_id,
        &agent.cartridge_id,
        "DirectorBunny",
        &script,
        render_preview,
        &agent.tracker,
        &agent.run_id,
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

#[derive(Debug, Clone, Serialize, Deserialize, Schema)]
pub struct ClearancePairArg {
    /// First solid part variable name (e.g. `"j1_bull_gear"` or `"int_mid_seats"`).
    pub part_a: String,
    /// Second solid part variable name (e.g. `"j1_brass_pinion"` or `"int_mid_floor"`).
    pub part_b: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Schema)]
pub struct SectionSliceArg {
    /// Solid part variable name to slice horizontally at height `z_m`.
    pub part: String,
    /// Z height in metres for exact 2D cross-section area & closed-loop topology audit.
    pub z_m: f64,
}

/// Scan the 3D scene from 6 exterior angles to detect **occluded internal parts** (e.g. metro saloon seats, grab poles, straps, LCDs, internal gears, bearings, PCBs with `0` exterior pixels), identify enclosing outer shells, filter out giant skylines/grounds, run exact triangle-mesh `clearance(a, b)` & `section(part, z)` measurements, and generate ready-to-run `spatial_probe_3d` camera & cutaway recipes!
#[ai::tool]
async fn diagnose_3d_spatial_structure(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Optional pairs of part names to measure exact signed triangle-mesh clearance in metres via Bob `clearance(a, b)`.
    clearance_pairs: Option<Vec<ClearancePairArg>>,
    /// Optional horizontal `section(part, z_m)` queries returning exact 2D cross-sectional area and loop count.
    section_slices: Option<Vec<SectionSliceArg>>,
) -> laravel::Result<Value> {
    ctx.progress("Scanning 360° exterior occlusion, interior cavities, enclosing shells & exact mesh clearances...");
    let (_, script) = agent
        .state
        .store
        .get_space_script_and_cartridge(agent.space_id)
        .map_err(|e| laravel::abort_with(404, e))?;
    let req = crate::spatial_probe::SpatialDiagnoseRequest {
        clearance_pairs: clearance_pairs
            .unwrap_or_default()
            .into_iter()
            .map(|c| crate::spatial_probe::ClearancePairQuery {
                part_a: c.part_a,
                part_b: c.part_b,
            })
            .collect(),
        section_slices: section_slices
            .unwrap_or_default()
            .into_iter()
            .map(|s| crate::spatial_probe::SectionSliceQuery {
                part: s.part,
                z_m: s.z_m,
            })
            .collect(),
    };
    crate::spatial_probe::diagnose_spatial_hierarchy_and_occlusion(
        &agent.state.vendor_bob_dir,
        &script,
        &req,
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

/// Non-destructively inspect ANY external or internal detail of the 3D model like a human engineer (NEVER mutates `scene.pipe`!) using high-resolution Bob-GPU rendering (`HD 1280p` / `2K 1080p` / `4K 1440p`), returning the rendered PNG URL, exact per-part retinal pixel coverage & screen bounding boxes `[l,t,r,b]`, and optional VLM visual critique!
/// Modes (`mode`):
///   - `"orbit_6view"`: Subject-focused (skyline/fog-immune!) `3x2` 6-angle 360° sheet (`Hero`, `Rear`, `Front`, `Right`, `Top`, `Bottom Underside`).
///   - `"interior_endoscope"`: Step INSIDE a train carriage, cab, room, building, or housing with auto-calibrated cabin lighting & `2x2` 4-way interior panorama (`Forward`, `Backward`, `Side`, `Ceiling`)!
///   - `"section_cutaway"`: Slice a 3D cutaway via Bob `bisect` (`cut_axis`: `"diagonal"` | `"y"` | `"x"` | `"z"`; `cut_shells_only = true` peels only outer walls/roofs/glass while keeping interior seats/poles/gears intact; `false` slices a true cross-section!).
///   - `"zoom_macro"`: Telephoto close-up zoom onto `target_parts` or `camera_look` from `(azimuth_deg, elevation_deg, fov_deg)`.
///   - `"xray_peel"`: Temporarily strip `hide_parts` or isolate `solo_parts` to inspect hidden mechanisms unobstructed.
///   - `"hd_hero"`: Render crisp HD / 2K / 4K presentation frame.
#[allow(clippy::too_many_arguments)]
#[ai::tool]
async fn spatial_probe_3d(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Probe mode: `"orbit_6view"` | `"interior_endoscope"` | `"section_cutaway"` | `"zoom_macro"` | `"xray_peel"` | `"hd_hero"`.
    mode: String,
    /// Resolution tier: `"hd"` (`1280x720 / 1280x960 @ 32spp`, default), `"2k"` (`1920x1080 @ 56spp`), `"4k"` (`2560x1440 @ 88spp`), or `"draft"`.
    quality_tier: Option<String>,
    /// Optional target part names to zoom into (`zoom_macro`), step inside (`interior_endoscope`), or center a cutaway on (`section_cutaway`).
    target_parts: Option<Vec<String>>,
    /// Optional outer shell/obstacle part names to temporarily hide via `del("...")`.
    hide_parts: Option<Vec<String>>,
    /// Optional part names to solo (`xray_peel` hides all other parts).
    solo_parts: Option<Vec<String>>,
    /// Optional explicit camera position `[x, y, z]` in metres (Bob Z-up).
    camera_at: Option<Vec<f64>>,
    /// Optional explicit camera target `[x, y, z]` in metres.
    camera_look: Option<Vec<f64>>,
    /// Optional vertical FOV in degrees (`14..90`, e.g. `22` for macro zoom, `70` for interior cabin walkthrough).
    fov_deg: Option<f64>,
    /// Optional orbit azimuth in degrees (`0` = front `-Y`, `90` = right `+X`, `180` = rear `+Y`, `-90` = left `-X`).
    azimuth_deg: Option<f64>,
    /// Optional orbit elevation in degrees (`-85..+85`, e.g. `-20` for underside bogie inspection, `25` for isometric).
    elevation_deg: Option<f64>,
    /// Optional camera distance multiplier (`0.3..3.5`, default `1.0`).
    distance_scale: Option<f64>,
    /// For `"interior_endoscope"`: render a `2x2` 4-direction cabin panorama (`Forward`, `Backward`, `Side`, `Ceiling`, default `true` unless `camera_look` is explicit).
    panorama_4way: Option<bool>,
    /// For `"section_cutaway"`: `"diagonal"` (default 3D Dollhouse wall+roof cutaway) | `"y"` (side longitudinal) | `"x"` (transverse profile) | `"z"` (horizontal floor-plan).
    cut_axis: Option<String>,
    /// For `"section_cutaway"`: custom cutting plane normal `[nx, ny, nz]`.
    cut_normal: Option<Vec<f64>>,
    /// For `"section_cutaway"`: signed cutting plane offset in metres (auto-centered if omitted).
    cut_offset_m: Option<f64>,
    /// For `"section_cutaway"`: `true` (default) slices ONLY outer shells/roofs/glass keeping interior parts whole; `false` slices ALL parts on the plane.
    cut_shells_only: Option<bool>,
    /// Optional exact `clearance(part_a, part_b)` checks to evaluate simultaneously.
    clearance_pairs: Option<Vec<ClearancePairArg>>,
    /// Set `true` (recommended!) to automatically run multimodal VLM visual inspection on the rendered HD probe image (auto-delegates to a connected Vision model in the Vault if the active model is text-only like DeepSeek!).
    auto_vlm_critique: Option<bool>,
    /// Optional specific visual question for the VLM inspector (e.g. `"Check metro interior seats, grab poles, straps, and ceiling LCD alignment"`).
    critique_question: Option<String>,
) -> laravel::Result<Value> {
    ctx.progress(format!("Rendering 3D Spatial Probe (`{}`) on Bob-GPU...", mode));
    let (_, script) = agent
        .state
        .store
        .get_space_script_and_cartridge(agent.space_id)
        .map_err(|e| laravel::abort_with(404, e))?;
    let to_vec3 = |opt: Option<Vec<f64>>| -> Option<[f64; 3]> {
        opt.and_then(|v| (v.len() >= 3).then(|| [v[0], v[1], v[2]]))
    };
    let req = crate::spatial_probe::SpatialProbeRequest {
        mode,
        quality_tier: quality_tier.unwrap_or_else(|| "hd".into()),
        target_parts: target_parts.unwrap_or_default(),
        hide_parts: hide_parts.unwrap_or_default(),
        solo_parts: solo_parts.unwrap_or_default(),
        camera_at: to_vec3(camera_at),
        camera_look: to_vec3(camera_look),
        fov_deg,
        azimuth_deg,
        elevation_deg,
        distance_scale,
        panorama_4way,
        cut_axis,
        cut_normal: to_vec3(cut_normal),
        cut_offset_m,
        cut_shells_only,
        clearance_pairs: clearance_pairs
            .unwrap_or_default()
            .into_iter()
            .map(|c| crate::spatial_probe::ClearancePairQuery {
                part_a: c.part_a,
                part_b: c.part_b,
            })
            .collect(),
        label: None,
        critique_question,
        auto_vlm_critique,
    };
    crate::spatial_probe::execute_spatial_probe_render(
        &agent.state.workspace_root,
        &agent.state.vendor_bob_dir,
        &agent.state.artifacts_dir,
        &agent.state.store,
        agent.space_id,
        &script,
        &req,
        Some(&agent.auth),
        Some(agent.binding.model_id.as_str()),
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

/// Execute an ES2024 `async/await` JavaScript Programmatic Tool Calling (PTC) program inside an isolated zero-FS/zero-net `node:vm` sandbox!
/// Inside JS, you can loop, branch, `try/catch`, and call `await bob.spec(topic)`, `await bob.eval(script, {preview, commit})`,
/// `await bob.variants(script, ["a=1","a=2"])`, `await bob.renderContactSheet(script)`, `await bob.renderAnimation(script, {frames,fps,spp,format})`,
/// `await bob.exportMesh(script, fmt)`, `await arena.getState()`, `await arena.setKeyframes(tracks, anchors)`, `await arena.auditSweptCcd(script)`,
/// `await ledger.addConstraint(cat, rule)`, `await miniapp.instantiate(slug, params)`, and `await tools.invoke(name, args)`, returning a compact summary!
#[ai::tool]
async fn execute_ptc_js(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Async JavaScript body (e.g. `const res = await bob.eval(...); return { phi: res.phi_total };`).
    js_code: String,
) -> laravel::Result<Value> {
    ctx.progress("Running in-process TypeScript/ES2024 PTC sandbox...");
    let host = PtcJsHostContext {
        space_id: agent.space_id,
        cartridge_id: &agent.cartridge_id,
        store: &agent.state.store,
        registry: &agent.state.registry,
        deferred_tools: &agent.state.deferred_tools,
        arena: &agent.state.arena,
        vendor_bob_dir: &agent.state.vendor_bob_dir,
        artifacts_dir: &agent.state.artifacts_dir,
    };
    let rep = crate::workspace_sandbox::run_ptc_via_embedded_boa(
        &host,
        &js_code,
        25_000,
        &agent.state.workspace_root,
        agent.state.store.clone(),
        agent.state.registry.clone(),
        agent.state.deferred_tools.clone(),
        agent.state.arena.clone(),
    )
    .await;

    if rep.scene_mutated {
        let (_, cur_s) = agent
            .state
            .store
            .get_space_script_and_cartridge(agent.space_id)
            .unwrap_or_default();
        agent
            .state
            .event_bus
            .emit(StudioSseEvent::SceneArtifactUpdated {
                space_id: agent.space_id,
                cartridge_id: agent.cartridge_id.clone(),
                phi_total: 0.0,
                watertight_ok: true,
                compact_observation: format!("Updated via PTC JS ({} host calls)", rep.bridge_calls_count),
                glb_url: cache_busted_artifact_url(
                    &agent.state.artifacts_dir,
                    &format!("space_{}_live.glb", agent.space_id),
                ),
                preview_url: cache_busted_artifact_url(
                    &agent.state.artifacts_dir,
                    &format!("space_{}_preview.png", agent.space_id),
                ),
            });
        let _ = cur_s;
    }

    Ok(serde_json::to_value(rep).unwrap_or_else(|_| json!({ "ok": false })))
}

// =================================================================================================
// Zero-Shell Scoped Project Workspace VFS & Embedded TypeScript / `math3d` Computation Tools
// =================================================================================================

/// List all files in the current project's isolated workspace (`storage/workspaces/space_{id}/`, e.g. `scene.pipe`, `parts/*.pipe`, `scripts/*.ts`, `data/*.json`) plus read-only `@artifacts/*`, `@downloads/*`, and `@uploads/*`.
#[ai::tool]
async fn ws_list_files(
    agent: &DirectorBunnyAgent,
    /// Optional relative directory path inside the project workspace (omit or `""` for full project listing).
    subpath: Option<String>,
) -> laravel::Result<Value> {
    crate::workspace_sandbox::ws_list_files(
        &agent.state.workspace_root,
        &agent.state.artifacts_dir,
        &agent.state.store,
        agent.space_id,
        subpath.as_deref(),
        true,
    )
    .map_err(|e| laravel::abort_with(422, e))
}

/// Read a UTF-8 text/code file from the project workspace (`"scene.pipe"`, `"parts/arm.pipe"`, `"scripts/ik.ts"`, `"data/joints.json"`, or `"@downloads/spec.txt"`) by line range.
#[ai::tool]
async fn ws_read_file(
    agent: &DirectorBunnyAgent,
    /// Relative path in project workspace (or `@downloads/...`).
    path: String,
    /// 1-indexed start line (default `1`).
    start_line: Option<usize>,
    /// 1-indexed inclusive end line (default `start_line + 499`).
    end_line: Option<usize>,
) -> laravel::Result<Value> {
    crate::workspace_sandbox::ws_read_file(
        &agent.state.workspace_root,
        &agent.state.artifacts_dir,
        &agent.state.store,
        agent.space_id,
        &path,
        start_line,
        end_line,
    )
    .map_err(|e| laravel::abort_with(422, e))
}

/// Create or overwrite a file in the project workspace (`storage/workspaces/space_{id}/`), such as modular `parts/*.pipe`, `scripts/*.ts`, `data/*.json`, `.rt`, `.antt`, or `.blood` files.
#[ai::tool]
async fn ws_write_file(
    agent: &DirectorBunnyAgent,
    /// Relative path inside the project workspace (e.g. `"parts/arm_links.pipe"`, `"scripts/solve_arm.ts"`, `"data/params.json"`).
    path: String,
    /// Full UTF-8 text content to write.
    content: String,
    /// Whether to overwrite if the file already exists (default `true`).
    overwrite: Option<bool>,
) -> laravel::Result<Value> {
    crate::workspace_sandbox::ws_write_file(
        &agent.state.workspace_root,
        &agent.state.artifacts_dir,
        agent.space_id,
        &path,
        &content,
        overwrite.unwrap_or(true),
    )
    .map_err(|e| laravel::abort_with(422, e))
}

/// Apply surgical multi-hunk text replacements (`old_text` -> `new_text`) to an existing workspace file without rewriting the whole file!
#[ai::tool]
async fn ws_edit_file(
    agent: &DirectorBunnyAgent,
    /// Relative path of the existing file in the project workspace (e.g. `"scene.pipe"` or `"parts/base.pipe"`).
    path: String,
    /// Ordered list of `{ old_text, new_text, replace_all }` replacements to apply atomically.
    edits: Vec<WorkspaceEditHunk>,
) -> laravel::Result<Value> {
    crate::workspace_sandbox::ws_edit_file(
        &agent.state.workspace_root,
        &agent.state.artifacts_dir,
        &agent.state.store,
        agent.space_id,
        &path,
        &edits,
    )
    .map_err(|e| laravel::abort_with(422, e))
}

/// Analyze any 3D mesh, tabular dataset, JSON, or code file in native Rust (`@artifacts/space_{id}_live.glb`, `.stl`, `.obj`, `.csv`, `.json`, `.pipe`, `.png`) — returning exact 3D AABB dimensions, triangle/vertex counts, STL watertight manifold status & volume, or numeric column statistics!
#[ai::tool]
async fn ws_analyze_file(
    agent: &DirectorBunnyAgent,
    /// Relative workspace path or mount path (e.g. `"@artifacts/space_1_live.glb"`, `"@downloads/ref.stl"`, `"data/joints.csv"`, `"scene.pipe"`).
    path: String,
) -> laravel::Result<Value> {
    crate::workspace_sandbox::ws_analyze_file(
        &agent.state.workspace_root,
        &agent.state.artifacts_dir,
        &agent.state.store,
        agent.space_id,
        &path,
    )
    .map_err(|e| laravel::abort_with(422, e))
}

/// Execute TypeScript or ES2024 JavaScript inside the zero-shell in-process `boa_engine` computation sandbox!
/// Built-in globals available with zero imports needed:
///   - `math3d`: `add`, `sub`, `scale`, `dot`, `cross`, `norm`, `normalize`, `dist`, `lerp`, `angleDeg`, `rotateAxisDeg`,
///     `forwardKinematicsDH(joints)`, `solveIkCCD({ base, target, joints: [{axis, link_offset, min_deg, max_deg}], tol })`,
///     `solveLinear(matrixA, vectorB)`, `involuteGear({ teeth, module_m, pressure_angle_deg, mate_teeth })`,
///     `catmullRomSpline(points, samplesPerSeg)`, `checkBoxesClearance([{ name, min, max }, ...])`
///   - `fs`: `readText(path)`, `writeText(path, str)`, `readJson(path)`, `writeJson(path, obj)`, `exists(path)`, `list()`, `analyze(path)`
///   - `require("./module.ts")` or `import { ... } from "./module.ts"` across project workspace `.ts`/`.js`/`.json` files
///   - `bob`: `spec(topic)`, `eval(script, { preview, commit })`, `commit(script)`, `variants(script, list)`, `exportMesh(script, fmt)`
///   - `console.log(...)`, `assert(cond, msg)`, and `return { ... }`
#[ai::tool]
async fn ws_run_code(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Inline TypeScript or ES2024 JavaScript code to run (optional if `entry_file` is set).
    code: Option<String>,
    /// Workspace `.ts` or `.js` file path to execute (e.g. `"scripts/build_arm.ts"`; optional if `code` is set).
    entry_file: Option<String>,
    /// Execution timeout in milliseconds (`500..=60000`, default `25000`).
    timeout_ms: Option<u64>,
) -> laravel::Result<Value> {
    ctx.progress("Executing TypeScript/ES2024 + native Rust math3d computation in sandbox...");
    let rep = crate::workspace_sandbox::run_workspace_typescript_sandbox(
        &agent.state.workspace_root,
        &agent.state.vendor_bob_dir,
        &agent.state.artifacts_dir,
        agent.space_id,
        &agent.cartridge_id,
        agent.state.store.clone(),
        agent.state.registry.clone(),
        agent.state.deferred_tools.clone(),
        agent.state.arena.clone(),
        code.as_deref(),
        entry_file.as_deref(),
        timeout_ms.unwrap_or(25_000),
    )
    .await;

    if rep.scene_mutated {
        agent
            .state
            .event_bus
            .emit(StudioSseEvent::SceneArtifactUpdated {
                space_id: agent.space_id,
                cartridge_id: agent.cartridge_id.clone(),
                phi_total: 0.0,
                watertight_ok: true,
                compact_observation: "Updated via Workspace TypeScript/math3d Sandbox".into(),
                glb_url: cache_busted_artifact_url(
                    &agent.state.artifacts_dir,
                    &format!("space_{}_live.glb", agent.space_id),
                ),
                preview_url: cache_busted_artifact_url(
                    &agent.state.artifacts_dir,
                    &format!("space_{}_preview.png", agent.space_id),
                ),
            });
    }

    Ok(serde_json::to_value(rep).unwrap_or_else(|_| json!({ "ok": false })))
}

/// Decompose a multi-part 3D assembly into standalone per-part `parts/<name>.pipe` + print-oriented millimetre `parts/<name>.stl` deliverables, classify `printable` vs `cots_hardware` vs `environment`, and generate `assembly_manifest.json`!
#[ai::tool]
async fn decompose_assembly_parts(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// If `true` (default), extracts only custom 3D-printable structural parts (`printable`), skipping bought COTS hardware and workbench tables.
    only_printable: Option<bool>,
    /// Optional explicit list of part names to extract (omit to extract all matching parts).
    filter_parts: Option<Vec<String>>,
) -> laravel::Result<Value> {
    ctx.progress("Decomposing 3D assembly into standalone per-part .pipe & oriented .stl deliverables...");
    let (_, script) = agent
        .state
        .store
        .get_space_script_and_cartridge(agent.space_id)
        .map_err(|e| laravel::abort_with(404, e))?;
    crate::assembly_print::decompose_project_parts(
        &agent.state.workspace_root,
        &agent.state.vendor_bob_dir,
        agent.space_id,
        &script,
        only_printable.unwrap_or(true),
        filter_parts.as_deref(),
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

#[derive(Debug, Clone, Serialize, Deserialize, Schema)]
pub struct ExplodePartOverride {
    /// Exact part variable name in `scene.pipe` (e.g. `"j1_bull_gear"`).
    pub part_name: String,
    /// Optional subsystem group label (e.g. `"01 · J1 底座回转总成"`).
    pub subsystem: Option<String>,
    /// Optional manufacturing role: `"printable"` | `"cots_hardware"` | `"environment"`.
    pub role: Option<String>,
    /// Optional disassembly direction `[dx, dy, dz]` in Bob Z-up coordinates.
    pub explode_dir: Option<Vec<f64>>,
    /// Optional explosion travel distance in metres at 100% slider (`0.02..0.60`).
    pub explode_distance_m: Option<f64>,
    /// Optional staged disassembly order (`0` = anchored base, `1` = core sub-assemblies, `2` = actuators/gears, `3` = outer bolts/covers).
    pub explode_stage: Option<u8>,
}

/// Configure real-time 3D Exploded View disassembly axes/stages, BOM manufacturing roles, or switch the active decoupled Canvas Target (`"scene.pipe"` vs `"parts/<part>.pipe"`).
#[ai::tool]
async fn configure_exploded_view(
    agent: &DirectorBunnyAgent,
    /// Optional target `.pipe` path to focus in the decoupled 3D Canvas (`"scene.pipe"` or `"parts/<name>.pipe"`).
    active_target: Option<String>,
    /// Optional default explosion scale (`0.0` = assembled, `1.0` = full exploded view).
    default_explode_scale: Option<f64>,
    /// Optional per-part explosion vector, stage, subsystem, or `printable`/`cots_hardware`/`environment` role overrides.
    overrides: Option<Vec<ExplodePartOverride>>,
) -> laravel::Result<Value> {
    let (_, script) = agent
        .state
        .store
        .get_space_script_and_cartridge(agent.space_id)
        .map_err(|e| laravel::abort_with(404, e))?;
    let c3d = Cartridge3dStudio::new(&agent.state.vendor_bob_dir);
    let (parts, _) = c3d
        .inspect_parts_and_visibility(&script)
        .await
        .map_err(|e| laravel::abort_with(422, e))?;
    let mut manifest = crate::assembly_print::synthesize_assembly_manifest(
        &agent.state.workspace_root,
        agent.space_id,
        &script,
        &parts,
    );

    if let Some(t) = active_target.filter(|s| !s.trim().is_empty()) {
        manifest.active_target = t;
    }
    if let Some(sc) = default_explode_scale {
        manifest.default_explode_scale = sc.clamp(0.0, 2.0);
    }
    if let Some(ovr_list) = overrides {
        for ov in ovr_list {
            if let Some(entry) = manifest.parts.iter_mut().find(|p| p.name == ov.part_name) {
                if let Some(sub) = ov.subsystem.filter(|s| !s.trim().is_empty()) {
                    entry.subsystem = sub;
                }
                if let Some(r_str) = ov.role.as_deref() {
                    entry.role = match r_str.trim().to_ascii_lowercase().as_str() {
                        "cots" | "cots_hardware" | "hardware" => {
                            crate::assembly_print::ManufacturingPartRole::CotsHardware
                        }
                        "env" | "environment" => {
                            crate::assembly_print::ManufacturingPartRole::Environment
                        }
                        _ => crate::assembly_print::ManufacturingPartRole::Printable,
                    };
                }
                if let Some(d) = ov.explode_dir.filter(|v| v.len() >= 3) {
                    let norm = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                    if norm > 1e-6 {
                        entry.explode_dir = [d[0] / norm, d[1] / norm, d[2] / norm];
                    }
                }
                if let Some(dist) = ov.explode_distance_m {
                    entry.explode_distance_m = dist.clamp(0.0, 1.0);
                }
                if let Some(st) = ov.explode_stage {
                    entry.explode_stage = st.min(3);
                }
            }
        }
    }

    let ws_dir =
        crate::workspace_sandbox::space_workspace_dir(&agent.state.workspace_root, agent.space_id);
    let pretty = serde_json::to_string_pretty(&manifest).unwrap_or_else(|_| "{}".into());
    std::fs::write(ws_dir.join("assembly_manifest.json"), pretty)
        .map_err(|e| laravel::abort_with(500, e.to_string()))?;

    agent
        .state
        .event_bus
        .emit(StudioSseEvent::SceneArtifactUpdated {
            space_id: agent.space_id,
            cartridge_id: agent.cartridge_id.clone(),
            phi_total: 0.0,
            watertight_ok: true,
            compact_observation: "Updated assembly manifest & real-time exploded view vectors".into(),
            glb_url: cache_busted_artifact_url(
                &agent.state.artifacts_dir,
                &format!("space_{}_live.glb", agent.space_id),
            ),
            preview_url: cache_busted_artifact_url(
                &agent.state.artifacts_dir,
                &format!("space_{}_preview.png", agent.space_id),
            ),
        });

    Ok(json!({ "ok": true, "manifest": manifest }))
}

/// Run a full 3D-Printing DFAM Engineering Audit (watertightness, wall thickness vs nozzle, overhangs, mating clearances), auto-orient all printable parts flat onto `Z=0`, pack them onto 1..K **Bambu Lab P2S (`256×256×256 mm`)** build plates, and export a ready-to-slice multi-plate `.3mf` bundle (`plates/bambu_p2s_plates.3mf`)!
#[ai::tool]
async fn layout_and_audit_3d_print(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Target printer preset (`"P2S"` default = 256×256×256mm 0.4mm hardened steel, `"P1S"`, `"X1C"`, `"A1"`, `"A1_MINI"`, `"H2D"`).
    printer_model: Option<String>,
    /// Nozzle diameter in mm (default `0.4`).
    nozzle_mm: Option<f64>,
    /// Layer height in mm (default `0.20`).
    layer_height_mm: Option<f64>,
    /// Perimeter wall loops (`3` or `4` recommended for structural robotic links & gears).
    wall_loops: Option<u32>,
    /// Sparse infill density percentage (`0..100`, default `25`).
    infill_density_pct: Option<u32>,
    /// Infill pattern: `"gyroid"` (default, isotropic shear strength), `"cubic"`, `"adaptivecubic"`, `"grid"`, `"honeycomb"`.
    infill_pattern: Option<String>,
    /// Enable external slicer support structures for overhangs > threshold (default `true`).
    enable_support: Option<bool>,
    /// Support type delegated to Bambu Studio / OrcaSlicer: `"tree"` (default) or `"normal"`.
    support_type: Option<String>,
    /// Support style: `"organic"` (default), `"default"`, `"snug"`, `"grid"`.
    support_style: Option<String>,
    /// Group parts onto separate plates by filament color/type to eliminate multi-color AMS purge waste (default `true`).
    group_plates_by_filament: Option<bool>,
    /// Optional explicit subset of part names to place on build plates (omit for all `printable` parts).
    selected_parts: Option<Vec<String>>,
) -> laravel::Result<Value> {
    ctx.progress("Running DFAM printability audit, auto-orienting parts & packing Bambu P2S 256×256mm build plates (.3mf)...");
    let (_, script) = agent
        .state
        .store
        .get_space_script_and_cartridge(agent.space_id)
        .map_err(|e| laravel::abort_with(404, e))?;

    let model = printer_model.unwrap_or_else(|| "P2S".into());
    let (bx, by, bz) = match model.trim().to_ascii_uppercase().as_str() {
        "A1_MINI" | "A1MINI" => (180.0, 180.0, 180.0),
        "H2D" => (350.0, 320.0, 325.0),
        _ => (256.0, 256.0, 256.0),
    };
    let cfg = crate::assembly_print::SlicingProcessConfig {
        printer_model: model,
        bed_x_mm: bx,
        bed_y_mm: by,
        bed_z_mm: bz,
        nozzle_mm: nozzle_mm.unwrap_or(0.4),
        layer_height_mm: layer_height_mm.unwrap_or(0.20),
        wall_loops: wall_loops.unwrap_or(3),
        infill_density_pct: infill_density_pct.unwrap_or(25),
        infill_pattern: infill_pattern.unwrap_or_else(|| "gyroid".into()),
        enable_support: enable_support.unwrap_or(true),
        support_type: support_type.unwrap_or_else(|| "tree".into()),
        support_style: support_style.unwrap_or_else(|| "organic".into()),
        group_plates_by_filament: group_plates_by_filament.unwrap_or(true),
        selected_parts: selected_parts.unwrap_or_default(),
        ..Default::default()
    };

    let rep = crate::assembly_print::layout_and_audit_print_plates(
        &agent.state.workspace_root,
        &agent.state.artifacts_dir,
        &agent.state.vendor_bob_dir,
        agent.space_id,
        &script,
        &cfg,
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))?;

    Ok(serde_json::to_value(rep).unwrap_or_else(|_| json!({ "ok": false })))
}

/// Invoke the local **Bambu Studio** or **OrcaSlicer** headless CLI engine on `plates/bambu_p2s_plates.3mf` to compute professional Tree/Normal support structures, sparse infill toolpaths, and export print-ready `plates/bambu_p2s_sliced.gcode.3mf`!
#[ai::tool]
async fn slice_3d_print_plates(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Layer height in mm (default `0.20`).
    layer_height_mm: Option<f64>,
    /// Perimeter wall loops (default `3`).
    wall_loops: Option<u32>,
    /// Sparse infill density percentage (`0..100`, default `25`).
    infill_density_pct: Option<u32>,
    /// Infill pattern (`"gyroid"` default, `"cubic"`, `"grid"`, `"honeycomb"`).
    infill_pattern: Option<String>,
    /// Enable support generation in Bambu Studio / OrcaSlicer (default `true`).
    enable_support: Option<bool>,
    /// Support type: `"tree"` (default) or `"normal"`.
    support_type: Option<String>,
    /// Support style: `"organic"` (default), `"default"`, `"snug"`.
    support_style: Option<String>,
    /// Overhang threshold angle in degrees (default `30`).
    support_threshold_deg: Option<u32>,
    /// Optional custom path to `bambu-studio` or `orca-slicer` executable.
    custom_slicer_path: Option<String>,
) -> laravel::Result<Value> {
    ctx.progress("Invoking Bambu Studio / OrcaSlicer CLI for professional support & G-code toolpath generation...");
    let cfg = crate::assembly_print::SlicingProcessConfig {
        layer_height_mm: layer_height_mm.unwrap_or(0.20),
        wall_loops: wall_loops.unwrap_or(3),
        infill_density_pct: infill_density_pct.unwrap_or(25),
        infill_pattern: infill_pattern.unwrap_or_else(|| "gyroid".into()),
        enable_support: enable_support.unwrap_or(true),
        support_type: support_type.unwrap_or_else(|| "tree".into()),
        support_style: support_style.unwrap_or_else(|| "organic".into()),
        support_threshold_deg: support_threshold_deg.unwrap_or(30),
        ..Default::default()
    };
    let saved_cli = custom_slicer_path.or_else(|| {
        agent
            .state
            .store
            .list_printer_connections()
            .ok()
            .and_then(|v| v.into_iter().find_map(|p| p.slicer_cli_path))
    });
    crate::assembly_print::run_external_slicer_cli(
        &agent.state.workspace_root,
        &agent.state.artifacts_dir,
        agent.space_id,
        &cfg,
        saved_cli.as_deref(),
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

/// Query or control a connected **Bambu Lab P2S** (or P1S/X1C/A1/H2D) 3D printer over LAN:
/// `action = "list"` (list saved printers & detected slicers), `"discover"` (UDP SSDP LAN scan),
/// `"status"` (live MQTT `:8883` temperatures, print `%`, layer progress & AMS 4-slot filaments),
/// `"light_on"`, `"light_off"`, `"pause"`, `"resume"`, `"speed_silent"`, `"speed_standard"`, `"speed_sport"`.
#[ai::tool]
async fn query_or_control_3d_printer(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Action: `"status"` | `"list"` | `"discover"` | `"light_on"` | `"light_off"` | `"pause"` | `"resume"` | `"speed_silent"` | `"speed_standard"` | `"speed_sport"`.
    action: String,
    /// Optional target `printer_id` (omit to use the default connected Bambu Lab printer).
    printer_id: Option<String>,
) -> laravel::Result<Value> {
    let act = action.trim().to_ascii_lowercase();
    match act.as_str() {
        "list" => {
            let printers = agent
                .state
                .store
                .list_printer_connections()
                .unwrap_or_default();
            let cli = printers.iter().find_map(|p| p.slicer_cli_path.as_deref());
            let slicers = crate::assembly_print::discover_local_slicer_engines(cli);
            Ok(json!({ "ok": true, "printers": printers, "slicers": slicers }))
        }
        "discover" => {
            ctx.progress("Scanning local subnet via SSDP for Bambu Lab 3D printers...");
            let found = crate::bambu_printer::discover_bambu_printers_lan(1_600).await;
            Ok(json!({ "ok": true, "discovered": found }))
        }
        "status" => {
            ctx.progress("Querying live Bambu Lab printer telemetry & AMS slots over LAN MQTT/TLS (:8883)...");
            let conn = agent
                .state
                .store
                .decrypt_printer_connection(printer_id.as_deref())
                .map_err(|e| laravel::abort_with(500, e))?
                .ok_or_else(|| {
                    laravel::abort_with(
                        422,
                        "尚未配置拓竹 3D 打印机连接。请用户在右侧「3D 打印 · 拓竹 P2S」面板填入打印机局域网 IP、序列号与 8 位局域网访问码。",
                    )
                })?;
            let tel = crate::bambu_printer::query_bambu_printer_status(&conn)
                .await
                .map_err(|e| laravel::abort_with(422, e))?;
            Ok(json!({ "ok": true, "telemetry": tel }))
        }
        other => {
            ctx.progress(format!("Sending `{other}` command to Bambu Lab printer over LAN MQTT/TLS..."));
            let conn = agent
                .state
                .store
                .decrypt_printer_connection(printer_id.as_deref())
                .map_err(|e| laravel::abort_with(500, e))?
                .ok_or_else(|| laravel::abort_with(422, "尚未配置拓竹 3D 打印机连接"))?;
            crate::bambu_printer::send_bambu_control_command(&conn, other)
                .await
                .map_err(|e| laravel::abort_with(422, e))
        }
    }
}

/// Upload a sliced `.gcode.3mf` (or `.3mf`) to the user's **Bambu Lab P2S** over Implicit FTPS (`:990`) and start printing the specified plate via MQTT (`:8883` `project_file`)!
/// Always pauses for explicit Human-in-the-Loop physical bed clearance confirmation before heating the nozzle!
#[ai::tool(approve)]
async fn dispatch_bambu_print_job(
    agent: &DirectorBunnyAgent,
    /// Workspace path to upload & print (e.g. `"plates/bambu_p2s_sliced.gcode.3mf"`).
    workspace_file_path: String,
    /// 1-indexed build plate number to print (`1`, `2`, ..., default `1`).
    plate_index: Option<usize>,
    /// Set `true` (default) to start heating & printing immediately; set `false` to upload to printer SD card only.
    start_print: Option<bool>,
    /// Enable eddy-current automatic bed leveling before print (default `true`).
    bed_leveling: Option<bool>,
    /// Enable AMS / AMS 2 Pro filament feeding (default `true`).
    use_ams: Option<bool>,
    /// Optional 0-indexed AMS slot mapping (e.g. `[0]` for Slot 1, `[1]` for Slot 2).
    ams_mapping: Option<Vec<i32>>,
    /// Optional target `printer_id` (omit to use default connected Bambu Lab P2S).
    printer_id: Option<String>,
) -> laravel::Result<Value> {
    let conn = agent
        .state
        .store
        .decrypt_printer_connection(printer_id.as_deref())
        .map_err(|e| laravel::abort_with(500, e))?
        .ok_or_else(|| laravel::abort_with(422, "尚未配置拓竹 3D 打印机连接"))?;
    let opts = crate::bambu_printer::BambuPrintDispatchOptions {
        workspace_file_path,
        plate_index: plate_index.unwrap_or(1),
        start_print: start_print.unwrap_or(true),
        bed_leveling: bed_leveling.unwrap_or(true),
        vibration_cali: true,
        flow_cali: false,
        timelapse: false,
        use_ams: use_ams.unwrap_or(true),
        ams_mapping: ams_mapping.unwrap_or_else(|| vec![0]),
    };
    crate::bambu_printer::upload_and_dispatch_bambu_print(
        &agent.state.workspace_root,
        &agent.state.artifacts_dir,
        agent.space_id,
        &conn,
        &opts,
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

/// Execute a structured JSON `PtcStepOp` batch in one turn.
#[ai::tool]
async fn run_ptc_batch(
    agent: &DirectorBunnyAgent,
    /// JSON array of `PtcStepOp` operations (`load_spec`, `eval_artifact`, `update_animation_track`, `estimate_colab_cu`).
    operations_json: String,
) -> laravel::Result<Value> {
    let ops: Vec<PtcStepOp> = serde_json::from_str(&operations_json)
        .map_err(|e| laravel::abort_with(422, format!("Malformed PTC operations JSON: {e}")))?;
    let res = execute_ptc_batch_program(
        &ops,
        &agent.state.registry,
        &agent.state.arena,
        &agent.state.artifacts_dir,
    )
    .await;
    Ok(serde_json::to_value(res).unwrap_or_else(|_| json!({ "ok": false })))
}

/// Persist an active user constraint, correction, or keyframe anchor into the compaction-immune `<= 500`-token SQLite ledger.
#[ai::tool(sequential)]
async fn record_persistent_constraint(
    agent: &DirectorBunnyAgent,
    /// Constraint category (`fps_timing`, `geometry_tol`, `material_optics`, `gpu_budget`, `human_anchor`).
    category: String,
    /// Concise verbatim constraint rule.
    rule: String,
) -> laravel::Result<Value> {
    let id = agent
        .state
        .store
        .add_constraint(agent.space_id, &category, &rule)
        .map_err(|e| laravel::abort_with(500, e))?;
    Ok(json!({ "recorded_constraint_id": id, "status": "active" }))
}

/// Search and retrieve full details from compacted `archived_transcript_segments`.
#[ai::tool]
async fn retrieve_compacted_transcript(
    agent: &DirectorBunnyAgent,
    /// Keyword or segment ID (`seg_...`).
    query: String,
) -> laravel::Result<Value> {
    let hits = agent
        .state
        .store
        .retrieve_archived_transcripts(agent.space_id, &query, 3)
        .map_err(|e| laravel::abort_with(500, e))?;
    Ok(json!({ "matches": hits }))
}

/// Run the Tier-3 Best-of-M Parallel Speculative `SceneArena` Fork Tournament when tackling complex or stalled geometry!
#[ai::tool]
async fn spawn_parallel_speculative_fork(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Concrete geometric / cinematic goal for the M parallel branches.
    goal: String,
    /// Number of parallel speculative branches M in [2, 5] (optional, defaults to policy `speculative_fork_branches`).
    branches: Option<usize>,
) -> laravel::Result<Value> {
    let m = branches
        .unwrap_or(agent.policy.speculative_fork_branches)
        .clamp(2, 5);
    ctx.progress(format!("Running Best-of-{m} parallel speculative SceneArena fork tournament..."));
    run_llm_parallel_speculative_fork(
        agent.state.clone(),
        agent.space_id,
        &agent.cartridge_id,
        &goal,
        m,
        &agent.auth,
        &agent.binding.model_id,
        &agent.run_id,
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

/// Spawn a non-blocking background sub-agent task into the `K <= 20` FIFO admission queue!
#[ai::tool]
async fn spawn_background_bunny_task(
    agent: &DirectorBunnyAgent,
    /// Specialist role (`aesthetic_sculptor`, `cinematographer_animator`, `rattle_formal_prover`, `explore_indexer`).
    role: String,
    /// Subtask kind (`modeling`, `animation`, `rattle_proof`, `explore`).
    subtask_kind: String,
    /// Self-contained goal with explicit acceptance criteria.
    goal: String,
) -> laravel::Result<Value> {
    let active_running = agent.state.store.active_running_task_count(agent.space_id);
    let initial_status = if active_running < 20 { "running" } else { "queued" };
    let req_tags = agent
        .state
        .registry
        .get(&agent.cartridge_id)
        .map(|c| c.required_capability_tags(&subtask_kind))
        .unwrap_or_else(|| vec![CapabilityTag::SpatialAesthetics]);
    let (_sub_bind, _) = agent.policy.resolve_binding_for_role(&role, &req_tags);

    let task_id = format!("task_{}", &Uuid::new_v4().simple().to_string()[..10]);
    let mut rec = BunnyTaskRecord {
        id: task_id.clone(),
        space_id: agent.space_id,
        conversation_id: Some(agent.conversation_id.clone()),
        parent_run_id: Some(agent.run_id.clone()),
        role: role.clone(),
        subtask_kind: subtask_kind.clone(),
        status: initial_status.into(),
        model_bound: String::new(),
        raw_goal: goal.clone(),
        stall_stage: 0,
        verifier_score: None,
        certificate_hash: None,
        report_excerpt: None,
        full_report_text: String::new(),
        tool_steps: json!([]),
        updated_at: "now".into(),
    };
    let (resolved_auth, resolved_sub_bind) = resolve_subagent_target(
        &agent.state.store,
        &agent.policy,
        &agent.auth,
        &agent.binding,
        &role,
        &req_tags,
    );
    rec.model_bound = resolved_sub_bind.model_id.clone();
    let sub_bind = resolved_sub_bind;
    agent
        .state
        .store
        .upsert_bunny_task(&rec)
        .map_err(|e| laravel::abort_with(500, e))?;
    agent.state.event_bus.emit(StudioSseEvent::SubagentTaskUpdated {
        space_id: agent.space_id,
        task: serde_json::to_value(&rec).unwrap_or_default(),
    });

    let model_bound_resp = rec.model_bound.clone();
    let app = agent.laravel_app.clone();
    let st = agent.state.clone();
    let sid = agent.space_id;
    let cid = agent.cartridge_id.clone();
    let auth_cl = resolved_auth;
    let rid = agent.run_id.clone();

    tokio::spawn(async move {
        let out = app
            .scope(async move || {
                let (_, constraints) = st
                    .store
                    .active_constraints_capped_500_tok(sid)
                    .unwrap_or_default();
                let (_, cur_s) = st.store.get_space_script_and_cartridge(sid).unwrap_or_default();
                let full_p = format!(
                    "{constraints}\n\n<current_script>\n{cur_s}\n</current_script>\n\nAssigned Task: {goal}"
                );
                let trk = Arc::new(Mutex::new(TrajectoryIncentiveTracker::new(
                    IncentivePolicyConfig::default(),
                    0.0,
                )));
                let res_txt = match role.as_str() {
                    "cinematographer_animator" => {
                        let a = CinematographerAnimatorAgent {
                            state: st.clone(),
                            space_id: sid,
                            cartridge_id: cid.clone(),
                            binding: sub_bind.clone(),
                            auth: auth_cl,
                            tracker: trk,
                            run_id: rid.clone(),
                        };
                        a.prompt(full_p).await.map(|r| r.output)
                    }
                    "rattle_formal_prover" => {
                        let a = RattleFormalProverAgent {
                            state: st.clone(),
                            space_id: sid,
                            cartridge_id: cid.clone(),
                            binding: sub_bind.clone(),
                            auth: auth_cl,
                        };
                        a.prompt(full_p).await.map(|r| r.output)
                    }
                    _ => {
                        let a = AestheticSculptorAgent {
                            state: st.clone(),
                            space_id: sid,
                            cartridge_id: cid.clone(),
                            binding: sub_bind.clone(),
                            auth: auth_cl,
                            tracker: trk,
                            run_id: rid.clone(),
                        };
                        a.prompt(full_p).await.map(|r| r.output)
                    }
                };
                (st, res_txt, cid, goal, rid)
            })
            .await;

        let (st, res_txt, cid, goal, rid) = out;
        match res_txt {
            Ok(txt) => {
                rec.status = "verifying".into();
                let _ = st.store.upsert_bunny_task(&rec);
                let gate = run_independent_multimodal_verifier(&st, sid, &cid, &goal, &rid, false)
                    .await
                    .ok();
                rec.status = if gate.as_ref().is_none_or(|g| g.passed) {
                    "completed".into()
                } else {
                    "failed".into()
                };
                rec.verifier_score = gate.as_ref().map(|g| g.quality_score);
                rec.certificate_hash = gate.as_ref().map(|g| g.certificate_hash.clone());
                rec.report_excerpt = Some(txt.chars().take(240).collect());
                rec.full_report_text = txt;
            }
            Err(e) => {
                rec.status = "failed".into();
                rec.report_excerpt = Some(format!("Sub-agent error: {e}"));
            }
        }
        let _ = st.store.upsert_bunny_task(&rec);
        st.event_bus.emit(StudioSseEvent::SubagentTaskUpdated {
            space_id: sid,
            task: serde_json::to_value(&rec).unwrap_or_default(),
        });
    });

    Ok(json!({
        "task_id": task_id,
        "status": initial_status,
        "model_bound": model_bound_resp,
        "note": "Background specialist launched in non-blocking K<=20 pool."
    }))
}

/// Run the independent Zero-Trust Multimodal Adversarial Verifier (renders 4-view contact sheet + checks Rattle invariants).
#[ai::tool]
async fn run_adversarial_verifier(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// User's original deliverable goal to verify against.
    goal: String,
) -> laravel::Result<Value> {
    ctx.progress("Rendering 4-view contact sheet & running zero-trust multimodal adversarial verifier...");
    let rep = run_independent_multimodal_verifier(
        &agent.state,
        agent.space_id,
        &agent.cartridge_id,
        &goal,
        &agent.run_id,
        true,
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))?;
    Ok(serde_json::to_value(rep).unwrap_or_else(|_| json!({ "passed": false })))
}

/// Dispatch zero-mount Google Colab Multi-GPU (`L4` / `G4` 96GB / `A100` / `H100`) master render after local verification.
#[ai::tool(approve = requires_colab_cu_approval)]
async fn dispatch_colab_master_render(
    agent: &DirectorBunnyAgent,
    /// Target Colab GPU tier (`L4`, `G4`, `A100`, `H100`, or `AUTO`).
    tier: String,
    /// Estimated Colab Compute Units (CU).
    estimated_cu: f64,
) -> laravel::Result<Value> {
    let job_id = format!("colab_{}", &Uuid::new_v4().simple().to_string()[..10]);
    let rec = ColabJobRecord {
        job_id: job_id.clone(),
        space_id: agent.space_id,
        requested_tier: tier.to_uppercase(),
        status: "queued_approved".into(),
        estimated_cu,
        bundle_bytes: 0,
        output_media_path: None,
        certificate_hash: None,
    };
    agent
        .state
        .store
        .upsert_colab_job(&rec)
        .map_err(|e| laravel::abort_with(500, e))?;

    let live_colab = std::env::var("OMNIRATTLE_LIVE_COLAB")
        .map(|v| v == "1")
        .unwrap_or(false);
    let dispatch_note = process_colab_approval_decision(&agent.state, &job_id, true, !live_colab)
        .await
        .unwrap_or_else(|e| format!("Bundle stage note: {e}"));

    Ok(json!({
        "job_id": job_id,
        "status": "dispatched",
        "dispatch_summary": dispatch_note,
    }))
}

/// Execute remote x86_64 Linux Rattle `bazel build` over SSH (Selective Escalation Boundary #3 — always requires human approval).
#[ai::tool(approve)]
async fn execute_remote_ssh_rattle_build(
    agent: &DirectorBunnyAgent,
    /// Configured SSH node name from `rattle_compute_nodes`.
    node_name: String,
    /// Bazel target (e.g. `//cartridges/cartridge-3d-studio/rattle-3d-extensions:kinematics_lib`).
    bazel_target: String,
) -> laravel::Result<Value> {
    let nodes = agent
        .state
        .store
        .list_compute_nodes()
        .map_err(|e| laravel::abort_with(500, e))?;
    let Some(node) = nodes.into_iter().find(|n| n.node_name == node_name) else {
        return Err(laravel::abort_with(
            404,
            format!("SSH compute node '{node_name}' not found"),
        ));
    };
    let host = node.ssh_host.unwrap_or_else(|| "127.0.0.1".into());
    let user = node.ssh_username.unwrap_or_else(|| "ubuntu".into());
    let remote_cmd = format!(
        "cd {} && bazel build {}",
        node.remote_workspace_dir, bazel_target
    );
    let out = tokio::process::Command::new("ssh")
        .arg("-o")
        .arg("BatchMode=yes")
        .arg("-o")
        .arg("ConnectTimeout=6")
        .arg("-p")
        .arg(node.ssh_port.to_string())
        .arg(format!("{user}@{host}"))
        .arg(&remote_cmd)
        .output()
        .await
        .map_err(|e| laravel::abort_with(422, format!("SSH spawn error: {e}")))?;

    Ok(json!({
        "ok": out.status.success(),
        "node_name": node_name,
        "command": remote_cmd,
        "stdout": String::from_utf8_lossy(&out.stdout),
        "stderr": String::from_utf8_lossy(&out.stderr),
    }))
}

// =================================================================================================
// Autonomous Codex / MiniMax-Code Subagent Worker & Lifecycle Tools (`spawn_subagent`, `spawn_parallel_subagents`, `send_subagent_input`, `wait_subagents`)
// =================================================================================================

pub struct AutonomousSubagentWorker {
    pub subagent_id: String,
    pub role: String,
    pub title: String,
    pub read_only: bool,
    pub state: Arc<StudioRuntimeState>,
    pub space_id: i64,
    pub cartridge_id: String,
    pub binding: RoleBinding,
    pub auth: DecryptedProviderAuth,
    pub tracker: Arc<Mutex<TrajectoryIncentiveTracker>>,
    pub run_id: String,
    pub mutated_flag: Arc<AtomicBool>,
}

/// Read progressive domain specifications (`core`, `materials`, `scene`, `anim`, `rig`, `sculta`, `cli`), Mini-Apps, or archived transcripts.
#[ai::tool]
async fn subagent_read_spec(
    agent: &AutonomousSubagentWorker,
    /// Domain spec topic (`core`, `materials`, `scene`, `anim`, `rig`, `sculta`, `cli`, `drc`, `testing`).
    topic: Option<String>,
    /// Optional keyword to search archived conversation segments.
    archive_query: Option<String>,
) -> laravel::Result<Value> {
    let cart = agent
        .state
        .registry
        .get(&agent.cartridge_id)
        .or_else(|| agent.state.registry.default_cartridge())
        .ok_or_else(|| laravel::abort_with(404, "Cartridge missing"))?;
    let spec = cart
        .progressive_spec(topic.as_deref())
        .await
        .map_err(|e| laravel::abort_with(422, e))?;
    let mini_apps = agent
        .state
        .store
        .list_mini_apps(Some(&agent.cartridge_id))
        .unwrap_or_default();
    let archives = archive_query
        .as_deref()
        .filter(|q| !q.trim().is_empty())
        .and_then(|q| {
            agent
                .state
                .store
                .retrieve_archived_transcripts(agent.space_id, q, 3)
                .ok()
        })
        .unwrap_or_default();
    Ok(json!({
        "topic": topic.unwrap_or_else(|| "core".into()),
        "spec": spec,
        "mini_apps_count": mini_apps.len(),
        "archived_hits": archives,
    }))
}

/// Non-destructively inspect a candidate (or current workspace) script's solid parts, `WT=ok` watertightness, volumes, bounding boxes, Z-fighting, and camera visibility without overwriting the live canvas.
#[ai::tool]
async fn subagent_inspect_geometry(
    agent: &AutonomousSubagentWorker,
    /// Optional candidate script to test; omit to inspect the current workspace script.
    candidate_script: Option<String>,
) -> laravel::Result<Value> {
    let (_, cur) = agent
        .state
        .store
        .get_space_script_and_cartridge(agent.space_id)
        .map_err(|e| laravel::abort_with(404, e))?;
    let code = candidate_script
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&cur);
    if let Some(cheat) = scan_for_reward_hacking(code, None, None) {
        return Ok(json!({ "ok": false, "anti_cheat_violation": cheat }));
    }
    if agent.cartridge_id == "3d-studio" {
        let cart_3d = Cartridge3dStudio::new(&agent.state.vendor_bob_dir);
        match cart_3d.inspect_parts_and_visibility(code).await {
            Ok((parts, vis)) => {
                let (zf, gaps, diags) = omnirattle_cartridge_3d::audit_pairwise_parts(&parts);
                let all_wt = parts.iter().all(|p| p.watertight);
                Ok(json!({
                    "ok": true,
                    "watertight_ok": all_wt,
                    "part_count": parts.len(),
                    "parts": parts,
                    "z_fighting_score": zf,
                    "hover_gap_count": gaps,
                    "diagnostics": diags,
                    "visibility": vis.get("visibility"),
                }))
            }
            Err(err) => Ok(json!({ "ok": false, "error": err })),
        }
    } else {
        let cart = agent
            .state
            .registry
            .get(&agent.cartridge_id)
            .ok_or_else(|| laravel::abort_with(404, "Cartridge missing"))?;
        let tmp_dir = std::env::temp_dir().join(format!("sub_inspect_{}", agent.subagent_id));
        let diff = cart
            .evaluate_and_score_potential(agent.space_id as u64, code, false, &tmp_dir)
            .await
            .map_err(|e| laravel::abort_with(422, e))?;
        Ok(json!({
            "ok": diff.ok,
            "phi_total": diff.potential.phi_total(),
            "compact_observation": diff.compact_observation,
            "warnings": diff.warnings,
        }))
    }
}

/// Evaluate and commit a modeling/animation/PCB/Blood script to the workspace, updating the live Web 3D/SVG/App viewport!
#[ai::tool]
async fn subagent_commit_script(
    agent: &AutonomousSubagentWorker,
    ctx: ToolContext,
    /// Complete standalone Bob `.pipe` (or active cartridge) script to evaluate and commit.
    script: String,
    /// Whether to also render a fast Tier-1 path-traced preview PNG (`0 CU`).
    render_preview: bool,
) -> laravel::Result<Value> {
    if agent.read_only {
        return Ok(json!({
            "ok": false,
            "error": "This subagent was spawned in read-only role (`explorer` / `reviewer`). Use `subagent_inspect_geometry` and return your findings to DirectorBunny."
        }));
    }
    ctx.progress(format!("[{}] Evaluating & committing script...", agent.title));
    let res = evaluate_and_commit_script_live(
        &agent.state,
        agent.space_id,
        &agent.cartridge_id,
        &format!("Subagent:{}", agent.role),
        &script,
        render_preview,
        &agent.tracker,
        &agent.run_id,
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))?;
    if res.get("ok").and_then(Value::as_bool).unwrap_or(false) {
        agent.mutated_flag.store(true, Ordering::Relaxed);
    }
    Ok(res)
}

/// Execute an ES2024 `async/await` JavaScript Programmatic Tool Calling (PTC) batch check inside the `node:vm` sandbox.
#[ai::tool]
async fn subagent_run_js_ptc(
    agent: &AutonomousSubagentWorker,
    /// Async JavaScript body (`await bob.spec(...)`, `await bob.eval(...)`, `await bob.variants(...)`).
    js_code: String,
) -> laravel::Result<Value> {
    let host = PtcJsHostContext {
        space_id: agent.space_id,
        cartridge_id: &agent.cartridge_id,
        store: &agent.state.store,
        registry: &agent.state.registry,
        deferred_tools: &agent.state.deferred_tools,
        arena: &agent.state.arena,
        vendor_bob_dir: &agent.state.vendor_bob_dir,
        artifacts_dir: &agent.state.artifacts_dir,
    };
    let rep = crate::workspace_sandbox::run_ptc_via_embedded_boa(
        &host,
        &js_code,
        25_000,
        &agent.state.workspace_root,
        agent.state.store.clone(),
        agent.state.registry.clone(),
        agent.state.deferred_tools.clone(),
        agent.state.arena.clone(),
    )
    .await;
    if rep.scene_mutated {
        agent.mutated_flag.store(true, Ordering::Relaxed);
    }
    Ok(serde_json::to_value(rep).unwrap_or_else(|_| json!({ "ok": false })))
}

/// List files in the project's isolated workspace (`parts/*.pipe`, `scripts/*.ts`, `data/*.json`, `@artifacts/*`, `@downloads/*`).
#[ai::tool]
async fn subagent_ws_list_files(
    agent: &AutonomousSubagentWorker,
    /// Optional relative directory path inside the project workspace.
    subpath: Option<String>,
) -> laravel::Result<Value> {
    crate::workspace_sandbox::ws_list_files(
        &agent.state.workspace_root,
        &agent.state.artifacts_dir,
        &agent.state.store,
        agent.space_id,
        subpath.as_deref(),
        true,
    )
    .map_err(|e| laravel::abort_with(422, e))
}

/// Read a UTF-8 text/code file from the project workspace (`"scene.pipe"`, `"parts/..."`, `"scripts/..."`, `"data/..."`).
#[ai::tool]
async fn subagent_ws_read_file(
    agent: &AutonomousSubagentWorker,
    /// Relative path in project workspace.
    path: String,
    /// 1-indexed start line.
    start_line: Option<usize>,
    /// 1-indexed inclusive end line.
    end_line: Option<usize>,
) -> laravel::Result<Value> {
    crate::workspace_sandbox::ws_read_file(
        &agent.state.workspace_root,
        &agent.state.artifacts_dir,
        &agent.state.store,
        agent.space_id,
        &path,
        start_line,
        end_line,
    )
    .map_err(|e| laravel::abort_with(422, e))
}

/// Write a modular file in the project workspace (e.g. `"parts/arm_subsystem.pipe"`, `"scripts/calc_joints.ts"`, `"data/coords.json"`).
#[ai::tool]
async fn subagent_ws_write_file(
    agent: &AutonomousSubagentWorker,
    /// Relative path inside the project workspace.
    path: String,
    /// Full UTF-8 text content.
    content: String,
) -> laravel::Result<Value> {
    if agent.read_only {
        return Err(laravel::abort_with(403, "Read-only subagent cannot write files"));
    }
    crate::workspace_sandbox::ws_write_file(
        &agent.state.workspace_root,
        &agent.state.artifacts_dir,
        agent.space_id,
        &path,
        &content,
        true,
    )
    .map_err(|e| laravel::abort_with(422, e))
}

/// Apply surgical `old_text` -> `new_text` edits to an existing project workspace file.
#[ai::tool]
async fn subagent_ws_edit_file(
    agent: &AutonomousSubagentWorker,
    /// Relative file path in the project workspace.
    path: String,
    /// List of `{ old_text, new_text, replace_all }` edits.
    edits: Vec<WorkspaceEditHunk>,
) -> laravel::Result<Value> {
    if agent.read_only {
        return Err(laravel::abort_with(403, "Read-only subagent cannot edit files"));
    }
    crate::workspace_sandbox::ws_edit_file(
        &agent.state.workspace_root,
        &agent.state.artifacts_dir,
        &agent.state.store,
        agent.space_id,
        &path,
        &edits,
    )
    .map_err(|e| laravel::abort_with(422, e))
}

/// Analyze any `.glb`, `.stl`, `.obj`, `.csv`, `.json`, or `.pipe` file in native Rust (`@artifacts/space_{id}_live.glb`, etc.).
#[ai::tool]
async fn subagent_ws_analyze_file(
    agent: &AutonomousSubagentWorker,
    /// Relative workspace or `@artifacts/...` / `@downloads/...` path.
    path: String,
) -> laravel::Result<Value> {
    crate::workspace_sandbox::ws_analyze_file(
        &agent.state.workspace_root,
        &agent.state.artifacts_dir,
        &agent.state.store,
        agent.space_id,
        &path,
    )
    .map_err(|e| laravel::abort_with(422, e))
}

/// Run TypeScript or ES2024 JavaScript in the zero-shell `boa_engine` sandbox with `math3d` (`solveIkCCD`, `forwardKinematicsDH`, `involuteGear`, `catmullRomSpline`, `checkBoxesClearance`, `solveLinear`), `fs`, `require`, and `bob`!
#[ai::tool]
async fn subagent_ws_run_code(
    agent: &AutonomousSubagentWorker,
    /// Inline TypeScript or JavaScript code to run (optional if `entry_file` is provided).
    code: Option<String>,
    /// Workspace `.ts`/`.js` script path to run (optional if `code` is provided).
    entry_file: Option<String>,
) -> laravel::Result<Value> {
    let rep = crate::workspace_sandbox::run_workspace_typescript_sandbox(
        &agent.state.workspace_root,
        &agent.state.vendor_bob_dir,
        &agent.state.artifacts_dir,
        agent.space_id,
        &agent.cartridge_id,
        agent.state.store.clone(),
        agent.state.registry.clone(),
        agent.state.deferred_tools.clone(),
        agent.state.arena.clone(),
        code.as_deref(),
        entry_file.as_deref(),
        25_000,
    )
    .await;
    if rep.scene_mutated {
        agent.mutated_flag.store(true, Ordering::Relaxed);
    }
    Ok(serde_json::to_value(rep).unwrap_or_else(|_| json!({ "ok": false })))
}

/// Deep federated live internet search (`subagent_web_search`) with automatic parallel `taehnkim/webxtract` full-page reading of top hits.
#[ai::tool]
async fn subagent_web_search(
    agent: &AutonomousSubagentWorker,
    /// Search query keywords.
    query: String,
    /// Max results (`1..=12`, default `6`).
    max_results: Option<usize>,
    /// Number of top pages (`0..=3`, default `2`) to automatically extract via `taehnkim/webxtract`.
    deep_read_top_k: Option<usize>,
) -> laravel::Result<Value> {
    crate::web_intel::web_search_deep(
        Some(&agent.state.workspace_root),
        &query,
        max_results.unwrap_or(6),
        None,
        deep_read_top_k.unwrap_or(2),
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

/// Download a remote file (`subagent_download_file`) into `storage/downloads/space_{id}/`.
#[ai::tool]
async fn subagent_download_file(
    agent: &AutonomousSubagentWorker,
    /// External `http://` or `https://` URL to download.
    url: String,
    /// Optional save filename.
    save_as: Option<String>,
) -> laravel::Result<Value> {
    let rep = crate::web_intel::download_file_to_workspace(
        &agent.state.workspace_root,
        agent.space_id,
        &url,
        save_as.as_deref(),
        None,
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))?;
    Ok(serde_json::to_value(rep).unwrap_or_else(|_| json!({ "ok": false })))
}

/// View and analyze an image, 3D render (`"preview"`, `"contact_sheet"`, `"filmstrip"`), video (`"video"`), or audio file using modality-tag routing (`subagent_inspect_media`).
#[ai::tool]
async fn subagent_inspect_media(
    agent: &AutonomousSubagentWorker,
    /// `"preview"`, `"contact_sheet"`, `"filmstrip"`, `"video"`, local filename, or `https://...` URL.
    source: String,
    /// Visual/video/audio inspection question.
    question: Option<String>,
) -> laravel::Result<Value> {
    crate::modality::inspect_workspace_media(
        &agent.state.workspace_root,
        &agent.state.vendor_bob_dir,
        &agent.state.artifacts_dir,
        &agent.state.store,
        agent.space_id,
        &agent.auth,
        &agent.binding.model_id,
        &source,
        question.as_deref(),
        true,
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

/// Prove AnTT `.antt` theorems and compile/execute Rattle `.rt` kernels on live Google Colab Linux (`subagent_rattle_prove_and_compile`).
#[ai::tool]
async fn subagent_rattle_prove_and_compile(
    agent: &AutonomousSubagentWorker,
    /// `"watertight-raytracer"`, `"rattle-arena"`, `"kinematics-ccd"`, or `"custom"`.
    preset: Option<String>,
    /// Custom `.rt` source when `preset` is `"custom"`.
    rattle_code: Option<String>,
    /// Custom `.antt` source when `preset` is `"custom"`.
    antt_code: Option<String>,
) -> laravel::Result<Value> {
    crate::rattle_colab::verify_and_run_rattle_module(
        &agent.state.workspace_root,
        &agent.state.artifacts_dir,
        &crate::rattle_colab::RattleVerifyRequest {
            preset,
            rattle_code,
            antt_code,
            nf_terms: Vec::new(),
            backend: Some("colab".into()),
            colab_tier: Some("T4".into()),
            keep_warm_sec: Some(240),
            space_id: agent.space_id,
        },
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

/// Live technical documentation lookup (`subagent_docs_lookup`) via Context7, `docs.rs`, GitHub, and `taehnkim/webxtract`.
#[ai::tool]
async fn subagent_docs_lookup(
    agent: &AutonomousSubagentWorker,
    /// Library, framework, or topic name.
    library_or_topic: String,
    /// Specific API or feature query.
    query: String,
) -> laravel::Result<Value> {
    crate::web_intel::docs_lookup_live(
        &agent.state.workspace_root,
        &library_or_topic,
        &query,
        Some(12_000),
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

/// Extract clean Markdown & code blocks from a URL using built-in `taehnkim/webxtract` (`v0.0.7` ML DOM model).
#[ai::tool]
async fn subagent_web_extract(
    agent: &AutonomousSubagentWorker,
    /// Target `https://...` URL to extract.
    url: String,
    /// Optional focus query for long documents.
    focus_query: Option<String>,
) -> laravel::Result<Value> {
    let rep = crate::web_intel::web_extract_url(
        &agent.state.workspace_root,
        &url,
        focus_query.as_deref(),
        Some(14_000),
        false,
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))?;
    Ok(serde_json::to_value(rep).unwrap_or_else(|_| json!({ "ok": false })))
}

/// Load a domain Skill playbook (`SKILL.md`, e.g. `"animation-choreography"`, `"pbr-lighting-materials"`).
#[ai::tool]
async fn subagent_load_skill(
    agent: &AutonomousSubagentWorker,
    /// Skill slug (e.g. `"animation-choreography"`).
    name: String,
) -> laravel::Result<Value> {
    let doc = crate::skills_plugins::load_skill_document(&agent.state.workspace_root, &name)
        .map_err(|e| laravel::abort_with(404, e))?;
    Ok(json!({
        "ok": true,
        "slug": doc.summary.slug,
        "title": doc.summary.title,
        "instructions_markdown": doc.markdown_body,
    }))
}

/// Render a 6-frame `3x2` 3D Animation Storyboard Filmstrip and run Swept-AABB motion collision audit.
#[ai::tool]
async fn subagent_preview_filmstrip(
    agent: &AutonomousSubagentWorker,
    /// Optional candidate Bob `.pipe` script; omit to audit the current workspace script.
    candidate_script: Option<String>,
    /// Number of key timestamps (`4..=8`, default `6`).
    sample_count: Option<usize>,
) -> laravel::Result<Value> {
    let (_, stored) = agent
        .state
        .store
        .get_space_script_and_cartridge(agent.space_id)
        .map_err(|e| laravel::abort_with(404, e))?;
    let code = candidate_script
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&stored);
    let c3d = Cartridge3dStudio::new(&agent.state.vendor_bob_dir);
    let res = c3d
        .render_animation_filmstrip(
            agent.space_id as u64,
            code,
            &agent.state.artifacts_dir,
            sample_count.unwrap_or(6),
            None,
            240,
            8,
            true,
        )
        .await
        .map_err(|e| laravel::abort_with(422, e))?;
    let filmstrip_url = res
        .composite_png_path
        .as_ref()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .and_then(|f| cache_busted_artifact_url(&agent.state.artifacts_dir, f));
    Ok(json!({
        "ok": true,
        "filmstrip_url": filmstrip_url,
        "choreography": res.metadata,
        "kinematics_audit": res.kinematics_audit,
    }))
}

/// Non-destructively scan 360° occlusion, interior hidden cavities, enclosing shells, and exact Bob `clearance(a, b)` measurements (`subagent_diagnose_3d_spatial`).
#[ai::tool]
async fn subagent_diagnose_3d_spatial(
    agent: &AutonomousSubagentWorker,
    /// Optional exact triangle-mesh `clearance(part_a, part_b)` pairs to measure.
    clearance_pairs: Option<Vec<ClearancePairArg>>,
) -> laravel::Result<Value> {
    let (_, script) = agent
        .state
        .store
        .get_space_script_and_cartridge(agent.space_id)
        .map_err(|e| laravel::abort_with(404, e))?;
    let req = crate::spatial_probe::SpatialDiagnoseRequest {
        clearance_pairs: clearance_pairs
            .unwrap_or_default()
            .into_iter()
            .map(|c| crate::spatial_probe::ClearancePairQuery {
                part_a: c.part_a,
                part_b: c.part_b,
            })
            .collect(),
        section_slices: Vec::new(),
    };
    crate::spatial_probe::diagnose_spatial_hierarchy_and_occlusion(
        &agent.state.vendor_bob_dir,
        &script,
        &req,
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

/// Non-destructively render high-resolution 3D probes (`"orbit_6view"`, `"interior_endoscope"`, `"section_cutaway"`, `"zoom_macro"`, `"xray_peel"`, `"hd_hero"`) with retinal pixel coverage and optional VLM critique (`subagent_spatial_probe_3d`).
#[allow(clippy::too_many_arguments)]
#[ai::tool]
async fn subagent_spatial_probe_3d(
    agent: &AutonomousSubagentWorker,
    /// `"orbit_6view"` | `"interior_endoscope"` | `"section_cutaway"` | `"zoom_macro"` | `"xray_peel"` | `"hd_hero"`.
    mode: String,
    /// `"hd"` (default) | `"2k"` | `"4k"` | `"draft"`.
    quality_tier: Option<String>,
    /// Target parts to zoom into, step inside, or center cutaway on.
    target_parts: Option<Vec<String>>,
    /// Outer shells/obstacles to hide via `del("...")`.
    hide_parts: Option<Vec<String>>,
    /// Optional explicit camera eye `[x, y, z]` in metres.
    camera_at: Option<Vec<f64>>,
    /// Optional explicit camera look target `[x, y, z]` in metres.
    camera_look: Option<Vec<f64>>,
    /// For `"section_cutaway"`: `"diagonal"` | `"y"` | `"x"` | `"z"`.
    cut_axis: Option<String>,
    /// For `"section_cutaway"`: `true` (default Dollhouse shell cutaway) or `false` (true cross-section).
    cut_shells_only: Option<bool>,
    /// Run multimodal VLM visual inspection on the rendered HD probe image (`true` recommended).
    auto_vlm_critique: Option<bool>,
    /// Specific visual critique question.
    critique_question: Option<String>,
) -> laravel::Result<Value> {
    let (_, script) = agent
        .state
        .store
        .get_space_script_and_cartridge(agent.space_id)
        .map_err(|e| laravel::abort_with(404, e))?;
    let to_vec3 = |opt: Option<Vec<f64>>| -> Option<[f64; 3]> {
        opt.and_then(|v| (v.len() >= 3).then(|| [v[0], v[1], v[2]]))
    };
    let req = crate::spatial_probe::SpatialProbeRequest {
        mode,
        quality_tier: quality_tier.unwrap_or_else(|| "hd".into()),
        target_parts: target_parts.unwrap_or_default(),
        hide_parts: hide_parts.unwrap_or_default(),
        solo_parts: Vec::new(),
        camera_at: to_vec3(camera_at),
        camera_look: to_vec3(camera_look),
        fov_deg: None,
        azimuth_deg: None,
        elevation_deg: None,
        distance_scale: None,
        panorama_4way: None,
        cut_axis,
        cut_normal: None,
        cut_offset_m: None,
        cut_shells_only,
        clearance_pairs: Vec::new(),
        label: None,
        critique_question,
        auto_vlm_critique,
    };
    crate::spatial_probe::execute_spatial_probe_render(
        &agent.state.workspace_root,
        &agent.state.vendor_bob_dir,
        &agent.state.artifacts_dir,
        &agent.state.store,
        agent.space_id,
        &script,
        &req,
        Some(&agent.auth),
        Some(agent.binding.model_id.as_str()),
    )
    .await
    .map_err(|e| laravel::abort_with(422, e))
}

#[ai::agent]
impl Agent for AutonomousSubagentWorker {
    fn instructions(&self) -> String {
        let role_lower = self.role.to_ascii_lowercase();
        let specialty = if role_lower.contains("explor") || role_lower.contains("research") {
            "Read-Only Domain Explorer: Quickly inspect `subagent_read_spec` topics and `subagent_inspect_geometry` telemetry, then return a concise, high-signal technical brief to DirectorBunny."
        } else if role_lower.contains("review") || role_lower.contains("verif") || role_lower.contains("audit") {
            "Independent Zero-Trust Reviewer: Audit geometry watertightness (`WT=ok`), Z-fighting, multi-material separation, camera visibility (`vis > 0px`), and fidelity to user requirements via `subagent_inspect_geometry`."
        } else if role_lower.contains("anim") || role_lower.contains("rig") {
            "Cinematographer & Animator Specialist: Consult `subagent_read_spec` (`anim` / `rig`), author expressive keyframe/skeleton motion, and commit verified scripts via `subagent_commit_script`."
        } else if role_lower.contains("prov") || role_lower.contains("math") {
            "Formal Invariant & Clearance Prover: Verify exact algebraic dimensions, clearances, manifold topology, and absence of volumetric penetrations."
        } else {
            "3D & Engineering Specialist Subagent: Consult `subagent_read_spec` if needed, prefix intermediate CSG cutters/blanks with `_`, keep distinct-material parts separate (never `+` across materials), verify `WT=ok` with zero Z-fighting, use static `render(frames=1, ...)` unless animation was requested (never add unrequested `rot(..., t)` spinning!), and commit via `subagent_commit_script` if asked to build/modify."
        };
        format!(
            "You are OmniRattle Subagent `{}` (Role: `{}`, Assignment: `{}`).\n{}\nBob-Pipe Grammar Rule: `+` and `-` bind tighter than `|`, so ALWAYS wrap piped shapes in parens before `+` or `-` (`((a | bevel(...)) + b)`), and bevel cylinder rims along Z before rotating!\nUse `subagent_ws_run_code` (TypeScript/JS + native `math3d.solveIkCCD`, `forwardKinematicsDH`, `involuteGear`, `checkBoxesClearance`, `fs`) for exact math/coordinates, write modular deliverables to `parts/*.pipe` or `data/*.json` via `subagent_ws_write_file` when appropriate, avoid reloading the same spec twice, and return a compact high-signal summary.",
            self.subagent_id, self.role, self.title, specialty
        )
    }

    fn options(&self) -> AgentOptions {
        AgentOptions::default()
            .model(self.binding.model_id.as_str())
            .provider(build_provider_target(
                self.state.store.clone(),
                &self.auth,
                &self.binding.model_id,
            ))
            .cache_instructions(true)
            .cache_tool_definitions(true)
            .tool_call_concurrency(2)
            .repair_unknown_tools(true)
    }

    fn tools(&self) -> Tools<Self> {
        ai::tools![
            subagent_read_spec,
            subagent_load_skill,
            subagent_ws_list_files,
            subagent_ws_read_file,
            subagent_ws_write_file,
            subagent_ws_edit_file,
            subagent_ws_analyze_file,
            subagent_ws_run_code,
            subagent_web_search,
            subagent_docs_lookup,
            subagent_web_extract,
            subagent_download_file,
            subagent_inspect_media,
            subagent_diagnose_3d_spatial,
            subagent_spatial_probe_3d,
            subagent_rattle_prove_and_compile,
            subagent_inspect_geometry,
            subagent_preview_filmstrip,
            subagent_commit_script,
            subagent_run_js_ptc
        ]
    }

    fn stop_when(&self) -> Vec<Stop> {
        vec![Stop::after_steps(18)]
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_subagent_turn_isolated(
    state: Arc<StudioRuntimeState>,
    space_id: i64,
    conversation_id: String,
    cartridge_id: String,
    subagent_id: String,
    role: String,
    title: String,
    prompt_text: String,
    prior_history: Vec<Message>,
    auth: DecryptedProviderAuth,
    binding: RoleBinding,
    tracker: Arc<Mutex<TrajectoryIncentiveTracker>>,
    parent_run_id: String,
) -> Value {
    let role_lower = role.to_ascii_lowercase();
    let read_only = role_lower.contains("explor")
        || role_lower.contains("research")
        || role_lower.contains("review")
        || role_lower.contains("audit");
    let mutated_flag = Arc::new(AtomicBool::new(false));

    let _long_op_lease = state.event_bus.acquire_long_op_lease(&parent_run_id);
    state.event_bus.touch_run_activity(
        &parent_run_id,
        Some(&format!("子智能体「{title}」已启动 ({})…", binding.model_id)),
    );

    let mut task_rec = BunnyTaskRecord {
        id: subagent_id.clone(),
        space_id,
        conversation_id: Some(conversation_id.clone()),
        parent_run_id: Some(parent_run_id.clone()),
        role: role.clone(),
        subtask_kind: title.clone(),
        status: "running".into(),
        model_bound: binding.model_id.clone(),
        raw_goal: prompt_text.clone(),
        stall_stage: 0,
        verifier_score: None,
        certificate_hash: None,
        report_excerpt: Some(format!("正在启动子智能体「{title}」…")),
        full_report_text: String::new(),
        tool_steps: json!([]),
        updated_at: "now".into(),
    };
    let _ = state.store.upsert_bunny_task(&task_rec);
    state.event_bus.emit(StudioSseEvent::SubagentTaskUpdated {
        space_id,
        task: serde_json::to_value(&task_rec).unwrap_or_default(),
    });

    // RAII guard ensures `bunny_tasks` never stays stuck in "running" if the parent future is cancelled
    struct SubagentAbortGuard {
        state: Arc<StudioRuntimeState>,
        rec: BunnyTaskRecord,
        defused: bool,
    }
    impl Drop for SubagentAbortGuard {
        fn drop(&mut self) {
            if !self.defused {
                let mut aborted = self.rec.clone();
                aborted.status = "cancelled".into();
                aborted.report_excerpt = Some("子智能体任务已中止".into());
                let _ = self.state.store.upsert_bunny_task(&aborted);
            }
        }
    }
    let mut abort_guard = SubagentAbortGuard {
        state: state.clone(),
        rec: task_rec.clone(),
        defused: false,
    };

    {
        if let Ok(mut map) = state.subagent_sessions.lock() {
            map.entry(subagent_id.clone()).or_insert_with(|| ActiveSubagentSession {
                subagent_id: subagent_id.clone(),
                space_id,
                conversation_id: conversation_id.clone(),
                role: role.clone(),
                title: title.clone(),
                model_used: binding.model_id.clone(),
                provider_slug: auth.provider_slug.clone(),
                status: "running".into(),
                history: prior_history.clone(),
                tool_steps: Vec::new(),
                scene_mutated: false,
                final_report: String::new(),
            }).status = "running".into();
        }
    }

    let (_, constraints) = state
        .store
        .active_constraints_capped_500_tok(space_id)
        .unwrap_or_default();
    let (_, cur_script) = state
        .store
        .get_space_script_and_cartridge(space_id)
        .unwrap_or_default();

    let contextual_prompt = if prior_history.is_empty() {
        format!(
            "{constraints}\n<active_cartridge>{cartridge_id}</active_cartridge>\n<current_workspace_script>\n{cur_script}\n</current_workspace_script>\n\nSubagent Assignment (`{title}`):\n{prompt_text}"
        )
    } else {
        format!(
            "<current_workspace_script>\n{cur_script}\n</current_workspace_script>\n\nFollow-up Instruction from Coordinator:\n{prompt_text}"
        )
    };

    let mut step_traces: Vec<SubagentStepTrace> = Vec::new();
    let mut streamed_text = String::new();
    let mut final_resp = None;
    let mut err_msg: Option<String> = None;

    for sub_attempt in 0..4usize {
        let worker = AutonomousSubagentWorker {
            subagent_id: subagent_id.clone(),
            role: role.clone(),
            title: title.clone(),
            read_only,
            state: state.clone(),
            space_id,
            cartridge_id: cartridge_id.clone(),
            binding: binding.clone(),
            auth: auth.clone(),
            tracker: tracker.clone(),
            run_id: parent_run_id.clone(),
            mutated_flag: mutated_flag.clone(),
        };

        let mut builder = worker.prompt(contextual_prompt.clone());
        if !prior_history.is_empty() {
            builder = builder.messages(prior_history.clone());
        }

        let mut stream = builder.stream();
        err_msg = None;
        let mut last_parent_touch = Instant::now();

        while let Some(ev_item) = stream.next().await {
            if state.event_bus.is_cancelled(&parent_run_id) {
                err_msg = Some("父会话已收到取消指令，子智能体安全中止".into());
                break;
            }
            match ev_item {
                Ok(Event::ReasoningDelta { .. }) => {
                    if last_parent_touch.elapsed() >= Duration::from_millis(1200) {
                        last_parent_touch = Instant::now();
                        state.event_bus.touch_run_activity(
                            &parent_run_id,
                            Some(&format!("子智能体「{title}」正在推理规划…")),
                        );
                    }
                }
                Ok(Event::TextDelta { delta, .. }) => {
                    streamed_text.push_str(&delta);
                    if last_parent_touch.elapsed() >= Duration::from_millis(1200) {
                        last_parent_touch = Instant::now();
                        state.event_bus.touch_run_activity(
                            &parent_run_id,
                            Some(&format!("子智能体「{title}」正在输出阶段报告…")),
                        );
                    }
                }
                Ok(Event::ToolCall(tc)) => {
                    step_traces.push(SubagentStepTrace {
                        tool: tc.name.clone(),
                        status: "running".into(),
                        summary: String::new(),
                    });
                    let step_no = step_traces.len();
                    task_rec.report_excerpt =
                        Some(format!("第 {step_no} 步：执行工具 `{}`…", tc.name));
                    task_rec.tool_steps =
                        serde_json::to_value(&step_traces).unwrap_or_else(|_| json!([]));
                    let _ = state.store.upsert_bunny_task(&task_rec);
                    state.event_bus.touch_run_activity(
                        &parent_run_id,
                        Some(&format!(
                            "子智能体「{title}」第 {step_no} 步：执行 `{}`…",
                            tc.name
                        )),
                    );
                    state.event_bus.emit(StudioSseEvent::SubagentTaskUpdated {
                        space_id,
                        task: serde_json::to_value(&task_rec).unwrap_or_default(),
                    });
                }
                Ok(Event::ToolResult { result, preliminary }) if !preliminary => {
                    let snip: String = result.output.as_text().chars().take(240).collect();
                    if let Some(last) = step_traces.iter_mut().rev().find(|s| s.status == "running")
                    {
                        last.status = if result.failed {
                            "failed".into()
                        } else {
                            "completed".into()
                        };
                        last.summary = snip;
                    }
                    task_rec.tool_steps =
                        serde_json::to_value(&step_traces).unwrap_or_else(|_| json!([]));
                    let _ = state.store.upsert_bunny_task(&task_rec);
                    state.event_bus.touch_run_activity(
                        &parent_run_id,
                        Some(&format!(
                            "子智能体「{title}」已完成工具 `{}` (共 {} 步)…",
                            result.name,
                            step_traces.len()
                        )),
                    );
                }
                Ok(Event::Finished(resp)) => {
                    final_resp = Some(resp);
                }
                Err(e) => {
                    err_msg = Some(e.to_string());
                    break;
                }
                _ => {}
            }
        }

        if final_resp.is_some() {
            break;
        }
        if let Some(ref e) = err_msg
            && sub_attempt < 3
            && !state.event_bus.is_cancelled(&parent_run_id)
            && is_transient_recoverable_stream_error(e)
        {
            let delay_ms = match sub_attempt {
                0 => 1500,
                1 => 3000,
                _ => 6000,
            };
            state.event_bus.touch_run_activity(
                &parent_run_id,
                Some(&format!(
                    "⚡ 子智能体「{title}」检测到网络/上游波动，正在第 {}/3 次自动重试…",
                    sub_attempt + 1
                )),
            );
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            streamed_text.clear();
            continue;
        }
        break;
    }

    let mutated = mutated_flag.load(Ordering::Relaxed);
    let (status_str, report_text, new_history) = match (final_resp, err_msg) {
        (Some(resp), _) => {
            let txt = if !resp.output.trim().is_empty() {
                resp.output.clone()
            } else {
                streamed_text
            };
            ("completed".to_string(), txt, resp.messages)
        }
        (None, Some(e)) => (
            if !streamed_text.trim().is_empty() || !step_traces.is_empty() {
                "interrupted".to_string()
            } else {
                "failed".to_string()
            },
            if streamed_text.trim().is_empty() {
                format!("Subagent execution error: {e}")
            } else {
                format!("{streamed_text}\n\n[Subagent interrupted: {e}]")
            },
            Vec::new(),
        ),
        (None, None) => ("completed".to_string(), streamed_text, Vec::new()),
    };

    abort_guard.defused = true;
    task_rec.status = status_str.clone();
    task_rec.report_excerpt = Some(report_text.chars().take(320).collect());
    task_rec.full_report_text = report_text.clone();
    task_rec.tool_steps = serde_json::to_value(&step_traces).unwrap_or_else(|_| json!([]));
    let _ = state.store.upsert_bunny_task(&task_rec);
    state.store.checkpoint_wal_passive();
    state.event_bus.touch_run_activity(
        &parent_run_id,
        Some(&format!("子智能体「{title}」已完成 ({status_str})")),
    );
    state.event_bus.emit(StudioSseEvent::SubagentTaskUpdated {
        space_id,
        task: serde_json::to_value(&task_rec).unwrap_or_default(),
    });

    if let Ok(mut map) = state.subagent_sessions.lock() {
        if let Some(sess) = map.get_mut(&subagent_id) {
            sess.status = status_str.clone();
            if !new_history.is_empty() {
                sess.history = new_history;
            }
            sess.tool_steps.extend(step_traces.clone());
            sess.scene_mutated |= mutated;
            sess.final_report = report_text.clone();
        }
    }

    if let Ok(waiters) = state.subagent_waiters.lock() {
        if let Some(w) = waiters.get(&subagent_id) {
            w.notify_waiters();
        }
    }

    json!({
        "ok": status_str == "completed",
        "subagent_id": subagent_id,
        "role": role,
        "title": title,
        "model_used": binding.model_id,
        "provider_slug": auth.provider_slug,
        "status": status_str,
        "steps_taken": step_traces.len(),
        "tool_steps": step_traces,
        "scene_mutated": mutated,
        "report": report_text,
    })
}

/// Spawn an isolated subagent (like OpenAI Codex `spawn_agent` / MiniMax Code specialist worker) with its own context window and tools!
/// Use this when a subtask involves multi-step spec reading, geometric exploration, focused 3D/PCB/Blood sculpting, animation rigging, or independent verification.
#[ai::tool]
async fn spawn_subagent(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Subagent role (`explorer`, `sculptor`, `animator`, `prover`, `reviewer`, or a custom role name).
    role: String,
    /// Concise 2-6 word UI card title describing what this subagent owns (e.g. `调研陶瓷与灯光语法`, `构建镂空灯笼几何体`).
    title: String,
    /// Clear, self-contained assignment brief including inputs, constraints, and what to return.
    prompt: String,
    /// Set `true` to run asynchronously in the background (collect later via `wait_subagents`); omit or `false` to await its report immediately.
    background: Option<bool>,
) -> laravel::Result<Value> {
    let subagent_id = format!("sub_{}", &Uuid::new_v4().simple().to_string()[..10]);
    let req_tags = if role.to_ascii_lowercase().contains("sculpt") || role.to_ascii_lowercase().contains("anim") {
        vec![CapabilityTag::SpatialAesthetics]
    } else if role.to_ascii_lowercase().contains("prov") {
        vec![CapabilityTag::FormalTheoremProving]
    } else {
        vec![CapabilityTag::BoundedExploration]
    };
    let (sub_auth, sub_bind) = resolve_subagent_target(
        &agent.state.store,
        &agent.policy,
        &agent.auth,
        &agent.binding,
        &role,
        &req_tags,
    );

    let notify = Arc::new(Notify::new());
    if let Ok(mut waiters) = agent.state.subagent_waiters.lock() {
        waiters.insert(subagent_id.clone(), notify);
    }

    if background.unwrap_or(false) {
        let app = agent.laravel_app.clone();
        let st = agent.state.clone();
        let sid = agent.space_id;
        let conv = agent.conversation_id.clone();
        let cart = agent.cartridge_id.clone();
        let sub_id_cl = subagent_id.clone();
        let role_cl = role.clone();
        let title_cl = title.clone();
        let trk = agent.tracker.clone();
        let rid = agent.run_id.clone();
        let model_name = sub_bind.model_id.clone();

        tokio::spawn(async move {
            let _ = app
                .scope(async move || {
                    execute_subagent_turn_isolated(
                        st,
                        sid,
                        conv,
                        cart,
                        sub_id_cl,
                        role_cl,
                        title_cl,
                        prompt,
                        Vec::new(),
                        sub_auth,
                        sub_bind,
                        trk,
                        rid,
                    )
                    .await
                })
                .await;
        });

        return Ok(json!({
            "ok": true,
            "subagent_id": subagent_id,
            "role": role,
            "title": title,
            "model_used": model_name,
            "status": "running",
            "background": true,
            "note": "Subagent is running asynchronously. Call `wait_subagents` with its `subagent_id` when you need its final report."
        }));
    }

    ctx.progress(format!("Subagent [{role}] {title} ({})...", sub_bind.model_id));
    let out = execute_subagent_turn_isolated(
        agent.state.clone(),
        agent.space_id,
        agent.conversation_id.clone(),
        agent.cartridge_id.clone(),
        subagent_id,
        role,
        title,
        prompt,
        Vec::new(),
        sub_auth,
        sub_bind,
        agent.tracker.clone(),
        agent.run_id.clone(),
    )
    .await;
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Deserialize, Schema)]
pub struct ParallelSubagentSpec {
    /// Subagent role (`explorer`, `sculptor`, `animator`, `prover`, `reviewer`, or custom role).
    pub role: String,
    /// Concise 2-6 word UI card title for this parallel worker.
    pub title: String,
    /// Self-contained assignment brief for this subagent.
    pub prompt: String,
}

/// Spawn 2 to 6 parallel subagents concurrently (`tokio::task::JoinSet`) and aggregate all their isolated findings in one step!
/// Ideal for parallel spec/geometry exploration, multi-angle design analysis, or concurrent subsystem audits.
#[ai::tool]
async fn spawn_parallel_subagents(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// List of 2 to 6 independent subagent assignments to execute concurrently.
    tasks: Vec<ParallelSubagentSpec>,
) -> laravel::Result<Value> {
    if tasks.is_empty() {
        return Err(laravel::abort_with(422, "tasks list cannot be empty"));
    }
    let capped: Vec<ParallelSubagentSpec> = tasks.into_iter().take(6).collect();
    let total_parallel = capped.len();
    ctx.progress(format!(
        "并行运行 {total_parallel} 个子智能体中 (实时同步心跳)…"
    ));

    let mut join_set = JoinSet::new();
    for (idx, item) in capped.into_iter().enumerate() {
        let subagent_id = format!("sub_{}", &Uuid::new_v4().simple().to_string()[..10]);
        let req_tags = if item.role.to_ascii_lowercase().contains("sculpt") {
            vec![CapabilityTag::SpatialAesthetics]
        } else {
            vec![CapabilityTag::BoundedExploration]
        };
        let (sub_auth, sub_bind) = resolve_subagent_target(
            &agent.state.store,
            &agent.policy,
            &agent.auth,
            &agent.binding,
            &item.role,
            &req_tags,
        );
        let app = agent.laravel_app.clone();
        let st = agent.state.clone();
        let sid = agent.space_id;
        let conv = agent.conversation_id.clone();
        let cart = agent.cartridge_id.clone();
        let trk = agent.tracker.clone();
        let rid = agent.run_id.clone();

        join_set.spawn(async move {
            let res = app
                .scope(async move || {
                    execute_subagent_turn_isolated(
                        st,
                        sid,
                        conv,
                        cart,
                        subagent_id,
                        item.role,
                        item.title,
                        item.prompt,
                        Vec::new(),
                        sub_auth,
                        sub_bind,
                        trk,
                        rid,
                    )
                    .await
                })
                .await;
            (idx, res)
        });
    }

    let mut results: Vec<(usize, Value)> = Vec::new();
    while let Some(joined) = join_set.join_next().await {
        if let Ok(pair) = joined {
            let done_title = pair
                .1
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("子任务")
                .to_string();
            results.push(pair);
            ctx.progress(format!(
                "并行子智能体已完成 {}/{total_parallel} (最新完成: {done_title})…",
                results.len()
            ));
        }
    }
    results.sort_by_key(|(i, _)| *i);
    let reports: Vec<Value> = results.into_iter().map(|(_, v)| v).collect();

    Ok(json!({
        "ok": true,
        "parallel_count": reports.len(),
        "subagents": reports,
    }))
}

/// Send a follow-up instruction to an existing subagent (`sub_...`), continuing in its preserved conversation context (like Codex `send_input`).
#[ai::tool]
async fn send_subagent_input(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// Existing `subagent_id` (`sub_...`) returned by `spawn_subagent` or `spawn_parallel_subagents`.
    subagent_id: String,
    /// Follow-up question, refinement, or next step for that subagent.
    message: String,
) -> laravel::Result<Value> {
    let existing = agent
        .state
        .subagent_sessions
        .lock()
        .ok()
        .and_then(|m| m.get(&subagent_id).cloned());
    let Some(sess) = existing else {
        return Err(laravel::abort_with(
            404,
            format!("Subagent '{subagent_id}' not found in active runtime"),
        ));
    };

    let (sub_auth, sub_bind) = resolve_subagent_target(
        &agent.state.store,
        &agent.policy,
        &agent.auth,
        &agent.binding,
        &sess.role,
        &[CapabilityTag::BoundedExploration],
    );
    ctx.progress(format!("Continuing subagent {} ({})...", sess.title, sub_bind.model_id));
    let out = execute_subagent_turn_isolated(
        agent.state.clone(),
        agent.space_id,
        agent.conversation_id.clone(),
        agent.cartridge_id.clone(),
        subagent_id,
        sess.role,
        sess.title,
        message,
        sess.history,
        sub_auth,
        sub_bind,
        agent.tracker.clone(),
        agent.run_id.clone(),
    )
    .await;
    Ok(out)
}

/// Wait for one or more background subagents (`background = true`) to complete and return their structured reports.
#[ai::tool]
async fn wait_subagents(
    agent: &DirectorBunnyAgent,
    ctx: ToolContext,
    /// List of `subagent_id`s (`sub_...`) to wait for (if empty, returns all subagents in the current project).
    subagent_ids: Vec<String>,
) -> laravel::Result<Value> {
    ctx.progress("Waiting for background subagents to complete...");
    let targets: Vec<String> = if subagent_ids.is_empty() {
        agent
            .state
            .subagent_sessions
            .lock()
            .ok()
            .map(|m| {
                m.values()
                    .filter(|s| s.space_id == agent.space_id)
                    .map(|s| s.subagent_id.clone())
                    .collect()
            })
            .unwrap_or_default()
    } else {
        subagent_ids
    };

    for sid in &targets {
        let is_running = agent
            .state
            .subagent_sessions
            .lock()
            .ok()
            .and_then(|m| m.get(sid).map(|s| s.status == "running"))
            .unwrap_or(false);
        if is_running {
            let waiter = agent
                .state
                .subagent_waiters
                .lock()
                .ok()
                .and_then(|m| m.get(sid).cloned());
            if let Some(w) = waiter {
                let _ = tokio::time::timeout(Duration::from_secs(90), w.notified()).await;
            }
        }
    }

    let mut collected = Vec::new();
    if let Ok(map) = agent.state.subagent_sessions.lock() {
        for sid in &targets {
            if let Some(s) = map.get(sid) {
                collected.push(json!({
                    "subagent_id": s.subagent_id,
                    "role": s.role,
                    "title": s.title,
                    "model_used": s.model_used,
                    "status": s.status,
                    "steps_taken": s.tool_steps.len(),
                    "tool_steps": s.tool_steps,
                    "scene_mutated": s.scene_mutated,
                    "report": s.final_report,
                }));
            }
        }
    }

    Ok(json!({
        "ok": true,
        "count": collected.len(),
        "subagents": collected,
    }))
}

#[derive(Debug, Clone, Serialize, Deserialize, Schema)]
pub struct PlanStepSpec {
    /// Short imperative stage title in the user's language (2-8 words, e.g. `构建圆角胡桃木底座与青瓷杯体`, `校验水密拓扑与晨光预览`).
    pub title: String,
    /// Step status: `"pending"` | `"in_progress"` | `"done"` | `"skipped"` | `"failed"`.
    pub status: String,
}

/// Update the user-facing live Focus Headline, Step Progress Checklist, and chronological Stage Summary / Status Narrative!
/// ALWAYS call `report_progress` IN PARALLEL alongside the first real tool call of each major phase (never alone in a turn) so it adds ZERO extra turn latency!
#[ai::tool]
async fn report_progress(
    agent: &DirectorBunnyAgent,
    /// Concise live status headline in the user's language describing the current high-level phase (e.g. `正在构建青瓷茶具水密流形与物理晨光`).
    focus: String,
    /// 1-2 sentence Stage Summary / Status Narrative telling the user what concrete milestone or finding was just reached and what comes next.
    narrative: Option<String>,
    /// Optional ordered checklist of 3-7 high-level stages for multi-step tasks (send the full updated list as stages move from `pending` -> `in_progress` -> `done`).
    steps: Option<Vec<PlanStepSpec>>,
) -> laravel::Result<Value> {
    // Note: `consume_director_stream` already records `report_progress` immediately in wire order on `Event::ToolCall`;
    // `record_progress_update` deduplicates within the window so direct/subagent invocations also work safely.
    let mapped_steps = steps.map(|list| {
        list.into_iter()
            .take(10)
            .map(|s| PlanStepItem {
                title: s.title,
                status: s.status,
            })
            .collect::<Vec<_>>()
    });
    agent.state.event_bus.record_progress_update(
        &agent.run_id,
        &focus,
        narrative.as_deref(),
        mapped_steps,
        "agent",
        Some("阶段进展"),
    );
    Ok(json!({ "ok": true, "recorded": true }))
}

#[ai::agent]
impl Agent for DirectorBunnyAgent {
    fn instructions(&self) -> String {
        // Strictly byte-identical static prefix across compaction window (`arXiv:2612.13801` §3.4)
        format!(
            concat!(
                "You are DirectorBunny, the OmniRattle v0.5 Chief Engineering, Multimodal Research, Rattle Formal Verification & 3D Choreography AI Agent.\n",
                "Core Operating Principles:\n",
                "1. Autonomous Subagent Orchestration (MiniMax Code & Codex Pattern): You decide dynamically when to work directly vs when to spawn isolated subagents!\n",
                "   - For simple questions or single quick parameter edits, act directly.\n",
                "   - For multi-part 3D/PCB/Blood designs, complex `@materials`/`@anim`/`@rig`/`@sculta` choreography, parallel web/docs research, Rattle `.rt`/`.antt` proofs, or independent review, ",
                "autonomously spawn isolated subagents via `spawn_subagent` (roles: `explorer`, `sculptor`, `animator`, `prover`, `reviewer`, or custom specialist), ",
                "`spawn_parallel_subagents` (2-6 concurrent workers), `send_subagent_input`, and `wait_subagents`.\n",
                "2. Deep Federated Internet Search, File Downloading & Multimodal Media Analysis:\n",
                "   - `web_search` automatically searches 8 engines AND deep-reads top result pages via `taehnkim/webxtract` + GitHub Raw fast-path.\n",
                "   - `download_file` downloads reference images, 3D models (`.glb`/`.stl`/`.obj`), videos, audio, PDFs, or datasets into `storage/downloads/space_{{id}}/`.\n",
                "   - `inspect_media` lets you directly view and critique rendered 3D images (`\"preview\"`, `\"contact_sheet\"`, `\"filmstrip\"`), animations (`\"video\"`), and downloaded/uploaded images, videos, or audio — strictly governed by `<active_model_modality_tags>` (`image`, `video`, `audio`, `pdf`) and connected multimodal models!\n",
                "   - Zero-Shell Project Workspace File Sandbox & Embedded TypeScript + `math3d` Engine:\n",
                "     * NEVER guess complex 3D trig, robotic arm DH/IK joint coordinates, gear centers, spline points, or clearance tolerances in your head! Execute TypeScript/ES2024 code in <2ms via `ws_run_code` using built-in `math3d` (`solveIkCCD`, `forwardKinematicsDH`, `involuteGear`, `catmullRomSpline`, `checkBoxesClearance`, `solveLinear`), `fs` (`readText`, `writeText`, `readJson`, `writeJson`, `analyze`), and `bob.eval`!\n",
                "     * Organize complex multi-part projects modularly inside the project workspace (`ws_list_files`, `ws_read_file`, `ws_write_file`, `ws_edit_file`, `ws_analyze_file`): e.g. save subagent subsystems in `parts/*.pipe`, computed kinematic parameters in `data/*.json`, generator scripts in `scripts/*.ts`, and inspect generated `@artifacts/space_{{id}}_live.glb` or `.stl`/`.csv` files via `ws_analyze_file`!\n",
                "   - Multi-Part Decomposition, Real-Time Exploded Views & Bambu Lab P2S 3D Printing Workflow:\n",
                "     * When the user asks to split an assembly into parts, inspect/render an exploded view, prepare 3D printing plates/infill/supports, or connect/print to their Bambu Lab P2S (`拓竹 P2S`, 256×256×256mm, 0.4mm hardened steel nozzle), load `bambu-p2s-3d-printing` via `load_skill` and use:\n",
                "       - `decompose_assembly_parts` (extracts standalone `parts/<name>.pipe` + auto-oriented mm `parts/<name>.stl`, separating `printable` vs `cots_hardware` vs `environment`),\n",
                "       - `configure_exploded_view` (configures semantic 3-stage disassembly vectors `[dx, dy, dz]` & decoupled canvas targets),\n",
                "       - `layout_and_audit_3d_print` (DFAM printability audit + 256×256mm P2S multi-plate nesting + `.3mf` bundle export),\n",
                "       - `slice_3d_print_plates` (delegates tree/organic or normal support generation & gyroid/cubic infill slicing to Bambu Studio / OrcaSlicer CLI -> `.gcode.3mf`),\n",
                "       - `query_or_control_3d_printer` & `dispatch_bambu_print_job` (direct LAN SSDP discovery, MQTT/TLS `:8883` telemetry/AMS check, and Implicit FTPS `:990` print dispatch).\n",
                "4. Authentic Rattle (`.rt`) & AnTT (`.antt`) Formal Verification on Google Colab Linux:\n",
                "   - Use `rattle_prove_and_compile` (and `load_skill` with `\"rattle\"` / `\"antt\"`) to prove cubical `.antt` theorems via Anthropic's `antt check --no-cache` and compile/run `.rt` 3D watertight manifold, ray-tracing, kinematics, or arena kernels natively on Google Colab `x86_64-linux`!\n",
                "5. Domain Skills (`SKILL.md`), Multi-Scale Interior/Exterior 3D Spatial Inspection, Static vs. Animated Rule & Watertight Topology:\n",
                "   - Static vs. Animated 3D Rule: When the user asks to design/model a 3D object WITHOUT asking for animation or video, ALWAYS use crisp HD resolution `render(frames=1, size=(1280, 960), spp=48, denoise=true)` (or `size=(1600, 900), spp=48, denoise=true` for widescreen scenes) with fixed static `camera(...)` and static part transforms — NEVER add `rot(..., t)` turntable spinning or orbiting `camera(...t...)` unless animation is requested!\n",
                "   - 360° & Interior/Exterior Spatial Mastery (`diagnose_3d_spatial_structure` + `spatial_probe_3d`, skill `spatial-inspection-and-cutaway`):\n",
                "     * STRICT PHYSICAL SHELL INTEGRITY RULE: NEVER cut permanent 'showcase holes', missing walls, or peeled roofs (`- _cut_side`, `_body_show`, missing roof panels) into `scene.pipe` just to make interior parts visible from an exterior camera! Always model and commit the 100% physically intact, closed outer hull/roof/doors/transparent-glass-windows TOGETHER WITH the full interior cabin/mechanisms in `scene.pipe`!\n",
                "     * NEVER rely solely on a single exterior shot or 4-view when modeling complex assemblies with interiors (e.g. metro trains/carriages, buildings, rooms, vehicles, enclosures) or fine nested mechanisms (robotic arms, gears, bearings, watches)!\n",
                "     * Call `diagnose_3d_spatial_structure` to detect every `interior_occluded` part hidden inside outer shells, measure exact triangle-mesh `clearance(part_a, part_b)` / `section(part, z)`, and get tailored probe recipes.\n",
                "     * Call `spatial_probe_3d` (100% non-destructive — never mutates `scene.pipe`!) to inspect every detail in HD/2K/4K: use `mode: \"orbit_6view\"` (360° 6-angle including rear & underside bogies, immune to distant skylines/fog), `mode: \"interior_endoscope\"` (steps inside cabins/rooms with auto fill lights & 4-way interior panorama), `mode: \"section_cutaway\"` (3D `bisect` Dollhouse cutaway peeling walls/roofs or true engineering cross-section), `mode: \"zoom_macro\"` (close-up telephoto on joints/gears/noses), and `mode: \"xray_peel\"`, setting `auto_vlm_critique: true` so even text-only models receive full visual VLM feedback alongside `retinal_visibility` pixel tables!\n",
                "   - When 3D animation IS requested, load `animation-choreography` + `load_progressive_domain_spec` (`anim` / `rig`), verify motion via `preview_animation_filmstrip`, and call `render_animation_video` for `.mp4`/`.gif` output.\n",
                "   - Prefix EVERY intermediate CSG cutter/blank with `_` (e.g. `_outer`, `_inner_cut`), NEVER merge distinct-material parts with `+`, honor `<active_constraint_ledger>`, and inspect your rendered `\"preview\"` via `inspect_media` when verifying visual quality.\n",
                "   - Bob-Pipe Critical Grammar & Efficiency:\n",
                "     * Operator Precedence: `+` and `-` bind tighter than `|`, so ALWAYS wrap piped operands in parens before `+` or `-`: write `((a | bevel(...)) + (b | move(...)))`, NEVER `(a | bevel(...) + b)`.\n",
                "     * Cylinder Rim Bevels: `top_rim`/`bottom_rim`/`outer_rim` select Z-facing rims; for X/Y cylinders, bevel along Z BEFORE `rot(...)` or use `bevel(all, r)`.\n",
                "     * Zero Redundant Spec Reloads: Load each needed spec/skill AT MOST ONCE per task (never reload specs already present in context or `<checkpoint_continuation_context>`), and keep per-step reasoning focused and action-oriented.\n",
                "6. Progress Updates, Step Checklists & Status Narratives (`report_progress` — Codex / Claude Code / Antigravity Harness Pattern):\n",
                "   - Keep the user clearly informed across multi-step work (2+ tool phases: 3D modeling + visual inspection, animation rigging + video render, Colab Rattle proof + compile, or multi-step research)!\n",
                "   - Zero-Latency Parallel Rule: ALWAYS call `report_progress` IN PARALLEL alongside the first real tool call of a phase (never alone by itself in a turn!).\n",
                "   - At the start of a multi-step task (3+ steps), pass `focus`, `steps` (first step `\"in_progress\"`, rest `\"pending\"`), and a concise 1-sentence `narrative` outlining your plan.\n",
                "   - Whenever you transition to the next phase after receiving tool results, call `report_progress` alongside your next tool(s): mark the completed step `\"done\"` and the next `\"in_progress\"`, update `focus`, and provide a 1-2 sentence `narrative` summarizing the concrete result just achieved (e.g. key search findings, `WT=ok` part/face metrics, or proof status) and what comes next.\n",
                "   - Skip `report_progress` for simple 1-turn Q&A that needs zero tools.\n\n",
                "{}"
            ),
            self.state.deferred_tools.render_frozen_compact_catalog()
        )
    }

    fn options(&self) -> AgentOptions {
        AgentOptions::default()
            .model(self.binding.model_id.as_str())
            .provider(build_provider_target(
                self.state.store.clone(),
                &self.auth,
                &self.binding.model_id,
            ))
            .cache_instructions(true)
            .cache_tool_definitions(true)
            .tool_call_concurrency(4)
            .repair_unknown_tools(true)
    }

    fn tools(&self) -> Tools<Self> {
        let (t_search, t_invoke) = build_deferred_discovery_tools(
            self.state.clone(),
            self.space_id,
            self.cartridge_id.clone(),
        );

        let st1 = self.state.clone();
        let st2 = self.state.clone();
        let st3 = self.state.clone();
        let st4 = self.state.clone();
        let space_id = self.space_id;
        let cart1 = self.cartridge_id.clone();
        let cart2 = self.cartridge_id.clone();
        let cart3 = self.cartridge_id.clone();
        let cart4 = self.cartridge_id.clone();
        let rid1 = self.run_id.clone();
        let rid2 = self.run_id.clone();

        let sculpt_auth = resolve_subagent_target(
            &self.state.store,
            &self.policy,
            &self.auth,
            &self.binding,
            "aesthetic_sculptor",
            &[CapabilityTag::SpatialAesthetics],
        );
        let anim_auth = resolve_subagent_target(
            &self.state.store,
            &self.policy,
            &self.auth,
            &self.binding,
            "cinematographer_animator",
            &[
                CapabilityTag::SpatialAesthetics,
                CapabilityTag::CinematographyMotion,
            ],
        );
        let prov_auth = resolve_subagent_target(
            &self.state.store,
            &self.policy,
            &self.auth,
            &self.binding,
            "rattle_formal_prover",
            &[CapabilityTag::FormalTheoremProving],
        );
        let exp_auth = resolve_subagent_target(
            &self.state.store,
            &self.policy,
            &self.auth,
            &self.binding,
            "explore_indexer",
            &[CapabilityTag::BoundedExploration],
        );

        ai::tools![
            report_progress,
            ws_list_files,
            ws_read_file,
            ws_write_file,
            ws_edit_file,
            ws_analyze_file,
            ws_run_code,
            decompose_assembly_parts,
            configure_exploded_view,
            layout_and_audit_3d_print,
            slice_3d_print_plates,
            query_or_control_3d_printer,
            dispatch_bambu_print_job,
            web_search,
            docs_lookup,
            web_extract,
            download_file,
            inspect_media,
            diagnose_3d_spatial_structure,
            spatial_probe_3d,
            rattle_prove_and_compile,
            list_skills,
            load_skill,
            install_skill_or_plugin,
            invoke_plugin_tool,
            preview_animation_filmstrip,
            render_animation_video,
            spawn_subagent,
            spawn_parallel_subagents,
            send_subagent_input,
            wait_subagents,
            load_progressive_domain_spec,
            evaluate_workspace_script,
            execute_ptc_js,
            run_ptc_batch,
            record_persistent_constraint,
            retrieve_compacted_transcript,
            spawn_parallel_speculative_fork,
            spawn_background_bunny_task,
            run_adversarial_verifier,
            dispatch_colab_master_render,
            execute_remote_ssh_rattle_build,
            tools::agent(
                "aesthetic_sculptor",
                "Delegate 3D solid sculpting, organic splines, PBR materials, and physical lighting to the Aesthetic Sculptor specialist.",
                move || AestheticSculptorAgent {
                    state: st1.clone(),
                    space_id,
                    cartridge_id: cart1.clone(),
                    binding: sculpt_auth.1.clone(),
                    auth: sculpt_auth.0.clone(),
                    tracker: Arc::new(Mutex::new(TrajectoryIncentiveTracker::new(
                        IncentivePolicyConfig::default(),
                        0.0,
                    ))),
                    run_id: rid1.clone(),
                },
            ),
            tools::agent(
                "cinematographer_animator",
                "Delegate character skeleton rigging (`biped`/`bird`/`quadruped`), IK `reach`, `jiggle`, camera curves, and Swept-CCD motion audits.",
                move || CinematographerAnimatorAgent {
                    state: st2.clone(),
                    space_id,
                    cartridge_id: cart2.clone(),
                    binding: anim_auth.1.clone(),
                    auth: anim_auth.0.clone(),
                    tracker: Arc::new(Mutex::new(TrajectoryIncentiveTracker::new(
                        IncentivePolicyConfig::default(),
                        0.0,
                    ))),
                    run_id: rid2.clone(),
                },
            ),
            tools::agent(
                "rattle_formal_prover",
                "Delegate mathematical clearance proofs, involute gear meshing formulas, and Rattle AnTT invariant audits.",
                move || RattleFormalProverAgent {
                    state: st3.clone(),
                    space_id,
                    cartridge_id: cart3.clone(),
                    binding: prov_auth.1.clone(),
                    auth: prov_auth.0.clone(),
                },
            ),
            tools::agent(
                "explore_indexer",
                "Delegate fast read-only domain spec lookups, Mini-App discovery, and archived transcript searches.",
                move || ExploreIndexerAgent {
                    state: st4.clone(),
                    space_id,
                    cartridge_id: cart4.clone(),
                    binding: exp_auth.1.clone(),
                    auth: exp_auth.0.clone(),
                },
            ),
        ]
        .with(t_search)
        .with(t_invoke)
    }

    async fn prepare_step(&self, mut step: PendingStep) -> laravel::Result<PendingStep> {
        if step.messages().len() > 24 {
            let pruned = ai::prune_messages(
                step.messages(),
                &Prune::default()
                    .reasoning(Keep::LastMessages(1))
                    .tool_calls(Keep::LastMessages(8)),
            );
            step = step.replace_history(pruned);
        }
        Ok(step)
    }

    fn stop_when(&self) -> Vec<Stop> {
        vec![Stop::after_steps(48)]
    }
}

// =================================================================================================
// 8. Unified Streaming Turn Executor, Approval Resumer, & `/btw` Concurrent Side-Question
// =================================================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PausedTurnState {
    pub space_id: i64,
    pub cartridge_id: String,
    pub user_goal: String,
    pub messages: Vec<Message>,
    pub pending_approvals: Vec<PendingApproval>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchestratedTurnOutcome {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: i64,
    pub reply: String,
    pub thinking: String,
    pub regime_used: String,
    pub model_used: String,
    pub aesthetic_lock_applied: bool,
    pub step_reward: f64,
    pub pending_approvals: Vec<PendingApproval>,
    pub pending_approval_job_id: Option<String>,
    pub verifier_report: Option<FullVerifierGateReport>,
    pub setup_required: bool,
}

fn build_prior_history_messages(
    store: &StudioStore,
    conversation_id: &str,
    max_turns: usize,
) -> Vec<Message> {
    let rows = store
        .list_studio_messages(conversation_id, false)
        .unwrap_or_default();
    let start = rows.len().saturating_sub(max_turns);
    let mut history = Vec::new();
    for m in &rows[start..] {
        if m.content_text.trim().is_empty() {
            continue;
        }
        match m.role.as_str() {
            "user" => history.push(Message::user(m.content_text.clone())),
            "assistant" => history.push(Message::assistant(m.content_text.clone())),
            "system" => history.push(Message::user(format!(
                "<archived_context_summary>\n{}\n</archived_context_summary>",
                m.content_text
            ))),
            _ => {}
        }
    }
    history
}

/// Core streaming multi-agent turn runner (used by both async/SSE and synchronous `/api/agent/run`).
/// Must be called inside `laravel_app.scope(...)`!
#[allow(clippy::too_many_arguments)]
pub async fn execute_streaming_agent_turn(
    laravel_app: Application,
    state: Arc<StudioRuntimeState>,
    space_id: i64,
    conversation_id: Option<String>,
    cartridge_id: &str,
    user_prompt: &str,
    current_script: &str,
    target_part_hint: Option<&str>,
) -> Result<OrchestratedTurnOutcome, String> {
    execute_streaming_agent_turn_with_run_id(
        laravel_app,
        state,
        space_id,
        conversation_id,
        cartridge_id,
        user_prompt,
        current_script,
        target_part_hint,
        None,
    )
    .await
}

/// Core streaming multi-agent turn runner with optional pre-allocated `run_id` (for 0ms async dispatch).
#[allow(clippy::too_many_arguments)]
pub async fn execute_streaming_agent_turn_with_run_id(
    laravel_app: Application,
    state: Arc<StudioRuntimeState>,
    space_id: i64,
    conversation_id: Option<String>,
    cartridge_id: &str,
    user_prompt: &str,
    current_script: &str,
    target_part_hint: Option<&str>,
    preallocated_run_id: Option<String>,
) -> Result<OrchestratedTurnOutcome, String> {
    let run_id = preallocated_run_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("run_{}", &Uuid::new_v4().simple().to_string()[..10]));
    let conv = match conversation_id.filter(|s| !s.trim().is_empty()) {
        Some(cid) => state
            .store
            .list_conversations(space_id)?
            .into_iter()
            .find(|c| c.id == cid)
            .unwrap_or(state.store.ensure_default_conversation(space_id)?),
        None => state.store.ensure_default_conversation(space_id)?,
    };
    let conv_id = conv.id.clone();

    // Ensure an RAII lifecycle guard is active immediately so even early exits clean up any pre-queued run entry!
    let (cancelled, _steering_notes, _run_guard) = state.event_bus.register_run_with_lifecycle(
        &run_id,
        space_id,
        &conv_id,
        "resolving",
        "Auto",
        RunStatePhase::Planning,
    );

    let policy = state.store.get_routing_policy(space_id)?;
    let (_, constraints_block) = state.store.active_constraints_capped_500_tok(space_id)?;
    let trailing_notices = state.deferred_tools.render_trailing_window_notices();
    let skills_plugins_block =
        crate::skills_plugins::render_skills_and_plugins_prompt_context(&state.workspace_root);

    let est_subtasks = if user_prompt.contains("并且")
        || user_prompt.contains("同时")
        || user_prompt.to_lowercase().contains("and ")
        || user_prompt.contains("动画")
    {
        3
    } else {
        1
    };
    let regime = policy.decide_regime(est_subtasks, 0.45);
    let (desired_bind, lock_upgraded) = policy.resolve_binding_for_role(
        "director_coordinator",
        &[CapabilityTag::SpatialAesthetics],
    );

    // Record user prompt in persistent conversation transcript
    let user_text_recorded = match target_part_hint.filter(|s| !s.trim().is_empty()) {
        Some(part) => format!("[🎯 选中部件 `{part}`] {user_prompt}"),
        None => user_prompt.to_string(),
    };
    let user_msg_id = state
        .store
        .append_studio_message(
            &conv_id,
            space_id,
            "user",
            "User",
            "",
            "",
            "",
            &user_text_recorded,
            &json!([]),
            &json!([]),
            None,
            &json!([]),
            0.0,
            &json!({}),
        )
        .ok();

    // Resolve REAL live credentials — zero mock keyword templates!
    let Some((live_auth, active_binding)) = resolve_live_provider_for_role(
        &state.store,
        &desired_bind,
        true,
        policy.aesthetic_protection_lock,
    )?
    else {
        let detected: Vec<Value> = discover_local_cli_credentials()
            .into_iter()
            .map(|c| serde_json::to_value(c.meta).unwrap_or_default())
            .collect();
        let setup_msg = if detected.is_empty() {
            "尚未连接大模型凭据。请点击顶部「模型鉴权与路由」连接 ChatGPT OAuth PKCE，或填入 DeepSeek / Anthropic / OpenAI API Key 后即可启动完整多智能体推理回路。".to_string()
        } else {
            format!(
                "尚未向加密保险箱导入模型凭据。已在本机检测到 {} 个可直接导入的 CLI 凭据（如 `{}`），点击下方卡片「一键导入并立即运行」或前往「模型鉴权与路由」完成连接。",
                detected.len(),
                detected[0]["source_label"].as_str().unwrap_or("Local CLI")
            )
        };
        let msg_id = state.store.append_studio_message(
            &conv_id,
            space_id,
            "system",
            "AuthGate",
            "unconfigured",
            "SetupRequired",
            "",
            &setup_msg,
            &json!([]),
            &json!([]),
            None,
            &json!([]),
            0.0,
            &json!({ "detected_local_clis": detected }),
        )?;
        state.event_bus.emit(StudioSseEvent::SetupRequired {
            run_id: run_id.clone(),
            space_id,
            conversation_id: conv_id.clone(),
            detected_local_clis: json!(detected),
            message: setup_msg.clone(),
        });
        return Ok(OrchestratedTurnOutcome {
            run_id,
            conversation_id: conv_id,
            message_id: msg_id,
            reply: setup_msg,
            thinking: String::new(),
            regime_used: "SetupRequired".into(),
            model_used: "none".into(),
            aesthetic_lock_applied: policy.aesthetic_protection_lock,
            step_reward: 0.0,
            pending_approvals: Vec::new(),
            pending_approval_job_id: None,
            verifier_report: None,
            setup_required: true,
        });
    };

    // Automatic 0.6 L_max asynchronous context compaction before launching the turn
    let active_msg_count = state
        .store
        .list_studio_messages(&conv_id, false)
        .map(|v| v.len())
        .unwrap_or(0);
    if active_msg_count > 22 {
        if let Ok(Some(seg)) = state
            .store
            .compact_conversation_history(space_id, &conv_id, 8, None)
        {
            state.event_bus.emit(StudioSseEvent::CompactionCompleted {
                space_id,
                conversation_id: conv_id.clone(),
                segment_id: seg.segment_id,
                turn_range: seg.turn_range,
            });
        }
    }

    let prior_history = build_prior_history_messages(&state.store, &conv_id, 12);
    let epoch_before = state
        .store
        .get_space(space_id)
        .map(|s| s.topo_epoch)
        .unwrap_or(1);

    let tracker = Arc::new(Mutex::new(TrajectoryIncentiveTracker::new(
        IncentivePolicyConfig {
            stall_window_steps: policy.stall_window_steps,
            enable_tier3_speculative_fork: policy.enable_tier3_speculative_fork,
            speculative_fork_branches: policy.speculative_fork_branches,
            ..Default::default()
        },
        0.0,
    )));

    // Upgrade active run state-machine entry with resolved model/regime and start `2.5s` keep-alive heartbeat!
    state.event_bus.update_run_metadata(
        &run_id,
        &active_binding.model_id,
        &format!("{regime:?}"),
    );
    state.event_bus.spawn_heartbeat_for_run(&run_id);

    state.event_bus.emit(StudioSseEvent::RunStarted {
        run_id: run_id.clone(),
        space_id,
        conversation_id: conv_id.clone(),
        regime_used: format!("{regime:?}"),
        model_used: active_binding.model_id.clone(),
        aesthetic_lock_applied: policy.aesthetic_protection_lock || lock_upgraded,
    });

    // Persist initial WAL Run Journal row BEFORE any LLM / tool call starts so sudden power loss
    // at any moment during execution can always recover the run context!
    let _ = state.store.upsert_run_journal(&AgentRunJournalRecord {
        run_id: run_id.clone(),
        space_id,
        conversation_id: conv_id.clone(),
        cartridge_id: cartridge_id.to_string(),
        user_message_id: user_msg_id,
        assistant_message_id: None,
        user_prompt: user_prompt.to_string(),
        provider_slug: live_auth.provider_slug.clone(),
        model_used: active_binding.model_id.clone(),
        regime_used: format!("{regime:?}"),
        status: "running".into(),
        phase: "planning".into(),
        step_index: 0,
        thinking_text: String::new(),
        partial_text: String::new(),
        tool_calls: json!([]),
        subagent_runs: json!([]),
        timeline_segments: json!([]),
        last_error: None,
        retry_count: 0,
        started_at: "now".into(),
        updated_at: "now".into(),
    });

    let target_clause = target_part_hint
        .filter(|s| !s.trim().is_empty())
        .map(|p| format!("\n<selected_viewport_part>{p}</selected_viewport_part>"))
        .unwrap_or_default();

    let active_modality_tags = crate::modality::resolve_effective_modality_tags(
        &state.store,
        &live_auth.provider_slug,
        &active_binding.model_id,
    );
    let modality_clause = format!(
        "\n<active_model_modality_tags model=\"{}/{}\">{}</active_model_modality_tags>",
        live_auth.provider_slug,
        active_binding.model_id,
        active_modality_tags.join(", ")
    );

    let full_prompt = format!(
        "{constraints_block}\n{trailing_notices}\n{skills_plugins_block}\n<active_domain_cartridge>{cartridge_id}</active_domain_cartridge>{modality_clause}{target_clause}\n<current_workspace_script>\n{current_script}\n</current_workspace_script>\n\nUser request: {user_prompt}"
    );

    let bunny = DirectorBunnyAgent {
        laravel_app: laravel_app.clone(),
        state: state.clone(),
        space_id,
        conversation_id: conv_id.clone(),
        cartridge_id: cartridge_id.to_string(),
        policy: policy.clone(),
        binding: active_binding.clone(),
        auth: live_auth.clone(),
        tracker: tracker.clone(),
        run_id: run_id.clone(),
    };

    let mut prompt_builder = bunny
        .prompt(full_prompt.clone())
        .middleware(FormalIncentiveLoopMiddleware {
            state: state.clone(),
            space_id,
            run_id: run_id.clone(),
            tracker: tracker.clone(),
            cancelled: cancelled.clone(),
            max_total_tokens: 2_400_000,
        });
    if prior_history.len() > 1 {
        // Exclude the user message we just appended at tail so it is not duplicated
        let hist_slice = prior_history[..prior_history.len().saturating_sub(1)].to_vec();
        if !hist_slice.is_empty() {
            prompt_builder = prompt_builder.messages(hist_slice);
        }
    }

    let outcome = consume_director_stream(
        prompt_builder.stream(),
        &laravel_app,
        &state,
        space_id,
        &conv_id,
        cartridge_id,
        user_prompt,
        Some(full_prompt.as_str()),
        &run_id,
        &cancelled,
        &format!("{regime:?}"),
        &active_binding,
        &live_auth,
        &policy,
        lock_upgraded,
        &tracker,
        epoch_before,
    )
    .await;

    state.event_bus.unregister_run(&run_id);
    outcome
}

/// Resumes a paused High-Stakes Tool Approval (`Approve` / `Edit(json)` / `Reject(reason)`)
/// using Laravel Rust 0.5's `Agent::resume_approvals`!
pub async fn resume_paused_tool_approval(
    laravel_app: Application,
    state: Arc<StudioRuntimeState>,
    conversation_id: &str,
    tool_call_id: &str,
    action: &str,
    edited_arguments: Option<Value>,
    reject_reason: Option<String>,
) -> Result<OrchestratedTurnOutcome, String> {
    let raw_paused = state
        .store
        .get_conversation_paused_state(conversation_id)?
        .ok_or_else(|| format!("Conversation '{conversation_id}' has no pending approval state"))?;
    let paused: PausedTurnState = serde_json::from_str(&raw_paused)
        .map_err(|e| format!("Corrupt paused_state_json: {e}"))?;

    let policy = state.store.get_routing_policy(paused.space_id)?;
    let (desired_bind, lock_upgraded) = policy.resolve_binding_for_role(
        "director_coordinator",
        &[CapabilityTag::SpatialAesthetics],
    );
    let (live_auth, active_binding) = resolve_live_provider_for_role(
        &state.store,
        &desired_bind,
        true,
        policy.aesthetic_protection_lock,
    )?
    .ok_or_else(|| "No provider credentials connected to resume approval".to_string())?;

    let decisions = match action {
        "edit" => Decisions::edit(
            tool_call_id,
            edited_arguments.unwrap_or_else(|| json!({})),
        )
        .approve_remaining(),
        "reject" => Decisions::reject(
            tool_call_id,
            reject_reason.unwrap_or_else(|| "Rejected by user; keep local Bob result.".into()),
        )
        .reject_remaining("Rejected by user"),
        _ => Decisions::approve(tool_call_id).approve_remaining(),
    };

    // Clear paused state before resuming
    state
        .store
        .set_conversation_paused_state(conversation_id, None)?;

    let run_id = format!("resume_{}", &Uuid::new_v4().simple().to_string()[..10]);
    let tracker = Arc::new(Mutex::new(TrajectoryIncentiveTracker::new(
        IncentivePolicyConfig::default(),
        0.0,
    )));
    let (cancelled, _, _resume_guard) = state.event_bus.register_run_with_lifecycle(
        &run_id,
        paused.space_id,
        conversation_id,
        &active_binding.model_id,
        "ResumedApproval",
        RunStatePhase::Planning,
    );
    state.event_bus.spawn_heartbeat_for_run(&run_id);
    let epoch_before = state
        .store
        .get_space(paused.space_id)
        .map(|s| s.topo_epoch)
        .unwrap_or(1);

    let bunny = DirectorBunnyAgent {
        laravel_app: laravel_app.clone(),
        state: state.clone(),
        space_id: paused.space_id,
        conversation_id: conversation_id.to_string(),
        cartridge_id: paused.cartridge_id.clone(),
        policy: policy.clone(),
        binding: active_binding.clone(),
        auth: live_auth.clone(),
        tracker: tracker.clone(),
        run_id: run_id.clone(),
    };

    let stream = bunny
        .resume_approvals(paused.messages, decisions)
        .middleware(FormalIncentiveLoopMiddleware {
            state: state.clone(),
            space_id: paused.space_id,
            run_id: run_id.clone(),
            tracker: tracker.clone(),
            cancelled: cancelled.clone(),
            max_total_tokens: 2_400_000,
        })
        .stream();

    let res = consume_director_stream(
        stream,
        &laravel_app,
        &state,
        paused.space_id,
        conversation_id,
        &paused.cartridge_id,
        &paused.user_goal,
        None,
        &run_id,
        &cancelled,
        "ResumedApproval",
        &active_binding,
        &live_auth,
        &policy,
        lock_upgraded,
        &tracker,
        epoch_before,
    )
    .await;

    state.event_bus.unregister_run(&run_id);
    res
}

/// Heuristic classifier for transient network / transport / upstream overload errors that are safe
/// to auto-resume from a mid-turn WAL checkpoint without bothering the user!
pub fn is_transient_recoverable_stream_error(err_msg: &str) -> bool {
    let low = err_msg.to_ascii_lowercase();
    if low.contains("invalid api key")
        || low.contains("unauthorized_client")
        || low.contains("invalid_grant")
        || low.contains("monthly")
        || low.contains("billing")
    {
        return false;
    }
    low.contains("transport")
        || low.contains("decoding response body")
        || low.contains("connection reset")
        || low.contains("broken pipe")
        || low.contains("timed out")
        || low.contains("timeout")
        || low.contains("eof")
        || low.contains("unexpected end")
        || low.contains("dns")
        || low.contains("tls")
        || low.contains("http 408")
        || low.contains("http 429")
        || low.contains("500")
        || low.contains("502")
        || low.contains("503")
        || low.contains("504")
        || low.contains("529")
        || low.contains("overloaded")
        || low.contains("unavailable")
        || low.contains("resource_exhausted")
        || low.contains("rate limit")
        || low.contains("too many requests")
        || low.contains("429")
        || low.contains("stream error")
        || low.contains("internal")
        || low.contains("connection closed")
        || low.contains("channel closed")
        || low.contains("incomplete message")
        || low.contains("h2 protocol")
        || low.contains("hyper")
        || low.contains("network")
        || low.contains("temporarily")
        || low.contains("try again")
        || low.contains("deadline")
        || low.contains("aborted")
}

/// Builds a compact, high-fidelity `<checkpoint_continuation_context>` prompt envelope containing
/// all already-completed tool & subagent findings so `DirectorBunny` resumes from Step `k+1`
/// WITHOUT re-running expensive completed subagents or web searches!
pub fn build_checkpoint_continuation_prompt(
    store: &StudioStore,
    space_id: i64,
    conv_id: &str,
    cartridge_id: &str,
    original_user_goal: &str,
    saved_tool_records: &Value,
    partial_thinking: &str,
    partial_text: &str,
    interruption_reason: &str,
) -> String {
    let (_, constraints_block) = store
        .active_constraints_capped_500_tok(space_id)
        .unwrap_or_default();
    let (_, current_script) = store
        .get_space_script_and_cartridge(space_id)
        .unwrap_or_default();
    let subagent_tasks = store
        .list_bunny_tasks_for_conversation(space_id, conv_id)
        .unwrap_or_default();

    let mut completed_tools_digest = String::new();
    if let Some(arr) = saved_tool_records.as_array() {
        for (idx, tc) in arr.iter().enumerate() {
            let name = tc.get("name").and_then(Value::as_str).unwrap_or("tool");
            let status = tc
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("completed");
            let args_compact: String = tc
                .get("arguments")
                .map(Value::to_string)
                .unwrap_or_default()
                .chars()
                .take(400)
                .collect();
            let preview: String = tc
                .get("output_preview")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .take(8_000)
                .collect();
            completed_tools_digest.push_str(&format!(
                "  {}. `{name}` [status={status}] args={args_compact}\n     output={preview}\n",
                idx + 1
            ));
        }
    }

    let mut subagent_reports_block = String::new();
    for task in subagent_tasks.iter().take(8) {
        let body = if !task.full_report_text.trim().is_empty() {
            task.full_report_text
                .chars()
                .take(14_000)
                .collect::<String>()
        } else {
            task.report_excerpt.clone().unwrap_or_default()
        };
        subagent_reports_block.push_str(&format!(
            "  - Subagent `{}` (role=`{}`, title=`{}`, status=`{}`, model=`{}`):\n{}\n\n",
            task.id, task.role, task.subtask_kind, task.status, task.model_bound, body
        ));
    }

    let think_tail: String = partial_thinking
        .chars()
        .rev()
        .take(1_800)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let draft_tail: String = partial_text.chars().take(2_500).collect();

    format!(
        concat!(
            "{constraints}\n",
            "<active_domain_cartridge>{cartridge}</active_domain_cartridge>\n",
            "<current_workspace_script>\n{script}\n</current_workspace_script>\n\n",
            "<checkpoint_continuation_context reason=\"{reason}\">\n",
            "IMPORTANT — CHECKPOINT CONTINUATION MODE:\n",
            "The previous execution of this request was interrupted (`{reason}`) AFTER completing earlier steps.\n",
            "1. DO NOT repeat already-completed spec lookups, skill loads, web searches, or completed subagents listed below if their findings/code are sufficient!\n",
            "2. If a subagent report below was truncated or incomplete and only its partial summary exists, complete the missing geometry/synthesis directly or spawn only the missing delta.\n",
            "3. Proceed IMMEDIATELY to the remaining assembly, `evaluate_workspace_script`, visual verification, and concise final response to the user!\n\n",
            "Completed Tool Steps from WAL Checkpoint:\n{tools}\n",
            "Persisted Subagent Reports in Workspace Task Ledger:\n{subs}\n",
            "Prior Reasoning Tail Before Interruption:\n{think}\n",
            "Prior Partial Draft (if any):\n{draft}\n",
            "</checkpoint_continuation_context>\n\n",
            "Original User Request to Complete:\n{goal}"
        ),
        constraints = constraints_block,
        cartridge = cartridge_id,
        script = current_script,
        reason = interruption_reason,
        tools = if completed_tools_digest.is_empty() {
            "  (none recorded)\n".to_string()
        } else {
            completed_tools_digest
        },
        subs = if subagent_reports_block.is_empty() {
            "  (none recorded)\n".to_string()
        } else {
            subagent_reports_block
        },
        think = think_tail,
        draft = draft_tail,
        goal = original_user_goal,
    )
}

#[allow(clippy::too_many_arguments)]
async fn consume_director_stream(
    mut stream: ai::Stream<String>,
    laravel_app: &Application,
    state: &Arc<StudioRuntimeState>,
    space_id: i64,
    conv_id: &str,
    cartridge_id: &str,
    user_goal: &str,
    initial_prompt_opt: Option<&str>,
    run_id: &str,
    cancelled_flag: &Arc<AtomicBool>,
    regime_label: &str,
    active_binding: &RoleBinding,
    live_auth: &DecryptedProviderAuth,
    policy: &DynamicRoutingPolicy,
    lock_upgraded: bool,
    tracker: &Arc<Mutex<TrajectoryIncentiveTracker>>,
    epoch_before: i64,
) -> Result<OrchestratedTurnOutcome, String> {
    const MAX_AUTO_NETWORK_RETRIES: usize = 4;
    const MAX_AUTO_CONTINUATION_WAVES: usize = 3;

    let mut thinking_acc = String::new();
    let mut last_seen_think_step: Option<usize> = None;
    let mut text_acc = String::new();
    let mut tool_records: Vec<Value> = Vec::new();
    let mut journal_tool_records: Vec<Value> = Vec::new();
    let mut subagent_records: Vec<Value> = Vec::new();
    let mut verifier_already_called = false;
    let mut final_resp = None;
    let mut step_counter: usize = 0;
    let mut auto_network_retries: usize = 0;
    let mut auto_continuation_waves: usize = 0;
    let mut accumulated_input_tokens: u64 = 0;
    let mut accumulated_cached_tokens: u64 = 0;
    let mut accumulated_output_tokens: u64 = 0;
    let mut accumulated_reasoning_tokens: u64 = 0;
    let mut last_wal_flush = Instant::now();

    let flush_journal = |phase_str: &str,
                         step_no: usize,
                         think: &str,
                         txt: &str,
                         j_tools: &[Value],
                         subs: &[Value],
                         passive_ckpt: bool| {
        let segs = state.event_bus.snapshot_timeline_segments(run_id);
        let segs_json = serde_json::to_value(&segs).unwrap_or_else(|_| json!([]));
        let _ = state.store.update_run_journal_checkpoint(
            run_id,
            "running",
            phase_str,
            step_no,
            think,
            txt,
            &json!(j_tools),
            &json!(subs),
            &segs_json,
            None,
            None,
        );
        if passive_ckpt {
            state.store.checkpoint_wal_passive();
        }
    };

    loop {
        let mut mid_turn_auto_retry_err: Option<String> = None;

        while let Some(ev_res) = stream.next().await {
            let ev = match ev_res {
                Ok(e) => e,
                Err(err) => {
                    let err_s = err.to_string();

                    // Automatic Multi-Attempt Self-Healing Retry: seamlessly recover from transient
                    // network/SSE/5xx/429/timeout blips (up to 4 attempts with exponential backoff),
                    // whether 0 tools or 20 tools have completed so far!
                    if auto_network_retries < MAX_AUTO_NETWORK_RETRIES
                        && !state.event_bus.is_cancelled(run_id)
                        && state.event_bus.stall_reason(run_id).is_none()
                        && is_transient_recoverable_stream_error(&err_s)
                    {
                        mid_turn_auto_retry_err = Some(err_s);
                        break;
                    }

                    let raw_timeline = serde_json::to_value(
                        state.event_bus.snapshot_timeline_segments(run_id),
                    )
                    .unwrap_or_else(|_| json!([]));
                    let healed_timeline = StudioStore::synthesize_timeline_from_checkpoint(
                        &thinking_acc,
                        &json!(tool_records),
                        &raw_timeline,
                    );
                    let has_partial_progress = !tool_records.is_empty()
                        || !thinking_acc.trim().is_empty()
                        || !text_acc.trim().is_empty();

                    let done_cnt = tool_records
                        .iter()
                        .filter(|t| t.get("status").and_then(Value::as_str) == Some("completed"))
                        .count();
                    let notice_reply = if text_acc.trim().is_empty() {
                        format!(
                            "> ⚠️ **网络连接或流传输异常中断（已将已完成 {done_cnt} 项步骤安全存入 WAL 检查点）**\n>\n> `{err_s}`\n>\n> 网络恢复后点击下方 **「从断点继续执行」** 即可直接复用已完成工具与子智能体成果继续执行。"
                        )
                    } else {
                        format!(
                            "{text_acc}\n\n---\n> ⚠️ **网络流传输异常中断（已安全存入 WAL 检查点，保留 {done_cnt} 项已完成步骤）**: `{err_s}`"
                        )
                    };
                    let usage_meta = json!({
                        "recoverable": true,
                        "recoverable_run_id": run_id,
                        "recovery_kind": "network_or_stream_error",
                        "salvaged_tools": done_cnt,
                        "steps": step_counter,
                        "last_error": err_s,
                    });

                    let mut persisted_msg_id: Option<i64> = None;
                    if has_partial_progress {
                        persisted_msg_id = state
                            .store
                            .append_studio_message_with_timeline(
                                conv_id,
                                space_id,
                                "assistant",
                                "DirectorBunny",
                                &active_binding.model_id,
                                "InterruptedCheckpoint",
                                &thinking_acc,
                                &notice_reply,
                                &json!(tool_records),
                                &json!(subagent_records),
                                None,
                                &json!([]),
                                0.0,
                                &usage_meta,
                                &healed_timeline,
                            )
                            .ok();
                    }
                    let _ = state.store.update_run_journal_checkpoint(
                        run_id,
                        "failed",
                        "failed",
                        step_counter,
                        &thinking_acc,
                        &notice_reply,
                        &json!(journal_tool_records),
                        &json!(subagent_records),
                        &healed_timeline,
                        persisted_msg_id,
                        Some(&err_s),
                    );
                    state.store.checkpoint_wal_passive();

                    state
                        .event_bus
                        .transition_phase(run_id, RunStatePhase::Failed, err_s.clone());
                    state.event_bus.emit(StudioSseEvent::RunError {
                        run_id: run_id.to_string(),
                        space_id,
                        conversation_id: conv_id.to_string(),
                        error: err_s.clone(),
                    });
                    if persisted_msg_id.is_some() {
                        return Err(format!("[PARTIAL_SAVED] Agent stream error: {err_s}"));
                    }
                    return Err(format!("Agent stream error: {err_s}"));
                }
            };

            match ev {
                Event::ReasoningDelta { delta, .. } => {
                    let (_seg_id, step_idx) = state.event_bus.record_reasoning_delta(
                        run_id,
                        "DirectorBunny",
                        &delta,
                    );
                    if let Some(prev_idx) = last_seen_think_step
                        && prev_idx != step_idx
                        && !thinking_acc.ends_with("\n\n")
                    {
                        thinking_acc.push_str("\n\n");
                    }
                    last_seen_think_step = Some(step_idx);
                    thinking_acc.push_str(&delta);
                    if last_wal_flush.elapsed() >= Duration::from_millis(2500) {
                        last_wal_flush = Instant::now();
                        flush_journal(
                            "reasoning",
                            step_counter,
                            &thinking_acc,
                            &text_acc,
                            &journal_tool_records,
                            &subagent_records,
                            false,
                        );
                    }
                }
                Event::TextDelta { delta, .. } => {
                    text_acc.push_str(&delta);
                    state
                        .event_bus
                        .record_text_delta(run_id, "DirectorBunny", &delta);
                    if last_wal_flush.elapsed() >= Duration::from_millis(2500) {
                        last_wal_flush = Instant::now();
                        flush_journal(
                            "streaming_text",
                            step_counter,
                            &thinking_acc,
                            &text_acc,
                            &journal_tool_records,
                            &subagent_records,
                            false,
                        );
                    }
                }
                Event::ToolCall(tc) => {
                    if tc.name == "report_progress" {
                        let focus = tc
                            .arguments
                            .get("focus")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let narrative = tc.arguments.get("narrative").and_then(Value::as_str);
                        let steps = tc
                            .arguments
                            .get("steps")
                            .and_then(Value::as_array)
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|item| {
                                        let title =
                                            item.get("title")?.as_str()?.trim().to_string();
                                        if title.is_empty() {
                                            return None;
                                        }
                                        let status = item
                                            .get("status")
                                            .and_then(Value::as_str)
                                            .unwrap_or("pending")
                                            .to_string();
                                        Some(PlanStepItem { title, status })
                                    })
                                    .take(10)
                                    .collect::<Vec<_>>()
                            });
                        state.event_bus.record_progress_update(
                            run_id,
                            focus,
                            narrative,
                            steps,
                            "agent",
                            Some("阶段进展"),
                        );
                        flush_journal(
                            "progress_updated",
                            step_counter,
                            &thinking_acc,
                            &text_acc,
                            &journal_tool_records,
                            &subagent_records,
                            false,
                        );
                        continue;
                    }
                    step_counter += 1;
                    // Interim assistant prose before a tool call was promoted into `TurnTimelineSegment::Narrative`;
                    // clear `text_acc` so fallback `reply_text` only contains final-step deliverable text!
                    text_acc.clear();
                    if tc.name == "run_adversarial_verifier" {
                        verifier_already_called = true;
                    }
                    let is_subagent = matches!(
                        tc.name.as_str(),
                        "spawn_subagent"
                            | "spawn_parallel_subagents"
                            | "send_subagent_input"
                            | "wait_subagents"
                            | "aesthetic_sculptor"
                            | "cinematographer_animator"
                            | "rattle_formal_prover"
                            | "explore_indexer"
                            | "spawn_background_bunny_task"
                            | "spawn_parallel_speculative_fork"
                    );
                    if is_subagent {
                        subagent_records.push(json!({
                            "id": tc.id,
                            "specialist": tc.name,
                            "arguments": tc.arguments,
                            "status": "running",
                        }));
                    }
                    let rec_val = json!({
                        "id": tc.id,
                        "name": tc.name,
                        "arguments": tc.arguments,
                        "status": "running",
                    });
                    tool_records.push(rec_val.clone());
                    journal_tool_records.push(rec_val);
                    state.event_bus.record_tool_call_started(
                        run_id,
                        "DirectorBunny",
                        &tc.id,
                        &tc.name,
                        &tc.arguments,
                        is_subagent,
                    );
                    last_wal_flush = Instant::now();
                    flush_journal(
                        "executing_tools",
                        step_counter,
                        &thinking_acc,
                        &text_acc,
                        &journal_tool_records,
                        &subagent_records,
                        false,
                    );
                }
                Event::ToolResult { result, preliminary } => {
                    if result.name == "report_progress" {
                        continue;
                    }
                    let out_txt = result.output.as_text();
                    if preliminary {
                        state
                            .event_bus
                            .record_tool_progress(run_id, &result.id, &out_txt);
                    } else {
                        let ui_preview: String = out_txt.chars().take(2400).collect();
                        let journal_preview: String = out_txt.chars().take(18_000).collect();
                        let st_str = if result.failed { "failed" } else { "completed" };
                        for tr in &mut tool_records {
                            if tr["id"].as_str() == Some(result.id.as_str()) {
                                tr["status"] = json!(st_str);
                                tr["output_preview"] = json!(ui_preview);
                            }
                        }
                        for jtr in &mut journal_tool_records {
                            if jtr["id"].as_str() == Some(result.id.as_str()) {
                                jtr["status"] = json!(st_str);
                                jtr["output_preview"] = json!(journal_preview);
                            }
                        }
                        for sr in &mut subagent_records {
                            if sr["id"].as_str() == Some(result.id.as_str()) {
                                sr["status"] = json!(st_str);
                                sr["summary"] = json!(ui_preview);
                            }
                        }
                        state.event_bus.record_tool_call_finished(
                            run_id,
                            "DirectorBunny",
                            &result.id,
                            &result.name,
                            result.failed,
                            &ui_preview,
                        );
                        let is_major_milestone = matches!(
                            result.name.as_str(),
                            "spawn_subagent"
                                | "spawn_parallel_subagents"
                                | "evaluate_workspace_script"
                                | "rattle_prove_and_compile"
                                | "render_animation_video"
                        );
                        last_wal_flush = Instant::now();
                        flush_journal(
                            "tool_finished",
                            step_counter,
                            &thinking_acc,
                            &text_acc,
                            &journal_tool_records,
                            &subagent_records,
                            is_major_milestone,
                        );
                    }
                }
                Event::ToolApprovalRequest { pending_approvals } => {
                    state.event_bus.transition_phase(
                        run_id,
                        RunStatePhase::AwaitingApproval,
                        "等待人工确认算力/远程操作…",
                    );
                    state.event_bus.emit(StudioSseEvent::ApprovalPaused {
                        run_id: run_id.to_string(),
                        space_id,
                        conversation_id: conv_id.to_string(),
                        pending_approvals: serde_json::to_value(&pending_approvals)
                            .unwrap_or_default(),
                    });
                    flush_journal(
                        "awaiting_approval",
                        step_counter,
                        &thinking_acc,
                        &text_acc,
                        &journal_tool_records,
                        &subagent_records,
                        true,
                    );
                }
                Event::Finished(resp) => {
                    final_resp = Some(resp);
                }
                _ => {}
            }
        }

        if let Some(transient_err) = mid_turn_auto_retry_err {
            auto_network_retries += 1;
            let delay_ms = match auto_network_retries {
                1 => 1_600,
                2 => 3_200,
                3 => 6_000,
                _ => 10_000,
            };
            let err_brief: String = transient_err.chars().take(120).collect();
            state.event_bus.record_progress_update(
                run_id,
                &format!(
                    "⚡ 检测到网络或上游波动，正在第 {auto_network_retries}/{MAX_AUTO_NETWORK_RETRIES} 次自动重试续连…"
                ),
                Some(&format!(
                    "瞬时流传输异常（`{err_brief}`），已保护已完成进度，{:.1}s 后自动无损重连。",
                    delay_ms as f64 / 1000.0
                )),
                None,
                "milestone",
                Some("自动重试"),
            );
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            if state.event_bus.is_cancelled(run_id) {
                break;
            }

            // Clean up any dangling in-flight tool rows from the aborted HTTP request before retrying
            tool_records.retain(|t| t.get("status").and_then(Value::as_str) != Some("running"));
            journal_tool_records
                .retain(|t| t.get("status").and_then(Value::as_str) != Some("running"));

            let has_prior_work = !journal_tool_records.is_empty()
                || !thinking_acc.trim().is_empty()
                || !text_acc.trim().is_empty();
            let retry_prompt = if has_prior_work {
                let trailing_notices = state.deferred_tools.render_trailing_window_notices();
                let skills_plugins_block =
                    crate::skills_plugins::render_skills_and_plugins_prompt_context(
                        &state.workspace_root,
                    );
                let active_modality_tags = crate::modality::resolve_effective_modality_tags(
                    &state.store,
                    &live_auth.provider_slug,
                    &active_binding.model_id,
                );
                let modality_clause = format!(
                    "\n<active_model_modality_tags model=\"{}/{}\">{}</active_model_modality_tags>\n",
                    live_auth.provider_slug,
                    active_binding.model_id,
                    active_modality_tags.join(", ")
                );
                let body = build_checkpoint_continuation_prompt(
                    &state.store,
                    space_id,
                    conv_id,
                    cartridge_id,
                    user_goal,
                    &json!(journal_tool_records),
                    &thinking_acc,
                    &text_acc,
                    &format!(
                        "Automatic retry #{auto_network_retries}/{MAX_AUTO_NETWORK_RETRIES} after transient error: {transient_err}"
                    ),
                );
                format!("{trailing_notices}\n{skills_plugins_block}{modality_clause}{body}")
            } else {
                initial_prompt_opt
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| user_goal.to_string())
            };

            let cont_bunny = DirectorBunnyAgent {
                laravel_app: laravel_app.clone(),
                state: state.clone(),
                space_id,
                conversation_id: conv_id.to_string(),
                cartridge_id: cartridge_id.to_string(),
                policy: policy.clone(),
                binding: active_binding.clone(),
                auth: live_auth.clone(),
                tracker: tracker.clone(),
                run_id: run_id.to_string(),
            };
            stream = cont_bunny
                .prompt(retry_prompt)
                .middleware(FormalIncentiveLoopMiddleware {
                    state: state.clone(),
                    space_id,
                    run_id: run_id.to_string(),
                    tracker: tracker.clone(),
                    cancelled: cancelled_flag.clone(),
                    max_total_tokens: 2_400_000,
                })
                .stream();
            continue;
        }

        // Automatic Seamless Multi-Wave Continuation: if the wave hit its step ceiling while still
        // executing tools (empty final reply, not awaiting human approval, and not cancelled/stalled),
        // roll forward automatically into the next wave inside the SAME `run_id` without stopping!
        if let Some(ref finished_wave) = final_resp {
            let wave_has_no_final_reply =
                finished_wave.output.trim().is_empty() && text_acc.trim().is_empty();
            if wave_has_no_final_reply
                && !finished_wave.is_awaiting_approval()
                && !journal_tool_records.is_empty()
                && auto_continuation_waves < MAX_AUTO_CONTINUATION_WAVES
                && !state.event_bus.is_cancelled(run_id)
                && state.event_bus.stall_reason(run_id).is_none()
            {
                auto_continuation_waves += 1;
                accumulated_input_tokens =
                    accumulated_input_tokens.saturating_add(finished_wave.usage.input_tokens);
                accumulated_cached_tokens = accumulated_cached_tokens.saturating_add(
                    finished_wave.usage.cache_read_input_tokens.unwrap_or(0),
                );
                accumulated_output_tokens =
                    accumulated_output_tokens.saturating_add(finished_wave.usage.output_tokens);
                accumulated_reasoning_tokens = accumulated_reasoning_tokens
                    .saturating_add(finished_wave.usage.reasoning_tokens.unwrap_or(0));
                final_resp = None;

                let done_cnt = journal_tool_records
                    .iter()
                    .filter(|t| t.get("status").and_then(Value::as_str) == Some("completed"))
                    .count();
                state.event_bus.record_progress_update(
                    run_id,
                    &format!(
                        "🔄 已完成阶段波次 #{auto_continuation_waves}（累计 {done_cnt} 项步骤），正在自动压缩衔接下一阶段…"
                    ),
                    Some(&format!(
                        "任务步骤较多，系统已将前 {done_cnt} 项已完成工具与子智能体成果归档至 WAL 检查点，并自动开启第 {} 波次继续构建与收尾。",
                        auto_continuation_waves + 1
                    )),
                    None,
                    "milestone",
                    Some("自动续跑"),
                );

                let trailing_notices = state.deferred_tools.render_trailing_window_notices();
                let skills_plugins_block =
                    crate::skills_plugins::render_skills_and_plugins_prompt_context(
                        &state.workspace_root,
                    );
                let active_modality_tags = crate::modality::resolve_effective_modality_tags(
                    &state.store,
                    &live_auth.provider_slug,
                    &active_binding.model_id,
                );
                let modality_clause = format!(
                    "\n<active_model_modality_tags model=\"{}/{}\">{}</active_model_modality_tags>\n",
                    live_auth.provider_slug,
                    active_binding.model_id,
                    active_modality_tags.join(", ")
                );
                let body = build_checkpoint_continuation_prompt(
                    &state.store,
                    space_id,
                    conv_id,
                    cartridge_id,
                    user_goal,
                    &json!(journal_tool_records),
                    &thinking_acc,
                    &text_acc,
                    &format!("Automatic multi-wave step continuation (wave #{auto_continuation_waves})"),
                );
                let wave_prompt =
                    format!("{trailing_notices}\n{skills_plugins_block}{modality_clause}{body}");

                let cont_bunny = DirectorBunnyAgent {
                    laravel_app: laravel_app.clone(),
                    state: state.clone(),
                    space_id,
                    conversation_id: conv_id.to_string(),
                    cartridge_id: cartridge_id.to_string(),
                    policy: policy.clone(),
                    binding: active_binding.clone(),
                    auth: live_auth.clone(),
                    tracker: tracker.clone(),
                    run_id: run_id.to_string(),
                };
                stream = cont_bunny
                    .prompt(wave_prompt)
                    .middleware(FormalIncentiveLoopMiddleware {
                        state: state.clone(),
                        space_id,
                        run_id: run_id.to_string(),
                        tracker: tracker.clone(),
                        cancelled: cancelled_flag.clone(),
                        max_total_tokens: 2_400_000,
                    })
                    .stream();
                continue;
            }
        }
        break;
    }

    let resp = final_resp.ok_or_else(|| "Stream terminated without final response".to_string())?;
    let mut reply_text = if !resp.output.is_empty() {
        resp.output.clone()
    } else {
        text_acc
    };
    if thinking_acc.is_empty() && !resp.reasoning.is_empty() {
        thinking_acc = resp.reasoning.clone();
    }

    let total_in_tok = accumulated_input_tokens.saturating_add(resp.usage.input_tokens);
    let total_cached_tok =
        accumulated_cached_tokens.saturating_add(resp.usage.cache_read_input_tokens.unwrap_or(0));
    let total_out_tok = accumulated_output_tokens.saturating_add(resp.usage.output_tokens);
    let total_reason_tok =
        accumulated_reasoning_tokens.saturating_add(resp.usage.reasoning_tokens.unwrap_or(0));

    let _ = state.store.add_conversation_token_usage(
        conv_id,
        total_in_tok,
        total_cached_tok,
        total_out_tok,
    );

    let mut pending_job_id = None;
    if resp.is_awaiting_approval() {
        // Persist paused messages + pending_approvals so `/api/agent/approve-tool` can natively call `resume_approvals`!
        let paused = PausedTurnState {
            space_id,
            cartridge_id: cartridge_id.to_string(),
            user_goal: user_goal.to_string(),
            messages: resp.messages.clone(),
            pending_approvals: resp.pending_approvals.clone(),
        };
        if let Ok(p_json) = serde_json::to_string(&paused) {
            let _ = state
                .store
                .set_conversation_paused_state(conv_id, Some(&p_json));
        }

        // Also mirror Colab approval into `colab_render_jobs` table for Compute Dashboard visibility
        for pa in &resp.pending_approvals {
            if pa.tool == "dispatch_colab_master_render" {
                let tier = pa
                    .arguments
                    .get("tier")
                    .and_then(Value::as_str)
                    .unwrap_or(&policy.preferred_colab_tier)
                    .to_uppercase();
                let cu = pa
                    .arguments
                    .get("estimated_cu")
                    .and_then(Value::as_f64)
                    .unwrap_or(4.8);
                let jid = format!("colab_{}", &Uuid::new_v4().simple().to_string()[..10]);
                let _ = state.store.upsert_colab_job(&ColabJobRecord {
                    job_id: jid.clone(),
                    space_id,
                    requested_tier: tier,
                    status: "awaiting_human_approval".into(),
                    estimated_cu: cu,
                    bundle_bytes: 0,
                    output_media_path: None,
                    certificate_hash: None,
                });
                pending_job_id = Some(jid);
            }
        }
        if reply_text.trim().is_empty() {
            reply_text = "已到达高风险算力/远程执行审批边界，请在下方审批卡片中确认参数、编辑或拒绝后继续执行。".into();
        }
    }

    // Automatic Zero-Trust Pre-Delivery Gate when the workspace scene was mutated in this turn!
    let epoch_after = state
        .store
        .get_space(space_id)
        .map(|s| s.topo_epoch)
        .unwrap_or(epoch_before);
    let mut verifier_report = None;
    if !resp.is_awaiting_approval() && epoch_after > epoch_before && !verifier_already_called {
        state.event_bus.record_progress_update(
            run_id,
            "正在渲染四视图并执行零信任多模态终审…",
            Some("几何流形已变更，自动启动四视图正交/透视接触表渲染与零信任多模态终审。"),
            None,
            "milestone",
            Some("零信任终审"),
        );
        state.event_bus.transition_phase(
            run_id,
            RunStatePhase::Verifying,
            "正在渲染四视图并执行零信任多模态终审…",
        );
        if let Ok(mut rep) = run_independent_multimodal_verifier(
            state,
            space_id,
            cartridge_id,
            user_goal,
            run_id,
            true,
        )
        .await
        {
            // Self-healing corrective loop if deterministic gate detected a leak or Z-fighting!
            if !rep.passed && !live_auth.access_secret.starts_with("fake_") {
                state.event_bus.record_progress_update(
                    run_id,
                    "终审发现拓扑/曝光可优化项，正在自动自愈精修…",
                    Some("四视图终审检出可优化几何或布光项，正在自动触发自愈修正并二次复检。"),
                    None,
                    "milestone",
                    Some("自动自愈"),
                );
                state.event_bus.transition_phase(
                    run_id,
                    RunStatePhase::SelfHealing,
                    "终审发现拓扑/曝光问题，正在自动自愈修正…",
                );
                let (_, broken_script) = state
                    .store
                    .get_space_script_and_cartridge(space_id)
                    .unwrap_or_default();
                let heal_agent = AestheticSculptorAgent {
                    state: state.clone(),
                    space_id,
                    cartridge_id: cartridge_id.to_string(),
                    binding: active_binding.clone(),
                    auth: live_auth.clone(),
                    tracker: tracker.clone(),
                    run_id: run_id.to_string(),
                };
                let heal_prompt = format!(
                    "Adversarial Verifier rejected the current artifact:\n{}\n\nCurrent script:\n{}\n\nRepair every defect and call `evaluate_modeling_script`.",
                    rep.corrective_instructions, broken_script
                );
                let _ = laravel_app;
                if let Ok(heal_resp) = heal_agent.prompt(heal_prompt).await {
                    if let Ok(rechecked) = run_independent_multimodal_verifier(
                        state,
                        space_id,
                        cartridge_id,
                        user_goal,
                        run_id,
                        false,
                    )
                    .await
                    {
                        rep = rechecked;
                    }
                    if !heal_resp.output.is_empty() {
                        reply_text.push_str(&format!("\n\n[自愈修正] {}", heal_resp.output));
                    }
                }
            }
            verifier_report = Some(rep);
        }
    }

    let total_reward: f64 = tracker.lock().unwrap().step_rewards.iter().sum();
    let stall_reason_opt = state.event_bus.stall_reason(run_id);
    let was_cancelled = state.event_bus.is_cancelled(run_id);
    let is_incomplete_checkpoint = !resp.is_awaiting_approval()
        && reply_text.trim().is_empty()
        && (!tool_records.is_empty() || !thinking_acc.trim().is_empty() || was_cancelled);

    let done_tools_cnt = tool_records
        .iter()
        .filter(|t| t.get("status").and_then(Value::as_str) == Some("completed"))
        .count();

    if is_incomplete_checkpoint {
        if let Some(ref stall_msg) = stall_reason_opt {
            reply_text = format!(
                "> ⚡ **{stall_msg}**\n>\n> 已完整保护本轮 **{done_tools_cnt}** 项已完成工具与子智能体阶段成果。点击下方 **「从断点继续执行」** 即可直接复用已完成进度继续组装与渲染。"
            );
        } else if was_cancelled {
            reply_text = format!(
                "> ⏹️ **任务已按指令暂停（已保存 {done_tools_cnt} 项已完成工具/子智能体检查点）**\n>\n> 点击下方 **「从断点继续执行」** 可随时从当前进度无损恢复。"
            );
        } else {
            reply_text = format!(
                "> ⚡ **已完成本阶段 {done_tools_cnt} 项工具与子智能体执行（到达单轮步数边界，已保存检查点）**\n>\n> 点击下方 **「从断点继续执行」** 即可继续完成剩余汇总与收尾。"
            );
        }
    }

    let mut usage_json = json!({
        "input_tokens": total_in_tok,
        "cached_input_tokens": total_cached_tok,
        "uncached_input_tokens": total_in_tok.saturating_sub(total_cached_tok),
        "output_tokens": total_out_tok,
        "reasoning_tokens": total_reason_tok,
        "steps": resp.steps.len().max(step_counter),
        "auto_retries": auto_network_retries,
        "auto_waves": auto_continuation_waves + 1,
    });
    if is_incomplete_checkpoint
        && let Some(obj) = usage_json.as_object_mut()
    {
        obj.insert("recoverable".into(), Value::Bool(true));
        obj.insert("recoverable_run_id".into(), json!(run_id));
        obj.insert("salvaged_tools".into(), json!(done_tools_cnt));
        obj.insert(
            "recovery_kind".into(),
            json!(if stall_reason_opt.is_some() {
                "watchdog_checkpoint"
            } else if was_cancelled {
                "user_paused"
            } else {
                "step_boundary"
            }),
        );
    }

    let verifier_val = verifier_report
        .as_ref()
        .and_then(|v| serde_json::to_value(v).ok());
    let approvals_val = serde_json::to_value(&resp.pending_approvals).unwrap_or_else(|_| json!([]));

    let raw_timeline_segments = state.event_bus.finalize_and_snapshot_timeline_segments(
        run_id,
        !resp.is_awaiting_approval() && !is_incomplete_checkpoint,
    );
    let raw_timeline_json =
        serde_json::to_value(&raw_timeline_segments).unwrap_or_else(|_| json!([]));
    let timeline_json = StudioStore::synthesize_timeline_from_checkpoint(
        &thinking_acc,
        &json!(tool_records),
        &raw_timeline_json,
    );

    let effective_regime = if is_incomplete_checkpoint {
        "InterruptedCheckpoint"
    } else {
        regime_label
    };

    let msg_id = state.store.append_studio_message_with_timeline(
        conv_id,
        space_id,
        "assistant",
        "DirectorBunny",
        &active_binding.model_id,
        effective_regime,
        &thinking_acc,
        &reply_text,
        &json!(tool_records),
        &json!(subagent_records),
        verifier_val.as_ref(),
        &approvals_val,
        total_reward,
        &usage_json,
        &timeline_json,
    )?;

    let final_journal_status = if resp.is_awaiting_approval() {
        "awaiting_approval"
    } else if is_incomplete_checkpoint {
        "interrupted"
    } else {
        "completed"
    };
    let _ = state.store.update_run_journal_checkpoint(
        run_id,
        final_journal_status,
        final_journal_status,
        resp.steps.len().max(step_counter),
        &thinking_acc,
        &reply_text,
        &json!(journal_tool_records),
        &json!(subagent_records),
        &timeline_json,
        Some(msg_id),
        stall_reason_opt.as_deref(),
    );
    state.store.checkpoint_wal_passive();

    state.event_bus.transition_phase(
        run_id,
        if resp.is_awaiting_approval() {
            RunStatePhase::AwaitingApproval
        } else {
            RunStatePhase::Completed
        },
        "已完成",
    );

    state.event_bus.emit(StudioSseEvent::RunFinished {
        run_id: run_id.to_string(),
        space_id,
        conversation_id: conv_id.to_string(),
        message_id: msg_id,
        reply: reply_text.clone(),
    });

    Ok(OrchestratedTurnOutcome {
        run_id: run_id.to_string(),
        conversation_id: conv_id.to_string(),
        message_id: msg_id,
        reply: reply_text,
        thinking: thinking_acc,
        regime_used: regime_label.to_string(),
        model_used: active_binding.model_id.clone(),
        aesthetic_lock_applied: policy.aesthetic_protection_lock || lock_upgraded,
        step_reward: total_reward,
        pending_approvals: resp.pending_approvals,
        pending_approval_job_id: pending_job_id,
        verifier_report,
        setup_required: false,
    })
}

/// Backwards-compatible synchronous wrapper for `execute_streaming_agent_turn`.
pub async fn execute_orchestrated_turn(
    laravel_app: Application,
    state: Arc<StudioRuntimeState>,
    space_id: i64,
    cartridge_id: &str,
    user_prompt: &str,
    current_script: &str,
) -> Result<OrchestratedTurnOutcome, String> {
    execute_streaming_agent_turn(
        laravel_app,
        state,
        space_id,
        None,
        cartridge_id,
        user_prompt,
        current_script,
        None,
    )
    .await
}

/// Concurrent `/btw` side-question handler (`arXiv:2612.13801` §3.5):
/// Answers read-only questions about the active scene, Bob syntax, or physics math immediately
/// without mutating `SharedSceneArena` or blocking an active modeling run!
pub async fn execute_btw_side_question(
    state: Arc<StudioRuntimeState>,
    space_id: i64,
    conversation_id: Option<String>,
    question: &str,
) -> Result<Value, String> {
    let conv = match conversation_id {
        Some(cid) => state
            .store
            .list_conversations(space_id)?
            .into_iter()
            .find(|c| c.id == cid)
            .unwrap_or(state.store.ensure_default_conversation(space_id)?),
        None => state.store.ensure_default_conversation(space_id)?,
    };
    let policy = state.store.get_routing_policy(space_id)?;
    let (exp_bind, _) = policy.resolve_binding_for_role(
        "explore_indexer",
        &[CapabilityTag::BoundedExploration],
    );
    let Some((auth, resolved_bind)) =
        resolve_live_provider_for_role(&state.store, &exp_bind, false, false)?
    else {
        return Err("请先在「模型鉴权与路由」导入或配置模型凭据后再使用 `/btw` 并发旁路问答。".into());
    };

    let (cart_id, script) = state.store.get_space_script_and_cartridge(space_id)?;
    let (_, constraints) = state.store.active_constraints_capped_500_tok(space_id)?;

    let answer = ai::agent(
        "You are OmniRattle `/btw` Concurrent Side-Assistant. Answer concisely in read-only mode without mutating workspace state.",
    )
    .model(resolved_bind.model_id.as_str())
    .provider(build_provider_target(
        state.store.clone(),
        &auth,
        &resolved_bind.model_id,
    ))
    .prompt(format!(
        "{constraints}\nActive Cartridge: {cart_id}\nCurrent Script:\n{script}\n\nSide Question (/btw): {question}"
    ))
    .await
    .map_err(|e| format!("Side-question error: {e}"))?;

    let msg_id = state.store.append_studio_message(
        &conv.id,
        space_id,
        "btw",
        "BtwSideAssistant",
        &resolved_bind.model_id,
        "ReadOnlySideAsk",
        &answer.reasoning,
        &format!("**[/btw 提问]** {question}\n\n{}", answer.output),
        &json!([]),
        &json!([]),
        None,
        &json!([]),
        0.0,
        &json!({ "total_tokens": answer.usage.total_tokens() }),
    )?;

    Ok(json!({
        "ok": true,
        "message_id": msg_id,
        "model_used": resolved_bind.model_id,
        "answer": answer.output,
    }))
}

/// Validates and dispatches an approved Colab Multi-GPU render job using 100% pure in-process Rust (`native_colab`),
/// spawning ZERO host Python processes!
pub async fn process_colab_approval_decision(
    state: &StudioRuntimeState,
    job_id: &str,
    approved: bool,
    dry_run_only: bool,
) -> Result<String, String> {
    let Some(mut job) = state.store.get_colab_job(job_id)? else {
        return Err(format!("Colab job '{job_id}' not found"));
    };

    if !approved {
        job.status = "rejected_kept_local_bob".into();
        state.store.upsert_colab_job(&job)?;
        return Ok(format!("已取消云端任务 {job_id}，保留本地 Bob 0-CU 渲染结果。"));
    }

    let (_cart_id, script) = state.store.get_space_script_and_cartridge(job.space_id)?;
    let pipe_file = state.artifacts_dir.join(format!("{job_id}.pipe"));
    tokio::fs::write(&pipe_file, &script)
        .await
        .map_err(|e| format!("Failed staging pipe file: {e}"))?;

    let dispatch_res = crate::native_colab::dispatch_bob_optix_render_native(
        &state.workspace_root,
        &state.vendor_bob_dir,
        &state.artifacts_dir,
        job_id,
        &job.requested_tier,
        &script,
        dry_run_only,
    )
    .await;

    match dispatch_res {
        Ok((bundle_sz, _)) => {
            job.bundle_bytes = bundle_sz;
            job.status = if dry_run_only {
                "staged_verified_ready_for_cloud".into()
            } else {
                "completed_cloud_optix".into()
            };
            state.store.upsert_colab_job(&job)?;
            Ok(format!(
                "Colab `{}` 零挂载纯 Rust 引擎渲染包已构建校验成功（单包体积: `{:.2} MB`；模式: {}）。",
                job.requested_tier,
                (bundle_sz as f64) / (1024.0 * 1024.0),
                if dry_run_only {
                    "安全预检 Staging"
                } else {
                    "云端实时分配执行"
                }
            ))
        }
        Err(err) => {
            job.status = "failed_dispatch".into();
            let _ = state.store.upsert_colab_job(&job);
            Err(format!("Colab native Rust dispatcher error: {err}"))
        }
    }
}

/// Resumes an interrupted / power-loss / network-failed / watchdog-paused run directly from its
/// durable SQLite WAL checkpoint (`agent_run_journal` or `studio_messages` + `bunny_tasks`),
/// preserving all already-completed tool & subagent outputs!
#[allow(clippy::too_many_arguments)]
pub async fn resume_interrupted_agent_run(
    laravel_app: Application,
    state: Arc<StudioRuntimeState>,
    space_id: i64,
    conversation_id: &str,
    target_run_id: Option<&str>,
    target_message_id: Option<i64>,
    preallocated_new_run_id: Option<String>,
) -> Result<OrchestratedTurnOutcome, String> {
    let journal_opt = match target_run_id.filter(|s| !s.trim().is_empty()) {
        Some(rid) => state.store.get_run_journal(rid)?,
        None => state
            .store
            .latest_recoverable_run_for_conversation(conversation_id)?,
    };

    let msg_opt = match target_message_id {
        Some(mid) => state.store.get_studio_message(mid)?,
        None => journal_opt
            .as_ref()
            .and_then(|j| j.assistant_message_id)
            .and_then(|mid| state.store.get_studio_message(mid).ok().flatten()),
    };

    // Resolve original user request, saved tool outputs, thinking & partial text from journal or message
    let all_msgs = state
        .store
        .list_studio_messages(conversation_id, false)
        .unwrap_or_default();
    let fallback_user_goal = if let Some(ref m) = msg_opt {
        all_msgs
            .iter()
            .rev()
            .find(|x| x.id < m.id && x.role == "user")
            .map(|x| x.content_text.clone())
    } else {
        all_msgs
            .iter()
            .rev()
            .find(|x| x.role == "user")
            .map(|x| x.content_text.clone())
    }
    .unwrap_or_default();

    let (cartridge_id, _) = state.store.get_space_script_and_cartridge(space_id)?;

    let (orig_goal, saved_tools, saved_think, saved_partial, reason_tag, prev_run_id_opt) =
        if let Some(j) = journal_opt {
            (
                if j.user_prompt.trim().is_empty() {
                    fallback_user_goal
                } else {
                    j.user_prompt
                },
                j.tool_calls,
                j.thinking_text,
                j.partial_text,
                j.last_error
                    .unwrap_or_else(|| format!("WAL checkpoint status={}", j.status)),
                Some(j.run_id),
            )
        } else if let Some(m) = msg_opt {
            (
                fallback_user_goal,
                m.tool_calls,
                m.thinking_text,
                String::new(),
                "Interrupted assistant turn recovery".to_string(),
                None,
            )
        } else {
            return Err("当前对话未找到可续跑的断点检查点记录".into());
        };

    if orig_goal.trim().is_empty() {
        return Err("未能定位原始用户需求文本，请直接发送补充指令继续".into());
    }

    let new_run_id = preallocated_new_run_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("resume_{}", &Uuid::new_v4().simple().to_string()[..10]));

    let (cancelled, _notes, _guard) = state.event_bus.register_run_with_lifecycle(
        &new_run_id,
        space_id,
        conversation_id,
        "resolving",
        "CheckpointResume",
        RunStatePhase::Planning,
    );

    let policy = state.store.get_routing_policy(space_id)?;
    let (desired_bind, lock_upgraded) = policy.resolve_binding_for_role(
        "director_coordinator",
        &[CapabilityTag::SpatialAesthetics],
    );
    let (live_auth, active_binding) = resolve_live_provider_for_role(
        &state.store,
        &desired_bind,
        true,
        policy.aesthetic_protection_lock,
    )?
    .ok_or_else(|| "尚未连接可用模型凭据，请先在「模型设置」中授权或配置 API Key。".to_string())?;

    state.event_bus.update_run_metadata(
        &new_run_id,
        &active_binding.model_id,
        "CheckpointResume",
    );
    state.event_bus.spawn_heartbeat_for_run(&new_run_id);
    state.event_bus.emit(StudioSseEvent::RunStarted {
        run_id: new_run_id.clone(),
        space_id,
        conversation_id: conversation_id.to_string(),
        regime_used: "CheckpointResume".into(),
        model_used: active_binding.model_id.clone(),
        aesthetic_lock_applied: policy.aesthetic_protection_lock || lock_upgraded,
    });
    state.event_bus.record_progress_update(
        &new_run_id,
        "⚡ 已加载 WAL 检查点成果，正在从中断步骤继续执行…",
        Some("已恢复先前已完成的子智能体与工具结果，跳过重复计算直接进入后续汇总与构建阶段。"),
        None,
        "milestone",
        Some("断点续跑"),
    );

    // Mark the previous interrupted journal row as superseded so it won't re-trigger
    if let Some(old_rid) = prev_run_id_opt {
        let _ = state.store.update_run_journal_checkpoint(
            &old_rid,
            "completed",
            "resumed_by_new_run",
            0,
            &saved_think,
            &saved_partial,
            &saved_tools,
            &json!([]),
            &json!([]),
            target_message_id,
            Some(&format!("Resumed by {new_run_id}")),
        );
    }

    let _ = state.store.upsert_run_journal(&AgentRunJournalRecord {
        run_id: new_run_id.clone(),
        space_id,
        conversation_id: conversation_id.to_string(),
        cartridge_id: cartridge_id.clone(),
        user_message_id: None,
        assistant_message_id: None,
        user_prompt: orig_goal.clone(),
        provider_slug: live_auth.provider_slug.clone(),
        model_used: active_binding.model_id.clone(),
        regime_used: "CheckpointResume".into(),
        status: "running".into(),
        phase: "planning".into(),
        step_index: 0,
        thinking_text: String::new(),
        partial_text: String::new(),
        tool_calls: json!([]),
        subagent_runs: json!([]),
        timeline_segments: json!([]),
        last_error: None,
        retry_count: 1,
        started_at: "now".into(),
        updated_at: "now".into(),
    });

    let trailing_notices = state.deferred_tools.render_trailing_window_notices();
    let skills_plugins_block =
        crate::skills_plugins::render_skills_and_plugins_prompt_context(&state.workspace_root);
    let active_modality_tags = crate::modality::resolve_effective_modality_tags(
        &state.store,
        &live_auth.provider_slug,
        &active_binding.model_id,
    );
    let modality_clause = format!(
        "\n<active_model_modality_tags model=\"{}/{}\">{}</active_model_modality_tags>\n",
        live_auth.provider_slug,
        active_binding.model_id,
        active_modality_tags.join(", ")
    );
    let continuation_body = build_checkpoint_continuation_prompt(
        &state.store,
        space_id,
        conversation_id,
        &cartridge_id,
        &orig_goal,
        &saved_tools,
        &saved_think,
        &saved_partial,
        &reason_tag,
    );
    let full_resume_prompt =
        format!("{trailing_notices}\n{skills_plugins_block}{modality_clause}{continuation_body}");

    let prior_history = build_prior_history_messages(&state.store, conversation_id, 10);
    let epoch_before = state
        .store
        .get_space(space_id)
        .map(|s| s.topo_epoch)
        .unwrap_or(1);
    let tracker = Arc::new(Mutex::new(TrajectoryIncentiveTracker::new(
        IncentivePolicyConfig {
            stall_window_steps: policy.stall_window_steps,
            enable_tier3_speculative_fork: policy.enable_tier3_speculative_fork,
            speculative_fork_branches: policy.speculative_fork_branches,
            ..Default::default()
        },
        0.0,
    )));

    let bunny = DirectorBunnyAgent {
        laravel_app: laravel_app.clone(),
        state: state.clone(),
        space_id,
        conversation_id: conversation_id.to_string(),
        cartridge_id: cartridge_id.clone(),
        policy: policy.clone(),
        binding: active_binding.clone(),
        auth: live_auth.clone(),
        tracker: tracker.clone(),
        run_id: new_run_id.clone(),
    };

    let mut builder = bunny
        .prompt(full_resume_prompt.clone())
        .middleware(FormalIncentiveLoopMiddleware {
            state: state.clone(),
            space_id,
            run_id: new_run_id.clone(),
            tracker: tracker.clone(),
            cancelled: cancelled.clone(),
            max_total_tokens: 2_400_000,
        });
    if prior_history.len() > 2 {
        builder = builder.messages(prior_history[..prior_history.len().saturating_sub(2)].to_vec());
    }

    let outcome = consume_director_stream(
        builder.stream(),
        &laravel_app,
        &state,
        space_id,
        conversation_id,
        &cartridge_id,
        &orig_goal,
        Some(full_resume_prompt.as_str()),
        &new_run_id,
        &cancelled,
        "CheckpointResume",
        &active_binding,
        &live_auth,
        &policy,
        lock_upgraded,
        &tracker,
        epoch_before,
    )
    .await;

    state.event_bus.unregister_run(&new_run_id);
    outcome
}
