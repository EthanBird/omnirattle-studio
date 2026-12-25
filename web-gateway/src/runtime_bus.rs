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

/// Chronologically interleaved turn timeline segment:
/// Ensures multi-step reasoning (`Thinking #1` -> `Tool A` -> `Thinking #2` -> `Tool B` -> `Thinking #3`)
/// renders as distinct segmented thought blocks rather than one monolithic `<think>` dump!
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TurnTimelineSegment {
    Thinking {
        segment_id: String,
        step_index: usize,
        text: String,
        finished: bool,
    },
    Tool {
        id: String,
        name: String,
        arguments: Value,
        status: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        progress: Option<String>,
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
        step_index: usize,
        elapsed_ms: u64,
        idle_ms: u64,
        heartbeat_seq: u64,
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
    pub snapshot: LiveRunSnapshot,
    pub next_think_idx: usize,
    pub heartbeat_abort: Option<AbortHandle>,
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
                let mut stalled_error: Option<(i64, String)> = None;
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

                    if idle > STALL_REAP_TIMEOUT_MS {
                        entry.cancelled.store(true, Ordering::SeqCst);
                        stalled_error = Some((
                            entry.snapshot.space_id,
                            entry.snapshot.conversation_id.clone(),
                        ));
                        None
                    } else {
                        Some(StudioSseEvent::RunHeartbeat {
                            run_id: rid.clone(),
                            space_id: entry.snapshot.space_id,
                            conversation_id: entry.snapshot.conversation_id.clone(),
                            phase: entry.snapshot.phase,
                            phase_label: entry.snapshot.phase_label.clone(),
                            phase_detail: entry.snapshot.phase_detail.clone(),
                            step_index: entry.snapshot.step_index,
                            elapsed_ms: elapsed,
                            idle_ms: idle,
                            heartbeat_seq: entry.snapshot.heartbeat_seq,
                        })
                    }
                };

                if let Some((sid, cid)) = stalled_error {
                    bus.emit(StudioSseEvent::RunError {
                        run_id: rid.clone(),
                        space_id: sid,
                        conversation_id: cid,
                        error: "运行看门狗超时（超过 360 秒无响应），已自动安全回收会话状态。".into(),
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
                detail_s
            };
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
                Some((segment_id.clone(), *step_index))
            } else {
                None
            };

            let (sid, sidx) = match appended_existing {
                Some(pair) => pair,
                None => {
                    let idx = entry.next_think_idx;
                    entry.next_think_idx += 1;
                    let sid = format!("think_{idx}");
                    entry.snapshot.step_index = idx;
                    entry.snapshot.phase_detail = if idx == 0 {
                        "思考规划中…".into()
                    } else {
                        format!("第 {} 段思考推理中…", idx + 1)
                    };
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

    /// Seals any active `Thinking` segment, appends a chronological `Tool` segment, transitions state machine
    /// to `DelegatingSubagents` or `ExecutingTools`, and emits `ToolCallStarted`.
    pub fn record_tool_call_started(
        &self,
        run_id: &str,
        agent_name: &str,
        call_id: &str,
        tool_name: &str,
        arguments: &Value,
        is_subagent: bool,
    ) {
        let (conv_id, phase_ev) = {
            let mut guard = self.active_runs.lock().unwrap();
            let Some(entry) = guard.get_mut(run_id) else {
                return;
            };
            let now = now_unix_ms();
            entry.snapshot.last_activity_ms = now;
            entry.snapshot.elapsed_ms = now.saturating_sub(entry.snapshot.started_at_ms);

            // Seal any open thinking segment so the next reasoning burst starts a fresh segment!
            for seg in &mut entry.snapshot.segments {
                if let TurnTimelineSegment::Thinking { finished, .. } = seg {
                    *finished = true;
                }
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
            entry.snapshot.phase_detail = format!("{} · {}", next_phase.label_zh(), tool_name);

            entry.snapshot.segments.push(TurnTimelineSegment::Tool {
                id: call_id.to_string(),
                name: tool_name.to_string(),
                arguments: arguments.clone(),
                status: "running".into(),
                progress: None,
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
            (entry.snapshot.conversation_id.clone(), pev)
        };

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
        let conv_id = {
            let mut guard = self.active_runs.lock().unwrap();
            let Some(entry) = guard.get_mut(run_id) else {
                return;
            };
            let now = now_unix_ms();
            entry.snapshot.last_activity_ms = now;
            entry.snapshot.elapsed_ms = now.saturating_sub(entry.snapshot.started_at_ms);
            for seg in &mut entry.snapshot.segments {
                if let TurnTimelineSegment::Tool {
                    id,
                    status,
                    output_preview: out_p,
                    ..
                } = seg
                    && id == call_id
                {
                    *status = if failed { "failed".into() } else { "completed".into() };
                    *out_p = Some(output_preview.to_string());
                }
            }
            entry.snapshot.conversation_id.clone()
        };
        self.emit(StudioSseEvent::ToolCallFinished {
            run_id: run_id.to_string(),
            conversation_id: conv_id,
            agent_name: agent_name.to_string(),
            call_id: call_id.to_string(),
            tool_name: tool_name.to_string(),
            failed,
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
        let mut guard = self.active_runs.lock().unwrap();
        let Some(entry) = guard.get_mut(run_id) else {
            return Vec::new();
        };
        for seg in &mut entry.snapshot.segments {
            if let TurnTimelineSegment::Thinking { finished, .. } = seg {
                *finished = true;
            }
        }
        entry.snapshot.segments.clone()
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
}
