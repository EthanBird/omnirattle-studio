//! Persistent SQLite Working-State, Multi-Workspace/Thread Store, Compaction Archive,
//! K <= 20 Non-Blocking Task Queue, Parametric Mini-Apps & AES-256-GCM Credential Vault.

use crate::routing::{DynamicRoutingPolicy, RegimeMode, RoleModelMatrix};
use crate::vault::{ProviderSummaryView, SecretCipher, mask_secret};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Mutex;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpaceRecord {
    pub id: i64,
    pub slug: String,
    pub title: String,
    pub cartridge_id: String,
    pub topo_epoch: i64,
    pub track_epoch: i64,
    pub mat_epoch: i64,
    pub compaction_window_id: i64,
    pub primary_script: String,
    pub track_keyframes_json: Value,
    pub human_anchors_json: Value,
    pub last_potential: f64,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpaceRevisionRecord {
    pub id: i64,
    pub space_id: i64,
    pub topo_epoch: i64,
    pub actor: String,
    pub summary: String,
    pub script: String,
    pub potential_score: f64,
    pub watertight_ok: bool,
    pub compact_observation: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationRecord {
    pub id: String,
    pub space_id: i64,
    pub title: String,
    pub compaction_count: i64,
    pub total_input_tokens: i64,
    pub total_cached_tokens: i64,
    pub total_output_tokens: i64,
    pub has_paused_approval: bool,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioMessageRecord {
    pub id: i64,
    pub conversation_id: String,
    pub space_id: i64,
    pub role: String,
    pub agent_name: String,
    pub model_used: String,
    pub regime_used: String,
    pub thinking_text: String,
    pub content_text: String,
    pub tool_calls: Value,
    pub subagent_runs: Value,
    pub verifier_report: Option<Value>,
    pub pending_approvals: Value,
    pub step_reward: f64,
    pub token_usage: Value,
    #[serde(default)]
    pub timeline_segments: Value,
    pub is_compacted: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchivedSegmentRecord {
    pub segment_id: String,
    pub space_id: i64,
    pub conversation_id: String,
    pub turn_range: String,
    pub summary_markdown: String,
    pub raw_transcript_json: String,
    pub keywords: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConstraintRecord {
    pub id: i64,
    pub category: String,
    pub verbatim_rule: String,
    pub status: String,
    pub estimated_tokens: usize,
    pub closing_reason: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BunnyTaskRecord {
    pub id: String,
    pub space_id: i64,
    pub conversation_id: Option<String>,
    #[serde(default)]
    pub parent_run_id: Option<String>,
    pub role: String,
    pub subtask_kind: String,
    pub status: String,
    pub model_bound: String,
    pub raw_goal: String,
    pub stall_stage: i64,
    pub verifier_score: Option<f64>,
    pub certificate_hash: Option<String>,
    pub report_excerpt: Option<String>,
    #[serde(default)]
    pub full_report_text: String,
    #[serde(default)]
    pub tool_steps: Value,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentRunJournalRecord {
    pub run_id: String,
    pub space_id: i64,
    pub conversation_id: String,
    pub cartridge_id: String,
    pub user_message_id: Option<i64>,
    pub assistant_message_id: Option<i64>,
    pub user_prompt: String,
    pub provider_slug: String,
    pub model_used: String,
    pub regime_used: String,
    pub status: String,
    pub phase: String,
    pub step_index: i64,
    pub thinking_text: String,
    pub partial_text: String,
    pub tool_calls: Value,
    pub subagent_runs: Value,
    pub timeline_segments: Value,
    pub last_error: Option<String>,
    pub retry_count: i64,
    pub started_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MiniAppRecord {
    pub slug: String,
    pub cartridge_id: String,
    pub title: String,
    pub description: String,
    pub param_schema: Value,
    pub default_params: Value,
    pub template_script: String,
    pub holding_tokens_hc: i64,
    pub break_even_rc: i64,
    pub reuse_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecryptedProviderAuth {
    pub provider_slug: String,
    pub display_name: String,
    pub auth_kind: String,
    pub base_url: String,
    pub default_model: String,
    pub access_secret: String,
    pub refresh_token: Option<String>,
    pub account_id: Option<String>,
    pub token_expires_at: Option<i64>,
    #[serde(default)]
    pub extra_options_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColabJobRecord {
    pub job_id: String,
    pub space_id: i64,
    pub requested_tier: String,
    pub status: String,
    pub estimated_cu: f64,
    pub bundle_bytes: i64,
    pub output_media_path: Option<String>,
    pub certificate_hash: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComputeNodeRecord {
    pub id: i64,
    pub node_name: String,
    pub backend_kind: String,
    pub ssh_host: Option<String>,
    pub ssh_port: u16,
    pub ssh_username: Option<String>,
    pub remote_workspace_dir: String,
    pub priority_order: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrinterConnectionSummary {
    pub id: String,
    pub name: String,
    pub brand: String,
    pub model_code: String,
    pub host_ip: String,
    pub serial_number: String,
    pub access_code_masked: String,
    pub mqtt_port: u16,
    pub ftps_port: u16,
    pub build_x_mm: f64,
    pub build_y_mm: f64,
    pub build_z_mm: f64,
    pub nozzle_mm: f64,
    pub bed_type: String,
    pub has_ams: bool,
    pub slicer_cli_path: Option<String>,
    pub is_default: bool,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct DecryptedPrinterConnection {
    pub summary: PrinterConnectionSummary,
    pub access_code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpsertPrinterConnectionInput {
    pub id: Option<String>,
    pub name: String,
    pub brand: Option<String>,
    pub model_code: String,
    pub host_ip: String,
    pub serial_number: String,
    /// Optional when updating an existing printer without changing its LAN Access Code.
    pub access_code: Option<String>,
    pub mqtt_port: Option<u16>,
    pub ftps_port: Option<u16>,
    pub build_x_mm: Option<f64>,
    pub build_y_mm: Option<f64>,
    pub build_z_mm: Option<f64>,
    pub nozzle_mm: Option<f64>,
    pub bed_type: Option<String>,
    pub has_ams: Option<bool>,
    pub slicer_cli_path: Option<String>,
    pub is_default: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrajectoryRewardRow {
    pub id: i64,
    pub space_id: i64,
    pub task_id: String,
    pub step_num: i64,
    pub model_used: String,
    pub uncached_input_tok: i64,
    pub cached_input_tok: i64,
    pub output_tok: i64,
    pub phi_domain: f64,
    pub step_reward_rt: f64,
    pub escalation_action: String,
    pub created_at: String,
}

pub struct StudioStore {
    conn: Mutex<Connection>,
    cipher: SecretCipher,
}

impl StudioStore {
    pub fn open(db_path: &Path, master_secret: &str) -> Result<Self, String> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("Failed creating DB dir: {e}"))?;
        }
        let conn = Connection::open(db_path).map_err(|e| format!("SQLite open failed: {e}"))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA busy_timeout = 5000;
             PRAGMA foreign_keys = ON;",
        )
        .map_err(|e| format!("SQLite pragma failed: {e}"))?;
        conn.execute_batch(include_str!("../database/schema.sql"))
            .map_err(|e| format!("SQLite schema migration failed: {e}"))?;

        // Idempotent column upgrades for existing v0.3 - v0.5 databases
        let _ = conn.execute("ALTER TABLE ai_provider_credentials ADD COLUMN account_id TEXT", []);
        let _ = conn.execute(
            "ALTER TABLE ai_provider_credentials ADD COLUMN extra_options_json TEXT NOT NULL DEFAULT '{}'",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE ai_provider_credentials ADD COLUMN discovered_models_json TEXT NOT NULL DEFAULT '[]'",
            [],
        );
        let _ = conn.execute("ALTER TABLE bunny_tasks ADD COLUMN conversation_id TEXT", []);
        let _ = conn.execute(
            "ALTER TABLE bunny_tasks ADD COLUMN full_report_text TEXT NOT NULL DEFAULT ''",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE bunny_tasks ADD COLUMN tool_steps_json TEXT NOT NULL DEFAULT '[]'",
            [],
        );
        let _ = conn.execute("ALTER TABLE bunny_tasks ADD COLUMN parent_run_id TEXT", []);
        let _ = conn.execute(
            "ALTER TABLE trajectory_step_rewards ADD COLUMN space_id INTEGER NOT NULL DEFAULT 1",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE studio_messages ADD COLUMN timeline_segments_json TEXT NOT NULL DEFAULT '[]'",
            [],
        );

        let store = Self {
            conn: Mutex::new(conn),
            cipher: SecretCipher::from_master_phrase(master_secret),
        };
        store.seed_defaults_if_empty()?;
        let _ = store.recover_orphaned_runs_on_startup();
        Ok(store)
    }

    fn seed_defaults_if_empty(&self) -> Result<(), String> {
        let default_3d_script = r##"render(frames=1, size=(640, 640), spp=32)
vase = revolve(spline([(0,0), (0.052,0), (0.092,0.06), (0.062,0.18), (0.038,0.24), (0.048,0.28)], 8), segs=64)
  | shell(0.0035) | smooth() | mat("ceramic", color="#7ba4d0")
ring = torus(0.054, 0.005, at=(0, 0, 0.145)) | mat("gold", roughness=0.18)
table = box(0.65, 0.65, 0.035, z0=-0.035) | bevel(vertical, 0.015, segs=4) | mat("walnut", roughness=0.62)
world(physical=2, sun=(-0.55, -1.0, 0.38))
camera((0.48, -0.52, 0.34), (0, 0, 0.12), fov=38)"##;

        let default_tracks = json!([
            {
                "track_id": "cam_orbit",
                "target": "camera.azimuth_deg",
                "easing": "smooth",
                "keyframes": [
                    { "frame": 0, "value": 0.0, "locked": true },
                    { "frame": 36, "value": 180.0, "locked": false },
                    { "frame": 72, "value": 360.0, "locked": true }
                ]
            },
            {
                "track_id": "ring_spin",
                "target": "ring.rot_z_deg",
                "easing": "linear",
                "keyframes": [
                    { "frame": 0, "value": 0.0, "locked": false },
                    { "frame": 72, "value": 360.0, "locked": false }
                ]
            }
        ]);

        {
            let guard = self.conn.lock().unwrap();
            let count: i64 = guard
                .query_row("SELECT COUNT(*) FROM bunny_spaces", [], |r| r.get(0))
                .unwrap_or(0);

            if count == 0 {
                guard
                    .execute(
                        "INSERT INTO bunny_spaces (slug, title, cartridge_id, primary_script, track_keyframes_json)
                         VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![
                            "default-3d",
                            "陶瓷金环晨光动画工作区",
                            "3d-studio",
                            default_3d_script,
                            default_tracks.to_string()
                        ],
                    )
                    .map_err(|e| format!("Seed space failed: {e}"))?;
                let space_id = guard.last_insert_rowid();

                guard
                    .execute(
                        "INSERT INTO space_revisions (space_id, topo_epoch, actor, summary, script, potential_score, watertight_ok, compact_observation)
                         VALUES (?1, 1, 'system', '初始化 3D 陶瓷花瓶与旋转金环动画场景', ?2, 0.0, 1, '[vase] WT=ok [ring] WT=ok [table] WT=ok')",
                        params![space_id, default_3d_script],
                    )
                    .ok();

                let default_policy = DynamicRoutingPolicy {
                    space_id,
                    ..Default::default()
                };
                let matrix_json = serde_json::to_string(&default_policy.matrix).unwrap_or_default();
                guard
                    .execute(
                        "INSERT INTO routing_and_incentive_policies (
                            space_id, regime_mode, min_subtasks_for_swarm, coupling_threshold,
                            aesthetic_protection_lock, stall_window_steps, enable_tier3_speculative_fork,
                            speculative_fork_branches, auto_approve_cu_limit, preferred_colab_tier,
                            role_model_matrix_json
                        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                        params![
                            space_id,
                            default_policy.regime_mode.as_str(),
                            default_policy.min_subtasks_for_swarm as i64,
                            default_policy.coupling_threshold,
                            i64::from(default_policy.aesthetic_protection_lock),
                            default_policy.stall_window_steps as i64,
                            i64::from(default_policy.enable_tier3_speculative_fork),
                            default_policy.speculative_fork_branches as i64,
                            default_policy.auto_approve_cu_limit,
                            default_policy.preferred_colab_tier,
                            matrix_json,
                        ],
                    )
                    .map_err(|e| format!("Seed policy failed: {e}"))?;

                guard
                    .execute(
                        "INSERT INTO bunny_constraint_ledger (space_id, category, verbatim_rule, estimated_tokens)
                         VALUES (?1, 'geometry_tol', 'Every exported solid must pass Rattle WT=ok closed-manifold check with zero heterogenous Z-fighting.', 22)",
                        params![space_id],
                    )
                    .ok();

                guard
                    .execute(
                        "INSERT INTO rattle_compute_nodes (node_name, backend_kind, remote_workspace_dir, priority_order)
                         VALUES ('colab-linux-shm-primary', 'colab_linux', '/dev/shm/omnirattle', 1)",
                        [],
                    )
                    .ok();
            }

            // Ensure every space has at least one conversation thread
            let space_ids: Vec<i64> = {
                let mut st = guard.prepare("SELECT id FROM bunny_spaces").unwrap();
                st.query_map([], |r| r.get(0)).unwrap().flatten().collect()
            };
            for sid in space_ids {
                let c_count: i64 = guard
                    .query_row(
                        "SELECT COUNT(*) FROM studio_conversations WHERE space_id = ?1",
                        params![sid],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                if c_count == 0 {
                    let cid = format!("conv_{}", &Uuid::new_v4().simple().to_string()[..12]);
                    guard
                        .execute(
                            "INSERT INTO studio_conversations (id, space_id, title) VALUES (?1, ?2, ?3)",
                            params![cid, sid, "主协调会话 #1"],
                        )
                        .ok();
                }
            }

            // Seed built-in Parametric Mini-Apps (Leverage Layer §5.1)
            let ma_count: i64 = guard
                .query_row("SELECT COUNT(*) FROM mini_apps", [], |r| r.get(0))
                .unwrap_or(0);
            if ma_count == 0 {
                let seeds = vec![
                    (
                        "involute-gear-stage",
                        "3d-studio",
                        "渐开线精密啮合齿轮组 (Bob Sculta)",
                        "严格按照中心距 module*(z1+z2)/2 与齿相位 180/z2 生成双啮合黄铜/钢制齿轮动画。",
                        json!({
                            "module_m": { "type": "number", "min": 0.002, "max": 0.012, "step": 0.001, "label": "模数 (m)" },
                            "teeth_a": { "type": "integer", "min": 10, "max": 32, "step": 2, "label": "主动轮齿数" },
                            "teeth_b": { "type": "integer", "min": 14, "max": 48, "step": 2, "label": "从动轮齿数" },
                            "height_m": { "type": "number", "min": 0.008, "max": 0.04, "step": 0.002, "label": "齿宽 (m)" },
                            "rpm": { "type": "number", "min": 10.0, "max": 120.0, "step": 5.0, "label": "转速" }
                        }),
                        json!({ "module_m": 0.004, "teeth_a": 16, "teeth_b": 28, "height_m": 0.016, "rpm": 45.0 }),
                        r##"render(frames=60, fps=30, size=(640, 640), spp=32)
m = {{module_m}}
za = {{teeth_a}}
zb = {{teeth_b}}
h = {{height_m}}
omega = {{rpm}} * 6.0 * t
dist = m * (za + zb) / 2.0
gear_drive = gear(za, module=m, h=h, bore=m*2.2) | align_z0(0.012) | rot(0, 0, omega) | mat("brass", roughness=0.20)
gear_driven = gear(zb, module=m, h=h, bore=m*2.5) | align_z0(0.012) | rot(0, 0, 180.0/zb - omega*(za/zb)) | move(dist, 0, 0) | mat("brushed_steel", roughness=0.26)
pin_a = cyl(m*2.15, h+0.016, z0=0.004) | mat("steel")
pin_b = cyl(m*2.45, h+0.016, z0=0.004) | move(dist, 0, 0) | mat("steel")
base = box(dist + m*(za+zb)*0.75, m*zb*1.5, 0.012, z0=0) | move(dist*0.5, 0, 0) | bevel(vertical, 0.006, segs=4) | mat("walnut", roughness=0.65)
world(physical=2, sun=(-0.5, -0.9, 0.55))
camera((dist*0.5, -dist*2.4, dist*1.65), (dist*0.5, 0, h*0.6), fov=36)"##,
                    ),
                    (
                        "biped-walk-rig",
                        "3d-studio",
                        "双足角色骨骼步态与物理飘带 (Bob Rig + Jiggle)",
                        "生成带 biped 骨骼绑定、cycle('walk') 行走循环与耳朵/围巾弹簧动力学的多片段动画 GLB。",
                        json!({
                            "height_m": { "type": "number", "min": 0.8, "max": 2.2, "step": 0.1, "label": "身高 (m)" },
                            "stride_style": { "type": "number", "min": 0.5, "max": 1.6, "step": 0.1, "label": "步幅活力" },
                            "stiffness": { "type": "number", "min": 1.5, "max": 8.0, "step": 0.5, "label": "飘带刚度" }
                        }),
                        json!({ "height_m": 1.6, "stride_style": 1.1, "stiffness": 3.5 }),
                        r##"render(frames=48, fps=24, size=(640, 640), spp=24)
h = {{height_m}}
rig = skeleton("biped", h, add=[("scarf_a", (0,0.03,h*0.84), (0,0.18,h*0.75), "neck"), ("scarf_b", 0, (0,0.34,h*0.64), "scarf_a")])
_half = join(
  tube([(0.06*h,0,0.52*h),(0.055*h,0,0.28*h),(0.055*h,0.01,0.03*h)], [0.052*h,0.038*h,0.03*h]),
  tube([(0.055*h,0.02,0.025*h),(0.055*h,-0.09*h,0.018*h)], [0.025*h,0.02*h]),
  tube([(0,0,0.79*h),(0.11*h,0,0.79*h),(0.21*h,0,0.66*h),(0.29*h,0,0.54*h)], [0.036*h,0.034*h,0.027*h,0.022*h])
)
_mesh = join(
  _half | mirror(x),
  tube([(0,0,0.50*h),(0,0,0.66*h),(0,0,0.80*h),(0,0,0.88*h)], [0.082*h,0.076*h,0.082*h,0.032*h]),
  sphere(0.068*h, at=(0,0,0.94*h))
) | remesh(0.014*h)
_scarf = tube([(0,0.03,h*0.84),(0,0.18,h*0.75),(0,0.34,h*0.64)], [0.028*h,0.032*h,0.022*h])
p = cycle(rig, "walk", t*1.2, style={{stride_style}})
p = jiggle(p, ["scarf_a"], stiffness={{stiffness}}, damping=0.22, loop=2.0)
runner = _mesh | bind(p) | smooth(55) | mat("ceramic", color="#e2e8f0", roughness=0.35)
scarf = _scarf | bind(p) | smooth(45) | mat("fabric", color="#ef4444")
stage = cyl(0.95, 0.03, z0=-0.03) | mat("concrete", color="#1e293b")
world(physical=3, sun=(-0.6, -0.9, 0.45))
camera((1.6*h, -1.8*h, 0.95*h), (0, 0, 0.52*h), fov=36)"##,
                    ),
                    (
                        "twilight-architectural-tower",
                        "3d-studio",
                        "暮光发光建筑立面与雨夜反射路面 (Bob Windows + Rain)",
                        "利用 Bob 程序化发光玻璃窗立面 shader 与潮湿积水路面构建建筑可视化场景。",
                        json!({
                            "floors_per_m": { "type": "number", "min": 0.25, "max": 0.5, "step": 0.05, "label": "层高密度" },
                            "lit_ratio": { "type": "number", "min": 0.1, "max": 0.95, "step": 0.05, "label": "亮灯率" },
                            "height_m": { "type": "number", "min": 18.0, "max": 64.0, "step": 2.0, "label": "塔楼高度 (m)" }
                        }),
                        json!({ "floors_per_m": 0.32, "lit_ratio": 0.68, "height_m": 36.0 }),
                        r##"render(size=(720, 540), spp=36)
h = {{height_m}}
tower = box(14, 14, h, z0=0) | bevel(vertical, 0.8, segs=3) | mat("windows", scale={{floors_per_m}}, bay=2, lit={{lit_ratio}}, color="#1e293b", color2="#93c5fd")
podium = box(22, 18, 4.2, z0=0) | mat("concrete", color="#334155", grime=0.35)
plaza = box(80, 80, 0.4, z0=-0.4) | mat("concrete", color="#0f172a", roughness=0.22)
world(physical=5, sun=(-0.8, -0.6, 0.06), glow=(0.95, 0.55, 0.25))
camera((36, -44, 18), (0, 0, h*0.42), fov=40)"##,
                    ),
                    (
                        "usbc-buck-pcb",
                        "pcb-eda",
                        "USB-C 5V 同步降压供电板 (双层铜箔 + 几何 DRC)",
                        "包含 USB-C 输入焊盘、电感开关节点铺铜与过孔阵列的零违例 PCB 参考设计。",
                        json!({
                            "board_w_mm": { "type": "number", "min": 24.0, "max": 60.0, "step": 2.0, "label": "板宽 (mm)" },
                            "board_h_mm": { "type": "number", "min": 18.0, "max": 45.0, "step": 1.0, "label": "板高 (mm)" },
                            "power_trace_mm": { "type": "number", "min": 0.3, "max": 1.2, "step": 0.1, "label": "主电源线宽 (mm)" }
                        }),
                        json!({ "board_w_mm": 36.0, "board_h_mm": 24.0, "power_trace_mm": 0.6 }),
                        r##"board({{board_w_mm}}, {{board_h_mm}})
pad("J1_VBUS", "VBUS_12V", 4.0, 8.0, 2.2, 1.4)
pad("J1_GND", "GND", 4.0, 16.0, 2.2, 1.4)
pad("U1_VIN", "VBUS_12V", 14.0, 8.0, 1.6, 1.2)
pad("U1_SW", "SW_NODE", 18.0, 8.0, 1.6, 1.2)
pad("U1_GND", "GND", 16.0, 16.0, 1.8, 1.4)
pad("L1_A", "SW_NODE", 23.5, 8.0, 2.4, 2.2)
pad("L1_B", "VOUT_5V", 29.5, 8.0, 2.4, 2.2)
pad("J2_5V", "VOUT_5V", 32.5, 14.0, 2.2, 1.6)
pad("J2_GND", "GND", 32.5, 18.5, 2.2, 1.6)
trace("VBUS_12V", "F.Cu", {{power_trace_mm}}, [(4.0,8.0), (14.0,8.0)])
trace("SW_NODE", "F.Cu", {{power_trace_mm}}, [(18.0,8.0), (23.5,8.0)])
trace("VOUT_5V", "F.Cu", {{power_trace_mm}}, [(29.5,8.0), (32.5,10.5), (32.5,14.0)])
trace("GND", "B.Cu", 0.7, [(4.0,16.0), (16.0,16.0), (26.0,18.5), (32.5,18.5)])
via("GND", 4.0, 16.0, 0.4)
via("GND", 16.0, 16.0, 0.4)
via("GND", 32.5, 18.5, 0.4)"##,
                    ),
                ];

                for (slug, cart, title, desc, schema, defaults, tpl) in seeds {
                    guard
                        .execute(
                            "INSERT INTO mini_apps (slug, cartridge_id, title, description, param_schema_json, default_params_json, template_script)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                            params![
                                slug,
                                cart,
                                title,
                                desc,
                                schema.to_string(),
                                defaults.to_string(),
                                tpl
                            ],
                        )
                        .ok();
                }
            }
        }
        Ok(())
    }

    // ==================== Spaces & Revisions ====================

    pub fn list_spaces(&self) -> Result<Vec<SpaceRecord>, String> {
        let guard = self.conn.lock().unwrap();
        let mut stmt = guard
            .prepare(
                "SELECT id, slug, title, cartridge_id, topo_epoch, track_epoch, mat_epoch,
                        compaction_window_id, primary_script, track_keyframes_json, human_anchors_json,
                        last_potential, updated_at
                 FROM bunny_spaces ORDER BY id ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                let kf_str: String = r.get(9)?;
                let ha_str: String = r.get(10)?;
                Ok(SpaceRecord {
                    id: r.get(0)?,
                    slug: r.get(1)?,
                    title: r.get(2)?,
                    cartridge_id: r.get(3)?,
                    topo_epoch: r.get(4)?,
                    track_epoch: r.get(5)?,
                    mat_epoch: r.get(6)?,
                    compaction_window_id: r.get(7)?,
                    primary_script: r.get(8)?,
                    track_keyframes_json: serde_json::from_str(&kf_str).unwrap_or_else(|_| json!([])),
                    human_anchors_json: serde_json::from_str(&ha_str).unwrap_or_else(|_| json!([])),
                    last_potential: r.get(11)?,
                    updated_at: r.get(12)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    pub fn get_space(&self, space_id: i64) -> Result<SpaceRecord, String> {
        let spaces = self.list_spaces()?;
        spaces
            .into_iter()
            .find(|s| s.id == space_id)
            .or_else(|| self.list_spaces().ok()?.into_iter().next())
            .ok_or_else(|| format!("Space #{space_id} not found"))
    }

    pub fn create_space(
        &self,
        title: &str,
        cartridge_id: &str,
        initial_script: Option<&str>,
    ) -> Result<SpaceRecord, String> {
        let slug = format!("space-{}", &Uuid::new_v4().simple().to_string()[..8]);
        let default_code = match cartridge_id {
            "pcb-eda" => r##"board(36.0, 24.0)
pad("J1_VCC", "VCC_5V", 4.0, 8.0, 2.0, 1.4)
pad("J1_GND", "GND", 4.0, 16.0, 2.0, 1.4)
pad("U1_VCC", "VCC_5V", 18.0, 8.0, 1.6, 1.2)
pad("U1_GND", "GND", 18.0, 16.0, 1.6, 1.2)
pad("LED1_A", "VCC_5V", 30.0, 8.0, 1.6, 1.4)
pad("LED1_K", "GND", 30.0, 16.0, 1.6, 1.4)
trace("VCC_5V", "F.Cu", 0.5, [(4.0,8.0), (18.0,8.0), (30.0,8.0)])
trace("GND", "B.Cu", 0.6, [(4.0,16.0), (18.0,16.0), (30.0,16.0)])
via("GND", 4.0, 16.0, 0.4)
via("GND", 18.0, 16.0, 0.4)
via("GND", 30.0, 16.0, 0.4)"##,
            "vibe-blood" => r##"// Blood Verifiable Reactive Module (anomalyco/blood paradigm)
needs {
    std.sys.Clock,
    std.ui.Canvas2D,
}

fn step_oscillator(pos: f64, vel: f64, target: f64, dt: f64) -> (f64, f64) {
    let stiffness = 18.0;
    let damping = 4.2;
    let accel = stiffness * (target - pos) - damping * vel;
    let next_vel = vel + accel * dt;
    let next_pos = pos + next_vel * dt;
    (next_pos, next_vel)
}

test "damped spring converges monotonically in energy" (seed: u64, mut tape: std.Tape) {
    provide { std.sys.MockClock }
    let (p1, v1) = step_oscillator(0.0, 0.0, 1.0, 0.016);
    assert!(p1 > 0.0 && p1 < 1.5);
    assert!(v1.is_finite());
}"##,
            _ => r##"render(frames=1, size=(640, 640), spp=32)
sculpture = torus(0.14, 0.038, at=(0, 0, 0.18)) | rot(35, 18, 0) | mat("gold", roughness=0.18)
pedestal = cyl(0.12, 0.04, z0=0) | bevel(top_rim, 0.006, segs=4) | mat("marble", color="#e2e8f0")
floor = box(0.9, 0.9, 0.03, z0=-0.03) | mat("walnut", roughness=0.65)
world(physical=2, sun=(-0.5, -0.9, 0.45))
camera((0.52, -0.58, 0.38), (0, 0, 0.15), fov=38)"##,
        };
        let script = initial_script.filter(|s| !s.trim().is_empty()).unwrap_or(default_code);

        // Inherit the user's most recently configured routing policy so new projects keep their active model channel!
        let inherited_policy = self
            .list_spaces()
            .ok()
            .and_then(|list| list.first().map(|s| s.id))
            .and_then(|prev_sid| self.get_routing_policy(prev_sid).ok());

        let space_id = {
            let guard = self.conn.lock().unwrap();
            guard
                .execute(
                    "INSERT INTO bunny_spaces (slug, title, cartridge_id, primary_script)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![slug, title, cartridge_id, script],
                )
                .map_err(|e| format!("Create space failed: {e}"))?;
            let sid = guard.last_insert_rowid();

            let mut default_policy = inherited_policy.unwrap_or_default();
            default_policy.space_id = sid;
            let matrix_json = serde_json::to_string(&default_policy.matrix).unwrap_or_default();
            guard
                .execute(
                    "INSERT INTO routing_and_incentive_policies (
                        space_id, regime_mode, min_subtasks_for_swarm, coupling_threshold,
                        aesthetic_protection_lock, stall_window_steps, enable_tier3_speculative_fork,
                        speculative_fork_branches, auto_approve_cu_limit, preferred_colab_tier,
                        role_model_matrix_json
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    params![
                        sid,
                        default_policy.regime_mode.as_str(),
                        default_policy.min_subtasks_for_swarm as i64,
                        default_policy.coupling_threshold,
                        i64::from(default_policy.aesthetic_protection_lock),
                        default_policy.stall_window_steps as i64,
                        i64::from(default_policy.enable_tier3_speculative_fork),
                        default_policy.speculative_fork_branches as i64,
                        default_policy.auto_approve_cu_limit,
                        default_policy.preferred_colab_tier,
                        matrix_json,
                    ],
                )
                .ok();

            let cid = format!("conv_{}", &Uuid::new_v4().simple().to_string()[..12]);
            guard
                .execute(
                    "INSERT INTO studio_conversations (id, space_id, title) VALUES (?1, ?2, ?3)",
                    params![cid, sid, "主协调会话 #1"],
                )
                .ok();

            guard
                .execute(
                    "INSERT INTO space_revisions (space_id, topo_epoch, actor, summary, script, potential_score, watertight_ok)
                     VALUES (?1, 1, 'user', '新建工作区初始化', ?2, 0.0, 1)",
                    params![sid, script],
                )
                .ok();
            sid
        };

        self.get_space(space_id)
    }

    pub fn rename_space(&self, space_id: i64, new_title: &str) -> Result<(), String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "UPDATE bunny_spaces SET title = ?2, updated_at = datetime('now') WHERE id = ?1",
                params![space_id, new_title],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_space(&self, space_id: i64) -> Result<(), String> {
        let guard = self.conn.lock().unwrap();
        let total: i64 = guard
            .query_row("SELECT COUNT(*) FROM bunny_spaces", [], |r| r.get(0))
            .unwrap_or(1);
        if total <= 1 {
            return Err("至少需保留一个活动工作区".into());
        }
        guard
            .execute("DELETE FROM bunny_spaces WHERE id = ?1", params![space_id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_space_script_and_cartridge(&self, space_id: i64) -> Result<(String, String), String> {
        let guard = self.conn.lock().unwrap();
        guard
            .query_row(
                "SELECT cartridge_id, primary_script FROM bunny_spaces WHERE id = ?1",
                params![space_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|e| format!("Space lookup failed: {e}"))
    }

    pub fn update_space_script_and_potential(
        &self,
        space_id: i64,
        cartridge_id: &str,
        script: &str,
        potential: f64,
    ) -> Result<i64, String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "UPDATE bunny_spaces
                 SET cartridge_id = ?2, primary_script = ?3, last_potential = ?4,
                     topo_epoch = topo_epoch + 1, updated_at = datetime('now')
                 WHERE id = ?1",
                params![space_id, cartridge_id, script, potential],
            )
            .map_err(|e| format!("Update space failed: {e}"))?;
        let epoch: i64 = guard
            .query_row(
                "SELECT topo_epoch FROM bunny_spaces WHERE id = ?1",
                params![space_id],
                |r| r.get(0),
            )
            .unwrap_or(1);
        Ok(epoch)
    }

    pub fn update_space_tracks_and_anchors(
        &self,
        space_id: i64,
        tracks: &Value,
        anchors: &Value,
    ) -> Result<i64, String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "UPDATE bunny_spaces
                 SET track_keyframes_json = ?2, human_anchors_json = ?3,
                     track_epoch = track_epoch + 1, updated_at = datetime('now')
                 WHERE id = ?1",
                params![space_id, tracks.to_string(), anchors.to_string()],
            )
            .map_err(|e| e.to_string())?;
        let track_epoch: i64 = guard
            .query_row(
                "SELECT track_epoch FROM bunny_spaces WHERE id = ?1",
                params![space_id],
                |r| r.get(0),
            )
            .unwrap_or(1);
        Ok(track_epoch)
    }

    pub fn record_space_revision(
        &self,
        space_id: i64,
        topo_epoch: i64,
        actor: &str,
        summary: &str,
        script: &str,
        potential_score: f64,
        watertight_ok: bool,
        compact_observation: &str,
    ) -> Result<i64, String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "INSERT INTO space_revisions (
                    space_id, topo_epoch, actor, summary, script, potential_score, watertight_ok, compact_observation
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    space_id,
                    topo_epoch,
                    actor,
                    summary,
                    script,
                    potential_score,
                    i64::from(watertight_ok),
                    compact_observation
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(guard.last_insert_rowid())
    }

    pub fn list_space_revisions(&self, space_id: i64, limit: usize) -> Result<Vec<SpaceRevisionRecord>, String> {
        let guard = self.conn.lock().unwrap();
        let mut stmt = guard
            .prepare(
                "SELECT id, space_id, topo_epoch, actor, summary, script, potential_score, watertight_ok, compact_observation, created_at
                 FROM space_revisions WHERE space_id = ?1 ORDER BY id DESC LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![space_id, limit as i64], |r| {
                Ok(SpaceRevisionRecord {
                    id: r.get(0)?,
                    space_id: r.get(1)?,
                    topo_epoch: r.get(2)?,
                    actor: r.get(3)?,
                    summary: r.get(4)?,
                    script: r.get(5)?,
                    potential_score: r.get(6)?,
                    watertight_ok: r.get::<_, i64>(7)? != 0,
                    compact_observation: r.get(8)?,
                    created_at: r.get(9)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    pub fn restore_space_revision(&self, space_id: i64, revision_id: i64) -> Result<String, String> {
        let (script, pot) = {
            let guard = self.conn.lock().unwrap();
            guard
                .query_row(
                    "SELECT script, potential_score FROM space_revisions WHERE id = ?1 AND space_id = ?2",
                    params![revision_id, space_id],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)),
                )
                .map_err(|e| format!("Revision #{revision_id} not found: {e}"))?
        };
        let (cart_id, _) = self.get_space_script_and_cartridge(space_id)?;
        let epoch = self.update_space_script_and_potential(space_id, &cart_id, &script, pot)?;
        let _ = self.record_space_revision(
            space_id,
            epoch,
            "user_rollback",
            &format!("回滚至历史版本 #{revision_id}"),
            &script,
            pot,
            true,
            "",
        );
        Ok(script)
    }

    // ==================== Multi-Conversation & Structured Messages ====================

    pub fn duplicate_space(&self, source_space_id: i64) -> Result<SpaceRecord, String> {
        let src = self.get_space(source_space_id)?;
        let copy_title = format!("{} (副本)", src.title);
        let created = self.create_space(&copy_title, &src.cartridge_id, Some(&src.primary_script))?;
        let _ = self.update_space_tracks_and_anchors(
            created.id,
            &src.track_keyframes_json,
            &src.human_anchors_json,
        );
        if let Ok(pol) = self.get_routing_policy(source_space_id) {
            let mut cloned_pol = pol;
            cloned_pol.space_id = created.id;
            let _ = self.save_routing_policy(&cloned_pol);
        }
        let _ = self.ensure_default_conversation(created.id);
        self.get_space(created.id)
    }

    pub fn list_all_conversations_by_space(
        &self,
    ) -> Result<std::collections::HashMap<i64, Vec<ConversationRecord>>, String> {
        let spaces = self.list_spaces()?;
        let mut grouped = std::collections::HashMap::new();
        for sp in spaces {
            let mut convs = self.list_conversations(sp.id)?;
            if convs.is_empty() {
                if let Ok(def_c) = self.create_conversation(sp.id, "主协调会话 #1") {
                    convs.push(def_c);
                }
            }
            grouped.insert(sp.id, convs);
        }
        Ok(grouped)
    }

    pub fn rename_conversation(&self, conversation_id: &str, new_title: &str) -> Result<(), String> {
        let clean = new_title.trim();
        if clean.is_empty() {
            return Err("对话标题不能为空".into());
        }
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "UPDATE studio_conversations SET title = ?2, updated_at = datetime('now') WHERE id = ?1",
                params![conversation_id, clean],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn auto_title_conversation_if_default(&self, conversation_id: &str, user_prompt: &str) {
        let current_title: Option<String> = {
            let guard = self.conn.lock().unwrap();
            guard
                .query_row(
                    "SELECT title FROM studio_conversations WHERE id = ?1",
                    params![conversation_id],
                    |r| r.get(0),
                )
                .ok()
        };
        let Some(cur) = current_title else {
            return;
        };
        let is_placeholder = cur.starts_with("主协调会话")
            || cur.starts_with("新协调会话")
            || cur.starts_with("默认对话")
            || cur.starts_with("新对话");
        if !is_placeholder {
            return;
        }
        let cleaned = user_prompt
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or(user_prompt)
            .trim();
        if cleaned.is_empty() {
            return;
        }
        let chars: Vec<char> = cleaned.chars().collect();
        let derived = if chars.len() > 22 {
            format!("{}…", chars[..22].iter().collect::<String>())
        } else {
            cleaned.to_string()
        };
        let _ = self.rename_conversation(conversation_id, &derived);
    }

    pub fn delete_conversation(
        &self,
        space_id: i64,
        conversation_id: &str,
    ) -> Result<ConversationRecord, String> {
        {
            let guard = self.conn.lock().unwrap();
            guard
                .execute(
                    "DELETE FROM studio_messages WHERE conversation_id = ?1",
                    params![conversation_id],
                )
                .map_err(|e| e.to_string())?;
            guard
                .execute(
                    "DELETE FROM studio_conversations WHERE id = ?1",
                    params![conversation_id],
                )
                .map_err(|e| e.to_string())?;
        }
        self.ensure_default_conversation(space_id)
    }

    pub fn truncate_conversation_from_message(
        &self,
        conversation_id: &str,
        from_message_id: i64,
    ) -> Result<(), String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "DELETE FROM studio_messages WHERE conversation_id = ?1 AND id >= ?2",
                params![conversation_id, from_message_id],
            )
            .map_err(|e| e.to_string())?;
        guard
            .execute(
                "UPDATE studio_conversations SET paused_state_json = NULL, updated_at = datetime('now') WHERE id = ?1",
                params![conversation_id],
            )
            .ok();
        Ok(())
    }

    pub fn save_discovered_models(
        &self,
        provider_slug: &str,
        models: &[String],
    ) -> Result<(), String> {
        let serialized = serde_json::to_string(models).unwrap_or_else(|_| "[]".into());
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "UPDATE ai_provider_credentials SET discovered_models_json = ?2, updated_at = datetime('now') WHERE provider_slug = ?1",
                params![provider_slug, serialized],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_conversations(&self, space_id: i64) -> Result<Vec<ConversationRecord>, String> {
        let guard = self.conn.lock().unwrap();
        let mut stmt = guard
            .prepare(
                "SELECT id, space_id, title, compaction_count, total_input_tokens,
                        total_cached_tokens, total_output_tokens, paused_state_json, updated_at
                 FROM studio_conversations WHERE space_id = ?1 ORDER BY updated_at DESC, rowid DESC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![space_id], |r| {
                let paused: Option<String> = r.get(7)?;
                Ok(ConversationRecord {
                    id: r.get(0)?,
                    space_id: r.get(1)?,
                    title: r.get(2)?,
                    compaction_count: r.get(3)?,
                    total_input_tokens: r.get(4)?,
                    total_cached_tokens: r.get(5)?,
                    total_output_tokens: r.get(6)?,
                    has_paused_approval: paused.as_deref().is_some_and(|s| !s.trim().is_empty()),
                    updated_at: r.get(8)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    pub fn ensure_default_conversation(&self, space_id: i64) -> Result<ConversationRecord, String> {
        let list = self.list_conversations(space_id)?;
        if let Some(first) = list.into_iter().next() {
            return Ok(first);
        }
        self.create_conversation(space_id, "主协调会话 #1")
    }

    pub fn create_conversation(&self, space_id: i64, title: &str) -> Result<ConversationRecord, String> {
        let cid = format!("conv_{}", &Uuid::new_v4().simple().to_string()[..12]);
        {
            let guard = self.conn.lock().unwrap();
            guard
                .execute(
                    "INSERT INTO studio_conversations (id, space_id, title) VALUES (?1, ?2, ?3)",
                    params![cid, space_id, title],
                )
                .map_err(|e| e.to_string())?;
        }
        self.list_conversations(space_id)?
            .into_iter()
            .find(|c| c.id == cid)
            .ok_or_else(|| "Failed loading created conversation".into())
    }

    pub fn set_conversation_paused_state(
        &self,
        conversation_id: &str,
        paused_json: Option<&str>,
    ) -> Result<(), String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "UPDATE studio_conversations SET paused_state_json = ?2, updated_at = datetime('now') WHERE id = ?1",
                params![conversation_id, paused_json],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_conversation_paused_state(&self, conversation_id: &str) -> Result<Option<String>, String> {
        let guard = self.conn.lock().unwrap();
        guard
            .query_row(
                "SELECT paused_state_json FROM studio_conversations WHERE id = ?1",
                params![conversation_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())
            .map(|opt| opt.flatten())
    }

    pub fn add_conversation_token_usage(
        &self,
        conversation_id: &str,
        input_tok: u64,
        cached_tok: u64,
        output_tok: u64,
    ) -> Result<(), String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "UPDATE studio_conversations
                 SET total_input_tokens = total_input_tokens + ?2,
                     total_cached_tokens = total_cached_tokens + ?3,
                     total_output_tokens = total_output_tokens + ?4,
                     updated_at = datetime('now')
                 WHERE id = ?1",
                params![
                    conversation_id,
                    input_tok as i64,
                    cached_tok as i64,
                    output_tok as i64
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn append_studio_message(
        &self,
        conversation_id: &str,
        space_id: i64,
        role: &str,
        agent_name: &str,
        model_used: &str,
        regime_used: &str,
        thinking_text: &str,
        content_text: &str,
        tool_calls: &Value,
        subagent_runs: &Value,
        verifier_report: Option<&Value>,
        pending_approvals: &Value,
        step_reward: f64,
        token_usage: &Value,
    ) -> Result<i64, String> {
        self.append_studio_message_with_timeline(
            conversation_id,
            space_id,
            role,
            agent_name,
            model_used,
            regime_used,
            thinking_text,
            content_text,
            tool_calls,
            subagent_runs,
            verifier_report,
            pending_approvals,
            step_reward,
            token_usage,
            &json!([]),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn append_studio_message_with_timeline(
        &self,
        conversation_id: &str,
        space_id: i64,
        role: &str,
        agent_name: &str,
        model_used: &str,
        regime_used: &str,
        thinking_text: &str,
        content_text: &str,
        tool_calls: &Value,
        subagent_runs: &Value,
        verifier_report: Option<&Value>,
        pending_approvals: &Value,
        step_reward: f64,
        token_usage: &Value,
        timeline_segments: &Value,
    ) -> Result<i64, String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "INSERT INTO studio_messages (
                    conversation_id, space_id, role, agent_name, model_used, regime_used,
                    thinking_text, content_text, tool_calls_json, subagent_runs_json,
                    verifier_report_json, pending_approvals_json, step_reward, token_usage_json,
                    timeline_segments_json
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                params![
                    conversation_id,
                    space_id,
                    role,
                    agent_name,
                    model_used,
                    regime_used,
                    thinking_text,
                    content_text,
                    tool_calls.to_string(),
                    subagent_runs.to_string(),
                    verifier_report.map(Value::to_string),
                    pending_approvals.to_string(),
                    step_reward,
                    token_usage.to_string(),
                    timeline_segments.to_string(),
                ],
            )
            .map_err(|e| e.to_string())?;
        let msg_id = guard.last_insert_rowid();
        let _ = guard.execute(
            "UPDATE studio_conversations SET updated_at = datetime('now') WHERE id = ?1",
            params![conversation_id],
        );
        Ok(msg_id)
    }

    pub fn list_studio_messages(
        &self,
        conversation_id: &str,
        include_compacted: bool,
    ) -> Result<Vec<StudioMessageRecord>, String> {
        let guard = self.conn.lock().unwrap();
        let sql = if include_compacted {
            "SELECT id, conversation_id, space_id, role, agent_name, model_used, regime_used,
                    thinking_text, content_text, tool_calls_json, subagent_runs_json,
                    verifier_report_json, pending_approvals_json, step_reward, token_usage_json,
                    is_compacted, created_at, timeline_segments_json
             FROM studio_messages WHERE conversation_id = ?1 ORDER BY id ASC"
        } else {
            "SELECT id, conversation_id, space_id, role, agent_name, model_used, regime_used,
                    thinking_text, content_text, tool_calls_json, subagent_runs_json,
                    verifier_report_json, pending_approvals_json, step_reward, token_usage_json,
                    is_compacted, created_at, timeline_segments_json
             FROM studio_messages WHERE conversation_id = ?1 AND is_compacted = 0 ORDER BY id ASC"
        };
        let mut stmt = guard.prepare(sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![conversation_id], |r| {
                let tc_s: String = r.get(9)?;
                let sr_s: String = r.get(10)?;
                let vr_s: Option<String> = r.get(11)?;
                let pa_s: String = r.get(12)?;
                let tu_s: String = r.get(14)?;
                let tl_s: String = r.get::<_, Option<String>>(17)?.unwrap_or_else(|| "[]".into());
                Ok(StudioMessageRecord {
                    id: r.get(0)?,
                    conversation_id: r.get(1)?,
                    space_id: r.get(2)?,
                    role: r.get(3)?,
                    agent_name: r.get(4)?,
                    model_used: r.get(5)?,
                    regime_used: r.get(6)?,
                    thinking_text: r.get(7)?,
                    content_text: r.get(8)?,
                    tool_calls: serde_json::from_str(&tc_s).unwrap_or_else(|_| json!([])),
                    subagent_runs: serde_json::from_str(&sr_s).unwrap_or_else(|_| json!([])),
                    verifier_report: vr_s.and_then(|s| serde_json::from_str(&s).ok()),
                    pending_approvals: serde_json::from_str(&pa_s).unwrap_or_else(|_| json!([])),
                    step_reward: r.get(13)?,
                    token_usage: serde_json::from_str(&tu_s).unwrap_or_else(|_| json!({})),
                    timeline_segments: serde_json::from_str(&tl_s).unwrap_or_else(|_| json!([])),
                    is_compacted: r.get::<_, i64>(15)? != 0,
                    created_at: r.get(16)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    // ==================== 0.6 L_max Segment Compaction & On-Demand Retrieval ====================

    pub fn compact_conversation_history(
        &self,
        space_id: i64,
        conversation_id: &str,
        keep_recent_messages: usize,
        custom_summary: Option<&str>,
    ) -> Result<Option<ArchivedSegmentRecord>, String> {
        let active_msgs = self.list_studio_messages(conversation_id, false)?;
        if active_msgs.len() <= keep_recent_messages + 1 {
            return Ok(None);
        }
        let split_at = active_msgs.len().saturating_sub(keep_recent_messages);
        let to_archive = &active_msgs[..split_at];
        if to_archive.is_empty() {
            return Ok(None);
        }

        let first_id = to_archive.first().unwrap().id;
        let last_id = to_archive.last().unwrap().id;
        let turn_range = format!("msg#{first_id}..msg#{last_id}");
        let segment_id = format!("seg_{}", &Uuid::new_v4().simple().to_string()[..10]);

        let mut auto_summary = format!("### 归档历史片段 `{segment_id}` ({turn_range})\n");
        let mut kw_bag = Vec::new();
        for m in to_archive {
            let preview: String = m.content_text.chars().take(160).collect();
            auto_summary.push_str(&format!("- **[{} / {}]**: {}\n", m.role, m.agent_name, preview));
            for word in m
                .content_text
                .split(|c: char| !c.is_alphanumeric() && !('\u{4e00}'..='\u{9fff}').contains(&c))
                .filter(|w| w.len() >= 2)
                .take(12)
            {
                kw_bag.push(word.to_lowercase());
            }
        }
        kw_bag.sort();
        kw_bag.dedup();
        let keywords = kw_bag.into_iter().take(40).collect::<Vec<_>>().join(" ");
        let summary_md = custom_summary
            .filter(|s| !s.trim().is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or(auto_summary);
        let raw_json = serde_json::to_string(to_archive).unwrap_or_else(|_| "[]".into());

        {
            let guard = self.conn.lock().unwrap();
            guard
                .execute(
                    "INSERT INTO archived_transcript_segments (
                        segment_id, space_id, conversation_id, turn_range, summary_markdown, raw_transcript_json, keywords
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        segment_id,
                        space_id,
                        conversation_id,
                        turn_range,
                        summary_md,
                        raw_json,
                        keywords
                    ],
                )
                .map_err(|e| e.to_string())?;

            guard
                .execute(
                    "UPDATE studio_messages SET is_compacted = 1
                     WHERE conversation_id = ?1 AND id >= ?2 AND id <= ?3",
                    params![conversation_id, first_id, last_id],
                )
                .map_err(|e| e.to_string())?;

            guard
                .execute(
                    "UPDATE studio_conversations
                     SET compaction_count = compaction_count + 1, updated_at = datetime('now')
                     WHERE id = ?1",
                    params![conversation_id],
                )
                .ok();

            guard
                .execute(
                    "UPDATE bunny_spaces SET compaction_window_id = compaction_window_id + 1 WHERE id = ?1",
                    params![space_id],
                )
                .ok();
        }

        // Insert a lightweight compaction anchor message into the active window
        let _ = self.append_studio_message(
            conversation_id,
            space_id,
            "system",
            "ContextCompactor",
            "0.6-Lmax-Archiver",
            "CompactionWindow",
            "",
            &format!(
                "已将早期 {} 条消息无损归档至段 `{}`（按需调用 `transcript_retrieve` 即可精确回溯原始工具输出）。\n{}",
                to_archive.len(),
                segment_id,
                summary_md
            ),
            &json!([]),
            &json!([]),
            None,
            &json!([]),
            0.0,
            &json!({}),
        );

        Ok(Some(ArchivedSegmentRecord {
            segment_id,
            space_id,
            conversation_id: conversation_id.to_string(),
            turn_range,
            summary_markdown: summary_md,
            raw_transcript_json: raw_json,
            keywords,
            created_at: "now".into(),
        }))
    }

    pub fn retrieve_archived_transcripts(
        &self,
        space_id: i64,
        query: &str,
        top_k: usize,
    ) -> Result<Vec<ArchivedSegmentRecord>, String> {
        let guard = self.conn.lock().unwrap();
        let mut stmt = guard
            .prepare(
                "SELECT segment_id, space_id, conversation_id, turn_range, summary_markdown,
                        raw_transcript_json, keywords, created_at
                 FROM archived_transcript_segments WHERE space_id = ?1 ORDER BY created_at DESC LIMIT 30",
            )
            .map_err(|e| e.to_string())?;
        let all: Vec<ArchivedSegmentRecord> = stmt
            .query_map(params![space_id], |r| {
                Ok(ArchivedSegmentRecord {
                    segment_id: r.get(0)?,
                    space_id: r.get(1)?,
                    conversation_id: r.get(2)?,
                    turn_range: r.get(3)?,
                    summary_markdown: r.get(4)?,
                    raw_transcript_json: r.get(5)?,
                    keywords: r.get(6)?,
                    created_at: r.get(7)?,
                })
            })
            .map_err(|e| e.to_string())?
            .flatten()
            .collect();

        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Ok(all.into_iter().take(top_k).collect());
        }

        let terms: Vec<&str> = q.split_whitespace().collect();
        let mut scored: Vec<(f64, ArchivedSegmentRecord)> = all
            .into_iter()
            .map(|seg| {
                if seg.segment_id.eq_ignore_ascii_case(&q) {
                    return (1000.0, seg);
                }
                let mut s = 0.1;
                let hay = format!(
                    "{} {} {}",
                    seg.summary_markdown.to_lowercase(),
                    seg.keywords,
                    seg.raw_transcript_json.to_lowercase()
                );
                for t in &terms {
                    if hay.contains(t) {
                        s += 5.0;
                    }
                }
                (s, seg)
            })
            .collect();
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        Ok(scored.into_iter().take(top_k.max(1)).map(|(_, r)| r).collect())
    }

    // ==================== Compaction-Immune <= 500-Token Constraint Ledger ====================

    pub fn add_constraint(
        &self,
        space_id: i64,
        category: &str,
        verbatim_rule: &str,
    ) -> Result<i64, String> {
        let est_tokens = (verbatim_rule.chars().count() / 3).max(8);
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "INSERT INTO bunny_constraint_ledger (space_id, category, verbatim_rule, estimated_tokens)
                 VALUES (?1, ?2, ?3, ?4)",
                params![space_id, category, verbatim_rule, est_tokens as i64],
            )
            .map_err(|e| format!("Insert constraint failed: {e}"))?;
        Ok(guard.last_insert_rowid())
    }

    pub fn close_constraint(&self, constraint_id: i64, reason: &str) -> Result<(), String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "UPDATE bunny_constraint_ledger SET status = 'closed', closing_reason = ?2 WHERE id = ?1",
                params![constraint_id, reason],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_all_constraints(&self, space_id: i64) -> Result<Vec<ConstraintRecord>, String> {
        let guard = self.conn.lock().unwrap();
        let mut stmt = guard
            .prepare(
                "SELECT id, category, verbatim_rule, status, estimated_tokens, closing_reason, created_at
                 FROM bunny_constraint_ledger WHERE space_id = ?1 ORDER BY id DESC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![space_id], |r| {
                Ok(ConstraintRecord {
                    id: r.get(0)?,
                    category: r.get(1)?,
                    verbatim_rule: r.get(2)?,
                    status: r.get(3)?,
                    estimated_tokens: r.get::<_, i64>(4)?.max(1) as usize,
                    closing_reason: r.get(5)?,
                    created_at: r.get(6)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    pub fn active_constraints_capped_500_tok(
        &self,
        space_id: i64,
    ) -> Result<(Vec<ConstraintRecord>, String), String> {
        let all = self.list_all_constraints(space_id)?;
        let mut kept = Vec::new();
        let mut budget_used = 0usize;
        for item in all.into_iter().filter(|c| c.status == "active") {
            if budget_used + item.estimated_tokens > 500 {
                break;
            }
            budget_used += item.estimated_tokens;
            kept.push(item);
        }
        kept.reverse();

        let formatted = if kept.is_empty() {
            String::new()
        } else {
            let mut s = String::from("<active_constraint_ledger>\n");
            for c in &kept {
                s.push_str(&format!("  - [{}] {}\n", c.category, c.verbatim_rule));
            }
            s.push_str("</active_constraint_ledger>");
            s
        };
        Ok((kept, formatted))
    }

    // ==================== K <= 20 Non-Blocking Sub-Agent Task Queue ====================

    pub fn upsert_bunny_task(&self, task: &BunnyTaskRecord) -> Result<(), String> {
        let guard = self.conn.lock().unwrap();
        let steps_str = if task.tool_steps.is_null() {
            "[]".to_string()
        } else {
            task.tool_steps.to_string()
        };
        guard
            .execute(
                "INSERT INTO bunny_tasks (
                    id, space_id, conversation_id, parent_run_id, role, subtask_kind, status, model_bound,
                    raw_goal, stall_stage, verifier_score, certificate_hash, report_excerpt,
                    full_report_text, tool_steps_json, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, datetime('now'))
                 ON CONFLICT(id) DO UPDATE SET
                    parent_run_id = COALESCE(excluded.parent_run_id, bunny_tasks.parent_run_id),
                    status = excluded.status,
                    model_bound = excluded.model_bound,
                    stall_stage = excluded.stall_stage,
                    verifier_score = COALESCE(excluded.verifier_score, bunny_tasks.verifier_score),
                    certificate_hash = COALESCE(excluded.certificate_hash, bunny_tasks.certificate_hash),
                    report_excerpt = COALESCE(excluded.report_excerpt, bunny_tasks.report_excerpt),
                    full_report_text = CASE
                        WHEN length(excluded.full_report_text) > 0 THEN excluded.full_report_text
                        ELSE bunny_tasks.full_report_text
                    END,
                    tool_steps_json = CASE
                        WHEN excluded.tool_steps_json != '[]' THEN excluded.tool_steps_json
                        ELSE bunny_tasks.tool_steps_json
                    END,
                    updated_at = datetime('now')",
                params![
                    task.id,
                    task.space_id,
                    task.conversation_id,
                    task.parent_run_id,
                    task.role,
                    task.subtask_kind,
                    task.status,
                    task.model_bound,
                    task.raw_goal,
                    task.stall_stage,
                    task.verifier_score,
                    task.certificate_hash,
                    task.report_excerpt,
                    task.full_report_text,
                    steps_str,
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Counts currently active `running` tasks (`awaiting_approval` explicitly releases its slot per `arXiv:2612.13801` §4.1).
    pub fn active_running_task_count(&self, space_id: i64) -> usize {
        let guard = self.conn.lock().unwrap();
        guard
            .query_row(
                "SELECT COUNT(*) FROM bunny_tasks WHERE space_id = ?1 AND status IN ('running', 'verifying')",
                params![space_id],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            .max(0) as usize
    }

    pub fn list_bunny_tasks(&self, space_id: i64, limit: usize) -> Result<Vec<BunnyTaskRecord>, String> {
        let guard = self.conn.lock().unwrap();
        let mut stmt = guard
            .prepare(
                "SELECT id, space_id, conversation_id, parent_run_id, role, subtask_kind, status, model_bound,
                        raw_goal, stall_stage, verifier_score, certificate_hash, report_excerpt,
                        full_report_text, tool_steps_json, updated_at
                 FROM bunny_tasks WHERE space_id = ?1 ORDER BY updated_at DESC, rowid DESC LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![space_id, limit as i64], |r| {
                let ts_raw: String = r.get::<_, Option<String>>(14)?.unwrap_or_else(|| "[]".into());
                Ok(BunnyTaskRecord {
                    id: r.get(0)?,
                    space_id: r.get(1)?,
                    conversation_id: r.get(2)?,
                    parent_run_id: r.get(3)?,
                    role: r.get(4)?,
                    subtask_kind: r.get(5)?,
                    status: r.get(6)?,
                    model_bound: r.get(7)?,
                    raw_goal: r.get(8)?,
                    stall_stage: r.get(9)?,
                    verifier_score: r.get(10)?,
                    certificate_hash: r.get(11)?,
                    report_excerpt: r.get(12)?,
                    full_report_text: r.get::<_, Option<String>>(13)?.unwrap_or_default(),
                    tool_steps: serde_json::from_str(&ts_raw).unwrap_or_else(|_| json!([])),
                    updated_at: r.get(15)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    pub fn cancel_bunny_task(&self, task_id: &str) -> Result<(), String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "UPDATE bunny_tasks SET status = 'cancelled', updated_at = datetime('now') WHERE id = ?1",
                params![task_id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    // ==================== Parametric Mini-Apps (Leverage Layer §5.1) ====================

    pub fn list_mini_apps(&self, cartridge_id: Option<&str>) -> Result<Vec<MiniAppRecord>, String> {
        let guard = self.conn.lock().unwrap();
        let mut stmt = guard
            .prepare(
                "SELECT slug, cartridge_id, title, description, param_schema_json,
                        default_params_json, template_script, holding_tokens_hc, break_even_rc, reuse_count
                 FROM mini_apps ORDER BY reuse_count DESC, slug ASC",
            )
            .map_err(|e| e.to_string())?;
        let all: Vec<MiniAppRecord> = stmt
            .query_map([], |r| {
                let ps: String = r.get(4)?;
                let dp: String = r.get(5)?;
                Ok(MiniAppRecord {
                    slug: r.get(0)?,
                    cartridge_id: r.get(1)?,
                    title: r.get(2)?,
                    description: r.get(3)?,
                    param_schema: serde_json::from_str(&ps).unwrap_or_else(|_| json!({})),
                    default_params: serde_json::from_str(&dp).unwrap_or_else(|_| json!({})),
                    template_script: r.get(6)?,
                    holding_tokens_hc: r.get(7)?,
                    break_even_rc: r.get(8)?,
                    reuse_count: r.get(9)?,
                })
            })
            .map_err(|e| e.to_string())?
            .flatten()
            .collect();

        Ok(match cartridge_id {
            Some(cid) => all.into_iter().filter(|m| m.cartridge_id == cid).collect(),
            None => all,
        })
    }

    pub fn upsert_mini_app(&self, app: &MiniAppRecord) -> Result<(), String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "INSERT INTO mini_apps (
                    slug, cartridge_id, title, description, param_schema_json,
                    default_params_json, template_script, holding_tokens_hc, break_even_rc, reuse_count
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(slug) DO UPDATE SET
                    title = excluded.title,
                    description = excluded.description,
                    param_schema_json = excluded.param_schema_json,
                    default_params_json = excluded.default_params_json,
                    template_script = excluded.template_script",
                params![
                    app.slug,
                    app.cartridge_id,
                    app.title,
                    app.description,
                    app.param_schema.to_string(),
                    app.default_params.to_string(),
                    app.template_script,
                    app.holding_tokens_hc,
                    app.break_even_rc,
                    app.reuse_count,
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn instantiate_mini_app(&self, slug: &str, params_override: &Value) -> Result<(MiniAppRecord, String), String> {
        let apps = self.list_mini_apps(None)?;
        let mut app = apps
            .into_iter()
            .find(|a| a.slug == slug)
            .ok_or_else(|| format!("Mini-App '{slug}' not found"))?;

        let mut merged = app.default_params.as_object().cloned().unwrap_or_default();
        if let Some(ov) = params_override.as_object() {
            for (k, v) in ov {
                merged.insert(k.clone(), v.clone());
            }
        }

        let mut rendered = app.template_script.clone();
        for (k, v) in &merged {
            let rep = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            rendered = rendered.replace(&format!("{{{{{k}}}}}"), &rep);
        }

        {
            let guard = self.conn.lock().unwrap();
            let _ = guard.execute(
                "UPDATE mini_apps SET reuse_count = reuse_count + 1 WHERE slug = ?1",
                params![slug],
            );
        }
        app.reuse_count += 1;
        Ok((app, rendered))
    }

    // ==================== Encrypted Multi-Provider Credential Vault ====================

    pub fn upsert_provider_credential(
        &self,
        provider_slug: &str,
        display_name: &str,
        auth_kind: &str,
        base_url: &str,
        default_model: &str,
        plain_secret: &str,
        refresh_token: Option<&str>,
    ) -> Result<(), String> {
        self.upsert_provider_credential_full(
            provider_slug,
            display_name,
            auth_kind,
            base_url,
            default_model,
            plain_secret,
            refresh_token,
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_provider_credential_full(
        &self,
        provider_slug: &str,
        display_name: &str,
        auth_kind: &str,
        base_url: &str,
        default_model: &str,
        plain_secret: &str,
        refresh_token: Option<&str>,
        account_id: Option<&str>,
        token_expires_at: Option<i64>,
    ) -> Result<(), String> {
        self.upsert_provider_credential_with_options(
            provider_slug,
            display_name,
            auth_kind,
            base_url,
            default_model,
            plain_secret,
            refresh_token,
            account_id,
            token_expires_at,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_provider_credential_with_options(
        &self,
        provider_slug: &str,
        display_name: &str,
        auth_kind: &str,
        base_url: &str,
        default_model: &str,
        plain_secret: &str,
        refresh_token: Option<&str>,
        account_id: Option<&str>,
        token_expires_at: Option<i64>,
        extra_options_json: Option<&str>,
    ) -> Result<(), String> {
        let enc_access = self.cipher.encrypt(plain_secret)?;
        let enc_refresh = match refresh_token {
            Some(rt) if !rt.is_empty() => Some(self.cipher.encrypt(rt)?),
            _ => None,
        };
        let default_opts = serde_json::to_string(
            &crate::jcode_providers::ProviderTransportOptions::from_json_or_slug("{}", provider_slug),
        )
        .unwrap_or_else(|_| "{}".into());
        let opts_str = extra_options_json
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&default_opts);
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "INSERT INTO ai_provider_credentials (
                    provider_slug, display_name, auth_kind, base_url,
                    encrypted_access_secret, encrypted_refresh_token, account_id,
                    token_expires_at, default_model, extra_options_json, is_connected, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 1, datetime('now'))
                ON CONFLICT(provider_slug) DO UPDATE SET
                    display_name = excluded.display_name,
                    auth_kind = excluded.auth_kind,
                    base_url = excluded.base_url,
                    encrypted_access_secret = excluded.encrypted_access_secret,
                    encrypted_refresh_token = COALESCE(excluded.encrypted_refresh_token, ai_provider_credentials.encrypted_refresh_token),
                    account_id = COALESCE(excluded.account_id, ai_provider_credentials.account_id),
                    token_expires_at = COALESCE(excluded.token_expires_at, ai_provider_credentials.token_expires_at),
                    default_model = excluded.default_model,
                    extra_options_json = CASE
                        WHEN ?11 = 1 THEN excluded.extra_options_json
                        ELSE COALESCE(NULLIF(ai_provider_credentials.extra_options_json, '{}'), excluded.extra_options_json)
                    END,
                    is_connected = 1,
                    updated_at = datetime('now')",
                params![
                    provider_slug,
                    display_name,
                    auth_kind,
                    base_url,
                    enc_access,
                    enc_refresh,
                    account_id,
                    token_expires_at,
                    default_model,
                    opts_str,
                    if extra_options_json.is_some() { 1i64 } else { 0i64 }
                ],
            )
            .map_err(|e| format!("Upsert provider credential failed: {e}"))?;
        Ok(())
    }

    pub fn update_provider_options(
        &self,
        provider_slug: &str,
        extra_options_json: &str,
        base_url_override: Option<&str>,
        default_model_override: Option<&str>,
    ) -> Result<bool, String> {
        let guard = self.conn.lock().unwrap();
        let changed = guard
            .execute(
                "UPDATE ai_provider_credentials
                 SET extra_options_json = ?2,
                     base_url = COALESCE(?3, base_url),
                     default_model = COALESCE(?4, default_model),
                     updated_at = datetime('now')
                 WHERE provider_slug = ?1",
                params![
                    provider_slug,
                    extra_options_json,
                    base_url_override.filter(|s| !s.trim().is_empty()),
                    default_model_override.filter(|s| !s.trim().is_empty()),
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(changed > 0)
    }

    pub fn disconnect_provider(&self, provider_slug: &str) -> Result<(), String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "DELETE FROM ai_provider_credentials WHERE provider_slug = ?1",
                params![provider_slug],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn decrypt_provider_full(&self, provider_slug: &str) -> Result<Option<DecryptedProviderAuth>, String> {
        let guard = self.conn.lock().unwrap();
        let row = guard
            .query_row(
                "SELECT display_name, auth_kind, base_url, default_model,
                        encrypted_access_secret, encrypted_refresh_token, account_id, token_expires_at,
                        COALESCE(extra_options_json, '{}')
                 FROM ai_provider_credentials WHERE provider_slug = ?1 AND is_connected = 1",
                params![provider_slug],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Vec<u8>>(4)?,
                        r.get::<_, Option<Vec<u8>>>(5)?,
                        r.get::<_, Option<String>>(6)?,
                        r.get::<_, Option<i64>>(7)?,
                        r.get::<_, String>(8)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| e.to_string())?;

        match row {
            Some((
                display_name,
                auth_kind,
                base_url,
                default_model,
                enc_acc,
                enc_ref,
                account_id,
                token_expires_at,
                extra_options_json,
            )) => {
                let access_secret = self.cipher.decrypt(&enc_acc)?;
                let refresh_token = match enc_ref {
                    Some(b) if !b.is_empty() => self.cipher.decrypt(&b).ok(),
                    _ => None,
                };
                Ok(Some(DecryptedProviderAuth {
                    provider_slug: provider_slug.to_string(),
                    display_name,
                    auth_kind,
                    base_url,
                    default_model,
                    access_secret,
                    refresh_token,
                    account_id,
                    token_expires_at,
                    extra_options_json,
                }))
            }
            None => Ok(None),
        }
    }

    pub fn decrypt_provider_secret(
        &self,
        provider_slug: &str,
    ) -> Result<Option<(String, String, String)>, String> {
        Ok(self
            .decrypt_provider_full(provider_slug)?
            .map(|d| (d.base_url, d.default_model, d.access_secret)))
    }

    pub fn list_provider_summaries(&self) -> Result<Vec<ProviderSummaryView>, String> {
        let guard = self.conn.lock().unwrap();
        let mut stmt = guard
            .prepare(
                "SELECT provider_slug, display_name, auth_kind, base_url, default_model,
                        is_connected, encrypted_access_secret, token_expires_at, account_id,
                        COALESCE(extra_options_json, '{}'), COALESCE(discovered_models_json, '[]')
                 FROM ai_provider_credentials ORDER BY provider_slug",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map([], |r| {
                let blob: Vec<u8> = r.get(6)?;
                let masked = self
                    .cipher
                    .decrypt(&blob)
                    .map(|p| if p.is_empty() { "local (no-key)".into() } else { mask_secret(&p) })
                    .unwrap_or_else(|_| "••••".into());
                let disc_raw: String = r.get(10)?;
                let discovered_models: Vec<String> =
                    serde_json::from_str(&disc_raw).unwrap_or_default();
                Ok(ProviderSummaryView {
                    provider_slug: r.get(0)?,
                    display_name: r.get(1)?,
                    auth_kind: r.get(2)?,
                    base_url: r.get(3)?,
                    default_model: r.get(4)?,
                    is_connected: r.get::<_, i64>(5)? != 0,
                    masked_credential: masked,
                    token_expires_at: r.get(7)?,
                    account_id: r.get(8)?,
                    extra_options_json: r.get(9)?,
                    discovered_models,
                })
            })
            .map_err(|e| e.to_string())?;

        Ok(rows.flatten().collect())
    }

    // ==================== Routing Policy, SSH Compute Fabric & Colab Jobs ====================

    pub fn get_routing_policy(&self, space_id: i64) -> Result<DynamicRoutingPolicy, String> {
        let guard = self.conn.lock().unwrap();
        let row = guard
            .query_row(
                "SELECT regime_mode, min_subtasks_for_swarm, coupling_threshold,
                        aesthetic_protection_lock, stall_window_steps, enable_tier3_speculative_fork,
                        speculative_fork_branches, auto_approve_cu_limit, preferred_colab_tier,
                        role_model_matrix_json
                 FROM routing_and_incentive_policies WHERE space_id = ?1",
                params![space_id],
                |r| {
                    let matrix_str: String = r.get(9)?;
                    let matrix: RoleModelMatrix =
                        serde_json::from_str(&matrix_str).unwrap_or_default();
                    Ok(DynamicRoutingPolicy {
                        space_id,
                        regime_mode: RegimeMode::from_str_lossy(&r.get::<_, String>(0)?),
                        min_subtasks_for_swarm: r.get::<_, i64>(1)?.max(1) as usize,
                        coupling_threshold: r.get(2)?,
                        aesthetic_protection_lock: r.get::<_, i64>(3)? != 0,
                        stall_window_steps: r.get::<_, i64>(4)?.max(1) as usize,
                        enable_tier3_speculative_fork: r.get::<_, i64>(5)? != 0,
                        speculative_fork_branches: r.get::<_, i64>(6)?.clamp(2, 5) as usize,
                        auto_approve_cu_limit: r.get(7)?,
                        preferred_colab_tier: r.get(8)?,
                        matrix,
                    })
                },
            )
            .optional()
            .map_err(|e| e.to_string())?;

        Ok(row.unwrap_or_else(|| DynamicRoutingPolicy {
            space_id,
            ..Default::default()
        }))
    }

    pub fn save_routing_policy(&self, policy: &DynamicRoutingPolicy) -> Result<(), String> {
        let matrix_json = serde_json::to_string(&policy.matrix).map_err(|e| e.to_string())?;
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "INSERT INTO routing_and_incentive_policies (
                    space_id, regime_mode, min_subtasks_for_swarm, coupling_threshold,
                    aesthetic_protection_lock, stall_window_steps, enable_tier3_speculative_fork,
                    speculative_fork_branches, auto_approve_cu_limit, preferred_colab_tier,
                    role_model_matrix_json
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                ON CONFLICT(space_id) DO UPDATE SET
                    regime_mode = excluded.regime_mode,
                    min_subtasks_for_swarm = excluded.min_subtasks_for_swarm,
                    coupling_threshold = excluded.coupling_threshold,
                    aesthetic_protection_lock = excluded.aesthetic_protection_lock,
                    stall_window_steps = excluded.stall_window_steps,
                    enable_tier3_speculative_fork = excluded.enable_tier3_speculative_fork,
                    speculative_fork_branches = excluded.speculative_fork_branches,
                    auto_approve_cu_limit = excluded.auto_approve_cu_limit,
                    preferred_colab_tier = excluded.preferred_colab_tier,
                    role_model_matrix_json = excluded.role_model_matrix_json",
                params![
                    policy.space_id,
                    policy.regime_mode.as_str(),
                    policy.min_subtasks_for_swarm as i64,
                    policy.coupling_threshold,
                    i64::from(policy.aesthetic_protection_lock),
                    policy.stall_window_steps as i64,
                    i64::from(policy.enable_tier3_speculative_fork),
                    policy.speculative_fork_branches as i64,
                    policy.auto_approve_cu_limit,
                    policy.preferred_colab_tier,
                    matrix_json,
                ],
            )
            .map_err(|e| format!("Save routing policy failed: {e}"))?;
        Ok(())
    }

    pub fn add_ssh_compute_node(
        &self,
        node_name: &str,
        ssh_host: &str,
        ssh_port: u16,
        ssh_username: &str,
        remote_workspace_dir: &str,
    ) -> Result<(), String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "INSERT INTO rattle_compute_nodes (
                    node_name, backend_kind, ssh_host, ssh_port, ssh_username, remote_workspace_dir, priority_order
                ) VALUES (?1, 'remote_ssh', ?2, ?3, ?4, ?5, 1)
                ON CONFLICT(node_name) DO UPDATE SET
                    ssh_host = excluded.ssh_host,
                    ssh_port = excluded.ssh_port,
                    ssh_username = excluded.ssh_username,
                    remote_workspace_dir = excluded.remote_workspace_dir",
                params![node_name, ssh_host, ssh_port as i64, ssh_username, remote_workspace_dir],
            )
            .map_err(|e| format!("Save SSH compute node failed: {e}"))?;
        Ok(())
    }

    pub fn delete_compute_node(&self, id: i64) -> Result<(), String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute("DELETE FROM rattle_compute_nodes WHERE id = ?1 AND backend_kind = 'remote_ssh'", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_compute_nodes(&self) -> Result<Vec<ComputeNodeRecord>, String> {
        let guard = self.conn.lock().unwrap();
        let mut stmt = guard
            .prepare(
                "SELECT id, node_name, backend_kind, ssh_host, ssh_port, ssh_username, remote_workspace_dir, priority_order
                 FROM rattle_compute_nodes WHERE is_enabled = 1 ORDER BY priority_order ASC, id ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ComputeNodeRecord {
                    id: r.get(0)?,
                    node_name: r.get(1)?,
                    backend_kind: r.get(2)?,
                    ssh_host: r.get(3)?,
                    ssh_port: r.get::<_, i64>(4)? as u16,
                    ssh_username: r.get(5)?,
                    remote_workspace_dir: r.get(6)?,
                    priority_order: r.get(7)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    pub fn upsert_colab_job(&self, job: &ColabJobRecord) -> Result<(), String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "INSERT INTO colab_render_jobs (
                    job_id, space_id, requested_tier, status, estimated_cu, bundle_bytes, output_media_path, certificate_hash
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                ON CONFLICT(job_id) DO UPDATE SET
                    status = excluded.status,
                    bundle_bytes = excluded.bundle_bytes,
                    output_media_path = COALESCE(excluded.output_media_path, colab_render_jobs.output_media_path),
                    certificate_hash = COALESCE(excluded.certificate_hash, colab_render_jobs.certificate_hash)",
                params![
                    job.job_id,
                    job.space_id,
                    job.requested_tier,
                    job.status,
                    job.estimated_cu,
                    job.bundle_bytes,
                    job.output_media_path,
                    job.certificate_hash,
                ],
            )
            .map_err(|e| format!("Upsert colab job failed: {e}"))?;
        Ok(())
    }

    pub fn get_colab_job(&self, job_id: &str) -> Result<Option<ColabJobRecord>, String> {
        let guard = self.conn.lock().unwrap();
        guard
            .query_row(
                "SELECT job_id, space_id, requested_tier, status, estimated_cu, bundle_bytes, output_media_path, certificate_hash
                 FROM colab_render_jobs WHERE job_id = ?1",
                params![job_id],
                |r| {
                    Ok(ColabJobRecord {
                        job_id: r.get(0)?,
                        space_id: r.get(1)?,
                        requested_tier: r.get(2)?,
                        status: r.get(3)?,
                        estimated_cu: r.get(4)?,
                        bundle_bytes: r.get(5)?,
                        output_media_path: r.get(6)?,
                        certificate_hash: r.get(7)?,
                    })
                },
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn list_colab_jobs(&self) -> Result<Vec<ColabJobRecord>, String> {
        let guard = self.conn.lock().unwrap();
        let mut stmt = guard
            .prepare(
                "SELECT job_id, space_id, requested_tier, status, estimated_cu, bundle_bytes, output_media_path, certificate_hash
                 FROM colab_render_jobs ORDER BY created_at DESC LIMIT 25",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ColabJobRecord {
                    job_id: r.get(0)?,
                    space_id: r.get(1)?,
                    requested_tier: r.get(2)?,
                    status: r.get(3)?,
                    estimated_cu: r.get(4)?,
                    bundle_bytes: r.get(5)?,
                    output_media_path: r.get(6)?,
                    certificate_hash: r.get(7)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    // ==================== Trajectory Step Reward Telemetry ====================

    #[allow(clippy::too_many_arguments)]
    pub fn record_trajectory_step_reward(
        &self,
        space_id: i64,
        task_id: &str,
        step_num: usize,
        model_used: &str,
        uncached_in: u64,
        cached_in: u64,
        out_tok: u64,
        phi_domain: f64,
        step_reward_rt: f64,
        escalation_action: &str,
    ) -> Result<(), String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "INSERT INTO trajectory_step_rewards (
                    space_id, task_id, step_num, model_used, uncached_input_tok, cached_input_tok,
                    output_tok, phi_domain, step_reward_rt, escalation_action
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    space_id,
                    task_id,
                    step_num as i64,
                    model_used,
                    uncached_in as i64,
                    cached_in as i64,
                    out_tok as i64,
                    phi_domain,
                    step_reward_rt,
                    escalation_action,
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_trajectory_rewards(&self, space_id: i64, limit: usize) -> Result<Vec<TrajectoryRewardRow>, String> {
        let guard = self.conn.lock().unwrap();
        let mut stmt = guard
            .prepare(
                "SELECT id, space_id, task_id, step_num, model_used, uncached_input_tok,
                        cached_input_tok, output_tok, phi_domain, step_reward_rt, escalation_action, created_at
                 FROM trajectory_step_rewards WHERE space_id = ?1 ORDER BY id DESC LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![space_id, limit as i64], |r| {
                Ok(TrajectoryRewardRow {
                    id: r.get(0)?,
                    space_id: r.get(1)?,
                    task_id: r.get(2)?,
                    step_num: r.get(3)?,
                    model_used: r.get(4)?,
                    uncached_input_tok: r.get(5)?,
                    cached_input_tok: r.get(6)?,
                    output_tok: r.get(7)?,
                    phi_domain: r.get(8)?,
                    step_reward_rt: r.get(9)?,
                    escalation_action: r.get(10)?,
                    created_at: r.get(11)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    // ==================== Durable WAL Run Journal & Power-Outage / Crash Recovery ====================

    /// Triggers a passive SQLite WAL checkpoint so recently committed run/subagent milestones are
    /// flushed into the primary database file without blocking concurrent readers or writers.
    pub fn checkpoint_wal_passive(&self) {
        if let Ok(guard) = self.conn.lock() {
            let _ = guard.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        }
    }

    pub fn upsert_run_journal(&self, rec: &AgentRunJournalRecord) -> Result<(), String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "INSERT INTO agent_run_journal (
                    run_id, space_id, conversation_id, cartridge_id, user_message_id,
                    assistant_message_id, user_prompt, provider_slug, model_used, regime_used,
                    status, phase, step_index, thinking_text, partial_text,
                    tool_calls_json, subagent_runs_json, timeline_segments_json,
                    last_error, retry_count, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, datetime('now'))
                 ON CONFLICT(run_id) DO UPDATE SET
                    assistant_message_id = COALESCE(excluded.assistant_message_id, agent_run_journal.assistant_message_id),
                    provider_slug = CASE WHEN excluded.provider_slug != '' THEN excluded.provider_slug ELSE agent_run_journal.provider_slug END,
                    model_used = CASE WHEN excluded.model_used != '' THEN excluded.model_used ELSE agent_run_journal.model_used END,
                    regime_used = CASE WHEN excluded.regime_used != '' THEN excluded.regime_used ELSE agent_run_journal.regime_used END,
                    status = excluded.status,
                    phase = excluded.phase,
                    step_index = excluded.step_index,
                    thinking_text = excluded.thinking_text,
                    partial_text = excluded.partial_text,
                    tool_calls_json = excluded.tool_calls_json,
                    subagent_runs_json = excluded.subagent_runs_json,
                    timeline_segments_json = excluded.timeline_segments_json,
                    last_error = excluded.last_error,
                    retry_count = excluded.retry_count,
                    updated_at = datetime('now')",
                params![
                    rec.run_id,
                    rec.space_id,
                    rec.conversation_id,
                    rec.cartridge_id,
                    rec.user_message_id,
                    rec.assistant_message_id,
                    rec.user_prompt,
                    rec.provider_slug,
                    rec.model_used,
                    rec.regime_used,
                    rec.status,
                    rec.phase,
                    rec.step_index,
                    rec.thinking_text,
                    rec.partial_text,
                    rec.tool_calls.to_string(),
                    rec.subagent_runs.to_string(),
                    rec.timeline_segments.to_string(),
                    rec.last_error,
                    rec.retry_count,
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_run_journal_checkpoint(
        &self,
        run_id: &str,
        status: &str,
        phase: &str,
        step_index: usize,
        thinking_text: &str,
        partial_text: &str,
        tool_calls: &Value,
        subagent_runs: &Value,
        timeline_segments: &Value,
        assistant_message_id: Option<i64>,
        last_error: Option<&str>,
    ) -> Result<(), String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "UPDATE agent_run_journal
                 SET status = ?2,
                     phase = ?3,
                     step_index = ?4,
                     thinking_text = ?5,
                     partial_text = ?6,
                     tool_calls_json = ?7,
                     subagent_runs_json = ?8,
                     timeline_segments_json = ?9,
                     assistant_message_id = COALESCE(?10, assistant_message_id),
                     last_error = ?11,
                     updated_at = datetime('now')
                 WHERE run_id = ?1",
                params![
                    run_id,
                    status,
                    phase,
                    step_index as i64,
                    thinking_text,
                    partial_text,
                    tool_calls.to_string(),
                    subagent_runs.to_string(),
                    timeline_segments.to_string(),
                    assistant_message_id,
                    last_error,
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_run_journal(&self, run_id: &str) -> Result<Option<AgentRunJournalRecord>, String> {
        let guard = self.conn.lock().unwrap();
        guard
            .query_row(
                "SELECT run_id, space_id, conversation_id, cartridge_id, user_message_id,
                        assistant_message_id, user_prompt, provider_slug, model_used, regime_used,
                        status, phase, step_index, thinking_text, partial_text,
                        tool_calls_json, subagent_runs_json, timeline_segments_json,
                        last_error, retry_count, started_at, updated_at
                 FROM agent_run_journal WHERE run_id = ?1",
                params![run_id],
                Self::map_run_journal_row,
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn latest_recoverable_run_for_conversation(
        &self,
        conversation_id: &str,
    ) -> Result<Option<AgentRunJournalRecord>, String> {
        let guard = self.conn.lock().unwrap();
        guard
            .query_row(
                "SELECT run_id, space_id, conversation_id, cartridge_id, user_message_id,
                        assistant_message_id, user_prompt, provider_slug, model_used, regime_used,
                        status, phase, step_index, thinking_text, partial_text,
                        tool_calls_json, subagent_runs_json, timeline_segments_json,
                        last_error, retry_count, started_at, updated_at
                 FROM agent_run_journal
                 WHERE conversation_id = ?1 AND status IN ('interrupted', 'failed')
                 ORDER BY updated_at DESC, rowid DESC LIMIT 1",
                params![conversation_id],
                Self::map_run_journal_row,
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    fn map_run_journal_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<AgentRunJournalRecord> {
        let tc_s: String = r.get(15)?;
        let sr_s: String = r.get(16)?;
        let tl_s: String = r.get(17)?;
        Ok(AgentRunJournalRecord {
            run_id: r.get(0)?,
            space_id: r.get(1)?,
            conversation_id: r.get(2)?,
            cartridge_id: r.get(3)?,
            user_message_id: r.get(4)?,
            assistant_message_id: r.get(5)?,
            user_prompt: r.get(6)?,
            provider_slug: r.get(7)?,
            model_used: r.get(8)?,
            regime_used: r.get(9)?,
            status: r.get(10)?,
            phase: r.get(11)?,
            step_index: r.get(12)?,
            thinking_text: r.get(13)?,
            partial_text: r.get(14)?,
            tool_calls: serde_json::from_str(&tc_s).unwrap_or_else(|_| json!([])),
            subagent_runs: serde_json::from_str(&sr_s).unwrap_or_else(|_| json!([])),
            timeline_segments: serde_json::from_str(&tl_s).unwrap_or_else(|_| json!([])),
            last_error: r.get(18)?,
            retry_count: r.get(19)?,
            started_at: r.get(20)?,
            updated_at: r.get(21)?,
        })
    }

    pub fn get_studio_message(&self, message_id: i64) -> Result<Option<StudioMessageRecord>, String> {
        let guard = self.conn.lock().unwrap();
        guard
            .query_row(
                "SELECT id, conversation_id, space_id, role, agent_name, model_used, regime_used,
                        thinking_text, content_text, tool_calls_json, subagent_runs_json,
                        verifier_report_json, pending_approvals_json, step_reward, token_usage_json,
                        is_compacted, created_at, timeline_segments_json
                 FROM studio_messages WHERE id = ?1",
                params![message_id],
                |r| {
                    let tc_s: String = r.get(9)?;
                    let sr_s: String = r.get(10)?;
                    let vr_s: Option<String> = r.get(11)?;
                    let pa_s: String = r.get(12)?;
                    let tu_s: String = r.get(14)?;
                    let tl_s: String =
                        r.get::<_, Option<String>>(17)?.unwrap_or_else(|| "[]".into());
                    Ok(StudioMessageRecord {
                        id: r.get(0)?,
                        conversation_id: r.get(1)?,
                        space_id: r.get(2)?,
                        role: r.get(3)?,
                        agent_name: r.get(4)?,
                        model_used: r.get(5)?,
                        regime_used: r.get(6)?,
                        thinking_text: r.get(7)?,
                        content_text: r.get(8)?,
                        tool_calls: serde_json::from_str(&tc_s).unwrap_or_else(|_| json!([])),
                        subagent_runs: serde_json::from_str(&sr_s).unwrap_or_else(|_| json!([])),
                        verifier_report: vr_s.and_then(|s| serde_json::from_str(&s).ok()),
                        pending_approvals: serde_json::from_str(&pa_s).unwrap_or_else(|_| json!([])),
                        step_reward: r.get(13)?,
                        token_usage: serde_json::from_str(&tu_s).unwrap_or_else(|_| json!({})),
                        timeline_segments: serde_json::from_str(&tl_s).unwrap_or_else(|_| json!([])),
                        is_compacted: r.get::<_, i64>(15)? != 0,
                        created_at: r.get(16)?,
                    })
                },
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn list_bunny_tasks_for_conversation(
        &self,
        space_id: i64,
        conversation_id: &str,
    ) -> Result<Vec<BunnyTaskRecord>, String> {
        let all = self.list_bunny_tasks(space_id, 40)?;
        Ok(all
            .into_iter()
            .filter(|t| t.conversation_id.as_deref() == Some(conversation_id))
            .collect())
    }

    /// Synthesizes chronological `timeline_segments` from `thinking_text` + `tool_calls` whenever
    /// an interrupted/recovered turn had missing or wiped timeline segments.
    pub fn synthesize_timeline_from_checkpoint(
        thinking_text: &str,
        tool_calls: &Value,
        existing_segments: &Value,
    ) -> Value {
        let tc_arr = tool_calls.as_array().cloned().unwrap_or_default();
        let mut segs = existing_segments.as_array().cloned().unwrap_or_default();

        // Seal any unfinished thinking segment & mark any lingering running tool in existing segments as interrupted
        for seg in &mut segs {
            if let Some(obj) = seg.as_object_mut() {
                match obj.get("kind").and_then(Value::as_str) {
                    Some("thinking") => {
                        obj.insert("finished".into(), Value::Bool(true));
                    }
                    Some("tool") => {
                        if obj.get("status").and_then(Value::as_str) == Some("running") {
                            obj.insert("status".into(), Value::String("failed".into()));
                            obj.entry("digest")
                                .or_insert_with(|| Value::String("⚡ 异常中断于此步骤".into()));
                        }
                    }
                    _ => {}
                }
            }
        }

        let existing_tool_count = segs
            .iter()
            .filter(|s| s.get("kind").and_then(Value::as_str) == Some("tool"))
            .count();

        let has_thinking_seg = segs
            .iter()
            .any(|s| s.get("kind").and_then(Value::as_str) == Some("thinking"));

        if !has_thinking_seg && !thinking_text.trim().is_empty() {
            let insert_idx = usize::from(
                segs.first()
                    .and_then(|s| s.get("kind"))
                    .and_then(Value::as_str)
                    == Some("plan"),
            );
            segs.insert(
                insert_idx,
                json!({
                    "kind": "thinking",
                    "segment_id": "think_0",
                    "step_index": 0,
                    "text": thinking_text,
                    "finished": true,
                }),
            );
        }

        if existing_tool_count < tc_arr.len() {
            for (idx, tc) in tc_arr.iter().enumerate() {
                let id = tc
                    .get("id")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| format!("tc_rec_{idx}"));
                let already = segs.iter().any(|s| {
                    s.get("kind").and_then(Value::as_str) == Some("tool")
                        && s.get("id").and_then(Value::as_str) == Some(id.as_str())
                });
                if already {
                    continue;
                }
                let raw_status = tc
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("completed");
                let final_status = if raw_status == "running" {
                    "failed"
                } else {
                    raw_status
                };
                segs.push(json!({
                    "kind": "tool",
                    "id": id,
                    "name": tc.get("name").and_then(Value::as_str).unwrap_or("tool"),
                    "arguments": tc.get("arguments").cloned().unwrap_or_else(|| json!({})),
                    "status": final_status,
                    "digest": if raw_status == "running" {
                        Some("⚡ 意外断电/重启时正在执行")
                    } else {
                        None
                    },
                    "output_preview": tc.get("output_preview").and_then(Value::as_str),
                }));
            }
        }

        Value::Array(segs)
    }

    /// Boot-time crash / power-outage WAL recovery sweep:
    /// 1. Transitions orphaned `running` `bunny_tasks` to `interrupted` while preserving their partial/full reports.
    /// 2. Materializes any orphaned `running` `agent_run_journal` rows into durable assistant messages in
    ///    `studio_messages` with `recoverable = true` so sudden power loss NEVER leaves a conversation blank.
    /// 3. Retroactively heals any pre-existing empty-text assistant turns that completed tools (such as a
    ///    watchdog-interrupted parallel subagent turn) so their full tool cards and 1-Click Resume button appear!
    pub fn recover_orphaned_runs_on_startup(&self) -> Result<usize, String> {
        let mut recovered_count = 0usize;

        // 1. Mark orphaned in-flight subagent tasks as `interrupted` without clobbering existing reports
        {
            let guard = self.conn.lock().unwrap();
            let _ = guard.execute(
                "UPDATE bunny_tasks
                 SET status = 'interrupted',
                     report_excerpt = CASE
                         WHEN report_excerpt IS NULL OR trim(report_excerpt) = ''
                             THEN '⚡ 检测到意外断电或服务重启中断（已保留阶段检查点）'
                         ELSE report_excerpt
                     END,
                     updated_at = datetime('now')
                 WHERE status IN ('running', 'verifying')",
                [],
            );
        }

        // 2. Materialize orphaned `running` rows in `agent_run_journal`
        let orphaned_runs: Vec<AgentRunJournalRecord> = {
            let guard = self.conn.lock().unwrap();
            let mut stmt = guard
                .prepare(
                    "SELECT run_id, space_id, conversation_id, cartridge_id, user_message_id,
                            assistant_message_id, user_prompt, provider_slug, model_used, regime_used,
                            status, phase, step_index, thinking_text, partial_text,
                            tool_calls_json, subagent_runs_json, timeline_segments_json,
                            last_error, retry_count, started_at, updated_at
                     FROM agent_run_journal WHERE status = 'running' ORDER BY rowid ASC",
                )
                .map_err(|e| e.to_string())?;
            let list: Vec<AgentRunJournalRecord> = stmt
                .query_map([], Self::map_run_journal_row)
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            list
        };

        for mut run in orphaned_runs {
            if let Some(arr) = run.tool_calls.as_array_mut() {
                for tc in arr.iter_mut() {
                    if tc.get("status").and_then(Value::as_str) == Some("running") {
                        tc["status"] = json!("failed");
                    }
                }
            }
            let completed_tools = run
                .tool_calls
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter(|t| t.get("status").and_then(Value::as_str) == Some("completed"))
                        .count()
                })
                .unwrap_or(0);
            let healed_timeline = Self::synthesize_timeline_from_checkpoint(
                &run.thinking_text,
                &run.tool_calls,
                &run.timeline_segments,
            );
            let recovery_notice = if run.partial_text.trim().is_empty() {
                format!(
                    "> ⚡ **检测到意外断电或服务异常重启（已从 SQLite WAL 检查点自动恢复）**\n>\n> 已安全找回本轮推理上下文与 **{completed_tools}** 项已完成工具/子智能体记录。点击下方 **「从断点继续执行」** 即可直接衔接已完成成果继续执行，无需从头重跑。"
                )
            } else {
                format!(
                    "{}\n\n---\n> ⚡ **检测到意外断电或服务异常重启（已从 SQLite WAL 检查点自动恢复，保留 {completed_tools} 项已完成步骤）** — 点击下方 **「从断点继续执行」** 即可继续完成剩余步骤。",
                    run.partial_text.trim_end()
                )
            };

            let usage_meta = json!({
                "recoverable": true,
                "recoverable_run_id": run.run_id,
                "recovery_kind": "power_or_crash",
                "salvaged_tools": completed_tools,
                "steps": run.step_index,
            });

            let msg_id = if let Some(existing_mid) = run.assistant_message_id {
                let guard = self.conn.lock().unwrap();
                let _ = guard.execute(
                    "UPDATE studio_messages
                     SET regime_used = 'InterruptedCheckpoint',
                         thinking_text = ?2,
                         content_text = ?3,
                         tool_calls_json = ?4,
                         subagent_runs_json = ?5,
                         token_usage_json = ?6,
                         timeline_segments_json = ?7
                     WHERE id = ?1",
                    params![
                        existing_mid,
                        run.thinking_text,
                        recovery_notice,
                        run.tool_calls.to_string(),
                        run.subagent_runs.to_string(),
                        usage_meta.to_string(),
                        healed_timeline.to_string(),
                    ],
                );
                existing_mid
            } else {
                self.append_studio_message_with_timeline(
                    &run.conversation_id,
                    run.space_id,
                    "assistant",
                    "DirectorBunny",
                    if run.model_used.is_empty() {
                        "recovered-checkpoint"
                    } else {
                        &run.model_used
                    },
                    "InterruptedCheckpoint",
                    &run.thinking_text,
                    &recovery_notice,
                    &run.tool_calls,
                    &run.subagent_runs,
                    None,
                    &json!([]),
                    0.0,
                    &usage_meta,
                    &healed_timeline,
                )?
            };

            self.update_run_journal_checkpoint(
                &run.run_id,
                "interrupted",
                "interrupted",
                run.step_index.max(0) as usize,
                &run.thinking_text,
                &recovery_notice,
                &run.tool_calls,
                &run.subagent_runs,
                &healed_timeline,
                Some(msg_id),
                Some("Power outage or unclean process exit recovered from SQLite WAL"),
            )?;
            recovered_count += 1;
        }

        // 3. Retroactively heal any pre-existing empty-content assistant messages that finished tools
        //    (e.g., watchdog-interrupted parallel subagent turns where `content_text` was saved as `""`!)
        let broken_msgs: Vec<(i64, i64, String, String, String, String, String)> = {
            let guard = self.conn.lock().unwrap();
            let mut stmt = guard
                .prepare(
                    "SELECT id, space_id, conversation_id, thinking_text, tool_calls_json,
                            timeline_segments_json, token_usage_json
                     FROM studio_messages
                     WHERE role = 'assistant'
                       AND trim(content_text) = ''
                       AND pending_approvals_json = '[]'
                       AND (length(trim(thinking_text)) > 0 OR tool_calls_json != '[]')",
                )
                .map_err(|e| e.to_string())?;
            let list: Vec<(i64, i64, String, String, String, String, String)> = stmt
                .query_map([], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get::<_, Option<String>>(5)?.unwrap_or_else(|| "[]".into()),
                        r.get(6)?,
                    ))
                })
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            list
        };

        for (mid, _sid, _cid, think_s, tc_s, tl_s, tu_s) in broken_msgs {
            let tcs: Value = serde_json::from_str(&tc_s).unwrap_or_else(|_| json!([]));
            let tls: Value = serde_json::from_str(&tl_s).unwrap_or_else(|_| json!([]));
            let mut tu: Value = serde_json::from_str(&tu_s).unwrap_or_else(|_| json!({}));
            let healed_tl = Self::synthesize_timeline_from_checkpoint(&think_s, &tcs, &tls);
            let done_cnt = tcs.as_array().map(Vec::len).unwrap_or(0);
            let healed_notice = format!(
                "> ⚡ **检测到上一轮长耗时子任务在汇总前中断（已自动恢复全部 {done_cnt} 项工具与子智能体检查点）**\n>\n> 上方步骤卡片中的并行子智能体与技能调研均已执行完毕。点击下方 **「从断点继续执行」** 即可直接衔接已完成成果完成最终组装与渲染。"
            );
            if let Some(obj) = tu.as_object_mut() {
                obj.insert("recoverable".into(), Value::Bool(true));
                obj.insert("recoverable_message_id".into(), json!(mid));
                obj.insert("recovery_kind".into(), json!("interrupted_checkpoint"));
                obj.insert("salvaged_tools".into(), json!(done_cnt));
            }
            let guard = self.conn.lock().unwrap();
            let _ = guard.execute(
                "UPDATE studio_messages
                 SET regime_used = CASE WHEN regime_used = '' THEN 'InterruptedCheckpoint' ELSE regime_used END,
                     content_text = ?2,
                     timeline_segments_json = ?3,
                     token_usage_json = ?4
                 WHERE id = ?1",
                params![
                    mid,
                    healed_notice,
                    healed_tl.to_string(),
                    tu.to_string(),
                ],
            );
            recovered_count += 1;
        }

        if recovered_count > 0 {
            self.checkpoint_wal_passive();
        }
        Ok(recovered_count)
    }

    // =========================================================================
    // 3D Printer Encrypted Vault (`printer_connections` — Bambu Lab P2S / LAN)
    // =========================================================================

    pub fn upsert_printer_connection(
        &self,
        input: &UpsertPrinterConnectionInput,
    ) -> Result<PrinterConnectionSummary, String> {
        let host = input.host_ip.trim();
        let serial = input.serial_number.trim();
        if host.is_empty() {
            return Err("打印机局域网 IP 不能为空".into());
        }
        if serial.is_empty() {
            return Err("打印机序列号 (Serial Number，如 01P... / 03W...) 不能为空".into());
        }

        let id = input
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format!("printer_{}", &Uuid::new_v4().simple().to_string()[..8]));

        let (def_x, def_y, def_z) = match input.model_code.trim().to_ascii_uppercase().as_str() {
            "A1_MINI" | "A1MINI" => (180.0, 180.0, 180.0),
            "H2D" => (350.0, 320.0, 325.0),
            _ => (256.0, 256.0, 256.0), // Bambu Lab P2S / P1S / X1C / A1 standard 256x256x256 mm
        };

        let guard = self.conn.lock().unwrap();
        let existing_blob: Option<Vec<u8>> = guard
            .query_row(
                "SELECT encrypted_access_code FROM printer_connections WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("Failed checking existing printer: {e}"))?;

        let encrypted_code = match input
            .access_code
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw_code) => self.cipher.encrypt(raw_code)?,
            None => existing_blob.ok_or_else(|| {
                "首次添加拓竹打印机必须填入局域网访问码 (8 位 Access Code)".to_string()
            })?,
        };

        let is_def = input.is_default.unwrap_or(true);
        if is_def {
            let _ = guard.execute("UPDATE printer_connections SET is_default = 0", []);
        }

        let brand = input
            .brand
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Bambu Lab");
        let name = if input.name.trim().is_empty() {
            format!("{brand} {} ({host})", input.model_code.trim())
        } else {
            input.name.trim().to_string()
        };
        let mqtt_port = input.mqtt_port.unwrap_or(8883);
        let ftps_port = input.ftps_port.unwrap_or(990);
        let bx = input.build_x_mm.unwrap_or(def_x).clamp(80.0, 1000.0);
        let by = input.build_y_mm.unwrap_or(def_y).clamp(80.0, 1000.0);
        let bz = input.build_z_mm.unwrap_or(def_z).clamp(80.0, 1000.0);
        let nozzle = input.nozzle_mm.unwrap_or(0.4).clamp(0.1, 1.6);
        let bed = input
            .bed_type
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Textured PEI Plate");
        let has_ams = input.has_ams.unwrap_or(true);
        let cli_path = input
            .slicer_cli_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        guard
            .execute(
                "INSERT INTO printer_connections (
                    id, name, brand, model_code, host_ip, serial_number, encrypted_access_code,
                    mqtt_port, ftps_port, build_x_mm, build_y_mm, build_z_mm, nozzle_mm,
                    bed_type, has_ams, slicer_cli_path, is_default, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, datetime('now'))
                ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    brand = excluded.brand,
                    model_code = excluded.model_code,
                    host_ip = excluded.host_ip,
                    serial_number = excluded.serial_number,
                    encrypted_access_code = excluded.encrypted_access_code,
                    mqtt_port = excluded.mqtt_port,
                    ftps_port = excluded.ftps_port,
                    build_x_mm = excluded.build_x_mm,
                    build_y_mm = excluded.build_y_mm,
                    build_z_mm = excluded.build_z_mm,
                    nozzle_mm = excluded.nozzle_mm,
                    bed_type = excluded.bed_type,
                    has_ams = excluded.has_ams,
                    slicer_cli_path = excluded.slicer_cli_path,
                    is_default = excluded.is_default,
                    updated_at = datetime('now')",
                params![
                    id,
                    name,
                    brand,
                    input.model_code.trim().to_ascii_uppercase(),
                    host,
                    serial,
                    encrypted_code,
                    i64::from(mqtt_port),
                    i64::from(ftps_port),
                    bx,
                    by,
                    bz,
                    nozzle,
                    bed,
                    i64::from(has_ams),
                    cli_path,
                    i64::from(is_def),
                ],
            )
            .map_err(|e| format!("Failed saving printer connection: {e}"))?;
        drop(guard);

        self.decrypt_printer_connection(Some(&id))?
            .map(|d| d.summary)
            .ok_or_else(|| "Failed reading back saved printer connection".into())
    }

    pub fn list_printer_connections(&self) -> Result<Vec<PrinterConnectionSummary>, String> {
        let guard = self.conn.lock().unwrap();
        let mut stmt = guard
            .prepare(
                "SELECT id, name, brand, model_code, host_ip, serial_number, encrypted_access_code,
                        mqtt_port, ftps_port, build_x_mm, build_y_mm, build_z_mm, nozzle_mm,
                        bed_type, has_ams, slicer_cli_path, is_default, updated_at
                 FROM printer_connections
                 ORDER BY is_default DESC, updated_at DESC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                let enc: Vec<u8> = r.get(6)?;
                let masked = self
                    .cipher
                    .decrypt(&enc)
                    .map(|s| mask_secret(&s))
                    .unwrap_or_else(|_| "••••••••".into());
                Ok(PrinterConnectionSummary {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    brand: r.get(2)?,
                    model_code: r.get(3)?,
                    host_ip: r.get(4)?,
                    serial_number: r.get(5)?,
                    access_code_masked: masked,
                    mqtt_port: r.get::<_, i64>(7)?.clamp(1, 65535) as u16,
                    ftps_port: r.get::<_, i64>(8)?.clamp(1, 65535) as u16,
                    build_x_mm: r.get(9)?,
                    build_y_mm: r.get(10)?,
                    build_z_mm: r.get(11)?,
                    nozzle_mm: r.get(12)?,
                    bed_type: r.get(13)?,
                    has_ams: r.get::<_, i64>(14)? != 0,
                    slicer_cli_path: r.get(15)?,
                    is_default: r.get::<_, i64>(16)? != 0,
                    updated_at: r.get(17)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows.flatten() {
            out.push(item);
        }
        Ok(out)
    }

    pub fn decrypt_printer_connection(
        &self,
        printer_id: Option<&str>,
    ) -> Result<Option<DecryptedPrinterConnection>, String> {
        let guard = self.conn.lock().unwrap();
        let sql = if printer_id.map(str::trim).is_some_and(|s| !s.is_empty()) {
            "SELECT id, name, brand, model_code, host_ip, serial_number, encrypted_access_code,
                    mqtt_port, ftps_port, build_x_mm, build_y_mm, build_z_mm, nozzle_mm,
                    bed_type, has_ams, slicer_cli_path, is_default, updated_at
             FROM printer_connections WHERE id = ?1 LIMIT 1"
        } else {
            "SELECT id, name, brand, model_code, host_ip, serial_number, encrypted_access_code,
                    mqtt_port, ftps_port, build_x_mm, build_y_mm, build_z_mm, nozzle_mm,
                    bed_type, has_ams, slicer_cli_path, is_default, updated_at
             FROM printer_connections ORDER BY is_default DESC, updated_at DESC LIMIT 1"
        };

        let mapper = |r: &rusqlite::Row<'_>| -> rusqlite::Result<(PrinterConnectionSummary, Vec<u8>)> {
            let enc: Vec<u8> = r.get(6)?;
            Ok((
                PrinterConnectionSummary {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    brand: r.get(2)?,
                    model_code: r.get(3)?,
                    host_ip: r.get(4)?,
                    serial_number: r.get(5)?,
                    access_code_masked: String::new(),
                    mqtt_port: r.get::<_, i64>(7)?.clamp(1, 65535) as u16,
                    ftps_port: r.get::<_, i64>(8)?.clamp(1, 65535) as u16,
                    build_x_mm: r.get(9)?,
                    build_y_mm: r.get(10)?,
                    build_z_mm: r.get(11)?,
                    nozzle_mm: r.get(12)?,
                    bed_type: r.get(13)?,
                    has_ams: r.get::<_, i64>(14)? != 0,
                    slicer_cli_path: r.get(15)?,
                    is_default: r.get::<_, i64>(16)? != 0,
                    updated_at: r.get(17)?,
                },
                enc,
            ))
        };

        let found = if let Some(pid) = printer_id.map(str::trim).filter(|s| !s.is_empty()) {
            guard.query_row(sql, params![pid], mapper).optional()
        } else {
            guard.query_row(sql, [], mapper).optional()
        }
        .map_err(|e| format!("Printer lookup failed: {e}"))?;

        let Some((mut summary, enc)) = found else {
            return Ok(None);
        };
        let raw_code = self.cipher.decrypt(&enc)?;
        summary.access_code_masked = mask_secret(&raw_code);
        Ok(Some(DecryptedPrinterConnection {
            summary,
            access_code: raw_code,
        }))
    }

    pub fn delete_printer_connection(&self, printer_id: &str) -> Result<bool, String> {
        let guard = self.conn.lock().unwrap();
        let rows = guard
            .execute(
                "DELETE FROM printer_connections WHERE id = ?1",
                params![printer_id.trim()],
            )
            .map_err(|e| format!("Failed deleting printer connection: {e}"))?;
        Ok(rows > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_power_outage_wal_journal_crash_sweep_and_retroactive_empty_turn_heal() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "omnirattle_wal_recovery_test_{}",
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let db_path = tmp_dir.join("power_loss_test.sqlite3");

        // Phase 1: Simulate an active 3D Robotic Arm run with 2 subagents + mid-turn power loss!
        let conv_id: String;
        {
            let store = StudioStore::open(&db_path, "test_master_secret_123").unwrap();
            let conv = store.ensure_default_conversation(1).unwrap();
            conv_id = conv.id.clone();

            let user_mid = store
                .append_studio_message(
                    &conv_id,
                    1,
                    "user",
                    "User",
                    "",
                    "",
                    "",
                    "设计一套 DIY 5轴电路焊接机械臂与防静电焊接工作台",
                    &json!([]),
                    &json!([]),
                    None,
                    &json!([]),
                    0.0,
                    &json!({}),
                )
                .unwrap();

            // Subagent A completed and persisted full `.pipe` source code; Subagent B was still running when power failed!
            let full_arm_pipe = "render(frames=1, size=(640,640), spp=32)\narm_base = cyl(0.06, 0.03) | mat(\"aluminum\")\n";
            store
                .upsert_bunny_task(&BunnyTaskRecord {
                    id: "sub_arm_a".into(),
                    space_id: 1,
                    conversation_id: Some(conv_id.clone()),
                    parent_run_id: Some("run_powerloss_01".into()),
                    role: "sculptor".into(),
                    subtask_kind: "构建5轴焊接机械臂主体".into(),
                    status: "completed".into(),
                    model_bound: "gemini-4-carbon-high".into(),
                    raw_goal: "Build 5-DOF arm".into(),
                    stall_stage: 0,
                    verifier_score: Some(0.96),
                    certificate_hash: None,
                    report_excerpt: Some("Verified 5-DOF arm".into()),
                    full_report_text: full_arm_pipe.repeat(30), // > 2KB untruncated report!
                    tool_steps: json!([{ "tool": "subagent_run_js_ptc", "status": "completed", "summary": "WT=ok" }]),
                    updated_at: "now".into(),
                })
                .unwrap();

            store
                .upsert_bunny_task(&BunnyTaskRecord {
                    id: "sub_bench_b".into(),
                    space_id: 1,
                    conversation_id: Some(conv_id.clone()),
                    parent_run_id: Some("run_powerloss_01".into()),
                    role: "sculptor".into(),
                    subtask_kind: "构建防静电工作台与夹具".into(),
                    status: "running".into(),
                    model_bound: "gemini-4-carbon-high".into(),
                    raw_goal: "Build ESD workbench".into(),
                    stall_stage: 0,
                    verifier_score: None,
                    certificate_hash: None,
                    report_excerpt: Some("第 3 步：执行 `subagent_run_js_ptc`…".into()),
                    full_report_text: String::new(),
                    tool_steps: json!([{ "tool": "subagent_read_spec", "status": "completed", "summary": "core" }]),
                    updated_at: "now".into(),
                })
                .unwrap();

            // Write mid-turn WAL journal checkpoint right before simulated sudden power outage
            store
                .upsert_run_journal(&AgentRunJournalRecord {
                    run_id: "run_powerloss_01".into(),
                    space_id: 1,
                    conversation_id: conv_id.clone(),
                    cartridge_id: "3d-studio".into(),
                    user_message_id: Some(user_mid),
                    assistant_message_id: None,
                    user_prompt: "设计一套 DIY 5轴电路焊接机械臂与防静电焊接工作台".into(),
                    provider_slug: "antigravity-oauth".into(),
                    model_used: "gemini-4-carbon-high".into(),
                    regime_used: "Swarm".into(),
                    status: "running".into(),
                    phase: "executing_tools".into(),
                    step_index: 3,
                    thinking_text: "先加载机械建模规范，再并行启动两个 Sculptor 子智能体。".into(),
                    partial_text: String::new(),
                    tool_calls: json!([
                        { "id": "tc_1", "name": "load_skill", "arguments": {"name":"mechanical-cad-printing"}, "status": "completed", "output_preview": "ok" },
                        { "id": "tc_2", "name": "spawn_parallel_subagents", "arguments": {"tasks":[{"title":"A"},{"title":"B"}]}, "status": "running" }
                    ]),
                    subagent_runs: json!([]),
                    timeline_segments: json!([]),
                    last_error: None,
                    retry_count: 0,
                    started_at: "now".into(),
                    updated_at: "now".into(),
                })
                .unwrap();

            // Also insert a pre-existing blank-text watchdog-interrupted turn (exact replica of Space #22 Msg #61!)
            let conv2 = store.create_conversation(1, "历史机械臂会话").unwrap();
            store
                .append_studio_message_with_timeline(
                    &conv2.id,
                    1,
                    "assistant",
                    "DirectorBunny",
                    "gemini-4-carbon-high",
                    "Swarm",
                    "完成了并行子任务规划。",
                    "", // Empty content_text!
                    &json!([
                        { "id": "c_old_1", "name": "load_skill", "arguments": {}, "status": "completed", "output_preview": "ok" },
                        { "id": "c_old_2", "name": "spawn_parallel_subagents", "arguments": {}, "status": "completed", "output_preview": "{\"ok\":true}" }
                    ]),
                    &json!([]),
                    None,
                    &json!([]),
                    0.0,
                    &json!({ "steps": 3 }),
                    &json!([{ "kind": "thinking", "segment_id": "think_0", "step_index": 0, "text": "完成了并行子任务规划。", "finished": true }]),
                )
                .unwrap();
            store.checkpoint_wal_passive();
        } // <-- Simulated sudden power cut (`StudioStore` dropped while `run_powerloss_01` & `sub_bench_b` are still `running`!)

        // Phase 2: Reboot `StudioStore::open` on the same database and verify full automatic WAL recovery!
        let rebooted = StudioStore::open(&db_path, "test_master_secret_123").unwrap();

        let rec_journal = rebooted
            .get_run_journal("run_powerloss_01")
            .unwrap()
            .expect("journal row preserved");
        assert_eq!(rec_journal.status, "interrupted");
        assert!(rec_journal.assistant_message_id.is_some());

        // Verify completed Subagent A's full >2KB `.pipe` report survived 100% untruncated, and Subagent B moved to `interrupted`!
        let tasks = rebooted
            .list_bunny_tasks_for_conversation(1, &conv_id)
            .unwrap();
        let task_a = tasks.iter().find(|t| t.id == "sub_arm_a").unwrap();
        let task_b = tasks.iter().find(|t| t.id == "sub_bench_b").unwrap();
        assert_eq!(task_a.status, "completed");
        assert!(task_a.full_report_text.len() > 1500);
        assert_eq!(task_b.status, "interrupted");

        // Verify materialized assistant recovery message in `conv_id`
        let msgs = rebooted.list_studio_messages(&conv_id, false).unwrap();
        assert_eq!(msgs.len(), 2, "user message + materialized WAL recovery assistant message");
        let assistant_msg = &msgs[1];
        assert_eq!(assistant_msg.regime_used, "InterruptedCheckpoint");
        assert!(assistant_msg.content_text.contains("从断点继续执行"));
        assert_eq!(assistant_msg.token_usage["recoverable"], json!(true));
        assert_eq!(
            assistant_msg.token_usage["recoverable_run_id"],
            json!("run_powerloss_01")
        );
        // Timeline segments must include 1 thinking + 2 tool cards (`tc_1` completed, `tc_2` failed due to power loss)
        let segs = assistant_msg.timeline_segments.as_array().unwrap();
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[1]["status"], json!("completed"));
        assert_eq!(segs[2]["status"], json!("failed"));

        // Verify retroactive healing of `conv2`'s empty-content watchdog turn!
        let all_convs = rebooted.list_conversations(1).unwrap();
        let conv2_rec = all_convs
            .iter()
            .find(|c| c.title == "历史机械臂会话")
            .unwrap();
        let conv2_msgs = rebooted.list_studio_messages(&conv2_rec.id, false).unwrap();
        assert!(!conv2_msgs[0].content_text.trim().is_empty());
        assert_eq!(conv2_msgs[0].token_usage["recoverable"], json!(true));
        assert_eq!(
            conv2_msgs[0].timeline_segments.as_array().unwrap().len(),
            3,
            "1 thinking + 2 backfilled tool cards!"
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
