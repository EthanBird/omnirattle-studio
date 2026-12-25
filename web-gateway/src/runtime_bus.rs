//! Real-Time Server-Sent Events (`RuntimeEventBus`) & Active Agent Run Steering/Cancellation Registry.
//!
//! Streams live typed multi-agent telemetry to the Web Studio IDE:
//!   - `run_started`, `reasoning_delta`, `text_delta`
//!   - `tool_call_started`, `tool_progress`, `tool_call_finished`
//!   - `scene_artifact_updated` (triggers instant mid-turn Three.js GLB & Bob Preview hot-reload!)
//!   - `potential_reward_tick` ($\Phi_t$, dense reward $r_t$, cached vs uncached token ratio, stall stage)
//!   - `subagent_task_updated` (`K <= 20` Bunny swarm lifecycle)
//!   - `speculative_branch_event` (Tier-3 Best-of-$M$ parallel `SceneArena` fork tournament)
//!   - `verifier_gate_report` (4-view contact sheet + multimodal critique + BLAKE3 certificate)
//!   - `approval_paused` (High-stakes Colab GPU / SSH boundary with editable JSON arguments)
//!   - `compaction_completed`, `run_finished`, `run_error`

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tokio::sync::broadcast;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum StudioSseEvent {
    RunStarted {
        run_id: String,
        space_id: i64,
        conversation_id: String,
        regime_used: String,
        model_used: String,
        aesthetic_lock_applied: bool,
    },
    ReasoningDelta {
        run_id: String,
        conversation_id: String,
        agent_name: String,
        delta: String,
    },
    TextDelta {
        run_id: String,
        conversation_id: String,
        agent_name: String,
        delta: String,
    },
    ToolCallStarted {
        run_id: String,
        conversation_id: String,
        agent_name: String,
        call_id: String,
        tool_name: String,
        arguments: Value,
    },
    ToolProgress {
        run_id: String,
        conversation_id: String,
        call_id: String,
        message: String,
    },
    ToolCallFinished {
        run_id: String,
        conversation_id: String,
        agent_name: String,
        call_id: String,
        tool_name: String,
        failed: bool,
        output_preview: String,
    },
    SceneArtifactUpdated {
        space_id: i64,
        cartridge_id: String,
        phi_total: f64,
        watertight_ok: bool,
        compact_observation: String,
        glb_url: Option<String>,
        preview_url: Option<String>,
    },
    PotentialRewardTick {
        space_id: i64,
        run_id: String,
        step_num: usize,
        phi_total: f64,
        step_reward_rt: f64,
        escalation_stage: u8,
        escalation_action: String,
        uncached_input_tokens: u64,
        cached_input_tokens: u64,
        output_tokens: u64,
    },
    SubagentTaskUpdated {
        space_id: i64,
        task: Value,
    },
    SpeculativeTournamentEvent {
        space_id: i64,
        run_id: String,
        branch_index: usize,
        total_branches: usize,
        status: String,
        utility_score: Option<f64>,
        watertight_ok: Option<bool>,
    },
    VerifierGateReport {
        space_id: i64,
        run_id: String,
        passed: bool,
        quality_score: f64,
        certificate_hash: String,
        contact_sheet_url: Option<String>,
        critique: String,
        failed_criteria: Vec<String>,
    },
    ApprovalPaused {
        run_id: String,
        space_id: i64,
        conversation_id: String,
        pending_approvals: Value,
    },
    CompactionCompleted {
        space_id: i64,
        conversation_id: String,
        segment_id: String,
        turn_range: String,
    },
    SetupRequired {
        run_id: String,
        space_id: i64,
        conversation_id: String,
        detected_local_clis: Value,
        message: String,
    },
    RunFinished {
        run_id: String,
        space_id: i64,
        conversation_id: String,
        message_id: i64,
        reply: String,
    },
    RunError {
        run_id: String,
        space_id: i64,
        conversation_id: String,
        error: String,
    },
    AgentTransportTelemetry {
        payload: Value,
    },
    FastcolabAuthCompleted {
        account_email: String,
    },
}

pub struct ActiveRunHandle {
    pub cancelled: Arc<AtomicBool>,
    pub steering_notes: Arc<Mutex<Vec<String>>>,
}

pub struct RuntimeEventBus {
    tx: broadcast::Sender<StudioSseEvent>,
    active_runs: Mutex<HashMap<String, ActiveRunHandle>>,
}

impl Default for RuntimeEventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl RuntimeEventBus {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(512);
        Self {
            tx,
            active_runs: Mutex::new(HashMap::new()),
        }
    }

    pub fn emit(&self, ev: StudioSseEvent) {
        let _ = self.tx.send(ev);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<StudioSseEvent> {
        self.tx.subscribe()
    }

    pub fn register_run(&self, run_id: &str) -> (Arc<AtomicBool>, Arc<Mutex<Vec<String>>>) {
        let cancelled = Arc::new(AtomicBool::new(false));
        let steering_notes = Arc::new(Mutex::new(Vec::new()));
        self.active_runs.lock().unwrap().insert(
            run_id.to_string(),
            ActiveRunHandle {
                cancelled: cancelled.clone(),
                steering_notes: steering_notes.clone(),
            },
        );
        (cancelled, steering_notes)
    }

    pub fn unregister_run(&self, run_id: &str) {
        self.active_runs.lock().unwrap().remove(run_id);
    }

    pub fn steer_or_cancel_run(&self, run_id: &str, cancel: bool, steer_message: Option<String>) -> bool {
        let guard = self.active_runs.lock().unwrap();
        let Some(handle) = guard.get(run_id) else {
            return false;
        };
        if cancel {
            handle.cancelled.store(true, Ordering::SeqCst);
        }
        if let Some(msg) = steer_message.filter(|s| !s.trim().is_empty()) {
            handle.steering_notes.lock().unwrap().push(msg);
        }
        true
    }
}
