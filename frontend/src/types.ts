export interface BobPartReport {
  name: string;
  faces: number;
  watertight: boolean;
  genus: number;
  pieces: number;
  volume: number;
  bbox_min: [number, number, number];
  bbox_max: [number, number, number];
  material: string;
  visible_pixels?: number | null;
}

export interface ConstraintRecord {
  id: number;
  category: string;
  verbatim_rule: string;
  status: string;
  estimated_tokens: number;
  closing_reason?: string | null;
  created_at?: string;
}

export interface SpaceRevisionRecord {
  id: number;
  space_id: number;
  topo_epoch: number;
  actor: string;
  summary: string;
  script: string;
  potential_score: number;
  watertight_ok: boolean;
  compact_observation: string;
  created_at: string;
}

export interface KeyframePoint {
  frame: number;
  value: number;
  locked: boolean;
}

export interface AnimationTrack {
  track_id: string;
  target: string;
  easing: "smooth" | "linear" | "in" | "out" | "bounce" | "spring";
  keyframes: KeyframePoint[];
}

export interface ChoreographyMetadata {
  frames: number;
  fps: number;
  duration_sec: number;
  keyframe_times_sec: number[];
  clip_names: string[];
  uses_skeleton_rig: boolean;
  uses_jiggle_physics: boolean;
  uses_camera_motion: boolean;
}

export type ManufacturingPartRole = "printable" | "cots_hardware" | "environment";

export interface AssemblyPartEntry {
  name: string;
  subsystem: string;
  role: ManufacturingPartRole;
  material: string;
  color_hex: string;
  recommended_filament: string;
  dimensions_mm: [number, number, number];
  volume_cm3: number;
  faces: number;
  watertight: boolean;
  explode_dir: [number, number, number];
  explode_distance_m: number;
  explode_stage: number;
  standalone_pipe_path?: string | null;
  standalone_stl_path?: string | null;
}

export interface WorkspaceDeliverableTarget {
  path: string;
  label: string;
  kind: string;
  size_bytes: number;
}

export interface AssemblyManifest {
  space_id: number;
  active_target: string;
  default_explode_scale: number;
  parts: AssemblyPartEntry[];
  deliverables: WorkspaceDeliverableTarget[];
}

export interface SlicingProcessConfig {
  printer_model: string;
  bed_x_mm: number;
  bed_y_mm: number;
  bed_z_mm: number;
  nozzle_mm: number;
  layer_height_mm: number;
  wall_loops: number;
  infill_density_pct: number;
  infill_pattern: string;
  enable_support: boolean;
  support_type: string;
  support_style: string;
  support_threshold_deg: number;
  support_on_build_plate_only: boolean;
  brim_type: string;
  part_spacing_mm: number;
  group_plates_by_filament: boolean;
  auto_orient: boolean;
  selected_parts: string[];
}

export interface PackedPlatePartPlacement {
  part_name: string;
  plate_index: number;
  extruder_slot: number;
  color_hex: string;
  filament: string;
  orientation: string;
  center_xy_mm: [number, number];
  size_mm: [number, number, number];
  volume_cm3: number;
  estimated_grams: number;
  overhang_area_pct: number;
  needs_support: boolean;
  needs_brim: boolean;
  stl_url?: string | null;
  dfm_notes: string[];
}

export interface BuildPlateSummary {
  plate_index: number;
  title: string;
  filament_group: string;
  color_hex: string;
  part_count: number;
  max_height_mm: number;
  estimated_layers: number;
  estimated_filament_grams: number;
  estimated_print_minutes: number;
  requires_support: boolean;
  placements: PackedPlatePartPlacement[];
}

export interface PrintLayoutAndDfmReport {
  ok: boolean;
  printer_model: string;
  bed_size_mm: [number, number, number];
  nozzle_mm: number;
  process: SlicingProcessConfig;
  total_printable_parts: number;
  excluded_cots_or_env_parts: string[];
  oversized_parts: string[];
  total_plates: number;
  total_estimated_grams: number;
  total_estimated_minutes: number;
  dfm_warnings: string[];
  engineering_recommendations: string[];
  plates: BuildPlateSummary[];
  workspace_3mf_path: string;
  download_3mf_url?: string | null;
}

export interface PrinterConnectionSummary {
  id: string;
  name: string;
  brand: string;
  model_code: string;
  host_ip: string;
  serial_number: string;
  access_code_masked: string;
  mqtt_port: number;
  ftps_port: number;
  build_x_mm: number;
  build_y_mm: number;
  build_z_mm: number;
  nozzle_mm: number;
  bed_type: string;
  has_ams: boolean;
  slicer_cli_path?: string | null;
  is_default: boolean;
  updated_at: string;
}

export interface AmsTrayStatus {
  ams_id: number;
  slot_index: number;
  filament_type: string;
  color_hex: string;
  nozzle_temp_min?: number | null;
  nozzle_temp_max?: number | null;
}

export interface BambuPrinterLiveTelemetry {
  ok: boolean;
  printer_id: string;
  printer_name: string;
  model_code: string;
  host_ip: string;
  gcode_state: string;
  progress_pct: number;
  remaining_minutes: number;
  current_layer: number;
  total_layers: number;
  subtask_name: string;
  nozzle_temp_c: number;
  nozzle_target_c: number;
  bed_temp_c: number;
  bed_target_c: number;
  chamber_temp_c?: number | null;
  speed_level: number;
  chamber_light_on: boolean;
  wifi_signal?: string | null;
  ams_trays: AmsTrayStatus[];
}

export interface SavedSpatialProbeItem {
  probe_id: string;
  mode: string;
  label: string;
  quality_tier: string;
  width: number;
  height: number;
  spp: number;
  image_url: string;
  camera_at: [number, number, number];
  camera_look: [number, number, number];
  fov_deg: number;
  elapsed_ms: number;
  visible_part_count: number;
  created_at_ms: number;
}

export interface SpaceView {
  space_id: number;
  slug: string;
  title: string;
  cartridge_id: string;
  epochs: { topo_epoch: number; track_epoch: number; mat_epoch: number };
  compaction_window_id: number;
  primary_script: string;
  track_keyframes: AnimationTrack[];
  human_anchors: any[];
  compact_observation: string;
  parts: BobPartReport[];
  assembly_manifest?: AssemblyManifest | null;
  last_print_layout?: PrintLayoutAndDfmReport | null;
  spatial_probes?: SavedSpatialProbeItem[];
  warnings: string[];
  potential_score: number;
  watertight_ok: boolean;
  glb_url: string | null;
  preview_url: string | null;
  contact_sheet_url: string | null;
  filmstrip_url?: string | null;
  choreography?: ChoreographyMetadata | null;
  anim_mp4_url: string | null;
  anim_gif_url: string | null;
  pcb_svg_url: string | null;
  blood_html_url: string | null;
  active_constraints: ConstraintRecord[];
  all_constraints: ConstraintRecord[];
  revisions: SpaceRevisionRecord[];
}

export interface SpaceSummary {
  id: number;
  slug: string;
  title: string;
  cartridge_id: string;
  topo_epoch: number;
  last_potential: number;
  updated_at: string;
}

export interface ConversationRecord {
  id: string;
  space_id: number;
  title: string;
  compaction_count: number;
  total_input_tokens: number;
  total_cached_tokens: number;
  total_output_tokens: number;
  has_paused_approval: boolean;
  updated_at: string;
}

export interface PlanStepItem {
  title: string;
  status: "pending" | "in_progress" | "done" | "skipped" | "failed" | string;
}

export interface ToolCallTrace {
  id: string;
  name: string;
  arguments: any;
  status: string;
  progress?: string;
  digest?: string;
  elapsed_ms?: number;
  output_preview?: string;
}

export interface PendingApprovalItem {
  id: string;
  tool: string;
  arguments: any;
  reason?: string | null;
}

export interface VerifierGateReport {
  passed: boolean;
  quality_score: number;
  math_proof_verified: boolean;
  domain_invariants_verified: boolean;
  certificate_hash: string;
  contact_sheet_url?: string | null;
  four_views?: { view: string; url: string }[];
  critique: string;
  corrective_instructions?: string;
  failed_criteria: string[];
}

export type TurnTimelineSegment =
  | {
      kind: "plan";
      steps: PlanStepItem[];
    }
  | {
      kind: "thinking";
      segment_id: string;
      step_index: number;
      text: string;
      finished: boolean;
    }
  | {
      kind: "narrative";
      segment_id: string;
      step_index: number;
      text: string;
      source?: string;
      phase_badge?: string | null;
    }
  | {
      kind: "tool";
      id: string;
      name: string;
      arguments: any;
      status: string;
      progress?: string;
      digest?: string;
      elapsed_ms?: number;
      output_preview?: string;
    };

export type RunStatePhase =
  | "queued"
  | "planning"
  | "reasoning"
  | "executing_tools"
  | "delegating_subagents"
  | "verifying"
  | "self_healing"
  | "awaiting_approval"
  | "completed"
  | "failed"
  | "cancelled";

export interface LiveRunSnapshot {
  run_id: string;
  space_id: number;
  conversation_id: string;
  phase: RunStatePhase;
  phase_label: string;
  phase_detail: string;
  focus_text?: string;
  plan_steps?: PlanStepItem[];
  step_index: number;
  model_used: string;
  regime_used: string;
  started_at_ms: number;
  last_activity_ms: number;
  last_heartbeat_ms: number;
  elapsed_ms: number;
  heartbeat_seq: number;
  segments: TurnTimelineSegment[];
  live_text: string;
}

export interface SkillSummary {
  slug: string;
  title: string;
  description: string;
  category: string;
  tags: string[];
  version: string;
  source_kind: string;
  source_url?: string | null;
  enabled: boolean;
}

export interface PluginManifest {
  id: string;
  name: string;
  version: string;
  description: string;
  author: string;
  category: string;
  source_url?: string | null;
  enabled: boolean;
  tools: {
    name: string;
    description: string;
    parameters_schema: any;
  }[];
  bundled_skills: string[];
}

export interface FeaturedCatalogPlugin {
  id: string;
  name: string;
  version: string;
  category: string;
  author: string;
  description: string;
  tool_names: string[];
  skill_slugs: string[];
  installed: boolean;
}

export interface StudioMessageRecord {
  id: number;
  conversation_id: string;
  space_id: number;
  role: "user" | "assistant" | "system" | "btw";
  agent_name: string;
  model_used: string;
  regime_used: string;
  thinking_text: string;
  content_text: string;
  tool_calls: ToolCallTrace[];
  subagent_runs: any[];
  timeline_segments?: TurnTimelineSegment[];
  verifier_report?: VerifierGateReport | null;
  pending_approvals: PendingApprovalItem[];
  step_reward: number;
  token_usage: {
    input_tokens?: number;
    cached_input_tokens?: number;
    uncached_input_tokens?: number;
    output_tokens?: number;
    reasoning_tokens?: number;
    steps?: number;
    detected_local_clis?: DetectedLocalCliAuth[];
  };
  is_compacted: boolean;
  created_at: string;
}

export interface BunnyTaskRecord {
  id: string;
  space_id: number;
  conversation_id?: string | null;
  role: string;
  subtask_kind: string;
  status: string;
  model_bound: string;
  raw_goal: string;
  stall_stage: number;
  verifier_score?: number | null;
  certificate_hash?: string | null;
  report_excerpt?: string | null;
  updated_at: string;
}

export interface MiniAppRecord {
  slug: string;
  cartridge_id: string;
  title: string;
  description: string;
  param_schema: Record<
    string,
    { type: string; min?: number; max?: number; step?: number; label?: string }
  >;
  default_params: Record<string, any>;
  template_script: string;
  holding_tokens_hc: number;
  break_even_rc: number;
  reuse_count: number;
}

export interface AntigravityModelQuotaInfo {
  display_name?: string;
  remaining_pct?: number;
  reset_time?: string;
  available: boolean;
}

export interface ProviderTransportOptions {
  incremental_mode?: boolean;
  wire_protocol?:
    | "auto"
    | "responses"
    | "chat_completions"
    | "google_code_assist"
    | "google_interactions_per_user_quota";
  session_cache_affinity?: boolean;
  modality_tags?: string[];
  model_modality_overrides?: Record<string, string[]>;
  model_quotas?: Record<string, AntigravityModelQuotaInfo>;
}

export interface UploadedMediaAttachment {
  filename: string;
  public_url: string;
  media_kind: string;
  mime_type: string;
  size_bytes: number;
}

export function inferClientModalityTags(
  providerSlug: string,
  modelId: string,
  catalogMap?: Record<string, string[]> | null,
  extraOptionsJson?: string
): string[] {
  if (extraOptionsJson && extraOptionsJson !== "{}") {
    try {
      const opts: ProviderTransportOptions = JSON.parse(extraOptionsJson);
      if (opts.model_modality_overrides) {
        const hitKey = Object.keys(opts.model_modality_overrides).find(
          (k) => k.toLowerCase() === modelId.toLowerCase()
        );
        if (hitKey && opts.model_modality_overrides[hitKey]?.length) {
          return opts.model_modality_overrides[hitKey];
        }
      }
      if (Array.isArray(opts.modality_tags) && opts.modality_tags.length > 0) {
        return opts.modality_tags;
      }
    } catch {
      // ignore malformed json
    }
  }
  const exactKey = `${providerSlug}:${modelId}`;
  if (catalogMap && Array.isArray(catalogMap[exactKey])) {
    return catalogMap[exactKey];
  }
  const p = (providerSlug || "").toLowerCase();
  const m = (modelId || "").toLowerCase();
  if (
    p === "gemini" ||
    p === "antigravity-oauth" ||
    p === "google-ai-plan" ||
    m.startsWith("gemini-") ||
    m.includes("/gemini-")
  ) {
    return ["text", "image", "video", "audio", "pdf"];
  }
  if (m.includes("omni") || m.includes("realtime")) {
    return ["text", "image", "video", "audio"];
  }
  if (m.includes("audio")) {
    return ["text", "image", "audio"];
  }
  if (p === "anthropic" || m.startsWith("claude-") || m.includes("/claude-")) {
    return ["text", "image", "video", "pdf"];
  }
  if (
    p === "chatgpt-oauth" ||
    p === "openai" ||
    m.startsWith("gpt-6") ||
    m.startsWith("gpt-5") ||
    m.startsWith("gpt-4o") ||
    m.startsWith("gpt-4.1") ||
    m.includes("/gpt-6") ||
    m.includes("/gpt-5") ||
    m.includes("/gpt-4o") ||
    m.startsWith("o3") ||
    m.startsWith("o4-") ||
    m.includes("kimi-k2.5") ||
    m.includes("vision") ||
    m.includes("-vl") ||
    m.includes("glm-4v") ||
    m.includes("glm-4.6v") ||
    m.startsWith("grok-4") ||
    m.includes("/grok-4")
  ) {
    return ["text", "image", "video"];
  }
  return ["text"];
}

export interface ProviderSummary {
  provider_slug: string;
  display_name: string;
  auth_kind: string;
  base_url: string;
  default_model: string;
  is_connected: boolean;
  masked_credential: string;
  token_expires_at?: number | null;
  account_id?: string | null;
  extra_options_json?: string;
  discovered_models?: string[];
}

export interface ColabCuStatus {
  ok: boolean;
  cli_available: boolean;
  paid_cu_balance?: number | null;
  burn_rate_hourly?: number | null;
  active_assignments?: number | null;
  active_gpu_sessions?: number | null;
  protected_cpu_sessions?: number | null;
  raw_text?: string;
  error?: string;
  note?: string;
}

export interface ToastNotice {
  id: string;
  kind: "success" | "error" | "info";
  text: string;
}

export interface ProviderCatalogEntry {
  slug: string;
  display_name: string;
  category: string;
  auth_kind: string;
  default_base_url: string;
  alt_base_url?: string | null;
  env_key: string;
  jcode_env_file: string;
  default_model: string;
  recommended_models: string[];
  requires_api_key: boolean;
  supports_incremental: boolean;
  incremental_default: boolean;
  setup_hint: string;
}

export interface IncrementalTransportTelemetry {
  total_requests: number;
  incremental_delta_hits: number;
  cache_affinity_requests: number;
  total_full_bytes: number;
  total_wire_sent_bytes: number;
  total_saved_bytes: number;
  last_ttft_ms?: number | null;
  avg_ttft_ms?: number | null;
  last_provider?: string | null;
  last_mode?: string | null;
}

export interface FastColabSessionView {
  name: string;
  endpoint: string;
  hardware: string;
  shape: string;
  variant: string;
  status: string;
  token_fresh: boolean;
  token_expires_at?: string | null;
  is_protected_cpu_resident: boolean;
  colab_web_url: string;
}

export interface FastColabStatusReport {
  fastcolab_available: boolean;
  fastcolab_binary?: string | null;
  fastcolab_version?: string | null;
  upstream_colab_available: boolean;
  upstream_colab_binary?: string | null;
  oauth_client_configured: boolean;
  oauth_authenticated: boolean;
  account_email?: string | null;
  has_refresh_token: boolean;
  token_expiry?: string | null;
  token_store_path: string;
  local_sessions: FastColabSessionView[];
}

export interface DetectedLocalCliAuth {
  source_id: string;
  source_label: string;
  provider_slug: string;
  display_name: string;
  auth_kind: string;
  base_url: string;
  detected_model: string;
  masked_preview: string;
  has_refresh_token: boolean;
  has_account_id: boolean;
}

export interface RoleBinding {
  provider_slug: string;
  model_id: string;
}

export interface RoutingPolicyState {
  space_id?: number;
  regime_mode: "auto" | "force_solo" | "force_swarm";
  min_subtasks_for_swarm: number;
  coupling_threshold: number;
  aesthetic_protection_lock: boolean;
  stall_window_steps: number;
  enable_tier3_speculative_fork: boolean;
  speculative_fork_branches: number;
  auto_approve_cu_limit: number;
  preferred_colab_tier: string;
  matrix: {
    director_coordinator: RoleBinding;
    aesthetic_sculptor: RoleBinding;
    cinematographer_animator: RoleBinding;
    rattle_formal_prover: RoleBinding;
    explore_indexer: RoleBinding;
    adversarial_verifier: RoleBinding;
  };
}
