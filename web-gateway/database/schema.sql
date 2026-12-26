-- OmniRattle v3.0 Production Persistent Database Schema
-- Multi-Workspace, Multi-Conversation, Compaction Archive, K<=20 Task DAG, Mini-Apps & Encrypted Vault

CREATE TABLE IF NOT EXISTS bunny_spaces (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL DEFAULT 1,
    slug TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    cartridge_id TEXT NOT NULL DEFAULT '3d-studio',
    topo_epoch INTEGER NOT NULL DEFAULT 1,
    track_epoch INTEGER NOT NULL DEFAULT 1,
    mat_epoch INTEGER NOT NULL DEFAULT 1,
    compaction_window_id INTEGER NOT NULL DEFAULT 1,
    frozen_prefix_hash TEXT NOT NULL DEFAULT '',
    primary_script TEXT NOT NULL DEFAULT '',
    track_keyframes_json TEXT NOT NULL DEFAULT '[]',
    human_anchors_json TEXT NOT NULL DEFAULT '[]',
    last_potential REAL NOT NULL DEFAULT 0.0,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS space_revisions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id INTEGER NOT NULL REFERENCES bunny_spaces(id) ON DELETE CASCADE,
    topo_epoch INTEGER NOT NULL DEFAULT 1,
    actor TEXT NOT NULL DEFAULT 'user',
    summary TEXT NOT NULL DEFAULT '',
    script TEXT NOT NULL,
    potential_score REAL NOT NULL DEFAULT 0.0,
    watertight_ok INTEGER NOT NULL DEFAULT 1,
    compact_observation TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS studio_conversations (
    id TEXT PRIMARY KEY,
    space_id INTEGER NOT NULL REFERENCES bunny_spaces(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    compaction_count INTEGER NOT NULL DEFAULT 0,
    total_input_tokens INTEGER NOT NULL DEFAULT 0,
    total_cached_tokens INTEGER NOT NULL DEFAULT 0,
    total_output_tokens INTEGER NOT NULL DEFAULT 0,
    paused_state_json TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS studio_messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    conversation_id TEXT NOT NULL REFERENCES studio_conversations(id) ON DELETE CASCADE,
    space_id INTEGER NOT NULL REFERENCES bunny_spaces(id) ON DELETE CASCADE,
    role TEXT NOT NULL,
    agent_name TEXT NOT NULL DEFAULT 'DirectorBunny',
    model_used TEXT NOT NULL DEFAULT '',
    regime_used TEXT NOT NULL DEFAULT '',
    thinking_text TEXT NOT NULL DEFAULT '',
    content_text TEXT NOT NULL DEFAULT '',
    tool_calls_json TEXT NOT NULL DEFAULT '[]',
    subagent_runs_json TEXT NOT NULL DEFAULT '[]',
    verifier_report_json TEXT,
    pending_approvals_json TEXT NOT NULL DEFAULT '[]',
    step_reward REAL NOT NULL DEFAULT 0.0,
    token_usage_json TEXT NOT NULL DEFAULT '{}',
    is_compacted INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS archived_transcript_segments (
    segment_id TEXT PRIMARY KEY,
    space_id INTEGER NOT NULL REFERENCES bunny_spaces(id) ON DELETE CASCADE,
    conversation_id TEXT NOT NULL REFERENCES studio_conversations(id) ON DELETE CASCADE,
    turn_range TEXT NOT NULL,
    summary_markdown TEXT NOT NULL,
    raw_transcript_json TEXT NOT NULL,
    keywords TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS bunny_constraint_ledger (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id INTEGER NOT NULL REFERENCES bunny_spaces(id) ON DELETE CASCADE,
    category TEXT NOT NULL,
    verbatim_rule TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'active',
    superseded_by_id INTEGER REFERENCES bunny_constraint_ledger(id),
    expiry_condition TEXT,
    closing_reason TEXT,
    estimated_tokens INTEGER NOT NULL DEFAULT 16,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS bunny_tasks (
    id TEXT PRIMARY KEY,
    space_id INTEGER NOT NULL REFERENCES bunny_spaces(id) ON DELETE CASCADE,
    conversation_id TEXT,
    role TEXT NOT NULL,
    subtask_kind TEXT NOT NULL DEFAULT 'modeling',
    status TEXT NOT NULL DEFAULT 'queued',
    model_bound TEXT NOT NULL,
    raw_goal TEXT NOT NULL,
    acceptance_criteria_json TEXT NOT NULL DEFAULT '[]',
    locked_spec_blake3 TEXT NOT NULL DEFAULT '',
    stall_stage INTEGER NOT NULL DEFAULT 0,
    verifier_score REAL,
    certificate_hash TEXT,
    report_excerpt TEXT,
    full_report_text TEXT NOT NULL DEFAULT '',
    tool_steps_json TEXT NOT NULL DEFAULT '[]',
    parent_run_id TEXT,
    delivery_seq INTEGER NOT NULL DEFAULT 0,
    delivered_watermark INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS mini_apps (
    slug TEXT PRIMARY KEY,
    cartridge_id TEXT NOT NULL DEFAULT '3d-studio',
    title TEXT NOT NULL,
    description TEXT NOT NULL,
    param_schema_json TEXT NOT NULL,
    default_params_json TEXT NOT NULL,
    template_script TEXT NOT NULL,
    holding_tokens_hc INTEGER NOT NULL DEFAULT 14,
    break_even_rc INTEGER NOT NULL DEFAULT 1,
    reuse_count INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS ai_provider_credentials (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    provider_slug TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL,
    auth_kind TEXT NOT NULL,
    base_url TEXT NOT NULL,
    encrypted_access_secret BLOB NOT NULL,
    encrypted_refresh_token BLOB,
    account_id TEXT,
    oauth_code_verifier TEXT,
    oauth_state TEXT,
    token_expires_at INTEGER,
    default_model TEXT NOT NULL,
    extra_options_json TEXT NOT NULL DEFAULT '{}',
    discovered_models_json TEXT NOT NULL DEFAULT '[]',
    is_connected INTEGER NOT NULL DEFAULT 1,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS routing_and_incentive_policies (
    space_id INTEGER PRIMARY KEY REFERENCES bunny_spaces(id) ON DELETE CASCADE,
    regime_mode TEXT NOT NULL DEFAULT 'auto',
    min_subtasks_for_swarm INTEGER NOT NULL DEFAULT 2,
    coupling_threshold REAL NOT NULL DEFAULT 0.75,
    aesthetic_protection_lock INTEGER NOT NULL DEFAULT 1,
    stall_window_steps INTEGER NOT NULL DEFAULT 3,
    enable_tier3_speculative_fork INTEGER NOT NULL DEFAULT 1,
    speculative_fork_branches INTEGER NOT NULL DEFAULT 3,
    auto_approve_cu_limit REAL NOT NULL DEFAULT 3.0,
    preferred_colab_tier TEXT NOT NULL DEFAULT 'G4',
    role_model_matrix_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS rattle_compute_nodes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    node_name TEXT NOT NULL UNIQUE,
    backend_kind TEXT NOT NULL,
    ssh_host TEXT,
    ssh_port INTEGER NOT NULL DEFAULT 22,
    ssh_username TEXT,
    encrypted_ssh_key BLOB,
    remote_workspace_dir TEXT NOT NULL DEFAULT '/var/lib/omnirattle',
    priority_order INTEGER NOT NULL DEFAULT 1,
    is_enabled INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS trajectory_step_rewards (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id INTEGER NOT NULL DEFAULT 1,
    task_id TEXT NOT NULL,
    step_num INTEGER NOT NULL,
    model_used TEXT NOT NULL,
    uncached_input_tok INTEGER NOT NULL DEFAULT 0,
    cached_input_tok INTEGER NOT NULL DEFAULT 0,
    output_tok INTEGER NOT NULL DEFAULT 0,
    phi_proof REAL NOT NULL DEFAULT 0.0,
    phi_domain REAL NOT NULL DEFAULT 0.0,
    step_reward_rt REAL NOT NULL DEFAULT 0.0,
    escalation_action TEXT NOT NULL DEFAULT 'ContinueNormal',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS colab_render_jobs (
    job_id TEXT PRIMARY KEY,
    space_id INTEGER NOT NULL REFERENCES bunny_spaces(id) ON DELETE CASCADE,
    requested_tier TEXT NOT NULL,
    status TEXT NOT NULL,
    estimated_cu REAL NOT NULL,
    approval_token TEXT,
    bundle_bytes INTEGER NOT NULL DEFAULT 0,
    output_media_path TEXT,
    certificate_hash TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    finished_at TEXT
);

CREATE TABLE IF NOT EXISTS agent_run_journal (
    run_id TEXT PRIMARY KEY,
    space_id INTEGER NOT NULL REFERENCES bunny_spaces(id) ON DELETE CASCADE,
    conversation_id TEXT NOT NULL REFERENCES studio_conversations(id) ON DELETE CASCADE,
    cartridge_id TEXT NOT NULL DEFAULT '3d-studio',
    user_message_id INTEGER,
    assistant_message_id INTEGER,
    user_prompt TEXT NOT NULL DEFAULT '',
    provider_slug TEXT NOT NULL DEFAULT '',
    model_used TEXT NOT NULL DEFAULT '',
    regime_used TEXT NOT NULL DEFAULT 'Auto',
    status TEXT NOT NULL DEFAULT 'running',
    phase TEXT NOT NULL DEFAULT 'planning',
    step_index INTEGER NOT NULL DEFAULT 0,
    thinking_text TEXT NOT NULL DEFAULT '',
    partial_text TEXT NOT NULL DEFAULT '',
    tool_calls_json TEXT NOT NULL DEFAULT '[]',
    subagent_runs_json TEXT NOT NULL DEFAULT '[]',
    timeline_segments_json TEXT NOT NULL DEFAULT '[]',
    last_error TEXT,
    retry_count INTEGER NOT NULL DEFAULT 0,
    started_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_agent_run_journal_conv_status
    ON agent_run_journal(conversation_id, status, updated_at DESC);

CREATE TABLE IF NOT EXISTS printer_connections (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    brand TEXT NOT NULL DEFAULT 'Bambu Lab',
    model_code TEXT NOT NULL DEFAULT 'P2S',
    host_ip TEXT NOT NULL,
    serial_number TEXT NOT NULL,
    encrypted_access_code BLOB NOT NULL,
    mqtt_port INTEGER NOT NULL DEFAULT 8883,
    ftps_port INTEGER NOT NULL DEFAULT 990,
    build_x_mm REAL NOT NULL DEFAULT 256.0,
    build_y_mm REAL NOT NULL DEFAULT 256.0,
    build_z_mm REAL NOT NULL DEFAULT 256.0,
    nozzle_mm REAL NOT NULL DEFAULT 0.4,
    bed_type TEXT NOT NULL DEFAULT 'Textured PEI Plate',
    has_ams INTEGER NOT NULL DEFAULT 1,
    slicer_cli_path TEXT,
    is_default INTEGER NOT NULL DEFAULT 1,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);


