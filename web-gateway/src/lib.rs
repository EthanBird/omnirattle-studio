//! OmniRattle v3.0 Cross-Platform Web Gateway & Multi-Agent Control Plane (Built on Laravel Rust 0.5).

pub mod agents;
pub mod assembly_print;
pub mod bambu_printer;
pub mod codex_provider;
pub mod embedded;
pub mod fastcolab_bridge;
pub mod google_oauth_protocols;
pub mod jcode_providers;
pub mod modality;
pub mod native_colab;
pub mod ptc_js;
pub mod rattle_colab;
pub mod routing;
pub mod runtime_bus;
pub mod skills_plugins;
pub mod spatial_probe;
pub mod store;
pub mod token_layer;
pub mod vault;
pub mod web_intel;
pub mod workspace_sandbox;

use agents::{
    StudioRuntimeState, cache_busted_artifact_url, default_workspace_root,
    execute_btw_side_question, execute_streaming_agent_turn_with_run_id,
    process_colab_approval_decision, resume_interrupted_agent_run, resume_paused_tool_approval,
    run_independent_multimodal_verifier,
};
use codex_provider::build_provider_target_with_bus;
use futures_util::StreamExt;
use laravel::Application;
use laravel::ai;
use laravel::axum::{
    Json, Router as AxumRouter,
    extract::{Path as AxumPath, Query, Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::{self, Next as AxumNext},
    response::{
        IntoResponse, Response,
        sse::{Event as AxumSseEvent, KeepAlive, Sse},
    },
    routing::{get, post},
};
use laravel::foundation::ApplicationBuilder;
use omnirattle_cartridge_3d::Cartridge3dStudio;
use omnirattle_cartridge_blood::CartridgeVibeBlood;
use omnirattle_cartridge_pcb::CartridgePcbEda;
use omnirattle_cartridge_spi::{CartridgeRegistry, wire_abi::SharedSceneArena};
use routing::DynamicRoutingPolicy;
use runtime_bus::{RuntimeEventBus, StudioSseEvent};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use store::{MiniAppRecord, StudioStore};
use token_layer::DeferredToolRegistry;
use vault::{
    CHATGPT_CODEX_RESPONSES_BASE_URL, OAuthPkceChallenge, OPENAI_CODEX_PUBLIC_CLIENT_ID,
    OPENAI_OAUTH_AUTHORIZE_URL, OPENAI_OAUTH_TOKEN_URL, discover_local_cli_credentials,
    exchange_oauth_pkce_code,
};

#[derive(Clone)]
pub struct CachedSpaceEval {
    pub script_blake3: String,
    pub compact_observation: String,
    pub warnings: Vec<String>,
    pub potential_score: f64,
    pub watertight_ok: bool,
    pub part_reports: Value,
}

pub struct GatewaySharedContext {
    pub laravel_app: Application,
    pub runtime: Arc<StudioRuntimeState>,
    pub latest_oauth_challenge: Mutex<Option<OAuthPkceChallenge>>,
    pub pending_colab_oauth: Arc<Mutex<Option<fastcolab_bridge::PendingColabWebOAuth>>>,
    pub space_eval_cache: Mutex<HashMap<i64, CachedSpaceEval>>,
    pub cached_fastcolab_status: Mutex<Option<(Instant, Value)>>,
}

pub(crate) static GLOBAL_CTX: OnceLock<Arc<GatewaySharedContext>> = OnceLock::new();

pub fn build_shared_context(root: PathBuf) -> Result<Arc<GatewaySharedContext>, String> {
    let storage_dir = root.join("storage");
    let artifacts_dir = storage_dir.join("artifacts");
    std::fs::create_dir_all(&artifacts_dir).map_err(|e| e.to_string())?;

    let laravel_app = configure()
        .for_testing(&root)
        .with_env(
            "APP_KEY",
            "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        )
        .create();

    let master_key = std::env::var("APP_KEY")
        .unwrap_or_else(|_| "omnirattle-v3-local-dev-master-key-change-in-prod".into());
    let store = Arc::new(StudioStore::open(
        &storage_dir.join("omnirattle.sqlite3"),
        &master_key,
    )?);

    // Prefer repo `vendor/bob` in dev mode; otherwise transparently self-extract embedded `bob` + `fastcolab`!
    let repo_bob_dir = root.join("vendor").join("bob");
    let expected_bob = repo_bob_dir.join(if cfg!(windows) {
        "bob-windows-x86_64.exe"
    } else {
        "bob-linux-x86_64"
    });
    let vendor_bob_dir = if expected_bob.exists() {
        repo_bob_dir
    } else {
        embedded::ensure_embedded_runtime_extracted(&storage_dir)?
    };

    let mut registry = CartridgeRegistry::new();
    registry.register(Arc::new(Cartridge3dStudio::new(&vendor_bob_dir)));
    registry.register(Arc::new(CartridgePcbEda));
    registry.register(Arc::new(CartridgeVibeBlood));

    let runtime = Arc::new(StudioRuntimeState {
        store,
        registry: Arc::new(registry),
        arena: Arc::new(SharedSceneArena::new()),
        deferred_tools: Arc::new(DeferredToolRegistry::new_builtin_catalog()),
        event_bus: Arc::new(RuntimeEventBus::new()),
        workspace_root: root.clone(),
        artifacts_dir,
        vendor_bob_dir,
        subagent_sessions: Mutex::new(HashMap::new()),
        subagent_waiters: Mutex::new(HashMap::new()),
    });

    Ok(Arc::new(GatewaySharedContext {
        laravel_app,
        runtime,
        latest_oauth_challenge: Mutex::new(None),
        pending_colab_oauth: Arc::new(Mutex::new(None)),
        space_eval_cache: Mutex::new(HashMap::new()),
        cached_fastcolab_status: Mutex::new(None),
    }))
}

pub fn global_context() -> Arc<GatewaySharedContext> {
    GLOBAL_CTX
        .get_or_init(|| {
            build_shared_context(default_workspace_root())
                .expect("Failed initializing OmniRattle Studio context")
        })
        .clone()
}

async fn build_space_view(
    ctx: &GatewaySharedContext,
    space_id: i64,
    force_regenerate_preview: bool,
) -> Value {
    let space_rec = match ctx.runtime.store.get_space(space_id) {
        Ok(s) => s,
        Err(_) => return json!({ "space_id": space_id }),
    };
    let actual_id = space_rec.id;
    let cart_id = space_rec.cartridge_id.clone();
    let script = space_rec.primary_script.clone();
    let script_hash = blake3::hash(script.as_bytes()).to_hex().to_string();

    let dir = &ctx.runtime.artifacts_dir;
    let primary_artifact_exists = match cart_id.as_str() {
        "pcb-eda" => dir.join(format!("space_{actual_id}_pcb.svg")).exists(),
        "vibe-blood" => dir.join(format!("space_{actual_id}_blood_app.html")).exists(),
        _ => dir.join(format!("space_{actual_id}_live.glb")).exists(),
    };
    let preview_exists = cart_id != "3d-studio"
        || dir.join(format!("space_{actual_id}_preview.png")).exists();

    let cached_hit = if !force_regenerate_preview && primary_artifact_exists && preview_exists {
        ctx.space_eval_cache
            .lock()
            .ok()
            .and_then(|map| map.get(&actual_id).cloned())
            .filter(|entry| entry.script_blake3 == script_hash)
    } else {
        None
    };

    let (compact_obs, warnings, potential_score, watertight_ok, part_reports) =
        if let Some(hit) = cached_hit {
            (
                hit.compact_observation,
                hit.warnings,
                hit.potential_score,
                hit.watertight_ok,
                hit.part_reports,
            )
        } else {
            let need_preview = force_regenerate_preview || !preview_exists;
            let cart = ctx
                .runtime
                .registry
                .get(&cart_id)
                .or_else(|| ctx.runtime.registry.default_cartridge());

            let mut c_obs = String::new();
            let mut warns = Vec::new();
            let mut pot_score = space_rec.last_potential;
            let mut wt_ok = true;
            let mut parts_val = Value::Array(Vec::new());

            if let Some(c) = cart {
                if let Ok(diff) = c
                    .evaluate_and_score_potential(
                        actual_id as u64,
                        &script,
                        need_preview,
                        &ctx.runtime.artifacts_dir,
                    )
                    .await
                {
                    c_obs = diff.compact_observation;
                    warns = diff.warnings;
                    pot_score = diff.potential.phi_total();
                    wt_ok = diff.ok && diff.potential.leaky_or_unrouted_count == 0;
                }
            }

            if cart_id == "3d-studio" {
                let c3d = Cartridge3dStudio::new(&ctx.runtime.vendor_bob_dir);
                if let Ok((parts, _)) = c3d.inspect_parts_and_visibility(&script).await {
                    parts_val = serde_json::to_value(parts).unwrap_or_else(|_| json!([]));
                }
            }

            if let Ok(mut map) = ctx.space_eval_cache.lock() {
                map.insert(
                    actual_id,
                    CachedSpaceEval {
                        script_blake3: script_hash,
                        compact_observation: c_obs.clone(),
                        warnings: warns.clone(),
                        potential_score: pot_score,
                        watertight_ok: wt_ok,
                        part_reports: parts_val.clone(),
                    },
                );
            }

            (c_obs, warns, pot_score, wt_ok, parts_val)
        };
    let glb_url = cache_busted_artifact_url(dir, &format!("space_{actual_id}_live.glb"));
    let preview_url = cache_busted_artifact_url(dir, &format!("space_{actual_id}_preview.png"));
    let contact_sheet_url =
        cache_busted_artifact_url(dir, &format!("space_{actual_id}_contact_sheet.png"));
    let filmstrip_url =
        cache_busted_artifact_url(dir, &format!("space_{actual_id}_filmstrip.png"));
    let anim_mp4_url = cache_busted_artifact_url(dir, &format!("space_{actual_id}_anim.mp4"));
    let anim_gif_url = cache_busted_artifact_url(dir, &format!("space_{actual_id}_anim.gif"));
    let pcb_svg_url = cache_busted_artifact_url(dir, &format!("space_{actual_id}_pcb.svg"));
    let blood_html_url =
        cache_busted_artifact_url(dir, &format!("space_{actual_id}_blood_app.html"));
    let choreography = if cart_id == "3d-studio" {
        serde_json::to_value(omnirattle_cartridge_3d::parse_choreography_metadata(&script))
            .unwrap_or(Value::Null)
    } else {
        Value::Null
    };

    let (active_constraints, _) = ctx
        .runtime
        .store
        .active_constraints_capped_500_tok(actual_id)
        .unwrap_or_default();
    let all_constraints = ctx
        .runtime
        .store
        .list_all_constraints(actual_id)
        .unwrap_or_default();
    let revisions = ctx
        .runtime
        .store
        .list_space_revisions(actual_id, 20)
        .unwrap_or_default();

    let assembly_manifest = if cart_id == "3d-studio" {
        let parsed_parts: Vec<omnirattle_cartridge_3d::BobPartReport> =
            serde_json::from_value(part_reports.clone()).unwrap_or_default();
        serde_json::to_value(assembly_print::synthesize_assembly_manifest(
            &ctx.runtime.workspace_root,
            actual_id,
            &script,
            &parsed_parts,
        ))
        .unwrap_or(Value::Null)
    } else {
        Value::Null
    };

    let last_print_layout = if cart_id == "3d-studio" {
        let layout_file = workspace_sandbox::space_workspace_dir(&ctx.runtime.workspace_root, actual_id)
            .join("plates")
            .join("last_print_layout.json");
        std::fs::read_to_string(layout_file)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .unwrap_or(Value::Null)
    } else {
        Value::Null
    };

    json!({
        "space_id": actual_id,
        "slug": space_rec.slug,
        "title": space_rec.title,
        "cartridge_id": cart_id,
        "epochs": {
            "topo_epoch": space_rec.topo_epoch,
            "track_epoch": space_rec.track_epoch,
            "mat_epoch": space_rec.mat_epoch,
        },
        "compaction_window_id": space_rec.compaction_window_id,
        "primary_script": script,
        "track_keyframes": space_rec.track_keyframes_json,
        "human_anchors": space_rec.human_anchors_json,
        "compact_observation": compact_obs,
        "parts": part_reports,
        "assembly_manifest": assembly_manifest,
        "last_print_layout": last_print_layout,
        "spatial_probes": spatial_probe::load_saved_probe_gallery(&ctx.runtime.workspace_root, actual_id),
        "warnings": warnings,
        "potential_score": potential_score,
        "watertight_ok": watertight_ok,
        "glb_url": glb_url,
        "preview_url": preview_url,
        "contact_sheet_url": contact_sheet_url,
        "filmstrip_url": filmstrip_url,
        "choreography": choreography,
        "anim_mp4_url": anim_mp4_url,
        "anim_gif_url": anim_gif_url,
        "pcb_svg_url": pcb_svg_url,
        "blood_html_url": blood_html_url,
        "active_constraints": active_constraints,
        "all_constraints": all_constraints,
        "revisions": revisions,
    })
}

/// Cross-Origin Resource Sharing (CORS) middleware enabling full Frontend-Backend Separation
/// across independent ports (`localhost:5173` -> `:8787`), Docker containers, or remote Linux servers.
async fn decoupled_cors_middleware(req: Request, next: AxumNext) -> Response {
    let configured_origin = std::env::var("OMNIRATTLE_CORS_ORIGIN").ok();
    let req_origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);

    let allow_origin = configured_origin
        .or(req_origin)
        .unwrap_or_else(|| "*".to_string());

    if req.method() == Method::OPTIONS {
        let mut preflight = StatusCode::NO_CONTENT.into_response();
        let headers = preflight.headers_mut();
        if let Ok(hv) = HeaderValue::from_str(&allow_origin) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, hv);
        }
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS"),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static(
                "Content-Type, Authorization, Accept, Cache-Control, X-Requested-With, X-OmniRattle-Key",
            ),
        );
        headers.insert(
            header::ACCESS_CONTROL_MAX_AGE,
            HeaderValue::from_static("86400"),
        );
        return preflight;
    }

    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();
    if let Ok(hv) = HeaderValue::from_str(&allow_origin) {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, hv);
    }
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("Content-Type, Content-Length"),
    );
    resp
}

pub fn build_axum_router(ctx: Arc<GatewaySharedContext>) -> AxumRouter {
    rattle_colab::spawn_background_rattle_lease_reaper(ctx.runtime.workspace_root.clone());
    AxumRouter::new()
        .route("/", get(serve_embedded_root))
        .route("/index.html", get(serve_embedded_root))
        .route("/api/health", get(api_service_health))
        .route("/up", get(|| async { "OK" }))
        .route("/artifacts/{file}", get(serve_generated_artifact))
        .route("/downloads/{space_id}/{file}", get(serve_downloaded_file))
        .route("/uploads/{space_id}/{file}", get(serve_uploaded_file))
        // Bootstrap, Workspaces, Revisions & Multi-Conversations
        .route("/api/bootstrap", get(api_bootstrap))
        .route("/api/spaces/switch", get(api_space_switch))
        .route("/api/conversations/thread", get(api_conversation_thread))
        .route("/api/events/subscribe", get(api_events_subscribe))
        .route("/api/spaces/create", post(api_space_create))
        .route("/api/spaces/duplicate", post(api_space_duplicate))
        .route("/api/spaces/rename", post(api_space_rename))
        .route("/api/spaces/delete", post(api_space_delete))
        .route("/api/spaces/restore-revision", post(api_space_restore_revision))
        .route("/api/conversations/create", post(api_conversation_create))
        .route("/api/conversations/rename", post(api_conversation_rename))
        .route("/api/conversations/delete", post(api_conversation_delete))
        .route("/api/conversations/truncate", post(api_conversation_truncate))
        // Dual-Surface Co-Editing, Local GPU Animation, CAD Export & Mini-Apps
        .route("/api/studio/eval", post(api_studio_eval))
        .route("/api/studio/tracks", post(api_studio_save_tracks))
        .route("/api/studio/constraints", post(api_add_constraint))
        .route("/api/studio/constraints/close", post(api_close_constraint))
        .route("/api/studio/render-local-video", post(api_render_local_video))
        .route("/api/studio/contact-sheet", post(api_render_contact_sheet))
        .route("/api/studio/filmstrip", post(api_render_filmstrip))
        .route("/api/studio/spatial-diagnose", post(api_spatial_diagnose))
        .route("/api/studio/spatial-probe", post(api_spatial_probe))
        .route("/api/studio/spatial-probes", get(api_list_spatial_probes))
        .route("/api/studio/export-cad", post(api_export_cad))
        .route("/api/studio/verify", post(api_run_verifier))
        .route("/api/studio/miniapps/instantiate", post(api_miniapp_instantiate))
        .route("/api/studio/miniapps/register", post(api_miniapp_register))
        // Real-Time Multi-Agent Loop, Active Run State Machine, Approvals, Steering, `/btw`, `/compact` & Swarm Tasks
        .route("/api/agent/run", post(api_agent_run))
        .route("/api/agent/runs/active", get(api_agent_active_runs))
        .route("/api/agent/runs/resume", post(api_agent_resume_run))
        .route("/api/agent/approve-tool", post(api_agent_approve_tool))
        .route("/api/agent/steer", post(api_agent_steer))
        .route("/api/agent/btw", post(api_agent_btw))
        .route("/api/agent/compact", post(api_agent_compact))
        .route("/api/agent/tasks/cancel", post(api_agent_cancel_task))
        // Live Web Search, Technical Documentation Lookup, `taehnkim/webxtract` Extraction, File Download, Multimodal Inspect & Colab Rattle Prover
        .route("/api/web/search", post(api_web_search))
        .route("/api/web/docs", post(api_web_docs))
        .route("/api/web/extract", post(api_web_extract))
        .route("/api/web/download", post(api_web_download))
        .route("/api/media/upload", post(api_media_upload))
        .route("/api/media/inspect", post(api_media_inspect))
        .route("/api/rattle/verify", post(api_rattle_verify))
        .route("/api/rattle/lease", get(api_rattle_lease_status))
        .route("/api/rattle/release", post(api_rattle_release_lease))
        // Zero-Shell Project Workspace VFS, Native 3D/Data File Analyzer & Embedded TypeScript + `math3d` Runner
        .route("/api/workspace/files", get(api_workspace_list_files))
        .route("/api/workspace/file", get(api_workspace_read_file))
        .route("/api/workspace/file/write", post(api_workspace_write_file))
        .route("/api/workspace/file/delete", post(api_workspace_delete_file))
        .route("/api/workspace/file/analyze", post(api_workspace_analyze_file))
        .route("/api/workspace/run-code", post(api_workspace_run_code))
        .route("/api/workspace/eval-target", post(api_workspace_eval_target))
        // Assembly Part Decomposition, Real-Time Exploded View, 3D Printing Build Plates (`.3mf`), Slicer CLI & Bambu Lab P2S Direct LAN Control
        .route("/api/print3d/manifest", get(api_print3d_get_manifest).post(api_print3d_save_manifest))
        .route("/api/print3d/decompose", post(api_print3d_decompose_parts))
        .route("/api/print3d/layout", post(api_print3d_layout_plates))
        .route("/api/print3d/slicers", get(api_print3d_detect_slicers))
        .route("/api/print3d/slice", post(api_print3d_run_slicer))
        .route("/api/print3d/printers", get(api_print3d_list_printers).post(api_print3d_save_printer))
        .route("/api/print3d/printers/delete", post(api_print3d_delete_printer))
        .route("/api/print3d/printers/discover", post(api_print3d_discover_printers))
        .route("/api/print3d/printers/status", get(api_print3d_printer_status))
        .route("/api/print3d/printers/control", post(api_print3d_printer_control))
        .route("/api/print3d/printers/dispatch", post(api_print3d_printer_dispatch))
        // Skills (`SKILL.md`) & Hot-Pluggable Plugin Manager (GitHub / URL / Featured Catalog)
        .route("/api/extensions/catalog", get(api_extensions_catalog))
        .route("/api/skills/detail", get(api_skill_detail))
        .route("/api/skills/save", post(api_skill_save))
        .route("/api/skills/toggle", post(api_skill_toggle))
        .route("/api/skills/delete", post(api_skill_delete))
        .route("/api/plugins/install", post(api_plugin_install))
        .route("/api/plugins/toggle", post(api_plugin_toggle))
        .route("/api/plugins/uninstall", post(api_plugin_uninstall))
        // Model Auth Vault, Real OAuth PKCE, Local CLI Import, Live Ping & Routing Policy
        .route("/api/models/oauth/start", post(api_oauth_start))
        .route("/api/models/oauth/complete", post(api_oauth_complete))
        .route("/api/models/scan-local-cli", get(api_scan_local_cli))
        .route("/api/models/import-local-cli", post(api_import_local_cli))
        .route("/api/models/credentials", post(api_save_credentials))
        .route("/api/models/options", post(api_update_provider_options))
        .route("/api/models/fetch-models", post(api_fetch_provider_models))
        .route("/api/models/transport-telemetry", get(api_transport_telemetry))
        .route("/api/models/disconnect", post(api_disconnect_provider))
        .route("/api/models/test", post(api_test_provider))
        .route("/api/models/routing-policy", post(api_save_routing_policy))
        // Compute Fabric (Local GPU, Remote SSH Rattle Builders, FastColab & Colab Multi-GPU)
        .route("/api/compute/local-hardware", get(api_local_hardware))
        .route("/api/compute/ssh-nodes", post(api_add_ssh_node))
        .route("/api/compute/ssh-delete", post(api_delete_ssh_node))
        .route("/api/compute/ssh-test", post(api_test_ssh_node))
        .route("/api/compute/fastcolab/status", get(api_fastcolab_status))
        .route("/api/compute/fastcolab/auth/start", post(api_fastcolab_auth_start))
        .route("/api/compute/fastcolab/auth/complete", post(api_fastcolab_auth_complete))
        .route("/api/compute/fastcolab/sync", post(api_fastcolab_sync))
        .route("/api/colab/status", get(api_colab_status))
        .route("/api/colab/emergency-release", post(api_colab_emergency_release))
        .route("/api/colab/approve", post(api_colab_approve))
        .fallback(get(serve_embedded_spa_fallback))
        .layer(middleware::from_fn(decoupled_cors_middleware))
        .with_state(ctx)
}

pub fn configure() -> ApplicationBuilder {
    Application::configure().with_routing(|routing, _| {
        routing.health("/up");
    })
}

async fn api_service_health(State(ctx): State<Arc<GatewaySharedContext>>) -> Json<Value> {
    let cartridges: Vec<&str> = ctx
        .runtime
        .registry
        .list_descriptors()
        .into_iter()
        .map(|d| d.id)
        .collect();
    Json(json!({
        "ok": true,
        "service": "omnirattle-studio",
        "embedded_frontend": embedded::has_embedded_frontend(),
        "version": env!("CARGO_PKG_VERSION"),
        "deferred_tools_count": ctx.runtime.deferred_tools.tool_count(),
        "cartridges": cartridges,
    }))
}

async fn serve_embedded_root(
    State(ctx): State<Arc<GatewaySharedContext>>,
    req: Request,
) -> Response {
    if let Some((mime, bytes, cache)) = embedded::lookup_embedded_frontend("index.html") {
        let mut resp = Response::new(bytes.into());
        resp.headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
        resp.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
        return resp;
    }
    let _ = req;
    api_service_health(State(ctx)).await.into_response()
}

async fn serve_embedded_spa_fallback(req: Request) -> Response {
    let path = req.uri().path();
    if path.starts_with("/api/") {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": format!("API route not found: {path}") })),
        )
            .into_response();
    }
    if let Some((mime, bytes, cache)) = embedded::lookup_embedded_frontend(path) {
        let mut resp = Response::new(bytes.into());
        resp.headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
        resp.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
        return resp;
    }
    StatusCode::NOT_FOUND.into_response()
}

async fn serve_generated_artifact(
    State(ctx): State<Arc<GatewaySharedContext>>,
    AxumPath(file): AxumPath<String>,
) -> Response {
    let clean = PathBuf::from(&file);
    if clean.components().count() != 1 {
        return StatusCode::BAD_REQUEST.into_response();
    }
    serve_static_file(&ctx.runtime.artifacts_dir.join(&file)).await
}

async fn serve_downloaded_file(
    State(ctx): State<Arc<GatewaySharedContext>>,
    AxumPath((space_id, file)): AxumPath<(i64, String)>,
) -> Response {
    let clean = PathBuf::from(&file);
    if clean.components().count() != 1 {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let path = ctx
        .runtime
        .workspace_root
        .join("storage")
        .join("downloads")
        .join(format!("space_{}", space_id.max(1)))
        .join(&file);
    serve_static_file(&path).await
}

async fn serve_uploaded_file(
    State(ctx): State<Arc<GatewaySharedContext>>,
    AxumPath((space_id, file)): AxumPath<(i64, String)>,
) -> Response {
    let clean = PathBuf::from(&file);
    if clean.components().count() != 1 {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let path = ctx
        .runtime
        .workspace_root
        .join("storage")
        .join("uploads")
        .join(format!("space_{}", space_id.max(1)))
        .join(&file);
    serve_static_file(&path).await
}

async fn serve_static_file(path: &std::path::Path) -> Response {
    let Ok(bytes) = tokio::fs::read(path).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = match ext.as_str() {
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "html" => "text/html; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "md" | "txt" | "rt" | "antt" | "pipe" => "text/plain; charset=utf-8",
        "glb" => "model/gltf-binary",
        "stl" => "model/stl",
        "obj" => "text/plain; charset=utf-8",
        "3mf" => "model/3mf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "svg" => "image/svg+xml",
        "csv" => "text/csv; charset=utf-8",
        _ => "application/octet-stream",
    };
    ([(header::CONTENT_TYPE, mime)], bytes).into_response()
}

// ==================== SSE Live Event Bus Endpoint ====================

async fn api_events_subscribe(
    State(ctx): State<Arc<GatewaySharedContext>>,
) -> Sse<impl futures_util::Stream<Item = Result<AxumSseEvent, Infallible>>> {
    // Immediately emit `ActiveRunsSnapshot` on stream open so reconnected tabs / F5 reloads / LAN devices
    // instantly rehydrate spinning conversation indicators, run phases, and segmented thoughts!
    let initial_runs = ctx.runtime.event_bus.list_active_runs();
    let init_payload = serde_json::to_string(&StudioSseEvent::ActiveRunsSnapshot {
        runs: initial_runs,
    })
    .unwrap_or_else(|_| "{}".into());
    let init_ev = AxumSseEvent::default()
        .event("studio_event")
        .data(init_payload);

    let rx = ctx.runtime.event_bus.subscribe();
    let live_stream = futures_util::stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    let payload = serde_json::to_string(&ev).unwrap_or_else(|_| "{}".into());
                    let sse_ev = AxumSseEvent::default().event("studio_event").data(payload);
                    return Some((Ok(sse_ev), rx));
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
            }
        }
    });
    let combined = futures_util::stream::once(async move { Ok(init_ev) })
        .chain(futures_util::StreamExt::boxed(live_stream));
    Sse::new(combined).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(10))
            .text("keepalive"),
    )
}

// ==================== Bootstrap, Spaces & Conversations ====================

async fn api_bootstrap(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let spaces = ctx.runtime.store.list_spaces().unwrap_or_default();
    let requested_sid = q
        .get("space_id")
        .and_then(|s| s.parse::<i64>().ok())
        .or_else(|| spaces.first().map(|s| s.id))
        .unwrap_or(1);

    let space = build_space_view(&ctx, requested_sid, false).await;
    let actual_sid = space["space_id"].as_i64().unwrap_or(requested_sid);

    let conversations = ctx
        .runtime
        .store
        .list_conversations(actual_sid)
        .unwrap_or_default();
    let active_conv_id = q
        .get("conversation_id")
        .cloned()
        .filter(|cid| conversations.iter().any(|c| &c.id == cid))
        .or_else(|| conversations.first().map(|c| c.id.clone()))
        .unwrap_or_else(|| {
            ctx.runtime
                .store
                .ensure_default_conversation(actual_sid)
                .map(|c| c.id)
                .unwrap_or_default()
        });

    let messages = ctx
        .runtime
        .store
        .list_studio_messages(&active_conv_id, false)
        .unwrap_or_default();
    let archived_segments = ctx
        .runtime
        .store
        .retrieve_archived_transcripts(actual_sid, "", 20)
        .unwrap_or_default();
    let bunny_tasks = ctx
        .runtime
        .store
        .list_bunny_tasks(actual_sid, 25)
        .unwrap_or_default();
    let mini_apps = ctx.runtime.store.list_mini_apps(None).unwrap_or_default();
    let cartridges = ctx.runtime.registry.list_descriptors();
    let providers = ctx
        .runtime
        .store
        .list_provider_summaries()
        .unwrap_or_default();
    let detected_local_clis: Vec<_> = discover_local_cli_credentials()
        .into_iter()
        .map(|c| c.meta)
        .collect();
    let policy = ctx
        .runtime
        .store
        .get_routing_policy(actual_sid)
        .unwrap_or_default();
    let compute_nodes = ctx.runtime.store.list_compute_nodes().unwrap_or_default();
    let colab_jobs = ctx.runtime.store.list_colab_jobs().unwrap_or_default();
    let reward_history = ctx
        .runtime
        .store
        .list_trajectory_rewards(actual_sid, 40)
        .unwrap_or_default();

    let conversations_by_space = ctx
        .runtime
        .store
        .list_all_conversations_by_space()
        .unwrap_or_default();
    let fastcolab_status = {
        let cached = ctx
            .cached_fastcolab_status
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .filter(|(ts, _)| ts.elapsed() < Duration::from_secs(30))
            .map(|(_, val)| val);
        if let Some(hit) = cached {
            hit
        } else {
            let fresh = serde_json::to_value(
                fastcolab_bridge::inspect_fastcolab_status(&ctx.runtime.workspace_root).await,
            )
            .unwrap_or(Value::Null);
            if let Ok(mut g) = ctx.cached_fastcolab_status.lock() {
                *g = Some((Instant::now(), fresh.clone()));
            }
            fresh
        }
    };
    let transport_telemetry = jcode_providers::snapshot_transport_telemetry();
    let active_runs = ctx.runtime.event_bus.list_active_runs();
    let skills = skills_plugins::list_skills(&ctx.runtime.workspace_root, true);
    let installed_plugins = skills_plugins::list_installed_plugins(&ctx.runtime.workspace_root);
    let model_modality_catalog = modality::build_modality_catalog_snapshot(&ctx.runtime.store);

    Json(json!({
        "cartridges": cartridges,
        "spaces": spaces,
        "space": space,
        "conversations": conversations,
        "conversations_by_space": conversations_by_space,
        "active_conversation_id": active_conv_id,
        "active_runs": active_runs,
        "skills": skills,
        "installed_plugins": installed_plugins,
        "messages": messages,
        "archived_segments": archived_segments,
        "bunny_tasks": bunny_tasks,
        "mini_apps": mini_apps,
        "deferred_tools": ctx.runtime.deferred_tools.list_all(),
        "providers": providers,
        "provider_catalog": jcode_providers::JCODE_PROVIDER_CATALOG,
        "model_modality_catalog": model_modality_catalog,
        "transport_telemetry": transport_telemetry,
        "fastcolab_status": fastcolab_status,
        "detected_local_clis": detected_local_clis,
        "routing_policy": policy,
        "compute_nodes": compute_nodes,
        "colab_jobs": colab_jobs,
        "reward_history": reward_history,
    }))
}

/// Sub-millisecond conversation switch endpoint within the active project (pure indexed SQLite read, zero subprocesses).
async fn api_conversation_thread(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let cid = q.get("conversation_id").cloned().unwrap_or_default();
    let messages = ctx
        .runtime
        .store
        .list_studio_messages(&cid, false)
        .unwrap_or_default();
    let active_run = ctx.runtime.event_bus.active_run_for_conversation(&cid);
    Json(json!({
        "ok": true,
        "conversation_id": cid,
        "messages": messages,
        "active_run": active_run,
    }))
}

/// Fast cross-project switch endpoint (~1-2 ms via `space_eval_cache`, skipping vault/CLI/FastColab scans).
async fn api_space_switch(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let requested_sid = q
        .get("space_id")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(1);
    let space = build_space_view(&ctx, requested_sid, false).await;
    let actual_sid = space["space_id"].as_i64().unwrap_or(requested_sid);

    let conversations = ctx
        .runtime
        .store
        .list_conversations(actual_sid)
        .unwrap_or_default();
    let active_conv_id = q
        .get("conversation_id")
        .cloned()
        .filter(|cid| conversations.iter().any(|c| &c.id == cid))
        .or_else(|| conversations.first().map(|c| c.id.clone()))
        .unwrap_or_else(|| {
            ctx.runtime
                .store
                .ensure_default_conversation(actual_sid)
                .map(|c| c.id)
                .unwrap_or_default()
        });
    let messages = ctx
        .runtime
        .store
        .list_studio_messages(&active_conv_id, false)
        .unwrap_or_default();
    let bunny_tasks = ctx
        .runtime
        .store
        .list_bunny_tasks(actual_sid, 25)
        .unwrap_or_default();
    let policy = ctx
        .runtime
        .store
        .get_routing_policy(actual_sid)
        .unwrap_or_default();
    let colab_jobs = ctx.runtime.store.list_colab_jobs().unwrap_or_default();

    Json(json!({
        "ok": true,
        "space": space,
        "conversations": conversations,
        "active_conversation_id": active_conv_id,
        "messages": messages,
        "bunny_tasks": bunny_tasks,
        "routing_policy": policy,
        "colab_jobs": colab_jobs,
    }))
}

#[derive(Deserialize)]
struct CreateSpaceInput {
    title: String,
    cartridge_id: String,
    initial_script: Option<String>,
}

async fn api_space_create(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<CreateSpaceInput>,
) -> Json<Value> {
    match ctx.runtime.store.create_space(
        &input.title,
        &input.cartridge_id,
        input.initial_script.as_deref(),
    ) {
        Ok(rec) => {
            let _ = ctx.runtime.store.ensure_default_conversation(rec.id);
            let space = build_space_view(&ctx, rec.id, true).await;
            Json(json!({ "ok": true, "space": space }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct DuplicateSpaceInput {
    space_id: i64,
}

async fn api_space_duplicate(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<DuplicateSpaceInput>,
) -> Json<Value> {
    match ctx.runtime.store.duplicate_space(input.space_id) {
        Ok(rec) => {
            let space = build_space_view(&ctx, rec.id, true).await;
            Json(json!({ "ok": true, "space": space }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct RenameSpaceInput {
    space_id: i64,
    title: String,
}

async fn api_space_rename(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<RenameSpaceInput>,
) -> Json<Value> {
    let res = ctx.runtime.store.rename_space(input.space_id, &input.title);
    Json(json!({ "ok": res.is_ok() }))
}

#[derive(Deserialize)]
struct DeleteSpaceInput {
    space_id: i64,
}

async fn api_space_delete(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<DeleteSpaceInput>,
) -> Json<Value> {
    match ctx.runtime.store.delete_space(input.space_id) {
        Ok(()) => Json(json!({ "ok": true })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct RestoreRevisionInput {
    space_id: i64,
    revision_id: i64,
}

async fn api_space_restore_revision(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<RestoreRevisionInput>,
) -> Json<Value> {
    match ctx
        .runtime
        .store
        .restore_space_revision(input.space_id, input.revision_id)
    {
        Ok(_) => {
            let space = build_space_view(&ctx, input.space_id, true).await;
            Json(json!({ "ok": true, "space": space }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct CreateConversationInput {
    space_id: i64,
    title: Option<String>,
}

async fn api_conversation_create(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<CreateConversationInput>,
) -> Json<Value> {
    let existing = ctx
        .runtime
        .store
        .list_conversations(input.space_id)
        .unwrap_or_default();
    let max_num = existing
        .iter()
        .filter_map(|c| {
            c.title
                .rsplit_once('#')
                .and_then(|(_, n)| n.trim().parse::<usize>().ok())
        })
        .max()
        .unwrap_or(existing.len());
    let title = input
        .title
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("新对话 #{}", max_num.max(existing.len()) + 1));
    match ctx.runtime.store.create_conversation(input.space_id, &title) {
        Ok(conv) => Json(json!({ "ok": true, "conversation": conv })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct RenameConversationInput {
    conversation_id: String,
    title: String,
}

async fn api_conversation_rename(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<RenameConversationInput>,
) -> Json<Value> {
    match ctx
        .runtime
        .store
        .rename_conversation(&input.conversation_id, &input.title)
    {
        Ok(()) => Json(json!({ "ok": true })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct DeleteConversationInput {
    space_id: i64,
    conversation_id: String,
}

async fn api_conversation_delete(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<DeleteConversationInput>,
) -> Json<Value> {
    match ctx
        .runtime
        .store
        .delete_conversation(input.space_id, &input.conversation_id)
    {
        Ok(fallback_conv) => Json(json!({ "ok": true, "active_conversation": fallback_conv })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct TruncateConversationInput {
    conversation_id: String,
    from_message_id: i64,
}

async fn api_conversation_truncate(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<TruncateConversationInput>,
) -> Json<Value> {
    match ctx
        .runtime
        .store
        .truncate_conversation_from_message(&input.conversation_id, input.from_message_id)
    {
        Ok(()) => Json(json!({ "ok": true })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

// ==================== Dual-Surface Studio, Local GPU Video, CAD & Mini-Apps ====================

#[derive(Deserialize)]
struct EvalInput {
    space_id: i64,
    cartridge_id: String,
    script: String,
    generate_preview: bool,
}

async fn api_studio_eval(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<EvalInput>,
) -> Json<Value> {
    let ep = ctx
        .runtime
        .store
        .update_space_script_and_potential(
            input.space_id,
            &input.cartridge_id,
            &input.script,
            0.0,
        )
        .unwrap_or(1);
    let snap = ctx.runtime.arena.get_or_init(input.space_id as u64);
    let _ = ctx.runtime.arena.commit_subdomain_mutation(
        input.space_id as u64,
        0,
        snap.epochs,
        &input.script,
        0.0,
    );
    let space = build_space_view(&ctx, input.space_id, input.generate_preview).await;
    let _ = ctx.runtime.store.record_space_revision(
        input.space_id,
        ep,
        "human_coeditor",
        "双表面源码手动协同更新",
        &input.script,
        space["potential_score"].as_f64().unwrap_or(0.0),
        space["watertight_ok"].as_bool().unwrap_or(true),
        space["compact_observation"].as_str().unwrap_or(""),
    );
    let refreshed = build_space_view(&ctx, input.space_id, false).await;
    Json(json!({ "ok": true, "space": refreshed }))
}

#[derive(Deserialize)]
struct SaveTracksInput {
    space_id: i64,
    tracks: Value,
    human_anchors: Value,
}

async fn api_studio_save_tracks(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<SaveTracksInput>,
) -> Json<Value> {
    let res = ctx.runtime.store.update_space_tracks_and_anchors(
        input.space_id,
        &input.tracks,
        &input.human_anchors,
    );
    Json(json!({ "ok": res.is_ok(), "track_epoch": res.unwrap_or(1) }))
}

#[derive(Deserialize)]
struct ConstraintInput {
    space_id: i64,
    category: String,
    verbatim_rule: String,
}

async fn api_add_constraint(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<ConstraintInput>,
) -> Json<Value> {
    let id = ctx
        .runtime
        .store
        .add_constraint(input.space_id, &input.category, &input.verbatim_rule)
        .unwrap_or(-1);
    Json(json!({ "ok": id > 0, "id": id }))
}

#[derive(Deserialize)]
struct CloseConstraintInput {
    constraint_id: i64,
    reason: Option<String>,
}

async fn api_close_constraint(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<CloseConstraintInput>,
) -> Json<Value> {
    let res = ctx.runtime.store.close_constraint(
        input.constraint_id,
        input.reason.as_deref().unwrap_or("Closed by user in UI"),
    );
    Json(json!({ "ok": res.is_ok() }))
}

#[derive(Deserialize)]
struct LocalVideoRenderInput {
    space_id: i64,
    script: Option<String>,
    frames: Option<u32>,
    fps: Option<u32>,
    spp: Option<u32>,
    size: Option<u32>,
    format: Option<String>,
}

async fn api_render_local_video(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<LocalVideoRenderInput>,
) -> Json<Value> {
    let (_, stored_script) = ctx
        .runtime
        .store
        .get_space_script_and_cartridge(input.space_id)
        .unwrap_or_default();
    let code = input
        .script
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(stored_script);
    let px = input.size.unwrap_or(480);
    let want_mp4 = input.format.as_deref().unwrap_or("mp4") != "gif";
    let c3d = Cartridge3dStudio::new(&ctx.runtime.vendor_bob_dir);
    match c3d
        .render_local_animation(
            input.space_id as u64,
            &code,
            &ctx.runtime.artifacts_dir,
            input.frames.unwrap_or(36),
            input.fps.unwrap_or(24),
            input.spp.unwrap_or(14),
            (px, px),
            want_mp4,
            true,
        )
        .await
    {
        Ok(res) => {
            let fname = res
                .media_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("anim.mp4");
            let url = cache_busted_artifact_url(&ctx.runtime.artifacts_dir, fname);
            Json(json!({
                "ok": true,
                "format": res.format,
                "frames": res.frames,
                "fps": res.fps,
                "used_gpu": res.used_gpu,
                "elapsed_ms": res.elapsed_ms,
                "media_url": url,
            }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct ContactSheetInput {
    space_id: i64,
    script: Option<String>,
    panel_px: Option<u32>,
    spp: Option<u32>,
}

async fn api_render_contact_sheet(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<ContactSheetInput>,
) -> Json<Value> {
    let (_, stored_script) = ctx
        .runtime
        .store
        .get_space_script_and_cartridge(input.space_id)
        .unwrap_or_default();
    let code = input
        .script
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(stored_script);
    let c3d = Cartridge3dStudio::new(&ctx.runtime.vendor_bob_dir);
    match c3d
        .render_4view_contact_sheet(
            input.space_id as u64,
            &code,
            &ctx.runtime.artifacts_dir,
            input.panel_px.unwrap_or(640),
            input.spp.unwrap_or(24),
            true,
        )
        .await
    {
        Ok(sheet) => {
            let url = sheet
                .composite_png_path
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .and_then(|f| cache_busted_artifact_url(&ctx.runtime.artifacts_dir, f));
            Json(json!({
                "ok": true,
                "elapsed_ms": sheet.elapsed_ms,
                "contact_sheet_url": url,
            }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct FilmstripInput {
    space_id: i64,
    script: Option<String>,
    sample_count: Option<usize>,
    duration_sec: Option<f64>,
    panel_px: Option<u32>,
    spp: Option<u32>,
}

async fn api_render_filmstrip(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<FilmstripInput>,
) -> Json<Value> {
    let (_, stored_script) = ctx
        .runtime
        .store
        .get_space_script_and_cartridge(input.space_id)
        .unwrap_or_default();
    let code = input
        .script
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(stored_script);
    let c3d = Cartridge3dStudio::new(&ctx.runtime.vendor_bob_dir);
    match c3d
        .render_animation_filmstrip(
            input.space_id as u64,
            &code,
            &ctx.runtime.artifacts_dir,
            input.sample_count.unwrap_or(6),
            input.duration_sec,
            input.panel_px.unwrap_or(480),
            input.spp.unwrap_or(18),
            true,
        )
        .await
    {
        Ok(res) => {
            let url = res
                .composite_png_path
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .and_then(|f| cache_busted_artifact_url(&ctx.runtime.artifacts_dir, f));
            Json(json!({
                "ok": true,
                "elapsed_ms": res.elapsed_ms,
                "sample_count": res.sample_count,
                "filmstrip_url": url,
                "choreography": res.metadata,
                "kinematics_audit": res.kinematics_audit,
            }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct SpatialDiagnoseApiInput {
    space_id: i64,
    script: Option<String>,
    #[serde(default)]
    clearance_pairs: Vec<spatial_probe::ClearancePairQuery>,
    #[serde(default)]
    section_slices: Vec<spatial_probe::SectionSliceQuery>,
}

async fn api_spatial_diagnose(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<SpatialDiagnoseApiInput>,
) -> Json<Value> {
    let (_, stored_script) = ctx
        .runtime
        .store
        .get_space_script_and_cartridge(input.space_id)
        .unwrap_or_default();
    let code = input
        .script
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(stored_script);
    let req = spatial_probe::SpatialDiagnoseRequest {
        clearance_pairs: input.clearance_pairs,
        section_slices: input.section_slices,
    };
    match spatial_probe::diagnose_spatial_hierarchy_and_occlusion(
        &ctx.runtime.vendor_bob_dir,
        &code,
        &req,
    )
    .await
    {
        Ok(val) => Json(val),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct SpatialProbeApiInput {
    space_id: i64,
    script: Option<String>,
    #[serde(flatten)]
    probe: spatial_probe::SpatialProbeRequest,
}

async fn api_spatial_probe(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<SpatialProbeApiInput>,
) -> Json<Value> {
    let (_, stored_script) = ctx
        .runtime
        .store
        .get_space_script_and_cartridge(input.space_id)
        .unwrap_or_default();
    let code = input
        .script
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(stored_script);
    let policy = ctx
        .runtime
        .store
        .get_routing_policy(input.space_id)
        .unwrap_or_default();
    let resolved = agents::resolve_live_provider_for_role(
        &ctx.runtime.store,
        &policy.matrix.director_coordinator,
        false,
        false,
    )
    .ok()
    .flatten();
    let auth_ref = resolved.as_ref().map(|(a, _)| a);
    let model_ref = resolved.as_ref().map(|(_, b)| b.model_id.as_str());

    match spatial_probe::execute_spatial_probe_render(
        &ctx.runtime.workspace_root,
        &ctx.runtime.vendor_bob_dir,
        &ctx.runtime.artifacts_dir,
        &ctx.runtime.store,
        input.space_id,
        &code,
        &input.probe,
        auth_ref,
        model_ref,
    )
    .await
    {
        Ok(mut val) => {
            let gallery =
                spatial_probe::load_saved_probe_gallery(&ctx.runtime.workspace_root, input.space_id);
            if let Some(obj) = val.as_object_mut() {
                obj.insert(
                    "gallery".into(),
                    serde_json::to_value(gallery).unwrap_or_else(|_| json!([])),
                );
            }
            Json(val)
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn api_list_spatial_probes(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let sid = q
        .get("space_id")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(1);
    let gallery = spatial_probe::load_saved_probe_gallery(&ctx.runtime.workspace_root, sid);
    Json(json!({ "ok": true, "probes": gallery }))
}

#[derive(Deserialize)]
struct ExportCadInput {
    space_id: i64,
    format: String,
    script: Option<String>,
}

async fn api_export_cad(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<ExportCadInput>,
) -> Json<Value> {
    let (_, stored_script) = ctx
        .runtime
        .store
        .get_space_script_and_cartridge(input.space_id)
        .unwrap_or_default();
    let code = input
        .script
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(stored_script);
    let fmt = input.format.trim_start_matches('.').to_lowercase();
    let fname = format!("space_{}_export.{fmt}", input.space_id);
    let out_path = ctx.runtime.artifacts_dir.join(&fname);
    let c3d = Cartridge3dStudio::new(&ctx.runtime.vendor_bob_dir);
    match c3d.export_cad_mesh(&code, &fmt, &out_path, true).await {
        Ok(bytes) => Json(json!({
            "ok": true,
            "format": fmt,
            "bytes": bytes,
            "download_url": cache_busted_artifact_url(&ctx.runtime.artifacts_dir, &fname),
        })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct RunVerifierInput {
    space_id: i64,
    cartridge_id: String,
    goal: String,
}

async fn api_run_verifier(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<RunVerifierInput>,
) -> Json<Value> {
    let rt = ctx.runtime.clone();
    let res = ctx
        .laravel_app
        .scope(async move || {
            run_independent_multimodal_verifier(
                &rt,
                input.space_id,
                &input.cartridge_id,
                &input.goal,
                "manual_verify",
                true,
            )
            .await
        })
        .await;
    match res {
        Ok(rep) => Json(json!({ "ok": true, "report": rep })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct InstantiateMiniAppInput {
    space_id: i64,
    slug: String,
    params: Value,
    apply_to_workspace: Option<bool>,
}

async fn api_miniapp_instantiate(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<InstantiateMiniAppInput>,
) -> Json<Value> {
    match ctx
        .runtime
        .store
        .instantiate_mini_app(&input.slug, &input.params)
    {
        Ok((app, rendered_script)) => {
            let mut space_view = None;
            if input.apply_to_workspace.unwrap_or(true) {
                let ep = ctx
                    .runtime
                    .store
                    .update_space_script_and_potential(
                        input.space_id,
                        &app.cartridge_id,
                        &rendered_script,
                        0.0,
                    )
                    .unwrap_or(1);
                let sv = build_space_view(&ctx, input.space_id, true).await;
                let _ = ctx.runtime.store.record_space_revision(
                    input.space_id,
                    ep,
                    &format!("MiniApp:{}", app.slug),
                    &format!("实例化参数化组件 {}", app.title),
                    &rendered_script,
                    sv["potential_score"].as_f64().unwrap_or(0.0),
                    sv["watertight_ok"].as_bool().unwrap_or(true),
                    sv["compact_observation"].as_str().unwrap_or(""),
                );
                space_view = Some(build_space_view(&ctx, input.space_id, false).await);
            }
            let mini_apps = ctx.runtime.store.list_mini_apps(None).unwrap_or_default();
            Json(json!({
                "ok": true,
                "rendered_script": rendered_script,
                "space": space_view,
                "mini_apps": mini_apps,
            }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn api_miniapp_register(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(app): Json<MiniAppRecord>,
) -> Json<Value> {
    let res = ctx.runtime.store.upsert_mini_app(&app);
    if res.is_ok() {
        // Queue trailing window notice without mutating frozen system prefix (`arXiv:2612.13801` §3.4)
        ctx.runtime.deferred_tools.push_trailing_window_notice(format!(
            "Newly packaged Mini-App available: `{}` ({}) -> invoke via `miniapp_package_and_instantiate`.",
            app.slug, app.title
        ));
    }
    let mini_apps = ctx.runtime.store.list_mini_apps(None).unwrap_or_default();
    Json(json!({ "ok": res.is_ok(), "mini_apps": mini_apps }))
}

// ==================== Multi-Agent Loop, Approvals, Steering, `/btw` & `/compact` ====================

#[derive(Deserialize)]
struct AgentRunInput {
    space_id: i64,
    conversation_id: Option<String>,
    cartridge_id: String,
    prompt: String,
    current_script: String,
    target_part: Option<String>,
    #[serde(default)]
    async_dispatch: Option<bool>,
    #[serde(default)]
    uploaded_media: Vec<String>,
}

async fn api_agent_active_runs(
    State(ctx): State<Arc<GatewaySharedContext>>,
) -> Json<Value> {
    Json(json!({
        "ok": true,
        "runs": ctx.runtime.event_bus.list_active_runs(),
    }))
}

async fn api_agent_run(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<AgentRunInput>,
) -> Json<Value> {
    let resolved_conv = match input.conversation_id.clone().filter(|s| !s.trim().is_empty()) {
        Some(cid) => ctx
            .runtime
            .store
            .list_conversations(input.space_id)
            .unwrap_or_default()
            .into_iter()
            .find(|c| c.id == cid)
            .or_else(|| ctx.runtime.store.ensure_default_conversation(input.space_id).ok()),
        None => ctx.runtime.store.ensure_default_conversation(input.space_id).ok(),
    };
    let resolved_cid = resolved_conv
        .map(|c| c.id)
        .unwrap_or_else(|| input.conversation_id.clone().unwrap_or_default());
    let run_id = format!("run_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]);
    let async_mode = input.async_dispatch.unwrap_or(false);

    // Auto-title immediately on first user turn so the sidebar spinner sits next to the real topic title!
    if !resolved_cid.is_empty() {
        ctx.runtime
            .store
            .auto_title_conversation_if_default(&resolved_cid, &input.prompt);
    }

    let app = ctx.laravel_app.clone();
    let app_inner = ctx.laravel_app.clone();
    let rt = ctx.runtime.clone();
    let cart_id = input.cartridge_id.clone();
    let prompt = if input.uploaded_media.is_empty() {
        input.prompt.clone()
    } else {
        format!(
            "{}\n\n<user_attached_media_files>\n{}\n(Call `inspect_media` on each attached path/URL to examine image, video, or audio content according to model modality tags!)\n</user_attached_media_files>",
            input.prompt,
            input
                .uploaded_media
                .iter()
                .map(|u| format!("- {u}"))
                .collect::<Vec<_>>()
                .join("\n")
        )
    };
    let cur_script = input.current_script.clone();
    let conv_id_opt = if resolved_cid.is_empty() {
        None
    } else {
        Some(resolved_cid.clone())
    };
    let target_part = input.target_part.clone();
    let space_id = input.space_id;
    let run_id_for_task = run_id.clone();

    let prompt_for_title = input.prompt.clone();
    let store_for_title = ctx.runtime.store.clone();
    let async_err_cid = resolved_cid.clone();
    let async_err_sid = space_id;
    let is_async_spawn = async_mode;

    // Execute inside `tokio::spawn` so transient LAN/browser HTTP drops never half-abort an active multi-subagent 3D turn!
    let turn_handle = tokio::spawn(async move {
        let res = app
            .scope(async move || {
                execute_streaming_agent_turn_with_run_id(
                    app_inner,
                    rt,
                    space_id,
                    conv_id_opt,
                    &cart_id,
                    &prompt,
                    &cur_script,
                    target_part.as_deref(),
                    Some(run_id_for_task),
                )
                .await
            })
            .await;
        match &res {
            Ok(out) => {
                store_for_title
                    .auto_title_conversation_if_default(&out.conversation_id, &prompt_for_title);
            }
            Err(err_msg)
                if is_async_spawn
                    && !async_err_cid.is_empty()
                    && !err_msg.starts_with("[PARTIAL_SAVED]") =>
            {
                let _ = store_for_title.append_studio_message(
                    &async_err_cid,
                    async_err_sid,
                    "system",
                    "RuntimeGuard",
                    "error",
                    "RunError",
                    "",
                    &format!("执行异常: {err_msg}"),
                    &json!([]),
                    &json!([]),
                    None,
                    &json!([]),
                    0.0,
                    &json!({}),
                );
            }
            _ => {}
        }
        res
    });

    if async_mode {
        let conversations = ctx
            .runtime
            .store
            .list_conversations(input.space_id)
            .unwrap_or_default();
        let conversations_by_space = ctx
            .runtime
            .store
            .list_all_conversations_by_space()
            .unwrap_or_default();
        return Json(json!({
            "ok": true,
            "async_dispatched": true,
            "run_id": run_id,
            "conversation_id": resolved_cid,
            "conversations": conversations,
            "conversations_by_space": conversations_by_space,
        }));
    }

    let turn_res = match turn_handle.await {
        Ok(r) => r,
        Err(join_err) => Err(format!("Agent task join error: {join_err}")),
    };

    match turn_res {
        Ok(outcome) => {
            ctx.runtime
                .store
                .auto_title_conversation_if_default(&outcome.conversation_id, &input.prompt);
            let space = build_space_view(&ctx, input.space_id, false).await;
            let conversations = ctx
                .runtime
                .store
                .list_conversations(input.space_id)
                .unwrap_or_default();
            let conversations_by_space = ctx
                .runtime
                .store
                .list_all_conversations_by_space()
                .unwrap_or_default();
            let messages = ctx
                .runtime
                .store
                .list_studio_messages(&outcome.conversation_id, false)
                .unwrap_or_default();
            let colab_jobs = ctx.runtime.store.list_colab_jobs().unwrap_or_default();
            let bunny_tasks = ctx
                .runtime
                .store
                .list_bunny_tasks(input.space_id, 25)
                .unwrap_or_default();
            let reward_history = ctx
                .runtime
                .store
                .list_trajectory_rewards(input.space_id, 40)
                .unwrap_or_default();

            Json(json!({
                "ok": true,
                "run_id": outcome.run_id,
                "conversation_id": outcome.conversation_id,
                "message_id": outcome.message_id,
                "reply": outcome.reply,
                "thinking": outcome.thinking,
                "regime_used": outcome.regime_used,
                "model_used": outcome.model_used,
                "aesthetic_lock_applied": outcome.aesthetic_lock_applied,
                "step_reward": outcome.step_reward,
                "pending_approvals": outcome.pending_approvals,
                "pending_approval_job_id": outcome.pending_approval_job_id,
                "verifier_report": outcome.verifier_report,
                "setup_required": outcome.setup_required,
                "space": space,
                "conversations": conversations,
                "conversations_by_space": conversations_by_space,
                "messages": messages,
                "colab_jobs": colab_jobs,
                "bunny_tasks": bunny_tasks,
                "reward_history": reward_history,
            }))
        }
        Err(e) => Json(json!({ "ok": false, "reply": format!("执行异常: {e}"), "error": e })),
    }
}

#[derive(Deserialize)]
struct ResumeRunInput {
    space_id: i64,
    conversation_id: String,
    run_id: Option<String>,
    message_id: Option<i64>,
    async_mode: Option<bool>,
}

async fn api_agent_resume_run(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<ResumeRunInput>,
) -> Json<Value> {
    let async_mode = input.async_mode.unwrap_or(true);
    let new_run_id = format!(
        "resume_{}",
        &uuid::Uuid::new_v4().simple().to_string()[..10]
    );
    if async_mode {
        let _ = ctx.runtime.event_bus.register_run_with_lifecycle(
            &new_run_id,
            input.space_id,
            &input.conversation_id,
            "resuming",
            "CheckpointResume",
            runtime_bus::RunStatePhase::Queued,
        );
    }

    let app = ctx.laravel_app.clone();
    let app_inner = ctx.laravel_app.clone();
    let rt = ctx.runtime.clone();
    let store_err = ctx.runtime.store.clone();
    let sid = input.space_id;
    let cid = input.conversation_id.clone();
    let cid_err = input.conversation_id.clone();
    let target_rid = input.run_id.clone();
    let target_mid = input.message_id;
    let rid_for_task = new_run_id.clone();

    let handle = tokio::spawn(async move {
        let res = app
            .scope(async move || {
                resume_interrupted_agent_run(
                    app_inner,
                    rt,
                    sid,
                    &cid,
                    target_rid.as_deref(),
                    target_mid,
                    Some(rid_for_task),
                )
                .await
            })
            .await;

        if let Err(ref err_msg) = res
            && async_mode
            && !err_msg.starts_with("[PARTIAL_SAVED]")
        {
            let _ = store_err.append_studio_message(
                &cid_err,
                sid,
                "system",
                "RuntimeGuard",
                "error",
                "RunError",
                "",
                &format!("断点续跑异常: {err_msg}"),
                &json!([]),
                &json!([]),
                None,
                &json!([]),
                0.0,
                &json!({}),
            );
        }
        res
    });

    if async_mode {
        return Json(json!({
            "ok": true,
            "async_dispatched": true,
            "run_id": new_run_id,
            "conversation_id": input.conversation_id,
        }));
    }

    match handle.await {
        Ok(Ok(outcome)) => {
            let space = build_space_view(&ctx, input.space_id, false).await;
            let messages = ctx
                .runtime
                .store
                .list_studio_messages(&outcome.conversation_id, false)
                .unwrap_or_default();
            Json(json!({
                "ok": true,
                "run_id": outcome.run_id,
                "conversation_id": outcome.conversation_id,
                "message_id": outcome.message_id,
                "reply": outcome.reply,
                "space": space,
                "messages": messages,
            }))
        }
        Ok(Err(e)) => Json(json!({ "ok": false, "error": e })),
        Err(join_err) => Json(json!({ "ok": false, "error": format!("Join error: {join_err}") })),
    }
}

// ==================== Zero-Shell Project Workspace VFS & TS/JS Runner Endpoints ====================

async fn api_workspace_list_files(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let space_id = q
        .get("space_id")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(1);
    let subpath = q.get("subpath").map(String::as_str);
    match workspace_sandbox::ws_list_files(
        &ctx.runtime.workspace_root,
        &ctx.runtime.artifacts_dir,
        &ctx.runtime.store,
        space_id,
        subpath,
        true,
    ) {
        Ok(v) => Json(v),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn api_workspace_read_file(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let space_id = q
        .get("space_id")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(1);
    let path = q.get("path").map(String::as_str).unwrap_or("scene.pipe");
    let start_line = q.get("start_line").and_then(|s| s.parse::<usize>().ok());
    let end_line = q
        .get("end_line")
        .and_then(|s| s.parse::<usize>().ok())
        .or(Some(20_000));
    match workspace_sandbox::ws_read_file(
        &ctx.runtime.workspace_root,
        &ctx.runtime.artifacts_dir,
        &ctx.runtime.store,
        space_id,
        path,
        start_line,
        end_line,
    ) {
        Ok(v) => Json(v),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct WorkspaceWriteInput {
    space_id: i64,
    path: String,
    content: String,
    #[serde(default)]
    sync_canvas: Option<bool>,
}

async fn api_workspace_write_file(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<WorkspaceWriteInput>,
) -> Json<Value> {
    let write_res = match workspace_sandbox::ws_write_file(
        &ctx.runtime.workspace_root,
        &ctx.runtime.artifacts_dir,
        input.space_id,
        &input.path,
        &input.content,
        true,
    ) {
        Ok(v) => v,
        Err(e) => return Json(json!({ "ok": false, "error": e })),
    };

    let should_sync = input.sync_canvas.unwrap_or(false)
        || matches!(
            input.path.trim(),
            "scene.pipe" | "board.pcb" | "app.blood"
        );
    let mut space_view = Value::Null;
    if should_sync
        && let Ok((cart_id, _)) = ctx
            .runtime
            .store
            .get_space_script_and_cartridge(input.space_id)
    {
        if let Some(cart) = ctx
            .runtime
            .registry
            .get(&cart_id)
            .or_else(|| ctx.runtime.registry.default_cartridge())
            && let Ok(diff) = cart
                .evaluate_and_score_potential(
                    input.space_id as u64,
                    &input.content,
                    true,
                    &ctx.runtime.artifacts_dir,
                )
                .await
            && diff.ok
        {
            let phi = diff.potential.phi_total();
            let wt = diff.potential.leaky_or_unrouted_count == 0;
            if let Ok(ep) = ctx.runtime.store.update_space_script_and_potential(
                input.space_id,
                &cart_id,
                &input.content,
                phi,
            ) {
                let _ = ctx.runtime.store.record_space_revision(
                    input.space_id,
                    ep,
                    "WorkspaceEditor",
                    &format!("保存项目文件 `{}` 同步画布", input.path),
                    &input.content,
                    phi,
                    wt,
                    &diff.compact_observation,
                );
            }
            if let Ok(mut map) = ctx.space_eval_cache.lock() {
                map.remove(&input.space_id);
            }
        }
        space_view = build_space_view(&ctx, input.space_id, false).await;
    }

    Json(json!({
        "ok": true,
        "file": write_res,
        "space": space_view,
    }))
}

#[derive(Deserialize)]
struct WorkspacePathInput {
    space_id: i64,
    path: String,
}

async fn api_workspace_delete_file(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<WorkspacePathInput>,
) -> Json<Value> {
    match workspace_sandbox::ws_delete_file(
        &ctx.runtime.workspace_root,
        &ctx.runtime.artifacts_dir,
        input.space_id,
        &input.path,
    ) {
        Ok(v) => Json(v),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn api_workspace_analyze_file(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<WorkspacePathInput>,
) -> Json<Value> {
    match workspace_sandbox::ws_analyze_file(
        &ctx.runtime.workspace_root,
        &ctx.runtime.artifacts_dir,
        &ctx.runtime.store,
        input.space_id,
        &input.path,
    ) {
        Ok(v) => Json(v),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct WorkspaceRunCodeInput {
    space_id: i64,
    code: Option<String>,
    entry_file: Option<String>,
    timeout_ms: Option<u64>,
}

async fn api_workspace_run_code(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<WorkspaceRunCodeInput>,
) -> Json<Value> {
    let cart_id = ctx
        .runtime
        .store
        .get_space_script_and_cartridge(input.space_id)
        .map(|(c, _)| c)
        .unwrap_or_else(|_| "3d-studio".into());

    let rep = workspace_sandbox::run_workspace_typescript_sandbox(
        &ctx.runtime.workspace_root,
        &ctx.runtime.vendor_bob_dir,
        &ctx.runtime.artifacts_dir,
        input.space_id,
        &cart_id,
        ctx.runtime.store.clone(),
        ctx.runtime.registry.clone(),
        ctx.runtime.deferred_tools.clone(),
        ctx.runtime.arena.clone(),
        input.code.as_deref(),
        input.entry_file.as_deref(),
        input.timeout_ms.unwrap_or(25_000),
    )
    .await;

    let space_view = if rep.scene_mutated {
        if let Ok(mut map) = ctx.space_eval_cache.lock() {
            map.remove(&input.space_id);
        }
        build_space_view(&ctx, input.space_id, false).await
    } else {
        Value::Null
    };

    Json(json!({
        "ok": rep.ok,
        "report": rep,
        "space": space_view,
    }))
}

#[derive(Deserialize)]
struct ApproveToolInput {
    conversation_id: String,
    #[serde(alias = "call_id")]
    tool_call_id: String,
    action: String, // "approve" | "edit" | "reject"
    edited_arguments: Option<Value>,
    reject_reason: Option<String>,
}

async fn api_agent_approve_tool(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<ApproveToolInput>,
) -> Json<Value> {
    let app = ctx.laravel_app.clone();
    let app_inner = ctx.laravel_app.clone();
    let rt = ctx.runtime.clone();
    let cid = input.conversation_id.clone();
    let call_id = input.tool_call_id.clone();
    let action = input.action.clone();
    let edited = input.edited_arguments.clone();
    let reason = input.reject_reason.clone();

    let res = app
        .scope(async move || {
            resume_paused_tool_approval(
                app_inner,
                rt,
                &cid,
                &call_id,
                &action,
                edited,
                reason,
            )
            .await
        })
        .await;

    match res {
        Ok(outcome) => {
            let messages = ctx
                .runtime
                .store
                .list_studio_messages(&outcome.conversation_id, false)
                .unwrap_or_default();
            let colab_jobs = ctx.runtime.store.list_colab_jobs().unwrap_or_default();
            Json(json!({
                "ok": true,
                "reply": outcome.reply,
                "messages": messages,
                "colab_jobs": colab_jobs,
            }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct SteerRunInput {
    run_id: String,
    cancel: Option<bool>,
    action: Option<String>,
    steer_message: Option<String>,
}

async fn api_agent_steer(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<SteerRunInput>,
) -> Json<Value> {
    let should_cancel = input.cancel.unwrap_or(false)
        || input
            .action
            .as_deref()
            .is_some_and(|a| a.eq_ignore_ascii_case("stop") || a.eq_ignore_ascii_case("cancel"));
    let found = ctx.runtime.event_bus.steer_or_cancel_run(
        &input.run_id,
        should_cancel,
        input.steer_message,
    );
    Json(json!({ "ok": found }))
}

#[derive(Deserialize)]
struct BtwInput {
    space_id: i64,
    conversation_id: Option<String>,
    question: String,
}

async fn api_agent_btw(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<BtwInput>,
) -> Json<Value> {
    let rt = ctx.runtime.clone();
    let res = ctx
        .laravel_app
        .scope(async move || {
            execute_btw_side_question(rt, input.space_id, input.conversation_id, &input.question)
                .await
        })
        .await;
    match res {
        Ok(v) => Json(v),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct CompactInput {
    space_id: i64,
    conversation_id: String,
}

async fn api_agent_compact(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<CompactInput>,
) -> Json<Value> {
    match ctx.runtime.store.compact_conversation_history(
        input.space_id,
        &input.conversation_id,
        4,
        None,
    ) {
        Ok(Some(seg)) => {
            ctx.runtime
                .event_bus
                .emit(StudioSseEvent::CompactionCompleted {
                    space_id: input.space_id,
                    conversation_id: input.conversation_id.clone(),
                    segment_id: seg.segment_id.clone(),
                    turn_range: seg.turn_range.clone(),
                });
            let messages = ctx
                .runtime
                .store
                .list_studio_messages(&input.conversation_id, false)
                .unwrap_or_default();
            Json(json!({ "ok": true, "compacted": true, "segment": seg, "messages": messages }))
        }
        Ok(None) => Json(json!({
            "ok": true,
            "compacted": false,
            "note": "当前活动消息条数较少，无需执行归档压缩。"
        })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct CancelTaskInput {
    task_id: String,
    space_id: i64,
}

async fn api_agent_cancel_task(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<CancelTaskInput>,
) -> Json<Value> {
    let _ = ctx.runtime.store.cancel_bunny_task(&input.task_id);
    let tasks = ctx
        .runtime
        .store
        .list_bunny_tasks(input.space_id, 25)
        .unwrap_or_default();
    Json(json!({ "ok": true, "bunny_tasks": tasks }))
}

// ==================== Model Vault, Real OAuth PKCE, Local CLI Import & Live Ping ====================

#[derive(Deserialize, Default)]
struct OAuthStartInput {
    #[serde(default)]
    provider_slug: Option<String>,
    #[serde(default)]
    client_id: Option<String>,
    #[serde(default)]
    client_secret: Option<String>,
}

async fn api_oauth_start(
    State(ctx): State<Arc<GatewaySharedContext>>,
    maybe_input: Option<Json<OAuthStartInput>>,
) -> Json<Value> {
    let input = maybe_input.map(|Json(b)| b).unwrap_or_default();
    let requested_slug = input
        .provider_slug
        .unwrap_or_else(|| "chatgpt-oauth".to_string());

    if google_oauth_protocols::is_google_oauth_provider_slug(&requested_slug) {
        return match google_oauth_protocols::start_google_oauth_flow(
            &requested_slug,
            input.client_id.as_deref(),
            input.client_secret.as_deref(),
            ctx.runtime.store.clone(),
            ctx.runtime.event_bus.clone(),
        )
        .await
        {
            Ok(v) => Json(v),
            Err(e) => {
                let missing_client = e.starts_with("MISSING_OAUTH_CLIENT:");
                let clean_err = e.strip_prefix("MISSING_OAUTH_CLIENT:").unwrap_or(&e);
                Json(json!({
                    "ok": false,
                    "missing_oauth_client": missing_client,
                    "error": clean_err,
                }))
            }
        };
    }

    let challenge = OAuthPkceChallenge::generate(
        OPENAI_CODEX_PUBLIC_CLIENT_ID,
        OPENAI_OAUTH_AUTHORIZE_URL,
        "http://localhost:1455/auth/callback",
    );
    *ctx.latest_oauth_challenge.lock().unwrap() = Some(challenge.clone());
    Json(json!({
        "ok": true,
        "provider_slug": "chatgpt-oauth",
        "authorize_url": challenge.authorize_url,
        "redirect_uri": challenge.redirect_uri,
        "state": challenge.state,
        "code_challenge": challenge.code_challenge,
        "auto_loopback": false,
    }))
}

#[derive(Deserialize)]
struct OAuthCompleteInput {
    #[serde(default)]
    provider_slug: Option<String>,
    callback_url_or_code: String,
}

async fn api_oauth_complete(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<OAuthCompleteInput>,
) -> Json<Value> {
    let requested_slug = input
        .provider_slug
        .as_deref()
        .unwrap_or("chatgpt-oauth")
        .trim();

    if google_oauth_protocols::is_google_oauth_provider_slug(requested_slug) {
        return match google_oauth_protocols::complete_google_oauth_from_input(
            requested_slug,
            &input.callback_url_or_code,
            &ctx.runtime.store,
        )
        .await
        {
            Ok(v) => {
                ctx.runtime
                    .event_bus
                    .emit(StudioSseEvent::ModelOAuthCompleted {
                        provider_slug: v["provider_slug"]
                            .as_str()
                            .unwrap_or(requested_slug)
                            .to_string(),
                        display_name: v["display_name"]
                            .as_str()
                            .unwrap_or(requested_slug)
                            .to_string(),
                        account_label: v["account_label"].as_str().map(ToOwned::to_owned),
                    });
                Json(v)
            }
            Err(e) => Json(json!({ "ok": false, "error": e })),
        };
    }

    let (code, pasted_state) =
        match OAuthPkceChallenge::parse_pasted_callback_or_code(&input.callback_url_or_code) {
            Ok(pair) => pair,
            Err(e) => return Json(json!({ "ok": false, "error": e })),
        };

    let stored_challenge = ctx.latest_oauth_challenge.lock().unwrap().clone();
    let challenge = match stored_challenge {
        Some(ch) => {
            if let Some(st) = &pasted_state {
                if st != &ch.state {
                    return Json(json!({
                        "ok": false,
                        "error": "OAuth PKCE state mismatch; please click Start OAuth Login again."
                    }));
                }
            }
            ch
        }
        None => OAuthPkceChallenge::generate(
            OPENAI_CODEX_PUBLIC_CLIENT_ID,
            OPENAI_OAUTH_AUTHORIZE_URL,
            "http://localhost:1455/auth/callback",
        ),
    };

    match exchange_oauth_pkce_code(OPENAI_OAUTH_TOKEN_URL, &challenge, &code).await {
        Ok(tokens) => {
            let res = ctx.runtime.store.upsert_provider_credential_full(
                "chatgpt-oauth",
                "ChatGPT / Codex OAuth (PKCE)",
                "codex_oauth",
                CHATGPT_CODEX_RESPONSES_BASE_URL,
                "gpt-6.3-astra",
                &tokens.access_token,
                tokens.refresh_token.as_deref(),
                tokens.account_id.as_deref(),
                tokens.expires_at_unix,
            );
            Json(json!({
                "ok": res.is_ok(),
                "has_account_id": tokens.account_id.is_some(),
                "has_refresh_token": tokens.refresh_token.is_some(),
            }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn api_scan_local_cli() -> Json<Value> {
    let items: Vec<_> = discover_local_cli_credentials()
        .into_iter()
        .map(|c| c.meta)
        .collect();
    Json(json!({ "ok": true, "detected": items }))
}

#[derive(Deserialize)]
struct ImportLocalCliInput {
    source_id: String,
}

async fn api_import_local_cli(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<ImportLocalCliInput>,
) -> Json<Value> {
    let found = discover_local_cli_credentials()
        .into_iter()
        .find(|c| c.meta.source_id == input.source_id);
    let Some(cred) = found else {
        return Json(json!({
            "ok": false,
            "error": format!("Local CLI credential source '{}' not found", input.source_id)
        }));
    };

    match ctx.runtime.store.upsert_provider_credential_full(
        &cred.meta.provider_slug,
        &cred.meta.display_name,
        &cred.meta.auth_kind,
        &cred.meta.base_url,
        &cred.meta.detected_model,
        &cred.access_secret,
        cred.refresh_token.as_deref(),
        cred.account_id.as_deref(),
        cred.expires_at,
    ) {
        Ok(()) => {
            let providers = ctx
                .runtime
                .store
                .list_provider_summaries()
                .unwrap_or_default();
            Json(json!({
                "ok": true,
                "imported_provider": cred.meta.provider_slug,
                "detected_model": cred.meta.detected_model,
                "providers": providers,
            }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct SaveCredentialInput {
    provider_slug: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    auth_kind: Option<String>,
    base_url: String,
    default_model: String,
    #[serde(default)]
    api_key: String,
    #[serde(default)]
    extra_options: Option<Value>,
}

async fn api_save_credentials(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<SaveCredentialInput>,
) -> Json<Value> {
    let cat = jcode_providers::find_catalog_entry(&input.provider_slug);
    let disp = input
        .display_name
        .filter(|s| !s.trim().is_empty())
        .or_else(|| cat.map(|c| c.display_name.to_string()))
        .unwrap_or_else(|| input.provider_slug.to_uppercase());
    let kind = input
        .auth_kind
        .filter(|s| !s.trim().is_empty())
        .or_else(|| cat.map(|c| c.auth_kind.to_string()))
        .unwrap_or_else(|| "api_key".into());
    let opts_json = input
        .extra_options
        .as_ref()
        .and_then(|v| serde_json::to_string(v).ok());

    let res = ctx.runtime.store.upsert_provider_credential_with_options(
        &input.provider_slug,
        &disp,
        &kind,
        &input.base_url,
        &input.default_model,
        &input.api_key,
        None,
        None,
        None,
        opts_json.as_deref(),
    );
    Json(json!({ "ok": res.is_ok() }))
}

#[derive(Deserialize)]
struct UpdateProviderOptionsInput {
    provider_slug: String,
    extra_options: Value,
    #[serde(default)]
    base_url: Option<String>,
    #[serde(default)]
    default_model: Option<String>,
}

async fn api_update_provider_options(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<UpdateProviderOptionsInput>,
) -> Json<Value> {
    let opts_str = serde_json::to_string(&input.extra_options).unwrap_or_else(|_| "{}".into());
    let res = ctx.runtime.store.update_provider_options(
        &input.provider_slug,
        &opts_str,
        input.base_url.as_deref(),
        input.default_model.as_deref(),
    );
    match res {
        Ok(updated) => Json(json!({ "ok": true, "updated": updated })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct FetchProviderModelsInput {
    provider_slug: String,
    #[serde(default)]
    base_url: Option<String>,
    #[serde(default)]
    api_key: Option<String>,
}

async fn api_fetch_provider_models(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<FetchProviderModelsInput>,
) -> Json<Value> {
    let saved = ctx
        .runtime
        .store
        .decrypt_provider_full(&input.provider_slug)
        .ok()
        .flatten();
    let cat = jcode_providers::find_catalog_entry(&input.provider_slug);

    let base_url = input
        .base_url
        .filter(|s| !s.trim().is_empty())
        .or_else(|| saved.as_ref().map(|a| a.base_url.clone()))
        .or_else(|| cat.map(|c| c.default_base_url.to_string()))
        .unwrap_or_else(|| "https://api.openai.com/v1".into());
    let auth_kind = saved
        .as_ref()
        .map(|a| a.auth_kind.clone())
        .or_else(|| cat.map(|c| c.auth_kind.to_string()))
        .unwrap_or_else(|| "api_key".into());
    let secret = input
        .api_key
        .filter(|s| !s.trim().is_empty())
        .or_else(|| saved.as_ref().map(|a| a.access_secret.clone()))
        .unwrap_or_default();
    let acct = saved.as_ref().and_then(|a| a.account_id.as_deref());

    let fetch_res = if google_oauth_protocols::is_google_oauth_provider_slug(&input.provider_slug) {
        google_oauth_protocols::fetch_google_oauth_provider_models(
            Some(&ctx.runtime.store),
            &input.provider_slug,
            &base_url,
            &secret,
            acct,
        )
        .await
    } else {
        jcode_providers::fetch_live_provider_models(
            &input.provider_slug,
            &base_url,
            &auth_kind,
            &secret,
            acct,
        )
        .await
    };

    match fetch_res {
        Ok(catalog) => {
            if saved.is_some() && !catalog.models.is_empty() {
                let _ = ctx
                    .runtime
                    .store
                    .save_discovered_models(&input.provider_slug, &catalog.models);
            }
            Json(json!({
                "ok": true,
                "count": catalog.models.len(),
                "models": catalog.models,
                "source": catalog.source,
                "note": catalog.note,
                "model_modality_catalog": modality::build_modality_catalog_snapshot(&ctx.runtime.store),
            }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn api_transport_telemetry() -> Json<Value> {
    Json(json!({
        "ok": true,
        "telemetry": jcode_providers::snapshot_transport_telemetry(),
    }))
}

#[derive(Deserialize)]
struct DisconnectProviderInput {
    provider_slug: String,
}

async fn api_disconnect_provider(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<DisconnectProviderInput>,
) -> Json<Value> {
    if let Ok(Some(saved)) = ctx.runtime.store.decrypt_provider_full(&input.provider_slug) {
        google_oauth_protocols::revoke_google_oauth_if_applicable(&saved).await;
    }
    let res = ctx.runtime.store.disconnect_provider(&input.provider_slug);
    Json(json!({ "ok": res.is_ok() }))
}

#[derive(Deserialize)]
struct TestProviderInput {
    provider_slug: String,
    model_override: Option<String>,
}

async fn api_test_provider(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<TestProviderInput>,
) -> Json<Value> {
    let Ok(Some(auth)) = ctx.runtime.store.decrypt_provider_full(&input.provider_slug) else {
        return Json(json!({
            "ok": false,
            "error": format!("Provider '{}' not found in encrypted vault", input.provider_slug)
        }));
    };
    let model = input
        .model_override
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| auth.default_model.clone());
    let store = ctx.runtime.store.clone();
    let bus = ctx.runtime.event_bus.clone();
    let t0 = Instant::now();

    let ping_res = ctx
        .laravel_app
        .scope(async move || {
            let target = build_provider_target_with_bus(store, &auth, &model, Some(bus));
            ai::agent("Reply with the exact single word: READY")
                .model(model.as_str())
                .provider(target)
                .max_tokens(32)
                .prompt("Health ping from OmniRattle Studio.")
                .await
        })
        .await;

    match ping_res {
        Ok(r) => Json(json!({
            "ok": true,
            "latency_ms": t0.elapsed().as_millis() as u64,
            "model": r.model,
            "reply": r.output.trim(),
            "tokens": r.usage.total_tokens(),
        })),
        Err(e) => Json(json!({
            "ok": false,
            "latency_ms": t0.elapsed().as_millis() as u64,
            "error": e.to_string(),
        })),
    }
}

async fn api_save_routing_policy(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(policy): Json<DynamicRoutingPolicy>,
) -> Json<Value> {
    let res = ctx.runtime.store.save_routing_policy(&policy);
    Json(json!({ "ok": res.is_ok() }))
}

// ==================== Compute Fabric (Local GPU, SSH Rattle Nodes, Live Colab Status) ====================

async fn api_local_hardware(State(ctx): State<Arc<GatewaySharedContext>>) -> Json<Value> {
    let c3d = Cartridge3dStudio::new(&ctx.runtime.vendor_bob_dir);
    let devices = c3d.query_local_devices().await.unwrap_or_default();
    let ff = tokio::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .await
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .to_string()
        })
        .unwrap_or_default();
    Json(json!({
        "ok": true,
        "bob_gpu_devices": devices,
        "ffmpeg_version": ff,
    }))
}

#[derive(Deserialize)]
struct AddSshNodeInput {
    node_name: String,
    ssh_host: String,
    ssh_port: u16,
    ssh_username: String,
    remote_workspace_dir: String,
}

async fn api_add_ssh_node(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<AddSshNodeInput>,
) -> Json<Value> {
    let res = ctx.runtime.store.add_ssh_compute_node(
        &input.node_name,
        &input.ssh_host,
        input.ssh_port,
        &input.ssh_username,
        &input.remote_workspace_dir,
    );
    Json(json!({ "ok": res.is_ok() }))
}

#[derive(Deserialize)]
struct DeleteSshNodeInput {
    id: i64,
}

async fn api_delete_ssh_node(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<DeleteSshNodeInput>,
) -> Json<Value> {
    let res = ctx.runtime.store.delete_compute_node(input.id);
    Json(json!({ "ok": res.is_ok() }))
}

#[derive(Deserialize)]
struct TestSshNodeInput {
    ssh_host: String,
    ssh_port: u16,
    ssh_username: String,
}

async fn api_test_ssh_node(Json(input): Json<TestSshNodeInput>) -> Json<Value> {
    let t0 = Instant::now();
    let out = tokio::time::timeout(
        Duration::from_secs(6),
        tokio::process::Command::new("ssh")
            .arg("-o")
            .arg("BatchMode=yes")
            .arg("-o")
            .arg("ConnectTimeout=4")
            .arg("-o")
            .arg("StrictHostKeyChecking=accept-new")
            .arg("-p")
            .arg(input.ssh_port.to_string())
            .arg(format!("{}@{}", input.ssh_username, input.ssh_host))
            .arg("uname -srm && (bazel --version || echo 'bazel:not_installed')")
            .output(),
    )
    .await;

    match out {
        Ok(Ok(o)) if o.status.success() => Json(json!({
            "ok": true,
            "latency_ms": t0.elapsed().as_millis() as u64,
            "probe_output": String::from_utf8_lossy(&o.stdout).trim(),
        })),
        Ok(Ok(o)) => Json(json!({
            "ok": false,
            "latency_ms": t0.elapsed().as_millis() as u64,
            "error": String::from_utf8_lossy(&o.stderr).trim(),
        })),
        Ok(Err(e)) => Json(json!({ "ok": false, "error": format!("SSH spawn error: {e}") })),
        Err(_) => Json(json!({ "ok": false, "error": "SSH probe timed out after 6s" })),
    }
}

async fn api_fastcolab_status(State(ctx): State<Arc<GatewaySharedContext>>) -> Json<Value> {
    let status = fastcolab_bridge::inspect_fastcolab_status(&ctx.runtime.workspace_root).await;
    Json(json!({ "ok": true, "status": status }))
}

async fn api_fastcolab_auth_start(State(ctx): State<Arc<GatewaySharedContext>>) -> Json<Value> {
    match fastcolab_bridge::start_fastcolab_web_oauth(
        ctx.pending_colab_oauth.clone(),
        ctx.runtime.event_bus.clone(),
    )
    .await
    {
        Ok(v) => Json(v),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct FastColabAuthCompleteInput {
    callback_url_or_code: String,
}

async fn api_fastcolab_auth_complete(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<FastColabAuthCompleteInput>,
) -> Json<Value> {
    match fastcolab_bridge::complete_fastcolab_web_oauth(
        &ctx.pending_colab_oauth,
        &input.callback_url_or_code,
    )
    .await
    {
        Ok(email) => {
            let status =
                fastcolab_bridge::inspect_fastcolab_status(&ctx.runtime.workspace_root).await;
            Json(json!({
                "ok": true,
                "account_email": email,
                "status": status,
            }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct FastColabSyncInput {
    #[serde(default)]
    online_sync: bool,
}

async fn api_fastcolab_sync(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<FastColabSyncInput>,
) -> Json<Value> {
    match fastcolab_bridge::run_fastcolab_sync_or_probe(
        &ctx.runtime.workspace_root,
        input.online_sync,
    )
    .await
    {
        Ok(v) => Json(v),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn api_colab_status() -> Json<Value> {
    Json(native_colab::query_colab_status_native().await)
}

async fn api_colab_emergency_release(
    State(ctx): State<Arc<GatewaySharedContext>>,
) -> Json<Value> {
    match native_colab::emergency_release_all_gpus_native(&ctx.runtime.workspace_root).await {
        Ok(parsed) => Json(json!({
            "ok": true,
            "engine": "native_rust_fastcolab",
            "result": parsed,
        })),
        Err(e) => Json(json!({
            "ok": false,
            "engine": "native_rust_fastcolab",
            "error": e,
        })),
    }
}

#[derive(Deserialize)]
struct ColabApproveInput {
    job_id: String,
    approved: bool,
}

async fn api_colab_approve(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<ColabApproveInput>,
) -> Json<Value> {
    let live_colab = std::env::var("OMNIRATTLE_LIVE_COLAB")
        .map(|v| v == "1")
        .unwrap_or(false);
    let msg =
        process_colab_approval_decision(&ctx.runtime, &input.job_id, input.approved, !live_colab)
            .await
            .unwrap_or_else(|e| format!("审批执行错误: {e}"));
    let colab_jobs = ctx.runtime.store.list_colab_jobs().unwrap_or_default();
    Json(json!({ "ok": true, "message": msg, "colab_jobs": colab_jobs }))
}

// ==================== Web Search, Docs Lookup (`webxtract`), Skills & Plugins REST API ====================

#[derive(Deserialize)]
struct WebSearchInput {
    query: String,
    max_results: Option<usize>,
    domain_filter: Option<String>,
    deep_read_top_k: Option<usize>,
}

async fn api_web_search(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<WebSearchInput>,
) -> Json<Value> {
    match web_intel::web_search_deep(
        Some(&ctx.runtime.workspace_root),
        &input.query,
        input.max_results.unwrap_or(8),
        input.domain_filter.as_deref(),
        input.deep_read_top_k.unwrap_or(2),
    )
    .await
    {
        Ok(v) => Json(v),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct WebDownloadInput {
    url: String,
    #[serde(default = "default_space_one_api")]
    space_id: i64,
    save_as: Option<String>,
}

fn default_space_one_api() -> i64 {
    1
}

async fn api_web_download(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<WebDownloadInput>,
) -> Json<Value> {
    match web_intel::download_file_to_workspace(
        &ctx.runtime.workspace_root,
        input.space_id,
        &input.url,
        input.save_as.as_deref(),
        None,
    )
    .await
    {
        Ok(rep) => Json(serde_json::to_value(rep).unwrap_or_else(|_| json!({ "ok": false }))),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct MediaUploadInput {
    #[serde(default = "default_space_one_api")]
    space_id: i64,
    filename: String,
    data_base64: String,
}

async fn api_media_upload(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<MediaUploadInput>,
) -> Json<Value> {
    use base64::Engine as _;
    let raw_b64 = input
        .data_base64
        .split_once(";base64,")
        .map(|(_, b)| b)
        .unwrap_or(input.data_base64.trim());
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(raw_b64) else {
        return Json(json!({ "ok": false, "error": "Invalid base64 media payload" }));
    };
    if bytes.len() > 50 * 1024 * 1024 {
        return Json(json!({ "ok": false, "error": "Uploaded media exceeds 50 MB limit" }));
    }
    let (mime_type, media_kind, ext) =
        web_intel::detect_mime_and_kind(&bytes[..bytes.len().min(4096)], "", &input.filename);
    let safe_name = web_intel::sanitize_download_filename(&input.filename, ext);
    let uploads_dir = ctx
        .runtime
        .workspace_root
        .join("storage")
        .join("uploads")
        .join(format!("space_{}", input.space_id.max(1)));
    if let Err(e) = tokio::fs::create_dir_all(&uploads_dir).await {
        return Json(json!({ "ok": false, "error": format!("Create uploads dir failed: {e}") }));
    }
    let dest = uploads_dir.join(&safe_name);
    if let Err(e) = tokio::fs::write(&dest, &bytes).await {
        return Json(json!({ "ok": false, "error": format!("Write upload failed: {e}") }));
    }
    let public_url = format!("/uploads/{}/{safe_name}", input.space_id.max(1));
    Json(json!({
        "ok": true,
        "filename": safe_name,
        "saved_path": dest.display().to_string(),
        "public_url": public_url,
        "mime_type": mime_type,
        "media_kind": media_kind,
        "size_bytes": bytes.len(),
    }))
}

#[derive(Deserialize)]
struct MediaInspectInput {
    #[serde(default = "default_space_one_api")]
    space_id: i64,
    source: String,
    question: Option<String>,
    #[serde(default = "default_true_api")]
    allow_vault_fallback: bool,
}

fn default_true_api() -> bool {
    true
}

async fn api_media_inspect(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<MediaInspectInput>,
) -> Json<Value> {
    let policy = ctx
        .runtime
        .store
        .get_routing_policy(input.space_id)
        .unwrap_or_default();
    let bind = policy.matrix.director_coordinator.clone();
    let Ok(Some((auth, active_bind))) = agents::resolve_live_provider_for_role(
        &ctx.runtime.store,
        &bind,
        false,
        false,
    ) else {
        return Json(json!({ "ok": false, "error": "No connected AI provider in Vault" }));
    };
    let rt = ctx.runtime.clone();
    let res = ctx
        .laravel_app
        .scope(async move || {
            modality::inspect_workspace_media(
                &rt.workspace_root,
                &rt.vendor_bob_dir,
                &rt.artifacts_dir,
                &rt.store,
                input.space_id,
                &auth,
                &active_bind.model_id,
                &input.source,
                input.question.as_deref(),
                input.allow_vault_fallback,
            )
            .await
        })
        .await;
    match res {
        Ok(v) => Json(v),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn api_rattle_verify(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<rattle_colab::RattleVerifyRequest>,
) -> Json<Value> {
    match rattle_colab::verify_and_run_rattle_module(
        &ctx.runtime.workspace_root,
        &ctx.runtime.artifacts_dir,
        &input,
    )
    .await
    {
        Ok(v) => Json(v),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn api_rattle_lease_status(
    State(ctx): State<Arc<GatewaySharedContext>>,
) -> Json<Value> {
    Json(rattle_colab::read_colab_rattle_lease_status(
        &ctx.runtime.workspace_root,
    ))
}

async fn api_rattle_release_lease(
    State(ctx): State<Arc<GatewaySharedContext>>,
) -> Json<Value> {
    match rattle_colab::release_colab_rattle_warm_lease(&ctx.runtime.workspace_root).await {
        Ok(v) => Json(v),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct WebDocsInput {
    library_or_topic: String,
    query: String,
    max_chars: Option<usize>,
}

async fn api_web_docs(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<WebDocsInput>,
) -> Json<Value> {
    match web_intel::docs_lookup_live(
        &ctx.runtime.workspace_root,
        &input.library_or_topic,
        &input.query,
        input.max_chars,
    )
    .await
    {
        Ok(v) => Json(v),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct WebExtractInput {
    url: String,
    focus_query: Option<String>,
    max_chars: Option<usize>,
    #[serde(default)]
    include_frontmatter: bool,
}

async fn api_web_extract(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<WebExtractInput>,
) -> Json<Value> {
    match web_intel::web_extract_url(
        &ctx.runtime.workspace_root,
        &input.url,
        input.focus_query.as_deref(),
        input.max_chars,
        input.include_frontmatter,
    )
    .await
    {
        Ok(rep) => Json(serde_json::to_value(rep).unwrap_or_else(|_| json!({ "ok": false }))),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn api_extensions_catalog(State(ctx): State<Arc<GatewaySharedContext>>) -> Json<Value> {
    let root = &ctx.runtime.workspace_root;
    let skills = skills_plugins::list_skills(root, true);
    let installed_plugins = skills_plugins::list_installed_plugins(root);
    let featured_catalog = skills_plugins::list_featured_catalog(root);
    let active_plugin_tools: Vec<Value> = skills_plugins::list_active_plugin_tools(root)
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
    Json(json!({
        "ok": true,
        "skills": skills,
        "installed_plugins": installed_plugins,
        "featured_catalog": featured_catalog,
        "active_plugin_tools": active_plugin_tools,
        "webxtract_ready": web_intel::resolve_webxtract_dir(root).is_some(),
    }))
}

async fn api_skill_detail(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let slug = q.get("slug").cloned().unwrap_or_default();
    match skills_plugins::load_skill_document(&ctx.runtime.workspace_root, &slug) {
        Ok(doc) => Json(json!({ "ok": true, "skill": doc })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct SaveSkillInput {
    slug: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    category: String,
    markdown_body: String,
}

async fn api_skill_save(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<SaveSkillInput>,
) -> Json<Value> {
    let root = &ctx.runtime.workspace_root;
    match skills_plugins::save_user_skill(
        root,
        &input.slug,
        &input.title,
        &input.description,
        &input.category,
        &input.markdown_body,
        None,
    ) {
        Ok(saved) => Json(json!({
            "ok": true,
            "skill": saved,
            "skills": skills_plugins::list_skills(root, true),
        })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct ToggleSkillInput {
    slug: String,
    enabled: bool,
}

async fn api_skill_toggle(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<ToggleSkillInput>,
) -> Json<Value> {
    let root = &ctx.runtime.workspace_root;
    match skills_plugins::toggle_skill_enabled(root, &input.slug, input.enabled) {
        Ok(()) => Json(json!({
            "ok": true,
            "skills": skills_plugins::list_skills(root, true),
        })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct DeleteSkillInput {
    slug: String,
}

async fn api_skill_delete(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<DeleteSkillInput>,
) -> Json<Value> {
    let root = &ctx.runtime.workspace_root;
    match skills_plugins::delete_user_skill(root, &input.slug) {
        Ok(()) => Json(json!({
            "ok": true,
            "skills": skills_plugins::list_skills(root, true),
        })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct InstallPluginInput {
    source: String,
}

async fn api_plugin_install(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<InstallPluginInput>,
) -> Json<Value> {
    let root = &ctx.runtime.workspace_root;
    match skills_plugins::install_skill_or_plugin_from_source(root, &input.source).await {
        Ok(res) => Json(json!({
            "ok": true,
            "installed": res,
            "skills": skills_plugins::list_skills(root, true),
            "installed_plugins": skills_plugins::list_installed_plugins(root),
            "featured_catalog": skills_plugins::list_featured_catalog(root),
        })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct TogglePluginInput {
    plugin_id: String,
    enabled: bool,
}

async fn api_plugin_toggle(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<TogglePluginInput>,
) -> Json<Value> {
    let root = &ctx.runtime.workspace_root;
    match skills_plugins::toggle_plugin_enabled(root, &input.plugin_id, input.enabled) {
        Ok(()) => Json(json!({
            "ok": true,
            "skills": skills_plugins::list_skills(root, true),
            "installed_plugins": skills_plugins::list_installed_plugins(root),
        })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct UninstallPluginInput {
    plugin_id: String,
}

async fn api_plugin_uninstall(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<UninstallPluginInput>,
) -> Json<Value> {
    let root = &ctx.runtime.workspace_root;
    match skills_plugins::uninstall_plugin(root, &input.plugin_id) {
        Ok(()) => Json(json!({
            "ok": true,
            "skills": skills_plugins::list_skills(root, true),
            "installed_plugins": skills_plugins::list_installed_plugins(root),
            "featured_catalog": skills_plugins::list_featured_catalog(root),
        })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

// ==================== Decoupled Target Evaluation, Exploded View, 3D Printing & Bambu P2S Endpoints ====================

#[derive(Deserialize)]
struct EvalTargetInput {
    space_id: i64,
    target_path: String,
    #[serde(default = "default_true_flag")]
    render_preview: bool,
}

fn default_true_flag() -> bool {
    true
}

async fn api_workspace_eval_target(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<EvalTargetInput>,
) -> Json<Value> {
    if input.target_path.trim() == "scene.pipe" || input.target_path.trim().is_empty() {
        let space = build_space_view(&ctx, input.space_id, false).await;
        return Json(json!({
            "ok": true,
            "target_path": "scene.pipe",
            "is_main_scene": true,
            "glb_url": space.get("glb_url"),
            "preview_url": space.get("preview_url"),
            "parts": space.get("parts"),
            "watertight_ok": space.get("watertight_ok"),
            "script": space.get("primary_script"),
        }));
    }
    match assembly_print::evaluate_decoupled_workspace_target(
        &ctx.runtime.workspace_root,
        &ctx.runtime.artifacts_dir,
        &ctx.runtime.vendor_bob_dir,
        input.space_id,
        &input.target_path,
        input.render_preview,
    )
    .await
    {
        Ok(val) => Json(val),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn api_print3d_get_manifest(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let space_id = q
        .get("space_id")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(1);
    let (_, script) = ctx
        .runtime
        .store
        .get_space_script_and_cartridge(space_id)
        .unwrap_or_default();
    let c3d = Cartridge3dStudio::new(&ctx.runtime.vendor_bob_dir);
    let parts = c3d
        .inspect_parts_and_visibility(&script)
        .await
        .map(|(p, _)| p)
        .unwrap_or_default();
    let manifest = assembly_print::synthesize_assembly_manifest(
        &ctx.runtime.workspace_root,
        space_id,
        &script,
        &parts,
    );
    Json(json!({ "ok": true, "manifest": manifest }))
}

#[derive(Deserialize)]
struct SaveManifestInput {
    space_id: i64,
    manifest: assembly_print::AssemblyManifest,
}

async fn api_print3d_save_manifest(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<SaveManifestInput>,
) -> Json<Value> {
    let ws_dir = workspace_sandbox::space_workspace_dir(&ctx.runtime.workspace_root, input.space_id);
    match serde_json::to_string_pretty(&input.manifest) {
        Ok(pretty) => {
            if let Err(e) = std::fs::write(ws_dir.join("assembly_manifest.json"), pretty) {
                return Json(json!({ "ok": false, "error": e.to_string() }));
            }
            let space = build_space_view(&ctx, input.space_id, false).await;
            Json(json!({ "ok": true, "manifest": input.manifest, "space": space }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e.to_string() })),
    }
}

#[derive(Deserialize)]
struct DecomposePartsInput {
    space_id: i64,
    #[serde(default = "default_true_flag")]
    only_printable: bool,
    filter_parts: Option<Vec<String>>,
}

async fn api_print3d_decompose_parts(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<DecomposePartsInput>,
) -> Json<Value> {
    let (_, script) = match ctx.runtime.store.get_space_script_and_cartridge(input.space_id) {
        Ok(pair) => pair,
        Err(e) => return Json(json!({ "ok": false, "error": e })),
    };
    match assembly_print::decompose_project_parts(
        &ctx.runtime.workspace_root,
        &ctx.runtime.vendor_bob_dir,
        input.space_id,
        &script,
        input.only_printable,
        input.filter_parts.as_deref(),
    )
    .await
    {
        Ok(mut val) => {
            let space = build_space_view(&ctx, input.space_id, false).await;
            if let Some(obj) = val.as_object_mut() {
                obj.insert("space".into(), space);
            }
            Json(val)
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct LayoutPlatesInput {
    space_id: i64,
    #[serde(default)]
    config: assembly_print::SlicingProcessConfig,
}

async fn api_print3d_layout_plates(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<LayoutPlatesInput>,
) -> Json<Value> {
    let (_, script) = match ctx.runtime.store.get_space_script_and_cartridge(input.space_id) {
        Ok(pair) => pair,
        Err(e) => return Json(json!({ "ok": false, "error": e })),
    };
    match assembly_print::layout_and_audit_print_plates(
        &ctx.runtime.workspace_root,
        &ctx.runtime.artifacts_dir,
        &ctx.runtime.vendor_bob_dir,
        input.space_id,
        &script,
        &input.config,
    )
    .await
    {
        Ok(rep) => {
            let space = build_space_view(&ctx, input.space_id, false).await;
            Json(json!({ "ok": true, "report": rep, "space": space }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn api_print3d_detect_slicers(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let custom = q.get("custom_path").map(String::as_str).or_else(|| {
        None
    });
    let default_printer_cli = ctx
        .runtime
        .store
        .list_printer_connections()
        .ok()
        .and_then(|v| v.into_iter().find_map(|p| p.slicer_cli_path));
    let engines = assembly_print::discover_local_slicer_engines(
        custom.or(default_printer_cli.as_deref()),
    );
    Json(json!({ "ok": true, "slicers": engines }))
}

#[derive(Deserialize)]
struct RunSlicerInput {
    space_id: i64,
    #[serde(default)]
    config: assembly_print::SlicingProcessConfig,
    custom_cli_path: Option<String>,
}

async fn api_print3d_run_slicer(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<RunSlicerInput>,
) -> Json<Value> {
    let fallback_cli = input.custom_cli_path.clone().or_else(|| {
        ctx.runtime
            .store
            .list_printer_connections()
            .ok()
            .and_then(|v| v.into_iter().find_map(|p| p.slicer_cli_path))
    });
    match assembly_print::run_external_slicer_cli(
        &ctx.runtime.workspace_root,
        &ctx.runtime.artifacts_dir,
        input.space_id,
        &input.config,
        fallback_cli.as_deref(),
    )
    .await
    {
        Ok(val) => Json(val),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn api_print3d_list_printers(
    State(ctx): State<Arc<GatewaySharedContext>>,
) -> Json<Value> {
    let printers = ctx
        .runtime
        .store
        .list_printer_connections()
        .unwrap_or_default();
    let default_cli = printers.iter().find_map(|p| p.slicer_cli_path.as_deref());
    let slicers = assembly_print::discover_local_slicer_engines(default_cli);
    Json(json!({
        "ok": true,
        "printers": printers,
        "slicers": slicers,
    }))
}

async fn api_print3d_save_printer(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<store::UpsertPrinterConnectionInput>,
) -> Json<Value> {
    match ctx.runtime.store.upsert_printer_connection(&input) {
        Ok(saved) => {
            let printers = ctx
                .runtime
                .store
                .list_printer_connections()
                .unwrap_or_default();
            Json(json!({ "ok": true, "printer": saved, "printers": printers }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct DeletePrinterInput {
    printer_id: String,
}

async fn api_print3d_delete_printer(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<DeletePrinterInput>,
) -> Json<Value> {
    match ctx.runtime.store.delete_printer_connection(&input.printer_id) {
        Ok(_) => {
            let printers = ctx
                .runtime
                .store
                .list_printer_connections()
                .unwrap_or_default();
            Json(json!({ "ok": true, "printers": printers }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn api_print3d_discover_printers() -> Json<Value> {
    let found = bambu_printer::discover_bambu_printers_lan(1_600).await;
    Json(json!({ "ok": true, "discovered": found }))
}

async fn api_print3d_printer_status(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let pid = q.get("printer_id").map(String::as_str);
    let conn = match ctx.runtime.store.decrypt_printer_connection(pid) {
        Ok(Some(c)) => c,
        Ok(None) => return Json(json!({ "ok": false, "error": "尚未添加拓竹 3D 打印机，请先填入打印机局域网 IP、序列号与 8 位访问码" })),
        Err(e) => return Json(json!({ "ok": false, "error": e })),
    };
    match bambu_printer::query_bambu_printer_status(&conn).await {
        Ok(tel) => Json(json!({ "ok": true, "telemetry": tel })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct PrinterControlInput {
    printer_id: Option<String>,
    action: String,
}

async fn api_print3d_printer_control(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<PrinterControlInput>,
) -> Json<Value> {
    let conn = match ctx
        .runtime
        .store
        .decrypt_printer_connection(input.printer_id.as_deref())
    {
        Ok(Some(c)) => c,
        Ok(None) => return Json(json!({ "ok": false, "error": "尚未配置拓竹 3D 打印机连接" })),
        Err(e) => return Json(json!({ "ok": false, "error": e })),
    };
    match bambu_printer::send_bambu_control_command(&conn, &input.action).await {
        Ok(res) => Json(res),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
struct PrinterDispatchInput {
    space_id: i64,
    printer_id: Option<String>,
    #[serde(flatten)]
    options: bambu_printer::BambuPrintDispatchOptions,
}

async fn api_print3d_printer_dispatch(
    State(ctx): State<Arc<GatewaySharedContext>>,
    Json(input): Json<PrinterDispatchInput>,
) -> Json<Value> {
    let conn = match ctx
        .runtime
        .store
        .decrypt_printer_connection(input.printer_id.as_deref())
    {
        Ok(Some(c)) => c,
        Ok(None) => return Json(json!({ "ok": false, "error": "尚未配置拓竹 3D 打印机连接" })),
        Err(e) => return Json(json!({ "ok": false, "error": e })),
    };
    match bambu_printer::upload_and_dispatch_bambu_print(
        &ctx.runtime.workspace_root,
        &ctx.runtime.artifacts_dir,
        input.space_id,
        &conn,
        &input.options,
    )
    .await
    {
        Ok(res) => Json(res),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

// ==================== Comprehensive Production Integration Test Suite ====================

#[cfg(test)]
mod tests {
    use super::*;
    use omnirattle_cartridge_spi::CapabilityTag;

    #[tokio::test]
    async fn full_stack_streaming_agent_js_ptc_resume_approval_compaction_and_multidomain_e2e() {
        let tmp_root =
            std::env::temp_dir().join(format!("omnirattle_v3_prod_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(tmp_root.join("vendor")).unwrap();

        let real_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        let mut ctx = Arc::try_unwrap(build_shared_context(tmp_root.clone()).unwrap())
            .ok()
            .unwrap();
        let mut rt = Arc::try_unwrap(ctx.runtime).ok().unwrap();
        rt.workspace_root = real_root.clone();
        rt.vendor_bob_dir = real_root.join("vendor").join("bob");
        let mut reg = CartridgeRegistry::new();
        reg.register(Arc::new(Cartridge3dStudio::new(&rt.vendor_bob_dir)));
        reg.register(Arc::new(CartridgePcbEda));
        reg.register(Arc::new(CartridgeVibeBlood));
        rt.registry = Arc::new(reg);
        ctx.runtime = Arc::new(rt);
        let ctx = Arc::new(ctx);

        // 1. Verify zero-key SetupRequired behavior (NO fake keyword LLM replies!)
        let app_c0 = ctx.laravel_app.clone();
        let app_c0_in = ctx.laravel_app.clone();
        let rt_c0 = ctx.runtime.clone();
        let unauthed_turn = app_c0
            .scope(async move || {
                agents::execute_orchestrated_turn(
                    app_c0_in,
                    rt_c0,
                    1,
                    "3d-studio",
                    "Design a ceramic vase",
                    "b = box(0.1,0.1,0.1)",
                )
                .await
            })
            .await
            .unwrap();
        assert!(unauthed_turn.setup_required);

        // 2. Verify AES-256-GCM Vault, Dynamic 3D Aesthetic Protection Lock, and 26-tool catalog
        assert_eq!(ctx.runtime.deferred_tools.tool_count(), 26);
        let mut policy = ctx.runtime.store.get_routing_policy(1).unwrap();
        policy.aesthetic_protection_lock = true;
        policy.matrix.aesthetic_sculptor.model_id = "deepseek-chat".into();
        let (resolved, upgraded) = policy
            .resolve_binding_for_role("aesthetic_sculptor", &[CapabilityTag::SpatialAesthetics]);
        assert!(upgraded);
        assert_eq!(resolved.model_id, "gpt-6.3-astra");

        // 3. Test REAL isolated ES2024 `async/await` JavaScript PTC Sandbox (`ptc_js.rs`)
        // executing parametric Bob variant sweeps, evaluating watertightness, and writing to Constraint Ledger!
        let js_host = ptc_js::PtcJsHostContext {
            space_id: 1,
            cartridge_id: "3d-studio",
            store: &ctx.runtime.store,
            registry: &ctx.runtime.registry,
            deferred_tools: &ctx.runtime.deferred_tools,
            arena: &ctx.runtime.arena,
            vendor_bob_dir: &ctx.runtime.vendor_bob_dir,
            artifacts_dir: &ctx.runtime.artifacts_dir,
        };
        let js_program = r#"
            const gearRes = await tools.invoke("bob_involute_gear_pair", {
                module_m: "0.004m",
                teeth_a: "16",
                teeth_b: "24",
                thickness_m: 0.014
            });
            const sceneScript = gearRes.generated_pipe_snippet + "\nworld(physical=2, sun=(-0.5,-0.9,0.5))";
            const evalRes = await bob.eval(sceneScript, { preview: true, commit: true });
            await ledger.addConstraint("geometry_tol", `Verified gear center distance=${gearRes.pitch_center_distance_m}m`);
            console.log("PTC gear eval WT=", evalRes.watertight_ok);
            return {
                ok: evalRes.ok && evalRes.watertight_ok,
                dist: gearRes.pitch_center_distance_m,
                phi: evalRes.phi_total
            };
        "#;
        let ptc_rep = ptc_js::run_ptc_javascript_sandbox(&js_host, js_program)
            .await
            .expect("ES2024 JS PTC executes cleanly");
        assert!(ptc_rep.ok, "PTC error: {:?}", ptc_rep.error);
        assert!(ptc_rep.return_value["ok"].as_bool().unwrap_or(false));
        assert!(ptc_rep.bridge_calls_count >= 3);

        // 4. Test PCB Euclidean DRC & Blood Verifiable Cartridges + Mini-App Instantiation
        let (_ma, pcb_rendered) = ctx
            .runtime
            .store
            .instantiate_mini_app("usbc-buck-pcb", &json!({ "power_trace_mm": 0.7 }))
            .unwrap();
        let pcb_diff = ctx
            .runtime
            .registry
            .get("pcb-eda")
            .unwrap()
            .evaluate_and_score_potential(1, &pcb_rendered, true, &ctx.runtime.artifacts_dir)
            .await
            .unwrap();
        assert!(pcb_diff.ok);
        assert_eq!(pcb_diff.potential.leaky_or_unrouted_count, 0);
        assert!(ctx.runtime.artifacts_dir.join("space_1_pcb.svg").exists());

        // 5. Test Full Streaming `DirectorBunnyAgent` Loop + High-Stakes Pause + `resume_paused_tool_approval`!
        ctx.runtime
            .store
            .upsert_provider_credential(
                "openai",
                "OpenAI Responses",
                "api_key",
                "https://api.openai.com/v1",
                "gpt-6.3-astra",
                "fake_key_for_laravel_stream_script",
                None,
            )
            .unwrap();

        let mut sse_rx = ctx.runtime.event_bus.subscribe();

        let app1 = ctx.laravel_app.clone();
        let app1_in = ctx.laravel_app.clone();
        let rt1 = ctx.runtime.clone();
        let paused_outcome = app1
            .scope(async move || {
                let _fake = laravel::ai::fake()
                    .script::<agents::DirectorBunnyAgent>([
                        laravel::ai::Reply::call(
                            "tool_search",
                            json!({ "query": "四视图 contact_sheet" }),
                        ),
                        laravel::ai::Reply::call(
                            "evaluate_workspace_script",
                            json!({
                                "script": "orb = sphere(0.09, at=(0,0,0.09)) | mat(\"ceramic\", color=\"#7ba4d0\")\nfloor = box(0.6,0.6,0.02, z0=-0.02) | mat(\"walnut\")\nworld(physical=2, sun=(-0.5,-1,0.4))",
                                "render_preview": true
                            }),
                        ),
                        laravel::ai::Reply::call(
                            "dispatch_colab_master_render",
                            json!({ "tier": "G4", "estimated_cu": 5.2 }),
                        ),
                    ])
                    .prevent_stray_prompts();

                agents::execute_streaming_agent_turn(
                    app1_in,
                    rt1,
                    1,
                    None,
                    "3d-studio",
                    "Sculpt a ceramic orb on walnut floor and dispatch Colab G4 master render",
                    "orb = sphere(0.05)",
                    Some("orb"),
                )
                .await
            })
            .await
            .unwrap();

        assert_eq!(paused_outcome.pending_approvals.len(), 1);
        let pending_call_id = paused_outcome.pending_approvals[0].id.clone();
        let conv_id = paused_outcome.conversation_id.clone();

        // Confirm real-time SSE events were emitted onto `RuntimeEventBus`!
        let mut saw_scene_update = false;
        let mut saw_approval_pause = false;
        while let Ok(ev) = sse_rx.try_recv() {
            match ev {
                StudioSseEvent::SceneArtifactUpdated { watertight_ok, .. } => {
                    assert!(watertight_ok);
                    saw_scene_update = true;
                }
                StudioSseEvent::ApprovalPaused { .. } => {
                    saw_approval_pause = true;
                }
                _ => {}
            }
        }
        assert!(saw_scene_update);
        assert!(saw_approval_pause);

        // Now RESUME the paused conversation via `resume_paused_tool_approval` (`Approve` -> stages real Linux Bob G4 bundle!)
        let app2 = ctx.laravel_app.clone();
        let app2_in = ctx.laravel_app.clone();
        let rt2 = ctx.runtime.clone();
        let cid_cl = conv_id.clone();
        let resumed_outcome = app2
            .scope(async move || {
                let _fake = laravel::ai::fake()
                    .script::<agents::DirectorBunnyAgent>([laravel::ai::Reply::text(
                        "Colab G4 零挂载渲染包已获批并校验投递完毕，水密状态 WT=ok。",
                    )])
                    .prevent_stray_prompts();

                resume_paused_tool_approval(
                    app2_in,
                    rt2,
                    &cid_cl,
                    &pending_call_id,
                    "approve",
                    None,
                    None,
                )
                .await
            })
            .await
            .unwrap();

        assert!(resumed_outcome.reply.contains("WT=ok"));
        assert!(resumed_outcome.pending_approvals.is_empty());

        // 6. Test 0.6 L_max Segment Compaction + `retrieve_archived_transcripts`
        for idx in 0..8 {
            ctx.runtime
                .store
                .append_studio_message(
                    &conv_id,
                    1,
                    "user",
                    "User",
                    "",
                    "",
                    "",
                    &format!("Historical gear iteration #{idx} with titanium bezel_tolerance=0.02mm"),
                    &json!([]),
                    &json!([]),
                    None,
                    &json!([]),
                    0.0,
                    &json!({}),
                )
                .unwrap();
        }
        let seg = ctx
            .runtime
            .store
            .compact_conversation_history(1, &conv_id, 3, None)
            .unwrap()
            .expect("compaction archives older messages");
        let retrieved = ctx
            .runtime
            .store
            .retrieve_archived_transcripts(1, "bezel_tolerance", 3)
            .unwrap();
        assert!(!retrieved.is_empty());
        assert_eq!(retrieved[0].segment_id, seg.segment_id);
    }
}
