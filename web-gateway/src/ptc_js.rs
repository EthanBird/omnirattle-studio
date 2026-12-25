//! Sandboxed ES2024 `async/await` JavaScript Programmatic Tool Calling (PTC) Engine (`arXiv:2612.13801` §3.3).
//!
//! Executes multi-step JavaScript orchestration written by `DirectorBunnyAgent` or specialist sub-agents
//! inside a zero-ambient-authority `node:vm` isolated context (`Object.create(null)`, `codeGeneration: { strings: false, wasm: false }`),
//! with ZERO `process`, `require`, `fs`, `net`, `fetch`, or `child_process` globals.
//!
//! Injected async host capabilities inside the JS sandbox:
//!   - `await bob.spec(topic)`
//!   - `await bob.eval(script, { preview, commit })`
//!   - `await bob.variants(script, ["w=0.2", "w=0.3"])`
//!   - `await bob.renderContactSheet(script, { panelPx, spp })`
//!   - `await bob.renderAnimation(script, { frames, fps, spp, format })`
//!   - `await bob.exportMesh(script, format)`
//!   - `await arena.getState()` / `await arena.setKeyframes(tracks, anchors)` / `await arena.auditSweptCcd(script, durationSec, samples)`
//!   - `await ledger.addConstraint(category, rule)` / `await ledger.listConstraints()`
//!   - `await miniapp.list()` / `await miniapp.instantiate(slug, params)` / `await miniapp.register(def)`
//!   - `await tools.invoke(name, args)` (executes any of the 26 deferred tools with lossless coercion!)
//!   - `console.log(...)`

use crate::store::StudioStore;
use crate::token_layer::{
    DeferredExecEnv, DeferredToolRegistry, coerce_arguments_lossless, execute_deferred_tool,
};
use omnirattle_cartridge_spi::{
    CartridgeRegistry, incentive::scan_for_reward_hacking, wire_abi::SharedSceneArena,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

const NODE_VM_HARNESS_JS: &str = r#"
'use strict';
const vm = require('node:vm');
const readline = require('node:readline');

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
let nextRpcId = 1;
const pending = new Map();

function hostCall(method, params) {
  return new Promise((resolve) => {
    const id = nextRpcId++;
    pending.set(id, resolve);
    process.stdout.write(JSON.stringify({ kind: 'rpc_req', id, method, params: params ?? {} }) + '\n');
  });
}

rl.on('line', async (line) => {
  if (!line.trim()) return;
  let msg;
  try { msg = JSON.parse(line); } catch (_) { return; }

  if (msg.kind === 'rpc_res') {
    const fn = pending.get(msg.id);
    if (fn) {
      pending.delete(msg.id);
      fn(msg.payload);
    }
    return;
  }

  if (msg.kind === 'start') {
    const logs = [];
    const safeConsole = Object.freeze({
      log: (...args) => logs.push(args.map(a => typeof a === 'string' ? a : JSON.stringify(a)).join(' ')),
      warn: (...args) => logs.push('[warn] ' + args.map(a => typeof a === 'string' ? a : JSON.stringify(a)).join(' ')),
      error: (...args) => logs.push('[error] ' + args.map(a => typeof a === 'string' ? a : JSON.stringify(a)).join(' ')),
    });

    const bob = Object.freeze({
      spec: (topic) => hostCall('bob.spec', { topic: topic ?? 'core' }),
      eval: (script, opts) => hostCall('bob.eval', { script, ...(opts || {}) }),
      variants: (script, variants) => hostCall('bob.variants', { script, variants: variants || [] }),
      renderContactSheet: (script, opts) => hostCall('bob.renderContactSheet', { script, ...(opts || {}) }),
      renderAnimation: (script, opts) => hostCall('bob.renderAnimation', { script, ...(opts || {}) }),
      exportMesh: (script, format) => hostCall('bob.exportMesh', { script, format: format || 'glb' }),
    });

    const arena = Object.freeze({
      getState: () => hostCall('arena.getState', {}),
      setKeyframes: (tracks, anchors) => hostCall('arena.setKeyframes', { tracks, anchors }),
      auditSweptCcd: (script, durationSec, sampleCount) =>
        hostCall('arena.auditSweptCcd', { script, duration_sec: durationSec ?? 2.0, sample_count: sampleCount ?? 6 }),
    });

    const ledger = Object.freeze({
      addConstraint: (category, rule) => hostCall('ledger.addConstraint', { category, rule }),
      listConstraints: () => hostCall('ledger.listConstraints', {}),
    });

    const miniapp = Object.freeze({
      list: () => hostCall('miniapp.op', { action: 'list' }),
      instantiate: (slug, params) => hostCall('miniapp.op', { action: 'instantiate', slug, params: params || {} }),
      register: (def) => hostCall('miniapp.op', { action: 'register', ...(def || {}) }),
    });

    const tools = Object.freeze({
      search: (query, topK) => hostCall('tools.search', { query, top_k: topK ?? 4 }),
      invoke: (toolName, args) => hostCall('tools.invoke', { tool_name: toolName, arguments: args || {} }),
    });

    const pcb = Object.freeze({
      evaluateDrc: (pcbScript, commit) => hostCall('tools.invoke', {
        tool_name: 'pcb_synthesizer_and_drc',
        arguments: { pcb_script: pcbScript, commit_to_workspace: commit !== false },
      }),
    });

    const blood = Object.freeze({
      checkModule: (bloodSource, commit) => hostCall('tools.invoke', {
        tool_name: 'blood_module_check_and_test',
        arguments: { blood_source: bloodSource, commit_to_workspace: commit !== false },
      }),
    });

    const sandbox = Object.create(null);
    Object.assign(sandbox, {
      console: safeConsole,
      bob,
      arena,
      ledger,
      miniapp,
      tools,
      pcb,
      blood,
      Math,
      JSON,
      Number,
      String,
      Boolean,
      Array,
      Object,
      Promise,
      Date,
      RegExp,
      Map,
      Set,
      parseFloat,
      parseInt,
      isFinite,
      isNaN,
    });

    const ctx = vm.createContext(sandbox, {
      name: 'OmniRattlePtcSandbox',
      codeGeneration: { strings: false, wasm: false },
    });

    const wrappedSource = `(async () => {\n${msg.js_code}\n})()`;
    try {
      const script = new vm.Script(wrappedSource, { filename: 'ptc_program.js' });
      const resultPromise = script.runInContext(ctx, { timeout: 2500 });
      const returnValue = await resultPromise;
      process.stdout.write(JSON.stringify({
        kind: 'done',
        ok: true,
        return_value: returnValue === undefined ? null : returnValue,
        logs,
      }) + '\n');
    } catch (err) {
      process.stdout.write(JSON.stringify({
        kind: 'done',
        ok: false,
        error: String(err && err.stack ? err.stack : err),
        logs,
      }) + '\n');
    }
    process.exit(0);
  }
});
"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PtcJsExecutionReport {
    pub ok: bool,
    pub bridge_calls_count: usize,
    pub scene_mutated: bool,
    pub elapsed_ms: u64,
    pub return_value: Value,
    pub logs: Vec<String>,
    pub error: Option<String>,
}

pub struct PtcJsHostContext<'a> {
    pub space_id: i64,
    pub cartridge_id: &'a str,
    pub store: &'a StudioStore,
    pub registry: &'a CartridgeRegistry,
    pub deferred_tools: &'a DeferredToolRegistry,
    pub arena: &'a SharedSceneArena,
    pub vendor_bob_dir: &'a Path,
    pub artifacts_dir: &'a Path,
}

async fn handle_ptc_rpc_call(
    host: &PtcJsHostContext<'_>,
    method: &str,
    params: &Value,
    scene_mutated: &mut bool,
) -> Value {
    let exec_env = DeferredExecEnv {
        space_id: host.space_id,
        cartridge_id: host.cartridge_id,
        store: host.store,
        registry: host.registry,
        arena: host.arena,
        vendor_bob_dir: host.vendor_bob_dir,
        artifacts_dir: host.artifacts_dir,
    };

    match method {
        "bob.spec" => {
            let topic = params.get("topic").and_then(Value::as_str);
            let cart = host
                .registry
                .get(host.cartridge_id)
                .or_else(|| host.registry.default_cartridge());
            match cart {
                Some(c) => match c.progressive_spec(topic).await {
                    Ok(txt) => json!({ "ok": true, "spec": txt }),
                    Err(e) => json!({ "ok": false, "error": e }),
                },
                None => json!({ "ok": false, "error": "Cartridge not registered" }),
            }
        }

        "bob.eval" => {
            let script = params["script"].as_str().unwrap_or("");
            if let Some(cheat) = scan_for_reward_hacking(script, None, None) {
                return json!({ "ok": false, "reward_hacking_blocked": true, "error": cheat });
            }
            let preview = params["preview"].as_bool().unwrap_or(true);
            let commit = params.get("commit").and_then(Value::as_bool).unwrap_or(true);

            let cart = host
                .registry
                .get(host.cartridge_id)
                .or_else(|| host.registry.default_cartridge());
            let Some(c) = cart else {
                return json!({ "ok": false, "error": "Cartridge missing" });
            };

            let out_dir = if commit {
                host.artifacts_dir.to_path_buf()
            } else {
                std::env::temp_dir().join(format!("omnirattle_ptc_eval_{}", host.space_id))
            };

            match c
                .evaluate_and_score_potential(host.space_id as u64, script, preview, &out_dir)
                .await
            {
                Ok(diff) => {
                    let wt_ok = diff.ok && diff.potential.leaky_or_unrouted_count == 0;
                    if commit && diff.ok {
                        *scene_mutated = true;
                        let snap = host.arena.get_or_init(host.space_id as u64);
                        let _ = host.arena.commit_subdomain_mutation(
                            host.space_id as u64,
                            0,
                            snap.epochs,
                            script,
                            diff.potential.phi_total(),
                        );
                        if let Ok(ep) = host.store.update_space_script_and_potential(
                            host.space_id,
                            host.cartridge_id,
                            script,
                            diff.potential.phi_total(),
                        ) {
                            let _ = host.store.record_space_revision(
                                host.space_id,
                                ep,
                                "ptc_js:bob.eval",
                                "JavaScript PTC 沙箱提交模型更新",
                                script,
                                diff.potential.phi_total(),
                                wt_ok,
                                &diff.compact_observation,
                            );
                        }
                    }
                    json!({
                        "ok": diff.ok,
                        "elapsed_ms": diff.elapsed_ms,
                        "phi_total": diff.potential.phi_total(),
                        "watertight_ok": wt_ok,
                        "compact_observation": diff.compact_observation,
                        "warnings": diff.warnings,
                    })
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }

        "bob.variants" => match execute_deferred_tool(&exec_env, "bob_batch_variant_sweep", params).await {
            Ok(v) => v,
            Err(e) => json!({ "ok": false, "error": e }),
        },

        "bob.renderContactSheet" => {
            let mapped = json!({
                "script": params.get("script").cloned().unwrap_or(Value::Null),
                "panel_px": params.get("panelPx").or_else(|| params.get("panel_px")).cloned().unwrap_or(json!(300)),
                "spp": params.get("spp").cloned().unwrap_or(json!(12)),
            });
            match execute_deferred_tool(&exec_env, "bob_render_4view_contact_sheet", &mapped).await {
                Ok(v) => v,
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }

        "bob.renderAnimation" => {
            *scene_mutated = true;
            match execute_deferred_tool(&exec_env, "bob_render_local_animation", params).await {
                Ok(v) => v,
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }

        "bob.exportMesh" => match execute_deferred_tool(&exec_env, "bob_export_cad_format", params).await {
            Ok(v) => v,
            Err(e) => json!({ "ok": false, "error": e }),
        },

        "arena.getState" => match host.store.get_space(host.space_id) {
            Ok(sp) => json!({ "ok": true, "space": sp }),
            Err(e) => json!({ "ok": false, "error": e }),
        },

        "arena.setKeyframes" => {
            *scene_mutated = true;
            let tracks = params.get("tracks").cloned().unwrap_or_else(|| json!([]));
            let anchors = params.get("anchors").cloned().unwrap_or_else(|| json!([]));
            match host
                .store
                .update_space_tracks_and_anchors(host.space_id, &tracks, &anchors)
            {
                Ok(ep) => json!({ "ok": true, "track_epoch": ep }),
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }

        "arena.auditSweptCcd" => {
            match execute_deferred_tool(&exec_env, "bob_swept_ccd_kinematic_audit", params).await {
                Ok(v) => v,
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }

        "ledger.addConstraint" => {
            let cat = params["category"].as_str().unwrap_or("general");
            let rule = params["rule"].as_str().unwrap_or("");
            match host.store.add_constraint(host.space_id, cat, rule) {
                Ok(id) => json!({ "ok": true, "id": id }),
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }

        "ledger.listConstraints" => match host.store.active_constraints_capped_500_tok(host.space_id) {
            Ok((items, _)) => json!({ "ok": true, "constraints": items }),
            Err(e) => json!({ "ok": false, "error": e }),
        },

        "miniapp.op" => {
            match execute_deferred_tool(&exec_env, "miniapp_package_and_instantiate", params).await {
                Ok(v) => v,
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }

        "tools.search" => {
            let q = params["query"].as_str().unwrap_or("");
            let top_k = params["top_k"].as_i64().unwrap_or(4) as usize;
            json!({ "ok": true, "tools": host.deferred_tools.search_bm25(q, top_k) })
        }

        "tools.invoke" => {
            let name = params["tool_name"].as_str().unwrap_or("");
            let raw_args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let Some(def) = host.deferred_tools.find_exact(name) else {
                return json!({ "ok": false, "error": format!("Unknown deferred tool '{name}'") });
            };
            let coerced = coerce_arguments_lossless(&raw_args, &def.parameters_schema);
            if matches!(
                name,
                "bob_csg_boolean_assembly"
                    | "pcb_synthesizer_and_drc"
                    | "blood_module_check_and_test"
                    | "bob_render_local_animation"
            ) {
                *scene_mutated = true;
            }
            match execute_deferred_tool(&exec_env, name, &coerced).await {
                Ok(v) => v,
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }

        other => json!({ "ok": false, "error": format!("Unknown PTC RPC method '{other}'") }),
    }
}

/// Runs an ES2024 `async/await` JavaScript PTC script inside the locked-down `node:vm` sandbox!
pub async fn run_ptc_javascript_sandbox(
    host: &PtcJsHostContext<'_>,
    js_code: &str,
) -> Result<PtcJsExecutionReport, String> {
    let t0 = Instant::now();
    let mut child = Command::new("node")
        .arg("-e")
        .arg(NODE_VM_HARNESS_JS)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Failed spawning isolated node:vm PTC sandbox: {e}"))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Missing PTC child stdin".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Missing PTC child stdout".to_string())?;

    let start_msg = json!({
        "kind": "start",
        "js_code": js_code,
    });
    stdin
        .write_all(format!("{start_msg}\n").as_bytes())
        .await
        .map_err(|e| format!("Failed sending PTC start payload: {e}"))?;
    stdin.flush().await.ok();

    let mut lines = BufReader::new(stdout).lines();
    let mut bridge_calls_count = 0usize;
    let mut scene_mutated = false;
    let max_bridge_calls = 64usize;

    let loop_fut = async {
        while let Some(line) = lines
            .next_line()
            .await
            .map_err(|e| format!("PTC stdout read error: {e}"))?
        {
            let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            match msg.get("kind").and_then(Value::as_str) {
                Some("rpc_req") => {
                    let id = msg["id"].as_u64().unwrap_or(0);
                    let method = msg["method"].as_str().unwrap_or("");
                    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
                    bridge_calls_count += 1;

                    let payload = if bridge_calls_count > max_bridge_calls {
                        json!({ "ok": false, "error": "PTC max bridge call cap (64) exceeded" })
                    } else {
                        handle_ptc_rpc_call(host, method, &params, &mut scene_mutated).await
                    };

                    let reply = json!({
                        "kind": "rpc_res",
                        "id": id,
                        "payload": payload,
                    });
                    stdin
                        .write_all(format!("{reply}\n").as_bytes())
                        .await
                        .map_err(|e| format!("Failed writing PTC rpc_res: {e}"))?;
                    stdin.flush().await.ok();
                }
                Some("done") => {
                    let ok = msg["ok"].as_bool().unwrap_or(false);
                    let return_value = msg.get("return_value").cloned().unwrap_or(Value::Null);
                    let logs = msg["logs"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(ToOwned::to_owned))
                                .collect()
                        })
                        .unwrap_or_default();
                    let error = msg
                        .get("error")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned);
                    return Ok(PtcJsExecutionReport {
                        ok,
                        bridge_calls_count,
                        scene_mutated,
                        elapsed_ms: t0.elapsed().as_millis() as u64,
                        return_value,
                        logs,
                        error,
                    });
                }
                _ => {}
            }
        }
        Err("PTC sandbox exited without returning a completion packet".to_string())
    };

    tokio::time::timeout(Duration::from_secs(35), loop_fut)
        .await
        .map_err(|_| "PTC JavaScript execution timed out after 35s".to_string())?
}
