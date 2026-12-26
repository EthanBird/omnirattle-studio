//! Real-Time Server-Sent Events (`RuntimeEventBus`), Deterministic Agent Run State Machine,
//! `2.5s` Keep-Alive Heartbeat Watchdog, & Chronologically Interleaved Segmented Thinking Buffer.
//!
//! State Machine Transitions per Active Conversation Run:
//!   `Queued` -> `Planning` -> `Reasoning` <-> `ExecutingTools` / `DelegatingSubagents`
//!   -> `Verifying` (-> `SelfHealing`) -> `AwaitingApproval` | `Completed` | `Failed` | `Cancelled`
//!
//! Every active run maintains a live `LiveRunSnapshot` inside `RuntimeEventBus` (including chronologically
//! segmented `Thinking` blocks separated by tool calls!) and emits `RunHeartbeat` every `2.5s` so:
//!   - Browser `F5` reloads, tab switches, or second LAN devices immediately rehydrate running spinners,
//!     current state-machine phase, elapsed time, and every segmented thought/tool step.
//!   - Stalled/orphaned runs exceeding the inactivity watchdog threshold are safely reaped.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;
use tokio::task::AbortHandle;

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn format_char_count_zh(chars: usize) -> String {
    if chars >= 1000 {
        format!("{:.1}k 字", (chars as f64) / 1000.0)
    } else {
        format!("{chars} 字")
    }
}

/// Extracts the latest Markdown bold section heading (`**Heading**`) or clean non-empty summary
/// line from a streaming reasoning trace (such as Gemini Carbon / Claude / DeepSeek thoughts)
/// so the live UI focus bar displays real-time reasoning intent instead of a static spinner!
fn extract_latest_thought_heading(thought: &str) -> Option<String> {
    // 1. Prefer latest closed `**Heading**` near the tail of the thought stream
    let tail_start = thought
        .char_indices()
        .rev()
        .nth(1400)
        .map(|(i, _)| i)
        .unwrap_or(0);
    let tail = &thought[tail_start..];
    let mut cursor = tail;
    let mut latest_bold: Option<String> = None;
    while let Some(open_idx) = cursor.find("**") {
        let after_open = &cursor[open_idx + 2..];
        if let Some(close_idx) = after_open.find("**") {
            let candidate = after_open[..close_idx].trim();
            if !candidate.is_empty()
                && !candidate.contains('\n')
                && candidate.chars().count() >= 4
                && candidate.chars().count() <= 72
            {
                latest_bold = Some(candidate.to_string());
            }
            cursor = &after_open[close_idx + 2..];
        } else {
            break;
        }
    }
    if latest_bold.is_some() {
        return latest_bold;
    }

    // 2. Fallback: latest complete non-code line (excluding the active incomplete trailing line)
    let mut lines: Vec<&str> = tail.lines().collect();
    if !tail.ends_with('\n') && !lines.is_empty() {
        lines.pop();
    }
    for raw_line in lines.into_iter().rev().take(8) {
        let cleaned = raw_line
            .trim()
            .trim_start_matches(['#', '-', '*', '>', ' '])
            .trim();
        let len = cleaned.chars().count();
        if len >= 6
            && len <= 68
            && !cleaned.starts_with("```")
            && !cleaned.starts_with('{')
            && !cleaned.starts_with('|')
        {
            return Some(cleaned.to_string());
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatePhase {
    Queued,
    Planning,
    Reasoning,
    ExecutingTools,
    DelegatingSubagents,
    Verifying,
    SelfHealing,
    AwaitingApproval,
    Completed,
    Failed,
    Cancelled,
}

impl RunStatePhase {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::AwaitingApproval | Self::Completed | Self::Failed | Self::Cancelled
        )
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Queued => "排队就绪",
            Self::Planning => "规划上下文",
            Self::Reasoning => "深度思考中",
            Self::ExecutingTools => "执行工具中",
            Self::DelegatingSubagents => "子智能体协作中",
            Self::Verifying => "四视图终审中",
            Self::SelfHealing => "几何自愈修正中",
            Self::AwaitingApproval => "等待人工审批",
            Self::Completed => "已完成",
            Self::Failed => "执行异常",
            Self::Cancelled => "已停止",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlanStepItem {
    pub title: String,
    /// `"pending"` | `"in_progress"` | `"done"` | `"skipped"` | `"failed"`
    pub status: String,
}

fn default_narrative_source() -> String {
    "agent".to_string()
}

/// Chronologically interleaved turn timeline segment:
/// Ensures multi-step reasoning, Progress Updates / Step Summaries / Status Narratives,
/// live Step Checklists, and Tool Result Micro-Digests render in exact chronological order!
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TurnTimelineSegment {
    Plan {
        steps: Vec<PlanStepItem>,
    },
    Thinking {
        segment_id: String,
        step_index: usize,
        text: String,
        finished: bool,
    },
    Narrative {
        segment_id: String,
        step_index: usize,
        text: String,
        #[serde(default = "default_narrative_source")]
        source: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        phase_badge: Option<String>,
    },
    Tool {
        id: String,
        name: String,
        arguments: Value,
        status: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        progress: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        digest: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elapsed_ms: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        output_preview: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveRunSnapshot {
    pub run_id: String,
    pub space_id: i64,
    pub conversation_id: String,
    pub phase: RunStatePhase,
    pub phase_label: String,
    pub phase_detail: String,
    #[serde(default)]
    pub focus_text: String,
    #[serde(default)]
    pub plan_steps: Vec<PlanStepItem>,
    pub step_index: usize,
    pub model_used: String,
    pub regime_used: String,
    pub started_at_ms: u64,
    pub last_activity_ms: u64,
    pub last_heartbeat_ms: u64,
    pub elapsed_ms: u64,
    pub heartbeat_seq: u64,
    pub segments: Vec<TurnTimelineSegment>,
    pub live_text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum StudioSseEvent {
    ActiveRunsSnapshot {
        runs: Vec<LiveRunSnapshot>,
    },
    RunStarted {
        run_id: String,
        space_id: i64,
        conversation_id: String,
        regime_used: String,
        model_used: String,
        aesthetic_lock_applied: bool,
    },
    RunPhaseChanged {
        run_id: String,
        space_id: i64,
        conversation_id: String,
        phase: RunStatePhase,
        phase_label: String,
        phase_detail: String,
        step_index: usize,
    },
    RunHeartbeat {
        run_id: String,
        space_id: i64,
        conversation_id: String,
        phase: RunStatePhase,
        phase_label: String,
        phase_detail: String,
        focus_text: String,
        step_index: usize,
        elapsed_ms: u64,
        idle_ms: u64,
        heartbeat_seq: u64,
    },
    ProgressUpdated {
        run_id: String,
        space_id: i64,
        conversation_id: String,
        focus_text: String,
        narrative: Option<TurnTimelineSegment>,
        plan_steps: Option<Vec<PlanStepItem>>,
        clear_live_text: bool,
    },
    ReasoningDelta {
        run_id: String,
        conversation_id: String,
        agent_name: String,
        segment_id: String,
        step_index: usize,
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        digest: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elapsed_ms: Option<u64>,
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
    ModelOAuthCompleted {
        provider_slug: String,
        display_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account_label: Option<String>,
    },
}

pub struct ActiveRunHandle {
    pub cancelled: Arc<AtomicBool>,
    pub steering_notes: Arc<Mutex<Vec<String>>>,
    pub snapshot: LiveRunSnapshot,
    pub next_think_idx: usize,
    pub next_narrative_idx: usize,
    pub custom_focus_set_at_ms: u64,
    pub has_narrative_in_current_phase: bool,
    pub has_new_thinking_since_last_tool: bool,
    pub completed_tools_in_prev_batch: usize,
    pub last_completed_tool_label: Option<String>,
    pub last_completed_digest: Option<String>,
    pub tool_start_times: HashMap<String, u64>,
    pub in_flight_long_ops: usize,
    pub stall_reason: Option<String>,
    pub heartbeat_abort: Option<AbortHandle>,
}

/// RAII lease acquired while a subagent, parallel subagent batch, Colab Rattle proof, or GPU video
/// render is actively running under a parent `run_id`, preventing false-positive watchdog reaping!
pub struct InFlightLongOpLease {
    bus: Arc<RuntimeEventBus>,
    run_id: String,
}

impl Drop for InFlightLongOpLease {
    fn drop(&mut self) {
        self.bus.adjust_in_flight_ops(&self.run_id, -1);
    }
}

pub struct RuntimeEventBus {
    tx: broadcast::Sender<StudioSseEvent>,
    active_runs: Mutex<HashMap<String, ActiveRunHandle>>,
}

/// RAII guard guaranteeing that an active run's heartbeat timer and registry slot are ALWAYS
/// cleaned up when the run task completes, errors, or is cancelled.
pub struct RunLifecycleGuard {
    bus: Arc<RuntimeEventBus>,
    pub run_id: String,
}

impl Drop for RunLifecycleGuard {
    fn drop(&mut self) {
        self.bus.unregister_run(&self.run_id);
    }
}

impl Default for RuntimeEventBus {
    fn default() -> Self {
        Self::new()
    }
}

const HEARTBEAT_INTERVAL_MS: u64 = 2_500;
const STALL_REAP_TIMEOUT_MS: u64 = 360_000; // 6 minutes of zero LLM/tool/progress activity
const LONG_OP_STALL_TIMEOUT_MS: u64 = 1_200_000; // 20 minutes of zero subagent/remote-compute heartbeat activity
const HARD_DEAD_TASK_GRACE_MS: u64 = 90_000; // Extra grace window allowing parent task to flush WAL checkpoint before hard reap

impl RuntimeEventBus {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(1024);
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

    /// Registers a run in the deterministic state machine and starts its `2.5s` keep-alive heartbeat task!
    pub fn register_run_with_lifecycle(
        self: &Arc<Self>,
        run_id: &str,
        space_id: i64,
        conversation_id: &str,
        model_used: &str,
        regime_used: &str,
        initial_phase: RunStatePhase,
    ) -> (Arc<AtomicBool>, Arc<Mutex<Vec<String>>>, RunLifecycleGuard) {
        let (cancelled, notes) = self.insert_run_entry(
            run_id,
            space_id,
            conversation_id,
            model_used,
            regime_used,
            initial_phase,
            true,
        );
        let guard = RunLifecycleGuard {
            bus: Arc::clone(self),
            run_id: run_id.to_string(),
        };
        (cancelled, notes, guard)
    }

    /// Backwards-compatible helper when `Arc<RuntimeEventBus>` is not needed for an RAII guard.
    pub fn register_run(&self, run_id: &str) -> (Arc<AtomicBool>, Arc<Mutex<Vec<String>>>) {
        self.insert_run_entry(
            run_id,
            1,
            "",
            "agent",
            "Auto",
            RunStatePhase::Planning,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_run_entry(
        &self,
        run_id: &str,
        space_id: i64,
        conversation_id: &str,
        model_used: &str,
        regime_used: &str,
        initial_phase: RunStatePhase,
        spawn_heartbeat: bool,
    ) -> (Arc<AtomicBool>, Arc<Mutex<Vec<String>>>) {
        // If an existing entry with the same `run_id` was pre-registered in `Queued` phase, upgrade it in place!
        {
            let mut map = self.active_runs.lock().unwrap();
            if let Some(existing) = map.get_mut(run_id) {
                let now = now_unix_ms();
                if space_id > 0 {
                    existing.snapshot.space_id = space_id;
                }
                if !conversation_id.is_empty() {
                    existing.snapshot.conversation_id = conversation_id.to_string();
                }
                if !model_used.is_empty() {
                    existing.snapshot.model_used = model_used.to_string();
                }
                if !regime_used.is_empty() {
                    existing.snapshot.regime_used = regime_used.to_string();
                }
                existing.snapshot.phase = initial_phase;
                existing.snapshot.phase_label = initial_phase.label_zh().to_string();
                existing.snapshot.last_activity_ms = now;
                return (existing.cancelled.clone(), existing.steering_notes.clone());
            }
        }

        let now = now_unix_ms();
        let cancelled = Arc::new(AtomicBool::new(false));
        let steering_notes = Arc::new(Mutex::new(Vec::new()));
        let snapshot = LiveRunSnapshot {
            run_id: run_id.to_string(),
            space_id,
            conversation_id: conversation_id.to_string(),
            phase: initial_phase,
            phase_label: initial_phase.label_zh().to_string(),
            phase_detail: initial_phase.label_zh().to_string(),
            focus_text: "正在分析任务并规划执行阶段…".to_string(),
            plan_steps: Vec::new(),
            step_index: 0,
            model_used: model_used.to_string(),
            regime_used: regime_used.to_string(),
            started_at_ms: now,
            last_activity_ms: now,
            last_heartbeat_ms: now,
            elapsed_ms: 0,
            heartbeat_seq: 0,
            segments: Vec::new(),
            live_text: String::new(),
        };

        self.active_runs.lock().unwrap().insert(
            run_id.to_string(),
            ActiveRunHandle {
                cancelled: cancelled.clone(),
                steering_notes: steering_notes.clone(),
                snapshot,
                next_think_idx: 0,
                next_narrative_idx: 0,
                custom_focus_set_at_ms: 0,
                has_narrative_in_current_phase: false,
                has_new_thinking_since_last_tool: false,
                completed_tools_in_prev_batch: 0,
                last_completed_tool_label: None,
                last_completed_digest: None,
                tool_start_times: HashMap::new(),
                in_flight_long_ops: 0,
                stall_reason: None,
                heartbeat_abort: None,
            },
        );

        if spawn_heartbeat {
            // Note: heartbeat task is attached by `spawn_heartbeat_for_run` when an `Arc<Self>` is available.
        }

        (cancelled, steering_notes)
    }

    pub fn update_run_metadata(&self, run_id: &str, model_used: &str, regime_used: &str) {
        if let Ok(mut map) = self.active_runs.lock()
            && let Some(entry) = map.get_mut(run_id)
        {
            if !model_used.is_empty() {
                entry.snapshot.model_used = model_used.to_string();
            }
            if !regime_used.is_empty() {
                entry.snapshot.regime_used = regime_used.to_string();
            }
            entry.snapshot.last_activity_ms = now_unix_ms();
        }
    }

    pub fn acquire_long_op_lease(self: &Arc<Self>, run_id: &str) -> InFlightLongOpLease {
        self.adjust_in_flight_ops(run_id, 1);
        InFlightLongOpLease {
            bus: Arc::clone(self),
            run_id: run_id.to_string(),
        }
    }

    pub fn adjust_in_flight_ops(&self, run_id: &str, delta: isize) {
        if let Ok(mut map) = self.active_runs.lock()
            && let Some(entry) = map.get_mut(run_id)
        {
            if delta >= 0 {
                entry.in_flight_long_ops = entry.in_flight_long_ops.saturating_add(delta as usize);
            } else {
                entry.in_flight_long_ops =
                    entry.in_flight_long_ops.saturating_sub((-delta) as usize);
            }
            entry.snapshot.last_activity_ms = now_unix_ms();
        }
    }

    /// Propagates live subagent / background tool activity to `parent_run_id` so `idle_ms` stays
    /// fresh and the UI live status bar shows what active subagents are currently doing!
    pub fn touch_run_activity(&self, run_id: &str, detail: Option<&str>) {
        if run_id.is_empty() {
            return;
        }
        let mut guard = match self.active_runs.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        let Some(entry) = guard.get_mut(run_id) else {
            return;
        };
        let now = now_unix_ms();
        entry.snapshot.last_activity_ms = now;
        entry.snapshot.elapsed_ms = now.saturating_sub(entry.snapshot.started_at_ms);
        if let Some(d) = detail.map(str::trim).filter(|s| !s.is_empty()) {
            entry.snapshot.phase_detail = d.to_string();
            if now.saturating_sub(entry.custom_focus_set_at_ms) > 4_000 {
                entry.snapshot.focus_text = d.to_string();
            }
        }
    }

    pub fn stall_reason(&self, run_id: &str) -> Option<String> {
        self.active_runs
            .lock()
            .ok()
            .and_then(|g| g.get(run_id).and_then(|e| e.stall_reason.clone()))
    }

    pub fn is_cancelled(&self, run_id: &str) -> bool {
        self.active_runs
            .lock()
            .ok()
            .and_then(|g| g.get(run_id).map(|e| e.cancelled.load(Ordering::SeqCst)))
            .unwrap_or(false)
    }

    /// Spawns the `2.5s` periodic keep-alive `RunHeartbeat` emitter and stall watchdog for `run_id`.
    pub fn spawn_heartbeat_for_run(self: &Arc<Self>, run_id: &str) {
        let Ok(tokio_handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let bus = Arc::clone(self);
        let rid = run_id.to_string();
        let join = tokio_handle.spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_millis(HEARTBEAT_INTERVAL_MS));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // Skip immediate 0ms tick
            ticker.tick().await;
            loop {
                ticker.tick().await;
                let now = now_unix_ms();
                let mut soft_stall_phase_ev: Option<StudioSseEvent> = None;
                let mut hard_reap_error: Option<(i64, String, String)> = None;
                let hb_event = {
                    let mut guard = bus.active_runs.lock().unwrap();
                    let Some(entry) = guard.get_mut(&rid) else {
                        break;
                    };
                    let elapsed = now.saturating_sub(entry.snapshot.started_at_ms);
                    let idle = now.saturating_sub(entry.snapshot.last_activity_ms);
                    entry.snapshot.last_heartbeat_ms = now;
                    entry.snapshot.elapsed_ms = elapsed;
                    entry.snapshot.heartbeat_seq += 1;

                    let stall_limit = if entry.in_flight_long_ops > 0 {
                        LONG_OP_STALL_TIMEOUT_MS
                    } else {
                        STALL_REAP_TIMEOUT_MS
                    };

                    if idle > stall_limit {
                        let secs = stall_limit / 1000;
                        let msg = format!(
                            "运行看门狗检测到连续 {secs} 秒无上游/工具响应，已触发 WAL 安全断点保护（可从断点继续执行）。"
                        );
                        if entry.stall_reason.is_none() {
                            entry.stall_reason = Some(msg.clone());
                            entry.cancelled.store(true, Ordering::SeqCst);
                            entry.snapshot.phase = RunStatePhase::Failed;
                            entry.snapshot.phase_label = "断点保护中".into();
                            entry.snapshot.phase_detail = msg.clone();
                            soft_stall_phase_ev = Some(StudioSseEvent::RunPhaseChanged {
                                run_id: rid.clone(),
                                space_id: entry.snapshot.space_id,
                                conversation_id: entry.snapshot.conversation_id.clone(),
                                phase: RunStatePhase::Failed,
                                phase_label: entry.snapshot.phase_label.clone(),
                                phase_detail: msg,
                                step_index: entry.snapshot.step_index,
                            });
                        }
                        if idle > stall_limit + HARD_DEAD_TASK_GRACE_MS {
                            hard_reap_error = Some((
                                entry.snapshot.space_id,
                                entry.snapshot.conversation_id.clone(),
                                entry.stall_reason.clone().unwrap_or_default(),
                            ));
                        }
                        None
                    } else {
                        Some(StudioSseEvent::RunHeartbeat {
                            run_id: rid.clone(),
                            space_id: entry.snapshot.space_id,
                            conversation_id: entry.snapshot.conversation_id.clone(),
                            phase: entry.snapshot.phase,
                            phase_label: entry.snapshot.phase_label.clone(),
                            phase_detail: entry.snapshot.phase_detail.clone(),
                            focus_text: entry.snapshot.focus_text.clone(),
                            step_index: entry.snapshot.step_index,
                            elapsed_ms: elapsed,
                            idle_ms: idle,
                            heartbeat_seq: entry.snapshot.heartbeat_seq,
                        })
                    }
                };

                if let Some(pev) = soft_stall_phase_ev {
                    bus.emit(pev);
                }

                if let Some((sid, cid, err_txt)) = hard_reap_error {
                    bus.emit(StudioSseEvent::RunError {
                        run_id: rid.clone(),
                        space_id: sid,
                        conversation_id: cid,
                        error: err_txt,
                    });
                    bus.unregister_run(&rid);
                    break;
                }

                if let Some(ev) = hb_event {
                    bus.emit(ev);
                }
            }
        });

        if let Ok(mut guard) = self.active_runs.lock()
            && let Some(entry) = guard.get_mut(run_id)
        {
            if let Some(prev) = entry.heartbeat_abort.replace(join.abort_handle()) {
                prev.abort();
            }
        } else {
            join.abort();
        }
    }

    /// Transitions `run_id` to a new deterministic `RunStatePhase` and broadcasts `RunPhaseChanged`.
    pub fn transition_phase(&self, run_id: &str, phase: RunStatePhase, detail: impl Into<String>) {
        let detail_s = detail.into();
        let ev = {
            let mut guard = self.active_runs.lock().unwrap();
            let Some(entry) = guard.get_mut(run_id) else {
                return;
            };
            let now = now_unix_ms();
            entry.snapshot.phase = phase;
            entry.snapshot.phase_label = phase.label_zh().to_string();
            entry.snapshot.phase_detail = if detail_s.trim().is_empty() {
                phase.label_zh().to_string()
            } else {
                detail_s.clone()
            };
            if !detail_s.trim().is_empty() && now.saturating_sub(entry.custom_focus_set_at_ms) > 2_500 {
                entry.snapshot.focus_text = detail_s;
            }
            entry.snapshot.last_activity_ms = now;
            entry.snapshot.elapsed_ms = now.saturating_sub(entry.snapshot.started_at_ms);

            // If leaving `Reasoning` into a non-reasoning phase, seal any open `Thinking` segment!
            if phase != RunStatePhase::Reasoning {
                for seg in &mut entry.snapshot.segments {
                    if let TurnTimelineSegment::Thinking { finished, .. } = seg {
                        *finished = true;
                    }
                }
            }

            StudioSseEvent::RunPhaseChanged {
                run_id: run_id.to_string(),
                space_id: entry.snapshot.space_id,
                conversation_id: entry.snapshot.conversation_id.clone(),
                phase,
                phase_label: entry.snapshot.phase_label.clone(),
                phase_detail: entry.snapshot.phase_detail.clone(),
                step_index: entry.snapshot.step_index,
            }
        };
        self.emit(ev);
    }

    /// Appends a `ReasoningDelta` to the current open `Thinking` segment, OR opens a NEW `Thinking` segment
    /// if the previous segment was closed by a tool call! Returns `(segment_id, step_index)`.
    pub fn record_reasoning_delta(
        &self,
        run_id: &str,
        agent_name: &str,
        delta: &str,
    ) -> (String, usize) {
        let (conv_id, seg_id, step_idx) = {
            let mut guard = self.active_runs.lock().unwrap();
            let Some(entry) = guard.get_mut(run_id) else {
                return ("think_0".into(), 0);
            };
            let now = now_unix_ms();
            entry.snapshot.last_activity_ms = now;
            entry.snapshot.elapsed_ms = now.saturating_sub(entry.snapshot.started_at_ms);
            entry.snapshot.phase = RunStatePhase::Reasoning;
            entry.snapshot.phase_label = RunStatePhase::Reasoning.label_zh().to_string();

            let appended_existing = if let Some(TurnTimelineSegment::Thinking {
                segment_id,
                step_index,
                text,
                finished: false,
            }) = entry.snapshot.segments.last_mut()
            {
                text.push_str(delta);
                let char_cnt = text.chars().count();
                let heading = extract_latest_thought_heading(text);
                Some((segment_id.clone(), *step_index, char_cnt, heading))
            } else {
                None
            };

            let (sid, sidx) = match appended_existing {
                Some((seg_id_existing, step_idx_existing, char_cnt, heading_opt)) => {
                    let count_tag = format_char_count_zh(char_cnt);
                    if let Some(h) = heading_opt {
                        let live_line = format!("正在推演：{h} ({count_tag})");
                        entry.snapshot.phase_detail = live_line.clone();
                        if now.saturating_sub(entry.custom_focus_set_at_ms) > 3_200 {
                            entry.snapshot.focus_text = live_line;
                        }
                    } else if char_cnt >= 60 {
                        let live_line = format!(
                            "第 {} 段深度思考中 ({count_tag})…",
                            step_idx_existing + 1
                        );
                        entry.snapshot.phase_detail = live_line.clone();
                        if now.saturating_sub(entry.custom_focus_set_at_ms) > 4_000 {
                            entry.snapshot.focus_text = live_line;
                        }
                    }
                    (seg_id_existing, step_idx_existing)
                }
                None => {
                    let idx = entry.next_think_idx;
                    entry.next_think_idx += 1;
                    let sid = format!("think_{idx}");
                    entry.snapshot.step_index = idx;
                    if entry.completed_tools_in_prev_batch > 0 {
                        entry.has_new_thinking_since_last_tool = true;
                        entry.has_narrative_in_current_phase = false;
                    }
                    let init_heading = extract_latest_thought_heading(delta);
                    entry.snapshot.phase_detail = if let Some(ref h) = init_heading {
                        format!("正在推演：{h}")
                    } else if idx == 0 {
                        "思考规划中…".into()
                    } else {
                        format!("第 {} 段思考推理中…", idx + 1)
                    };
                    if now.saturating_sub(entry.custom_focus_set_at_ms) > 2_500 {
                        entry.snapshot.focus_text = if let Some(h) = init_heading {
                            format!("正在推演：{h}")
                        } else if let Some(ref last_dig) = entry.last_completed_digest {
                            format!("正在综合上一步结果（{last_dig}）推进下一阶段…")
                        } else if idx == 0 {
                            "正在理解需求并规划执行路径…".into()
                        } else {
                            format!("正在进行第 {} 阶段推理与决策…", idx + 1)
                        };
                    }
                    entry.snapshot.segments.push(TurnTimelineSegment::Thinking {
                        segment_id: sid.clone(),
                        step_index: idx,
                        text: delta.to_string(),
                        finished: false,
                    });
                    (sid, idx)
                }
            };
            (entry.snapshot.conversation_id.clone(), sid, sidx)
        };

        self.emit(StudioSseEvent::ReasoningDelta {
            run_id: run_id.to_string(),
            conversation_id: conv_id,
            agent_name: agent_name.to_string(),
            segment_id: seg_id.clone(),
            step_index: step_idx,
            delta: delta.to_string(),
        });
        (seg_id, step_idx)
    }

    /// Records an explicit Agent Harness `report_progress` update (Focus Headline + optional Stage Summary Narrative + optional Step Plan Checklist),
    /// or an autonomous system milestone (e.g. Zero-Trust 4-View Verification / Geometry Self-Healing).
    pub fn record_progress_update(
        &self,
        run_id: &str,
        focus: &str,
        narrative: Option<&str>,
        steps: Option<Vec<PlanStepItem>>,
        source: &str,
        phase_badge: Option<&str>,
    ) {
        let ev_opt = {
            let mut guard = self.active_runs.lock().unwrap();
            let Some(entry) = guard.get_mut(run_id) else {
                return;
            };
            let now = now_unix_ms();
            entry.snapshot.last_activity_ms = now;
            entry.snapshot.elapsed_ms = now.saturating_sub(entry.snapshot.started_at_ms);

            // Seal any open thinking segment so the status narrative sits cleanly after the thought!
            for seg in &mut entry.snapshot.segments {
                if let TurnTimelineSegment::Thinking { finished, .. } = seg {
                    *finished = true;
                }
            }

            let clean_focus = focus.trim();
            if !clean_focus.is_empty() {
                entry.snapshot.focus_text = clean_focus.to_string();
                entry.snapshot.phase_detail = clean_focus.to_string();
                entry.custom_focus_set_at_ms = now;
            }

            let updated_steps = if let Some(st) = steps.filter(|v| !v.is_empty()) {
                entry.snapshot.plan_steps = st.clone();
                Some(st)
            } else {
                None
            };

            let narrative_seg = narrative
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .and_then(|txt| {
                    // Avoid duplicate narrative strings within the same turn
                    let already_present = entry.snapshot.segments.iter().rev().take(8).any(|s| {
                        matches!(s, TurnTimelineSegment::Narrative { text, .. } if text.trim() == txt)
                    });
                    if already_present {
                        return None;
                    }
                    // If `report_progress` provided an explicit narrative, clear any redundant 1-line `live_text` preamble in this step
                    let had_preamble = !entry.snapshot.live_text.trim().is_empty();
                    if had_preamble {
                        entry.snapshot.live_text.clear();
                    }
                    let nidx = entry.next_narrative_idx;
                    entry.next_narrative_idx += 1;
                    entry.has_narrative_in_current_phase = true;
                    entry.has_new_thinking_since_last_tool = false;
                    let seg = TurnTimelineSegment::Narrative {
                        segment_id: format!("nar_{nidx}"),
                        step_index: entry.snapshot.step_index,
                        text: txt.to_string(),
                        source: source.to_string(),
                        phase_badge: phase_badge.map(ToOwned::to_owned),
                    };
                    entry.snapshot.segments.push(seg.clone());
                    Some((seg, had_preamble))
                });

            let clear_live = narrative_seg.as_ref().is_some_and(|(_, had_p)| *had_p);
            Some(StudioSseEvent::ProgressUpdated {
                run_id: run_id.to_string(),
                space_id: entry.snapshot.space_id,
                conversation_id: entry.snapshot.conversation_id.clone(),
                focus_text: entry.snapshot.focus_text.clone(),
                narrative: narrative_seg.map(|(s, _)| s),
                plan_steps: updated_steps,
                clear_live_text: clear_live,
            })
        };

        if let Some(ev) = ev_opt {
            self.emit(ev);
        }
    }

    /// Seals any active `Thinking` segment, automatically promotes any interim assistant commentary (`live_text`)
    /// into a chronological `Narrative` segment (or synthesizes a stage transition summary when hopping across tool phases),
    /// appends the `Tool` segment, and emits `ToolCallStarted`.
    pub fn record_tool_call_started(
        &self,
        run_id: &str,
        agent_name: &str,
        call_id: &str,
        tool_name: &str,
        arguments: &Value,
        is_subagent: bool,
    ) {
        let (conv_id, progress_ev_opt, phase_ev) = {
            let mut guard = self.active_runs.lock().unwrap();
            let Some(entry) = guard.get_mut(run_id) else {
                return;
            };
            let now = now_unix_ms();
            entry.snapshot.last_activity_ms = now;
            entry.snapshot.elapsed_ms = now.saturating_sub(entry.snapshot.started_at_ms);
            entry.tool_start_times.insert(call_id.to_string(), now);

            // Seal any open thinking segment so the next reasoning burst starts a fresh segment!
            for seg in &mut entry.snapshot.segments {
                if let TurnTimelineSegment::Thinking { finished, .. } = seg {
                    *finished = true;
                }
            }

            let auto_focus = friendly_tool_focus_zh(tool_name, arguments);
            if now.saturating_sub(entry.custom_focus_set_at_ms) > 3_000 {
                entry.snapshot.focus_text = auto_focus.clone();
            }

            // 1. If the LLM streamed interim text (`live_text`) before calling this tool, promote it to a chronological Narrative
            //    (unless `report_progress` ALREADY provided an explicit narrative for this exact phase)!
            let mut progress_ev = None;
            if !entry.snapshot.live_text.trim().is_empty() {
                let commentary = std::mem::take(&mut entry.snapshot.live_text)
                    .trim()
                    .to_string();
                if entry.has_narrative_in_current_phase {
                    progress_ev = Some(StudioSseEvent::ProgressUpdated {
                        run_id: run_id.to_string(),
                        space_id: entry.snapshot.space_id,
                        conversation_id: entry.snapshot.conversation_id.clone(),
                        focus_text: entry.snapshot.focus_text.clone(),
                        narrative: None,
                        plan_steps: None,
                        clear_live_text: true,
                    });
                } else {
                    let nidx = entry.next_narrative_idx;
                    entry.next_narrative_idx += 1;
                    entry.has_narrative_in_current_phase = true;
                    entry.has_new_thinking_since_last_tool = false;
                    let nseg = TurnTimelineSegment::Narrative {
                        segment_id: format!("nar_{nidx}"),
                        step_index: entry.snapshot.step_index,
                        text: commentary,
                        source: "commentary".into(),
                        phase_badge: Some("阶段说明".into()),
                    };
                    entry.snapshot.segments.push(nseg.clone());
                    progress_ev = Some(StudioSseEvent::ProgressUpdated {
                        run_id: run_id.to_string(),
                        space_id: entry.snapshot.space_id,
                        conversation_id: entry.snapshot.conversation_id.clone(),
                        focus_text: entry.snapshot.focus_text.clone(),
                        narrative: Some(nseg),
                        plan_steps: None,
                        clear_live_text: true,
                    });
                }
            } else if entry.completed_tools_in_prev_batch > 0
                && entry.has_new_thinking_since_last_tool
                && !entry.has_narrative_in_current_phase
            {
                // 2. Auto-synthesize a concise 1-sentence Stage Summary if a silent model hopped to a new tool phase!
                let prev_summary = match (
                    entry.last_completed_tool_label.as_deref(),
                    entry.last_completed_digest.as_deref(),
                ) {
                    (Some(lbl), Some(dig)) if !dig.is_empty() => format!("已完成{lbl}（{dig}）"),
                    (Some(lbl), _) => format!("已完成{lbl}"),
                    _ => "上一阶段执行完毕".to_string(),
                };
                let next_action = auto_focus
                    .strip_prefix("正在")
                    .unwrap_or(&auto_focus);
                let auto_text = format!("{prev_summary}，接下来{next_action}。");
                let nidx = entry.next_narrative_idx;
                entry.next_narrative_idx += 1;
                entry.has_narrative_in_current_phase = true;
                entry.has_new_thinking_since_last_tool = false;
                let nseg = TurnTimelineSegment::Narrative {
                    segment_id: format!("nar_{nidx}"),
                    step_index: entry.snapshot.step_index,
                    text: auto_text,
                    source: "auto_summary".into(),
                    phase_badge: Some("阶段小结".into()),
                };
                entry.snapshot.segments.push(nseg.clone());
                progress_ev = Some(StudioSseEvent::ProgressUpdated {
                    run_id: run_id.to_string(),
                    space_id: entry.snapshot.space_id,
                    conversation_id: entry.snapshot.conversation_id.clone(),
                    focus_text: entry.snapshot.focus_text.clone(),
                    narrative: Some(nseg),
                    plan_steps: None,
                    clear_live_text: false,
                });
            }

            let next_phase = if is_subagent {
                RunStatePhase::DelegatingSubagents
            } else if tool_name == "run_adversarial_verifier" {
                RunStatePhase::Verifying
            } else {
                RunStatePhase::ExecutingTools
            };
            entry.snapshot.phase = next_phase;
            entry.snapshot.phase_label = next_phase.label_zh().to_string();
            entry.snapshot.phase_detail = entry.snapshot.focus_text.clone();

            entry.snapshot.segments.push(TurnTimelineSegment::Tool {
                id: call_id.to_string(),
                name: tool_name.to_string(),
                arguments: arguments.clone(),
                status: "running".into(),
                progress: None,
                digest: None,
                elapsed_ms: None,
                output_preview: None,
            });

            let pev = StudioSseEvent::RunPhaseChanged {
                run_id: run_id.to_string(),
                space_id: entry.snapshot.space_id,
                conversation_id: entry.snapshot.conversation_id.clone(),
                phase: next_phase,
                phase_label: entry.snapshot.phase_label.clone(),
                phase_detail: entry.snapshot.phase_detail.clone(),
                step_index: entry.snapshot.step_index,
            };
            (entry.snapshot.conversation_id.clone(), progress_ev, pev)
        };

        if let Some(pev) = progress_ev_opt {
            self.emit(pev);
        }
        self.emit(phase_ev);
        self.emit(StudioSseEvent::ToolCallStarted {
            run_id: run_id.to_string(),
            conversation_id: conv_id,
            agent_name: agent_name.to_string(),
            call_id: call_id.to_string(),
            tool_name: tool_name.to_string(),
            arguments: arguments.clone(),
        });
    }

    pub fn record_tool_progress(&self, run_id: &str, call_id: &str, message: &str) {
        let conv_id = {
            let mut guard = self.active_runs.lock().unwrap();
            let Some(entry) = guard.get_mut(run_id) else {
                return;
            };
            let now = now_unix_ms();
            entry.snapshot.last_activity_ms = now;
            entry.snapshot.elapsed_ms = now.saturating_sub(entry.snapshot.started_at_ms);
            for seg in &mut entry.snapshot.segments {
                if let TurnTimelineSegment::Tool { id, progress, .. } = seg
                    && id == call_id
                {
                    *progress = Some(message.to_string());
                }
            }
            entry.snapshot.conversation_id.clone()
        };
        self.emit(StudioSseEvent::ToolProgress {
            run_id: run_id.to_string(),
            conversation_id: conv_id,
            call_id: call_id.to_string(),
            message: message.to_string(),
        });
    }

    pub fn record_tool_call_finished(
        &self,
        run_id: &str,
        agent_name: &str,
        call_id: &str,
        tool_name: &str,
        failed: bool,
        output_preview: &str,
    ) {
        let digest = summarize_tool_output_digest(tool_name, failed, output_preview);
        let (conv_id, tool_elapsed) = {
            let mut guard = self.active_runs.lock().unwrap();
            let Some(entry) = guard.get_mut(run_id) else {
                return;
            };
            let now = now_unix_ms();
            entry.snapshot.last_activity_ms = now;
            entry.snapshot.elapsed_ms = now.saturating_sub(entry.snapshot.started_at_ms);
            let dur_opt = entry
                .tool_start_times
                .remove(call_id)
                .map(|st| now.saturating_sub(st));
            if tool_name != "report_progress" {
                entry.has_narrative_in_current_phase = false;
            }
            if !failed && tool_name != "report_progress" {
                entry.completed_tools_in_prev_batch += 1;
                entry.last_completed_tool_label = Some(short_tool_noun_zh(tool_name));
                entry.last_completed_digest = digest.clone();
            }
            for seg in &mut entry.snapshot.segments {
                if let TurnTimelineSegment::Tool {
                    id,
                    status,
                    digest: dig_slot,
                    elapsed_ms: dur_slot,
                    output_preview: out_p,
                    ..
                } = seg
                    && id == call_id
                {
                    *status = if failed { "failed".into() } else { "completed".into() };
                    *dig_slot = digest.clone();
                    *dur_slot = dur_opt;
                    *out_p = Some(output_preview.to_string());
                }
            }
            (entry.snapshot.conversation_id.clone(), dur_opt)
        };
        self.emit(StudioSseEvent::ToolCallFinished {
            run_id: run_id.to_string(),
            conversation_id: conv_id,
            agent_name: agent_name.to_string(),
            call_id: call_id.to_string(),
            tool_name: tool_name.to_string(),
            failed,
            digest,
            elapsed_ms: tool_elapsed,
            output_preview: output_preview.to_string(),
        });
    }

    pub fn record_text_delta(&self, run_id: &str, agent_name: &str, delta: &str) {
        let conv_id = {
            let mut guard = self.active_runs.lock().unwrap();
            let Some(entry) = guard.get_mut(run_id) else {
                return;
            };
            let now = now_unix_ms();
            entry.snapshot.last_activity_ms = now;
            entry.snapshot.elapsed_ms = now.saturating_sub(entry.snapshot.started_at_ms);
            for seg in &mut entry.snapshot.segments {
                if let TurnTimelineSegment::Thinking { finished, .. } = seg {
                    *finished = true;
                }
            }
            entry.snapshot.live_text.push_str(delta);
            entry.snapshot.conversation_id.clone()
        };
        self.emit(StudioSseEvent::TextDelta {
            run_id: run_id.to_string(),
            conversation_id: conv_id,
            agent_name: agent_name.to_string(),
            delta: delta.to_string(),
        });
    }

    /// Extracts the sealed chronological `Vec<TurnTimelineSegment>` for database persistence at turn end.
    pub fn snapshot_timeline_segments(&self, run_id: &str) -> Vec<TurnTimelineSegment> {
        self.finalize_and_snapshot_timeline_segments(run_id, false)
    }

    /// Seals all open `Thinking` segments, optionally promotes remaining `in_progress` checklist items to `done`
    /// on successful turn completion, and embeds `TurnTimelineSegment::Plan` at the head of the persisted timeline!
    pub fn finalize_and_snapshot_timeline_segments(
        &self,
        run_id: &str,
        mark_remaining_steps_done: bool,
    ) -> Vec<TurnTimelineSegment> {
        let mut guard = self.active_runs.lock().unwrap();
        let Some(entry) = guard.get_mut(run_id) else {
            return Vec::new();
        };
        for seg in &mut entry.snapshot.segments {
            if let TurnTimelineSegment::Thinking { finished, .. } = seg {
                *finished = true;
            }
        }
        if mark_remaining_steps_done {
            for item in &mut entry.snapshot.plan_steps {
                if item.status == "in_progress" || item.status == "pending" {
                    item.status = "done".to_string();
                }
            }
        }
        let mut out = Vec::with_capacity(entry.snapshot.segments.len() + 1);
        if !entry.snapshot.plan_steps.is_empty() {
            out.push(TurnTimelineSegment::Plan {
                steps: entry.snapshot.plan_steps.clone(),
            });
        }
        out.extend(entry.snapshot.segments.iter().cloned());
        out
    }

    /// Lists all active in-flight runs across all spaces and conversations (for `/api/bootstrap`,
    /// `/api/agent/runs/active`, and initial SSE `ActiveRunsSnapshot` rehydration).
    pub fn list_active_runs(&self) -> Vec<LiveRunSnapshot> {
        let now = now_unix_ms();
        let guard = self.active_runs.lock().unwrap();
        let mut list: Vec<LiveRunSnapshot> = guard
            .values()
            .map(|h| {
                let mut snap = h.snapshot.clone();
                snap.elapsed_ms = now.saturating_sub(snap.started_at_ms);
                snap
            })
            .collect();
        list.sort_by_key(|s| s.started_at_ms);
        list
    }

    pub fn active_run_for_conversation(&self, conversation_id: &str) -> Option<LiveRunSnapshot> {
        let now = now_unix_ms();
        let guard = self.active_runs.lock().unwrap();
        guard
            .values()
            .find(|h| h.snapshot.conversation_id == conversation_id)
            .map(|h| {
                let mut snap = h.snapshot.clone();
                snap.elapsed_ms = now.saturating_sub(snap.started_at_ms);
                snap
            })
    }

    pub fn unregister_run(&self, run_id: &str) {
        if let Some(removed) = self.active_runs.lock().unwrap().remove(run_id)
            && let Some(abort) = removed.heartbeat_abort
        {
            abort.abort();
        }
    }

    pub fn steer_or_cancel_run(
        &self,
        run_id: &str,
        cancel: bool,
        steer_message: Option<String>,
    ) -> bool {
        let cancel_ev = {
            let mut guard = self.active_runs.lock().unwrap();
            let Some(handle) = guard.get_mut(run_id) else {
                return false;
            };
            let mut ev = None;
            if cancel {
                handle.cancelled.store(true, Ordering::SeqCst);
                handle.snapshot.phase = RunStatePhase::Cancelled;
                handle.snapshot.phase_label = RunStatePhase::Cancelled.label_zh().to_string();
                handle.snapshot.phase_detail = "正在安全中止当前推理…".into();
                ev = Some(StudioSseEvent::RunPhaseChanged {
                    run_id: run_id.to_string(),
                    space_id: handle.snapshot.space_id,
                    conversation_id: handle.snapshot.conversation_id.clone(),
                    phase: RunStatePhase::Cancelled,
                    phase_label: handle.snapshot.phase_label.clone(),
                    phase_detail: handle.snapshot.phase_detail.clone(),
                    step_index: handle.snapshot.step_index,
                });
            }
            if let Some(msg) = steer_message.filter(|s| !s.trim().is_empty()) {
                handle.steering_notes.lock().unwrap().push(msg);
            }
            ev
        };
        if let Some(ev) = cancel_ev {
            self.emit(ev);
        }
        true
    }
}

pub fn short_tool_noun_zh(tool_name: &str) -> String {
    match tool_name {
        "web_search" => "多源联网检索".into(),
        "docs_lookup" => "在线技术文档查阅".into(),
        "web_extract" => "网页正文提取".into(),
        "download_file" | "subagent_download_file" => "资源文件下载".into(),
        "inspect_media" | "subagent_inspect_media" => "多模态媒体检视".into(),
        "rattle_prove_and_compile"
        | "subagent_rattle_prove_and_compile"
        | "prover_compile_rattle_on_colab" => "Colab Rattle/AnTT 证明与编译".into(),
        "evaluate_workspace_script" => "几何流形编译与画布更新".into(),
        "execute_ptc_js" | "run_ptc_batch" => "PTC 参数化程序求解".into(),
        "ws_list_files" | "subagent_ws_list_files" => "工作区文件目录扫描".into(),
        "ws_read_file" | "subagent_ws_read_file" => "读取项目工作区文件".into(),
        "ws_write_file" | "subagent_ws_write_file" => "写入项目工作区文件".into(),
        "ws_edit_file" | "subagent_ws_edit_file" => "精确编辑工作区文件".into(),
        "ws_analyze_file" | "subagent_ws_analyze_file" => "原生 3D/数据文件结构分析".into(),
        "ws_run_code" | "subagent_ws_run_code" => "内嵌 TS/JS + math3d 代码计算".into(),
        "preview_animation_filmstrip" => "多帧动画分镜与碰撞校验".into(),
        "render_animation_video" => "本机 GPU 动画短片合成".into(),
        "load_skill" => "领域技能装载".into(),
        "load_progressive_domain_spec" => "领域规范查阅".into(),
        "spawn_subagent" => "专职子智能体委派".into(),
        "spawn_parallel_subagents" => "并行子智能体协作".into(),
        "run_adversarial_verifier" => "四视图对抗终审".into(),
        "dispatch_colab_master_render" => "FastColab 云端主渲染调度".into(),
        other => format!("工具 {other}"),
    }
}

pub fn friendly_tool_focus_zh(tool_name: &str, args: &Value) -> String {
    match tool_name {
        "web_search" => {
            let q = args.get("query").and_then(Value::as_str).unwrap_or("").trim();
            if q.is_empty() {
                "正在执行多源联网检索与网页精读".into()
            } else {
                format!("正在多源检索「{q}」并提取核心网页正文")
            }
        }
        "docs_lookup" => {
            let lib = args
                .get("library_or_topic")
                .and_then(Value::as_str)
                .unwrap_or("文档");
            format!("正在查阅 {lib} 在线技术规范")
        }
        "web_extract" => "正在使用 WebXtract 提取目标网页结构化正文".into(),
        "download_file" | "subagent_download_file" => "正在下载外部资源文件至项目工作区".into(),
        "ws_list_files" | "subagent_ws_list_files" => "正在扫描项目工作区文件目录树".into(),
        "ws_read_file" | "subagent_ws_read_file" => {
            let p = args.get("path").and_then(Value::as_str).unwrap_or("文件");
            format!("正在读取工作区文件 `{p}`")
        }
        "ws_write_file" | "subagent_ws_write_file" => {
            let p = args.get("path").and_then(Value::as_str).unwrap_or("文件");
            format!("正在写入模块化工程文件 `{p}`")
        }
        "ws_edit_file" | "subagent_ws_edit_file" => {
            let p = args.get("path").and_then(Value::as_str).unwrap_or("文件");
            format!("正在局部编辑工作区文件 `{p}`")
        }
        "ws_analyze_file" | "subagent_ws_analyze_file" => {
            let p = args.get("path").and_then(Value::as_str).unwrap_or("产物");
            format!("正在原生解析 `{p}` 的几何包围盒与数据特征")
        }
        "ws_run_code" | "subagent_ws_run_code" => {
            let f = args
                .get("entry_file")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("内联 TypeScript/math3d 计算");
            format!("正在进程内沙箱运行 `{f}` 精确求解")
        }
        "inspect_media" | "subagent_inspect_media" => {
            let src = args.get("source").and_then(Value::as_str).unwrap_or("preview");
            format!("正在多模态检视媒体资产 ({src})")
        }
        "rattle_prove_and_compile"
        | "subagent_rattle_prove_and_compile"
        | "prover_compile_rattle_on_colab" => {
            let preset = args.get("preset").and_then(Value::as_str).unwrap_or("custom");
            format!("正在 Colab 实机核验 AnTT 定理并编译 Rattle 内核 ({preset})")
        }
        "evaluate_workspace_script" => "正在编译 3D 几何流形、校验水密拓扑并更新画布".into(),
        "execute_ptc_js" | "run_ptc_batch" => "正在运行 JavaScript PTC 参数化几何求解".into(),
        "preview_animation_filmstrip" => "正在渲染多帧动画分镜条并执行连续碰撞校验".into(),
        "render_animation_video" => "正在调用本机 GPU 渲染多帧动画视频".into(),
        "load_skill" => {
            let nm = args.get("name").and_then(Value::as_str).unwrap_or("");
            format!("正在装载技能规范 {nm}")
        }
        "load_progressive_domain_spec" => {
            let tp = args.get("topic").and_then(Value::as_str).unwrap_or("core");
            format!("正在读取 {tp} 领域语法与工程约束")
        }
        "spawn_subagent" => {
            let title = args
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("专职子任务");
            format!("正在协同子智能体推进「{title}」")
        }
        "spawn_parallel_subagents" => "正在并行调度多个专职子智能体协同执行".into(),
        "run_adversarial_verifier" => "正在执行四视图零信任对抗终审".into(),
        _ => format!("正在执行 {}", short_tool_noun_zh(tool_name)),
    }
}

/// Deterministically extracts a crisp 1-line human-readable engineering digest from a tool's output preview
/// (`0` extra LLM latency; surfaces key results right on collapsed tool rows!).
pub fn summarize_tool_output_digest(
    tool_name: &str,
    failed: bool,
    output_preview: &str,
) -> Option<String> {
    if failed {
        return Some("执行异常 · 已反馈重试".into());
    }
    let trimmed = output_preview.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        match tool_name {
            "evaluate_workspace_script" => {
                let wt = v
                    .get("watertight_ok")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let parts = v
                    .get("parts")
                    .and_then(Value::as_array)
                    .map(|a| a.len())
                    .or_else(|| v.get("part_count").and_then(Value::as_u64).map(|n| n as usize));
                let mut out = vec![if wt { "WT=ok 闭合流形".to_string() } else { "存在非水密边".to_string() }];
                if let Some(p) = parts.filter(|&n| n > 0) {
                    out.push(format!("{p} 部件"));
                }
                if let Some(phi) = v
                    .get("potential_score")
                    .or_else(|| v.get("phi_total"))
                    .and_then(Value::as_f64)
                    && phi.abs() >= 0.005
                {
                    out.push(format!("Φ={phi:.2}"));
                }
                return Some(out.join(" · "));
            }
            "web_search" => {
                let hits = v
                    .get("results")
                    .and_then(Value::as_array)
                    .map(|a| a.len())
                    .or_else(|| v.get("total_results").and_then(Value::as_u64).map(|n| n as usize))
                    .unwrap_or(0);
                let extracts = v
                    .get("results")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter(|item| {
                                item.get("extracted_markdown")
                                    .and_then(Value::as_str)
                                    .is_some_and(|s| !s.is_empty())
                                    || item
                                        .get("deep_excerpt")
                                        .and_then(Value::as_str)
                                        .is_some_and(|s| !s.is_empty())
                            })
                            .count()
                    })
                    .unwrap_or(0);
                if hits > 0 {
                    return Some(if extracts > 0 {
                        format!("命中 {hits} 条 · 精读 {extracts} 篇")
                    } else {
                        format!("命中 {hits} 条结果")
                    });
                }
            }
            "web_extract" => {
                let chars = v
                    .get("char_count")
                    .and_then(Value::as_u64)
                    .or_else(|| {
                        v.get("markdown")
                            .and_then(Value::as_str)
                            .map(|s| s.chars().count() as u64)
                    })
                    .unwrap_or(0);
                if chars > 0 {
                    return Some(format!("提取 {chars} 字正文"));
                }
            }
            "download_file" | "subagent_download_file" => {
                let fname = v.get("filename").and_then(Value::as_str).unwrap_or("文件");
                let kb = v
                    .get("size_bytes")
                    .and_then(Value::as_u64)
                    .map(|b| (b as f64) / 1024.0)
                    .unwrap_or(0.0);
                return Some(if kb > 0.0 {
                    format!("{fname} · {kb:.1} KB")
                } else {
                    format!("已下载 {fname}")
                });
            }
            "inspect_media" | "subagent_inspect_media" => {
                let m = v
                    .get("model_used")
                    .and_then(Value::as_str)
                    .unwrap_or("多模态");
                return Some(format!("检视完成 · {m}"));
            }
            "rattle_prove_and_compile"
            | "subagent_rattle_prove_and_compile"
            | "prover_compile_rattle_on_colab" => {
                let antt_ok = v
                    .pointer("/antt_verification/passed")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let cmp_ms = v
                    .pointer("/rattle_compilation/compile_ms")
                    .and_then(Value::as_u64);
                let warm = v
                    .pointer("/colab_orchestration/warm_websocket_reused")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let mut parts = vec![if antt_ok {
                    "AnTT 定理通过".to_string()
                } else {
                    "已返回校验报告".to_string()
                }];
                if let Some(ms) = cmp_ms {
                    parts.push(format!("编译 {ms}ms"));
                }
                if warm {
                    parts.push("WS 热复用".into());
                }
                return Some(parts.join(" · "));
            }
            "spawn_subagent" => {
                let steps = v.get("steps_taken").and_then(Value::as_u64).unwrap_or(0);
                return Some(if steps > 0 {
                    format!("已完成 · {steps} 步")
                } else {
                    "子任务已汇总".into()
                });
            }
            "spawn_parallel_subagents" => {
                let cnt = v.get("parallel_count").and_then(Value::as_u64).unwrap_or(0);
                if cnt > 0 {
                    return Some(format!("{cnt} 个子智能体已完成"));
                }
            }
            _ => {}
        }
    }

    // Fallback heuristic on truncated JSON or plain-text previews
    if tool_name == "evaluate_workspace_script" {
        if trimmed.contains("WT=ok") || trimmed.contains("\"watertight_ok\":true") || trimmed.contains("\"watertight_ok\": true") {
            return Some("WT=ok 闭合流形".into());
        }
    } else if tool_name == "web_search" {
        let url_hits = trimmed.matches("\"url\"").count();
        if url_hits > 0 {
            return Some(format!("检索命中 {url_hits}+ 条来源"));
        }
    } else if tool_name == "load_skill" || tool_name == "load_progressive_domain_spec" {
        return Some("规范已载入".into());
    } else if tool_name == "inspect_media" || tool_name == "subagent_inspect_media" {
        return Some("多模态视觉检视完成".into());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn segmented_thinking_and_state_machine_interleave_chronologically() {
        let bus = Arc::new(RuntimeEventBus::new());
        let (_cancelled, _notes, _guard) = bus.register_run_with_lifecycle(
            "run_test_seg",
            1,
            "conv_1",
            "deepseek-v4.1-flash",
            "Auto",
            RunStatePhase::Planning,
        );
        bus.spawn_heartbeat_for_run("run_test_seg");

        // Burst 1: initial reasoning
        let (s0, i0) = bus.record_reasoning_delta("run_test_seg", "DirectorBunny", "先查阅动画规范。");
        assert_eq!(s0, "think_0");
        assert_eq!(i0, 0);

        // Tool 1 seals think_0 and opens Tool segment
        bus.record_tool_call_started(
            "run_test_seg",
            "DirectorBunny",
            "call_1",
            "load_skill",
            &json!({ "name": "animation-choreography" }),
            false,
        );
        bus.record_tool_call_finished(
            "run_test_seg",
            "DirectorBunny",
            "call_1",
            "load_skill",
            false,
            "Loaded skill animation-choreography",
        );

        // Burst 2: post-tool reasoning MUST open a brand-new `think_1` segment!
        let (s1, i1) = bus.record_reasoning_delta("run_test_seg", "DirectorBunny", "现在编写多幕关键帧脚本。");
        assert_eq!(s1, "think_1");
        assert_eq!(i1, 1);

        let snap = bus
            .active_run_for_conversation("conv_1")
            .expect("active run present");
        assert_eq!(snap.phase, RunStatePhase::Reasoning);
        assert_eq!(snap.segments.len(), 3);
        assert!(matches!(&snap.segments[0], TurnTimelineSegment::Thinking { segment_id, finished: true, .. } if segment_id == "think_0"));
        assert!(matches!(&snap.segments[1], TurnTimelineSegment::Tool { name, status, .. } if name == "load_skill" && status == "completed"));
        assert!(matches!(&snap.segments[2], TurnTimelineSegment::Thinking { segment_id, finished: false, .. } if segment_id == "think_1"));
    }

    #[tokio::test]
    async fn progress_updates_interim_commentary_and_tool_digests_interleave_cleanly() {
        let bus = Arc::new(RuntimeEventBus::new());
        let (_cancelled, _notes, _guard) = bus.register_run_with_lifecycle(
            "run_prog_1",
            1,
            "conv_prog",
            "deepseek-v4.1-flash",
            "Auto",
            RunStatePhase::Planning,
        );

        bus.record_reasoning_delta("run_prog_1", "DirectorBunny", "规划三步水密茶具建模。");
        bus.record_progress_update(
            "run_prog_1",
            "构建圆角胡桃木底座与青瓷杯体",
            Some("已确定茶盘与杯体比例参数，开始编译水密 CSG 几何流形。"),
            Some(vec![
                PlanStepItem {
                    title: "构建胡桃木底座与青瓷茶杯流形".into(),
                    status: "in_progress".into(),
                },
                PlanStepItem {
                    title: "检视预览光照并完成四视图终审".into(),
                    status: "pending".into(),
                },
            ]),
            "agent",
            Some("阶段进展"),
        );

        bus.record_tool_call_started(
            "run_prog_1",
            "DirectorBunny",
            "call_eval_1",
            "evaluate_workspace_script",
            &json!({ "render_preview": true }),
            false,
        );
        bus.record_tool_call_finished(
            "run_prog_1",
            "DirectorBunny",
            "call_eval_1",
            "evaluate_workspace_script",
            false,
            r#"{"ok":true,"watertight_ok":true,"part_count":3,"potential_score":0.96}"#,
        );

        // Next step: model emits interim prose commentary before calling `inspect_media`!
        bus.record_text_delta(
            "run_prog_1",
            "DirectorBunny",
            "水密流形已就绪，现在检视预览图的釉面高光与曝光。",
        );
        bus.record_tool_call_started(
            "run_prog_1",
            "DirectorBunny",
            "call_insp_2",
            "inspect_media",
            &json!({ "source": "preview" }),
            false,
        );
        bus.record_tool_call_finished(
            "run_prog_1",
            "DirectorBunny",
            "call_insp_2",
            "inspect_media",
            false,
            r#"{"ok":true,"model_used":"gemini-2.5-flash"}"#,
        );

        // Final deliverable text should NOT contain the earlier interim commentary!
        bus.record_text_delta("run_prog_1", "DirectorBunny", "## 茶具建模已完成");
        let snap = bus.active_run_for_conversation("conv_prog").unwrap();
        assert_eq!(snap.live_text, "## 茶具建模已完成");

        let sealed = bus.finalize_and_snapshot_timeline_segments("run_prog_1", true);
        // [0] Plan (both steps auto-promoted to done!), [1] Thinking, [2] Narrative (agent), [3] Tool (with WT=ok digest), [4] Narrative (commentary), [5] Tool (inspect_media)
        assert!(matches!(&sealed[0], TurnTimelineSegment::Plan { steps } if steps.len() == 2 && steps.iter().all(|s| s.status == "done")));
        assert!(matches!(&sealed[2], TurnTimelineSegment::Narrative { source, .. } if source == "agent"));
        assert!(matches!(&sealed[3], TurnTimelineSegment::Tool { digest: Some(d), .. } if d.contains("WT=ok") && d.contains("3 部件")));
        assert!(matches!(&sealed[4], TurnTimelineSegment::Narrative { source, text, .. } if source == "commentary" && text.contains("检视预览图")));
    }

    #[tokio::test]
    async fn long_op_lease_and_subagent_touch_keep_parent_run_alive() {
        let bus = Arc::new(RuntimeEventBus::new());
        let (_cancelled, _notes, _guard) = bus.register_run_with_lifecycle(
            "run_sub_parent",
            22,
            "conv_arm",
            "gemini-4-carbon-high",
            "Swarm",
            RunStatePhase::ExecutingTools,
        );

        {
            let lease_a = bus.acquire_long_op_lease("run_sub_parent");
            let lease_b = bus.acquire_long_op_lease("run_sub_parent");
            {
                let g = bus.active_runs.lock().unwrap();
                assert_eq!(g["run_sub_parent"].in_flight_long_ops, 2);
            }
            bus.touch_run_activity(
                "run_sub_parent",
                Some("子智能体「构建5轴焊接机械臂」第 3 步：执行 `subagent_run_js_ptc`…"),
            );
            let snap = bus.active_run_for_conversation("conv_arm").unwrap();
            assert!(snap.phase_detail.contains("构建5轴焊接机械臂"));
            drop(lease_a);
            {
                let g = bus.active_runs.lock().unwrap();
                assert_eq!(g["run_sub_parent"].in_flight_long_ops, 1);
            }
            drop(lease_b);
        }

        let g = bus.active_runs.lock().unwrap();
        assert_eq!(g["run_sub_parent"].in_flight_long_ops, 0);
    }
}
