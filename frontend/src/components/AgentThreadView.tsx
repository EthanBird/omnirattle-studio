import React, { useEffect, useRef, useState } from "react";
import {
  ArrowRight,
  ArrowUp,
  Blocks,
  Box,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Copy,
  Cpu,
  FolderOpen,
  KeyRound,
  Layers,
  Loader2,
  MessageSquare,
  MessageSquareDashed,
  Minimize2,
  PanelLeftOpen,
  Paperclip,
  Pencil,
  Plus,
  Puzzle,
  RotateCcw,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Square,
  Target,
  Wrench,
  X,
  Zap,
} from "lucide-react";
import {
  ConversationRecord,
  DetectedLocalCliAuth,
  IncrementalTransportTelemetry,
  LiveRunSnapshot,
  MiniAppRecord,
  PendingApprovalItem,
  PlanStepItem,
  ProviderCatalogEntry,
  ProviderSummary,
  ProviderTransportOptions,
  RoutingPolicyState,
  SpaceSummary,
  SpaceView,
  StudioMessageRecord,
  ToolCallTrace,
  TurnTimelineSegment,
  UploadedMediaAttachment,
  inferClientModalityTags,
} from "../types";
import { MarkdownRenderer } from "./MarkdownRenderer";
import { apiPost, resolveArtifactUrl } from "../api/client";

interface AgentThreadViewProps {
  sidebarCollapsed: boolean;
  artifactOpen: boolean;
  spaces: SpaceSummary[];
  space: SpaceView | null;
  conversations: ConversationRecord[];
  activeConversationId: string;
  conversationTitle: string;
  messages: StudioMessageRecord[];
  policy: RoutingPolicyState | null;
  providers: ProviderSummary[];
  providerCatalog: ProviderCatalogEntry[];
  modelModalityCatalog?: Record<string, string[]>;
  transportTelemetry: IncrementalTransportTelemetry | null;
  detectedLocalClis: DetectedLocalCliAuth[];
  miniApps: MiniAppRecord[];
  activeTasksCount: number;
  activeRunsByConv: Record<string, LiveRunSnapshot>;
  activeRun: LiveRunSnapshot | null;
  skillsCount: number;
  pluginsCount: number;
  liveRunId: string | null;
  liveReasoning: string;
  liveText: string;
  liveTools: ToolCallTrace[];
  selectedPartName: string | null;
  busy: boolean;
  isStreaming?: boolean;
  onExpandSidebar: () => void;
  onToggleArtifact: () => void;
  onOpenSettings: (tab?: string) => void;
  onOpenExtensions: (tab?: "skills" | "plugins" | "webxtract") => void;
  onSelectSpaceAndConversation: (spaceId: number, convId?: string) => void;
  onCreateConversation: () => void;
  onSelectDirectorBinding: (providerSlug: string, modelId: string) => void;
  onClearSelectedPart: () => void;
  onSendPrompt: (
    prompt: string,
    isBtw: boolean,
    uploadedMedia?: UploadedMediaAttachment[]
  ) => void;
  onEditAndResend: (fromMessageId: number, editedPrompt: string) => void;
  onRegenerateFromAssistant: (assistantMessageId: number, precedingUserPrompt: string) => void;
  onResumeCheckpoint?: (assistantMessageId: number, recoverableRunId?: string) => void;
  onStopRun: (runId: string) => void;
  onCompactConversation: () => void;
  onInstantiateMiniApp: (slug: string) => void;
  onImportLocalCliAndRetry: (sourceId: string, retryPrompt?: string) => void;
  onApproveToolDecision: (
    conversationId: string,
    callId: string,
    action: "approve" | "edit" | "reject",
    editedArgs?: any,
    rejectReason?: string
  ) => void;
  onNotify: (kind: "success" | "error" | "info", text: string) => void;
}

const STARTER_PROMPTS = [
  {
    title: "渐开线黄铜啮合齿轮组动画",
    subtitle: "PTC 参数化齿廓 + 旋转动力学",
    prompt:
      "使用 PTC 计算并构建一组 16 齿与 28 齿精密啮合黄铜/拉丝钢齿轮传动底座（含旋转动画），确保水密 WT=ok 并渲染预览。",
  },
  {
    title: "双足角色步态与飘带物理绑定",
    subtitle: "Skeleton Biped + Jiggle 弹簧解算",
    prompt:
      "构建一个带双足骨骼绑定（skeleton biped）、walk 行走循环与围巾 jiggle 弹簧动力学的角色场景并导出动画 GLB。",
  },
  {
    title: "青瓷茶具晨光布光与四视图终审",
    subtitle: "水密 CSG + 多模态零信任验收",
    prompt:
      "设计一套圆角胡桃木茶盘上的青瓷茶杯与鎏金茶托，配置柔和物理晨光，验证水密无穿模并生成预览。",
  },
  {
    title: "本机 GPU 渲染多帧 MP4 动画",
    subtitle: "平滑环绕运镜 + H.264 硬件合成",
    prompt:
      "为当前 3D 场景优化环绕平滑运镜轨迹，并调用本机 GPU 渲染一段 MP4 动画短片。",
  },
];

function parseOpts(raw?: string): ProviderTransportOptions {
  if (!raw) return {};
  try {
    return JSON.parse(raw) || {};
  } catch {
    return {};
  }
}

export const AgentThreadView: React.FC<AgentThreadViewProps> = ({
  sidebarCollapsed,
  artifactOpen,
  spaces,
  space,
  conversations,
  activeConversationId,
  conversationTitle,
  messages,
  policy,
  providers,
  providerCatalog,
  modelModalityCatalog,
  transportTelemetry,
  detectedLocalClis,
  miniApps,
  activeTasksCount,
  activeRunsByConv,
  activeRun,
  skillsCount,
  pluginsCount,
  liveRunId,
  liveReasoning,
  liveText,
  liveTools,
  selectedPartName,
  busy,
  isStreaming,
  onExpandSidebar,
  onToggleArtifact,
  onOpenSettings,
  onOpenExtensions,
  onSelectSpaceAndConversation,
  onCreateConversation,
  onSelectDirectorBinding,
  onClearSelectedPart,
  onSendPrompt,
  onEditAndResend,
  onRegenerateFromAssistant,
  onResumeCheckpoint,
  onStopRun,
  onCompactConversation,
  onInstantiateMiniApp,
  onImportLocalCliAndRetry,
  onApproveToolDecision,
  onNotify,
}) => {
  const [input, setInput] = useState("");
  const [isBtwMode, setIsBtwMode] = useState(false);
  const [showToolsMenu, setShowToolsMenu] = useState(false);
  const [showModelMenu, setShowModelMenu] = useState(false);
  const [modelSearch, setModelSearch] = useState("");
  const [showTopThreadMenu, setShowTopThreadMenu] = useState(false);

  const [openSteps, setOpenSteps] = useState<Record<string, boolean>>({});
  const [editingApproval, setEditingApproval] = useState<Record<string, string>>({});
  const [showApprovalEditor, setShowApprovalEditor] = useState<Record<string, boolean>>({});

  const [editingUserMsgId, setEditingUserMsgId] = useState<number | null>(null);
  const [editingUserText, setEditingUserText] = useState("");
  const [copiedMsgId, setCopiedMsgId] = useState<number | null>(null);
  const [pendingAttachments, setPendingAttachments] = useState<UploadedMediaAttachment[]>([]);
  const [uploadingMedia, setUploadingMedia] = useState(false);

  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const endRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    endRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [
    messages.length,
    liveText,
    liveReasoning,
    liveTools.length,
    activeRun?.segments?.length,
    activeRun?.live_text,
  ]);

  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(190, Math.max(46, el.scrollHeight))}px`;
  }, [input]);

  const toggleStep = (key: string) =>
    setOpenSteps((prev) => ({ ...prev, [key]: !prev[key] }));

  const activeProviderSlug =
    policy?.matrix?.director_coordinator?.provider_slug ||
    providers[0]?.provider_slug ||
    "chatgpt-oauth";
  const activeModelName =
    policy?.matrix?.director_coordinator?.model_id ||
    providers[0]?.default_model ||
    "gpt-6.3-astra";

  const activeProviderObj = providers.find(
    (p) => p.provider_slug === activeProviderSlug
  );
  const activeCatalogEntry = providerCatalog.find(
    (c) => c.slug === activeProviderSlug
  );
  const activeIncrementalOn = activeProviderObj
    ? parseOpts(activeProviderObj.extra_options_json).incremental_mode ??
      activeCatalogEntry?.incremental_default ??
      false
    : activeCatalogEntry?.incremental_default ?? false;
  const activeModalityTags = inferClientModalityTags(
    activeProviderSlug,
    activeModelName,
    modelModalityCatalog,
    activeProviderObj?.extra_options_json
  );

  const lastUserPrompt =
    [...messages].reverse().find((m) => m.role === "user")?.content_text || "";

  const handleFilesSelected = async (files: FileList | null) => {
    if (!files || files.length === 0) return;
    setUploadingMedia(true);
    try {
      for (const file of Array.from(files).slice(0, 5)) {
        const b64 = await new Promise<string>((resolve, reject) => {
          const reader = new FileReader();
          reader.onload = () => resolve(String(reader.result || ""));
          reader.onerror = () => reject(reader.error);
          reader.readAsDataURL(file);
        });
        const res = await apiPost("/api/media/upload", {
          space_id: space?.space_id || 1,
          filename: file.name,
          data_base64: b64,
        });
        if (res?.ok && res.public_url) {
          setPendingAttachments((prev) => [
            ...prev,
            {
              filename: res.filename,
              public_url: res.public_url,
              media_kind: res.media_kind || "binary",
              mime_type: res.mime_type || file.type || "application/octet-stream",
              size_bytes: res.size_bytes || file.size,
            },
          ]);
        } else if (res?.error) {
          onNotify("error", `附件上传失败: ${res.error}`);
        }
      }
    } catch (e: any) {
      onNotify("error", `读取附件失败: ${e?.message || e}`);
    } finally {
      setUploadingMedia(false);
      if (fileInputRef.current) fileInputRef.current.value = "";
    }
  };

  const handleSend = () => {
    const trimmed = input.trim();
    if (!trimmed && pendingAttachments.length === 0) return;
    if (!isBtwMode && busy) return;
    const effectivePrompt =
      trimmed ||
      `请查看并分析我上传的媒体文件 (${pendingAttachments.map((a) => a.filename).join(", ")})`;
    const attached = [...pendingAttachments];
    setInput("");
    setPendingAttachments([]);
    onSendPrompt(effectivePrompt, isBtwMode, attached);
  };

  const copyMessage = (id: number, text: string) => {
    navigator.clipboard?.writeText(text);
    setCopiedMsgId(id);
    setTimeout(() => setCopiedMsgId(null), 1600);
  };

  const friendlyToolLabel = (tc: ToolCallTrace) => {
    switch (tc.name) {
      case "web_search":
        return `多源深度联网搜索与阅读 (${tc.arguments?.query || ""})`;
      case "docs_lookup":
        return `查阅在线技术文档 (${tc.arguments?.library_or_topic || ""} · ${tc.arguments?.query || ""})`;
      case "web_extract":
        return `WebXtract 机器学习提取网页 (${tc.arguments?.url || ""})`;
      case "download_file":
      case "subagent_download_file":
        return `下载网络文件至工作区 (${tc.arguments?.save_as || tc.arguments?.url || ""})`;
      case "inspect_media":
      case "subagent_inspect_media":
        return `多模态媒体检视与信号分析 (${tc.arguments?.source || "preview"})`;
      case "diagnose_3d_spatial_structure":
      case "subagent_diagnose_3d_spatial":
        return "三维全向遮挡扫描 · 识别内部隐藏构件与精确网格间隙";
      case "spatial_probe_3d":
      case "subagent_spatial_probe_3d":
        return `Bob-GPU 三维空间探针精渲 (${tc.arguments?.mode || "hd"} · ${(tc.arguments?.quality_tier || "hd").toUpperCase()})`;
      case "rattle_prove_and_compile":
      case "subagent_rattle_prove_and_compile":
      case "prover_compile_rattle_on_colab":
        return `Colab 实机编译 Rattle (.rt) 与验证 AnTT (.antt) 形式化定理 (${tc.arguments?.preset || "custom"})`;
      case "list_skills":
        return "扫描已启用 Skills 技能库与插件列表";
      case "load_skill":
        return `装载领域技能规范 (${tc.arguments?.name || ""})`;
      case "install_skill_or_plugin":
        return `安装扩展包 (${tc.arguments?.source || ""})`;
      case "invoke_plugin_tool":
        return `调用插件工具 (${tc.arguments?.tool_name || ""})`;
      case "preview_animation_filmstrip":
        return "渲染 3D 动画多帧分镜条并校验连续运动碰撞";
      case "render_animation_video":
        return `渲染本机 GPU 多帧动画 (${(tc.arguments?.format || "mp4").toUpperCase()})`;
      case "load_progressive_domain_spec":
        return `查阅领域规范 (${tc.arguments?.topic || "core"})`;
      case "evaluate_workspace_script":
        return "编译几何流形并更新实时画布";
      case "execute_ptc_js":
        return "执行进程内 TypeScript/JS PTC 编排程序";
      case "ws_list_files":
      case "subagent_ws_list_files":
        return `扫描项目工作区文件目录 (${tc.arguments?.subpath || "/"})`;
      case "ws_read_file":
      case "subagent_ws_read_file":
        return `读取工作区文件 (${tc.arguments?.path || ""})`;
      case "ws_write_file":
      case "subagent_ws_write_file":
        return `写入项目工作区文件 (${tc.arguments?.path || ""})`;
      case "ws_edit_file":
      case "subagent_ws_edit_file":
        return `精确局部编辑工作区文件 (${tc.arguments?.path || ""})`;
      case "ws_analyze_file":
      case "subagent_ws_analyze_file":
        return `原生 Rust 解析 3D/数据文件 (${tc.arguments?.path || ""})`;
      case "ws_run_code":
      case "subagent_ws_run_code":
        return `运行内嵌 TypeScript + math3d 科学计算 (${tc.arguments?.entry_file || "内联求解"})`;
      case "decompose_assembly_parts":
        return "拆解总装为独立可打印零件 (.pipe + 毫米落床 .stl)";
      case "configure_exploded_view":
        return `配置三级装配爆炸分解图与目标解耦 (${tc.arguments?.active_target || "总装爆炸向量"})`;
      case "layout_and_audit_3d_print":
        return `拓竹 ${tc.arguments?.printer_model || "P2S"} 多盘自动摆盘、DFAM 审查与 .3mf 导出`;
      case "slice_3d_print_plates":
        return `调用外部专业切片引擎生成 ${tc.arguments?.support_type || "tree"} 支撑与 ${tc.arguments?.infill_pattern || "gyroid"} 填充刀路`;
      case "query_or_control_3d_printer":
        return `拓竹 3D 打印机局域网通信 (${tc.arguments?.action || "status"})`;
      case "dispatch_bambu_print_job":
        return `经 FTPS/MQTT 发送打印工程至拓竹 P2S (第 ${tc.arguments?.plate_index || 1} 盘)`;
      case "tool_search":
        return `检索内置工具 (${tc.arguments?.query || ""})`;
      case "tool_invoke":
        return `调用工具 ${tc.arguments?.tool_name || ""}`;
      case "spawn_subagent":
        return `子智能体 (${tc.arguments?.role || "worker"}) · ${tc.arguments?.title || "执行专职子任务"}`;
      case "spawn_parallel_subagents":
        return `并行启动 ${Array.isArray(tc.arguments?.tasks) ? tc.arguments.tasks.length : "多"} 个子智能体`;
      case "send_subagent_input":
        return `追问子智能体 (${tc.arguments?.subagent_id || ""})`;
      case "wait_subagents":
        return "汇总后台子智能体执行报告";
      case "aesthetic_sculptor":
        return "子智能体 (sculptor) · 3D 空间造型与材质精修";
      case "cinematographer_animator":
        return "子智能体 (animator) · 骨骼绑定与镜头曲线";
      case "rattle_formal_prover":
        return "子智能体 (prover) · 形式化公差与拓扑校验";
      case "explore_indexer":
        return "子智能体 (explorer) · 规范与历史快速检索";
      case "spawn_background_bunny_task":
        return `后台子智能体 (${tc.arguments?.role || "worker"})`;
      case "spawn_parallel_speculative_fork":
        return "运行 Best-of-M 并行投机分支锦标赛";
      case "run_adversarial_verifier":
        return "执行四视图多模态零信任终审";
      case "dispatch_colab_master_render":
        return `请求 FastColab ${tc.arguments?.tier || "G4"} 云端渲染`;
      default:
        return tc.name;
    }
  };

  const isSubagentToolName = (name: string) =>
    name === "spawn_subagent" ||
    name === "spawn_parallel_subagents" ||
    name === "send_subagent_input" ||
    name === "wait_subagents" ||
    name === "aesthetic_sculptor" ||
    name === "cinematographer_animator" ||
    name === "rattle_formal_prover" ||
    name === "explore_indexer" ||
    name === "spawn_background_bunny_task" ||
    name === "spawn_parallel_speculative_fork";

  const parseSubagentResult = (raw?: string): any | null => {
    if (!raw) return null;
    try {
      const parsed = JSON.parse(raw);
      return parsed && typeof parsed === "object" ? parsed : null;
    } catch {
      return null;
    }
  };

  const renderStepRow = (tc: ToolCallTrace, keyId: string) => {
    const isOpen = !!openSteps[keyId];
    const isRunning = tc.status === "running";
    const isFailed = tc.status === "failed";

    // Dedicated Rich Subagent Card (Codex / MiniMax Code / Claude Code Task Style)
    if (isSubagentToolName(tc.name)) {
      const parsedOut = parseSubagentResult(tc.output_preview);
      const parallelList: any[] | null = Array.isArray(parsedOut?.subagents)
        ? parsedOut.subagents
        : null;
      const parallelSpecs: any[] | null = Array.isArray(tc.arguments?.tasks)
        ? tc.arguments.tasks
        : null;
      const roleTag =
        parsedOut?.role ||
        tc.arguments?.role ||
        (tc.name === "spawn_parallel_subagents" ? "parallel" : tc.name);
      const modelTag = parsedOut?.model_used || "";
      const subSteps: any[] = Array.isArray(parsedOut?.tool_steps)
        ? parsedOut.tool_steps
        : [];
      const reportText: string =
        typeof parsedOut?.report === "string" ? parsedOut.report : "";

      return (
        <div
          key={keyId}
          style={{
            margin: "6px 0",
            borderRadius: 11,
            border: "1px solid var(--border-strong)",
            background: "var(--bg-elevated)",
            overflow: "hidden",
          }}
        >
          <button
            onClick={() => toggleStep(keyId)}
            style={{
              width: "100%",
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              gap: 8,
              padding: "8px 11px",
              background: "transparent",
              border: "none",
              color: "var(--text-primary)",
              cursor: "pointer",
              fontFamily: "inherit",
              textAlign: "left",
            }}
          >
            <div
              style={{
                display: "flex",
                alignItems: "center",
                gap: 7,
                minWidth: 0,
                flex: 1,
              }}
            >
              {isRunning ? (
                <Loader2
                  size={13.5}
                  className="spin-icon"
                  style={{ color: "var(--accent-blue)", flexShrink: 0 }}
                />
              ) : isFailed ? (
                <X
                  size={13.5}
                  style={{ color: "var(--accent-danger)", flexShrink: 0 }}
                />
              ) : (
                <CheckCircle2
                  size={13.5}
                  style={{ color: "var(--accent-emerald)", flexShrink: 0 }}
                />
              )}

              <span
                className="mono"
                style={{
                  fontSize: "10.5px",
                  fontWeight: 600,
                  padding: "1px 6px",
                  borderRadius: 5,
                  background: "var(--bg-hover)",
                  border: "1px solid var(--border-subtle)",
                  color: "var(--text-secondary)",
                  flexShrink: 0,
                }}
              >
                SUBAGENT · {String(roleTag).toUpperCase()}
              </span>

              <span
                style={{
                  fontSize: "var(--fs-xs)",
                  fontWeight: 500,
                  overflow: "hidden",
                  textOverflow: "ellipsis",
                  whiteSpace: "nowrap",
                }}
              >
                {tc.name === "spawn_parallel_subagents"
                  ? `并行协作组 (${parallelList?.length || parallelSpecs?.length || 0} 个独立子智能体)`
                  : tc.arguments?.title || friendlyToolLabel(tc)}
              </span>

              {tc.progress && isRunning && (
                <span
                  style={{
                    fontSize: "var(--fs-2xs)",
                    color: "var(--text-muted)",
                    overflow: "hidden",
                    textOverflow: "ellipsis",
                    whiteSpace: "nowrap",
                  }}
                >
                  — {tc.progress}
                </span>
              )}
            </div>

            <div
              style={{
                display: "flex",
                alignItems: "center",
                gap: 6,
                flexShrink: 0,
              }}
            >
              {modelTag && (
                <span
                  className="mono"
                  style={{
                    fontSize: "10.5px",
                    color: "var(--text-muted)",
                  }}
                >
                  {modelTag}
                </span>
              )}
              {subSteps.length > 0 && (
                <span
                  className="tabular"
                  style={{
                    fontSize: "10.5px",
                    color: "var(--text-muted)",
                  }}
                >
                  {subSteps.length} 步
                </span>
              )}
              {isOpen ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
            </div>
          </button>

          {/* Compact Preview of Parallel Workers even when collapsed */}
          {!isOpen && (parallelList || parallelSpecs) && (
            <div
              style={{
                display: "flex",
                flexWrap: "wrap",
                gap: 6,
                padding: "0 11px 8px",
              }}
            >
              {(parallelList || parallelSpecs || []).map((item: any, i: number) => (
                <span
                  key={i}
                  style={{
                    display: "inline-flex",
                    alignItems: "center",
                    gap: 5,
                    padding: "2px 8px",
                    borderRadius: 999,
                    background: "var(--bg-hover)",
                    fontSize: "11px",
                    color: "var(--text-secondary)",
                  }}
                >
                  <span className="mono" style={{ opacity: 0.75 }}>
                    {item.role}
                  </span>
                  <span>·</span>
                  <span>{item.title}</span>
                  {item.steps_taken !== undefined && (
                    <span className="tabular" style={{ opacity: 0.65 }}>
                      ({item.steps_taken}步)
                    </span>
                  )}
                </span>
              ))}
            </div>
          )}

          {isOpen && (
            <div
              style={{
                borderTop: "1px solid var(--border-subtle)",
                padding: "9px 12px",
                fontSize: "var(--fs-xs)",
                display: "flex",
                flexDirection: "column",
                gap: 8,
              }}
            >
              {tc.arguments?.prompt && (
                <div>
                  <div style={{ color: "var(--text-muted)", fontSize: "11px", marginBottom: 3 }}>
                    委派任务指令
                  </div>
                  <div style={{ color: "var(--text-secondary)", whiteSpace: "pre-wrap" }}>
                    {tc.arguments.prompt}
                  </div>
                </div>
              )}

              {subSteps.length > 0 && (
                <div style={{ display: "flex", flexWrap: "wrap", gap: 5 }}>
                  {subSteps.map((st, idx) => (
                    <span
                      key={idx}
                      className="mono"
                      style={{
                        fontSize: "10.5px",
                        padding: "2px 7px",
                        borderRadius: 6,
                        background: "var(--bg-hover)",
                        color:
                          st.status === "failed"
                            ? "var(--accent-danger)"
                            : "var(--text-secondary)",
                      }}
                    >
                      {st.tool} ({st.status})
                    </span>
                  ))}
                </div>
              )}

              {reportText && (
                <div
                  style={{
                    padding: "8px 10px",
                    borderRadius: 8,
                    background: "var(--bg-app)",
                    border: "1px solid var(--border-subtle)",
                  }}
                >
                  <MarkdownRenderer content={reportText} />
                </div>
              )}

              {parallelList && (
                <div style={{ display: "flex", flexDirection: "column", gap: 7 }}>
                  {parallelList.map((sub: any, idx: number) => (
                    <div
                      key={idx}
                      style={{
                        padding: "8px 10px",
                        borderRadius: 8,
                        background: "var(--bg-app)",
                        border: "1px solid var(--border-subtle)",
                      }}
                    >
                      <div
                        style={{
                          display: "flex",
                          justifyContent: "space-between",
                          marginBottom: 4,
                          fontWeight: 600,
                        }}
                      >
                        <span>
                          [{sub.role}] {sub.title}
                        </span>
                        <span className="mono" style={{ fontSize: "10.5px", color: "var(--text-muted)" }}>
                          {sub.subagent_id} · {sub.model_used} · {sub.steps_taken ?? 0} 步
                        </span>
                      </div>
                      {sub.report && <MarkdownRenderer content={sub.report} />}
                    </div>
                  ))}
                </div>
              )}

              {!reportText && !parallelList && tc.output_preview && (
                <pre
                  className="mono"
                  style={{
                    margin: 0,
                    whiteSpace: "pre-wrap",
                    fontSize: "11px",
                    color: "var(--text-secondary)",
                  }}
                >
                  {tc.output_preview}
                </pre>
              )}
            </div>
          )}
        </div>
      );
    }

    return (
      <div key={keyId} className="step-row">
        <button className="step-trigger" onClick={() => toggleStep(keyId)}>
          {isRunning ? (
            <Loader2 size={13} className="spin-icon" style={{ color: "var(--accent-blue)", flexShrink: 0 }} />
          ) : isOpen ? (
            <ChevronDown size={13} style={{ flexShrink: 0 }} />
          ) : (
            <ChevronRight size={13} style={{ flexShrink: 0 }} />
          )}
          {isRunning ? (
            <Wrench size={12.5} style={{ opacity: 0.72, flexShrink: 0 }} />
          ) : isFailed ? (
            <X size={13} style={{ color: "var(--accent-danger)", flexShrink: 0 }} />
          ) : (
            <CheckCircle2
              size={12.5}
              style={{ color: "var(--accent-emerald)", opacity: 0.88, flexShrink: 0 }}
            />
          )}
          <span
            style={{
              color: isFailed ? "var(--accent-danger)" : "inherit",
              overflow: "hidden",
              textOverflow: "ellipsis",
              whiteSpace: "nowrap",
            }}
          >
            {friendlyToolLabel(tc)}
          </span>
          {tc.digest && !isRunning && (
            <span className="tool-digest-pill tabular">{tc.digest}</span>
          )}
          {typeof tc.elapsed_ms === "number" && tc.elapsed_ms >= 200 && !isRunning && (
            <span
              className="mono tabular"
              style={{ fontSize: "10.5px", opacity: 0.55, flexShrink: 0 }}
            >
              {(tc.elapsed_ms / 1000).toFixed(1)}s
            </span>
          )}
          {tc.progress && isRunning && (
            <span style={{ opacity: 0.68, fontSize: "var(--fs-2xs)" }}>
              — {tc.progress}
            </span>
          )}
        </button>

        {isOpen && (
          <div className="step-detail-box mono">
            <div style={{ color: "var(--text-muted)", marginBottom: 4 }}>输入参数</div>
            <pre style={{ margin: 0, whiteSpace: "pre-wrap" }}>
              {typeof tc.arguments === "string"
                ? tc.arguments
                : JSON.stringify(tc.arguments, null, 2)}
            </pre>
            {tc.output_preview && (
              <>
                <div style={{ color: "var(--text-muted)", margin: "8px 0 4px" }}>
                  返回摘要
                </div>
                <pre
                  style={{
                    margin: 0,
                    whiteSpace: "pre-wrap",
                    color: "var(--text-primary)",
                  }}
                >
                  {tc.output_preview}
                </pre>
              </>
            )}
          </div>
        )}
      </div>
    );
  };

  const renderPlanChecklistCard = (
    steps: PlanStepItem[],
    cardKey: string,
    defaultExpanded: boolean
  ) => {
    if (!steps || steps.length === 0) return null;
    const isOpen = openSteps[cardKey] ?? defaultExpanded;
    const doneCount = steps.filter(
      (s) => s.status === "done" || s.status === "skipped"
    ).length;
    const activeStep =
      steps.find((s) => s.status === "in_progress") ||
      steps.find((s) => s.status === "pending");
    const allDone = doneCount >= steps.length;
    const pct = Math.min(100, Math.round((doneCount / Math.max(1, steps.length)) * 100));

    return (
      <div key={cardKey} className="harness-plan-card">
        <button className="harness-plan-header" onClick={() => toggleStep(cardKey)}>
          <div
            style={{
              display: "flex",
              alignItems: "center",
              gap: 8,
              minWidth: 0,
              flex: 1,
            }}
          >
            {allDone ? (
              <CheckCircle2
                size={14}
                style={{ color: "var(--accent-emerald)", flexShrink: 0 }}
              />
            ) : (
              <Loader2
                size={13.5}
                className="spin-icon"
                style={{ color: "var(--accent-blue)", flexShrink: 0 }}
              />
            )}
            <span style={{ fontWeight: 600, flexShrink: 0 }}>
              {allDone ? "阶段计划已完成" : "阶段执行进度"}
            </span>
            {activeStep && !allDone && (
              <span
                style={{
                  color: "var(--text-secondary)",
                  overflow: "hidden",
                  textOverflow: "ellipsis",
                  whiteSpace: "nowrap",
                }}
              >
                · {activeStep.title}
              </span>
            )}
          </div>

          <div
            style={{
              display: "flex",
              alignItems: "center",
              gap: 7,
              flexShrink: 0,
            }}
          >
            <span
              className="mono tabular"
              style={{
                fontSize: "11px",
                color: allDone ? "var(--accent-emerald)" : "var(--text-secondary)",
                fontWeight: 600,
              }}
            >
              {doneCount}/{steps.length}
            </span>
            {isOpen ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
          </div>
        </button>

        <div className="harness-plan-bar-track">
          <div className="harness-plan-bar-fill" style={{ width: `${pct}%` }} />
        </div>

        {isOpen && (
          <div className="harness-plan-list">
            {steps.map((st, idx) => {
              const isStepDone = st.status === "done";
              const isStepRunning = st.status === "in_progress";
              const isStepFailed = st.status === "failed";
              return (
                <div key={idx} className="harness-plan-step">
                  {isStepDone ? (
                    <CheckCircle2
                      size={13}
                      style={{ color: "var(--accent-emerald)", flexShrink: 0 }}
                    />
                  ) : isStepRunning ? (
                    <Loader2
                      size={13}
                      className="spin-icon"
                      style={{ color: "var(--accent-blue)", flexShrink: 0 }}
                    />
                  ) : isStepFailed ? (
                    <X
                      size={13}
                      style={{ color: "var(--accent-danger)", flexShrink: 0 }}
                    />
                  ) : (
                    <span
                      style={{
                        width: 11,
                        height: 11,
                        margin: "0 1px",
                        borderRadius: "50%",
                        border: "1.5px solid var(--border-strong)",
                        flexShrink: 0,
                      }}
                    />
                  )}
                  <span
                    style={{
                      color: isStepDone
                        ? "var(--text-secondary)"
                        : isStepRunning
                        ? "var(--text-primary)"
                        : "var(--text-muted)",
                      fontWeight: isStepRunning ? 500 : 400,
                    }}
                  >
                    {st.title}
                  </span>
                </div>
              );
            })}
          </div>
        )}
      </div>
    );
  };

  const renderNarrativeRow = (
    seg: Extract<TurnTimelineSegment, { kind: "narrative" }>,
    keyId: string
  ) => {
    if (!seg.text || !seg.text.trim()) return null;
    const badgeLabel =
      seg.phase_badge ||
      (seg.source === "milestone"
        ? "系统校验"
        : seg.source === "commentary"
        ? "阶段说明"
        : "阶段小结");
    return (
      <div key={keyId} className="status-narrative-row">
        <span className="status-narrative-badge">{badgeLabel}</span>
        <span style={{ flex: 1, minWidth: 0, whiteSpace: "pre-wrap" }}>{seg.text}</span>
      </div>
    );
  };

  const renderApprovalPrompt = (convId: string, pa: PendingApprovalItem) => {
    const editing = !!showApprovalEditor[pa.id];
    const jsonDraft =
      editingApproval[pa.id] ?? JSON.stringify(pa.arguments || {}, null, 2);

    return (
      <div
        key={pa.id}
        style={{
          marginTop: 6,
          padding: "14px 16px",
          borderRadius: 13,
          background: "var(--bg-elevated)",
          border: "1px solid var(--border-strong)",
          maxWidth: 540,
        }}
      >
        <div
          style={{
            display: "flex",
            alignItems: "center",
            gap: 8,
            fontSize: "var(--fs-sm)",
            fontWeight: 600,
          }}
        >
          <ShieldAlert size={15} style={{ color: "var(--accent-amber)" }} />
          <span>需要确认高算力 / 远程操作：`{pa.tool}`</span>
        </div>
        {pa.reason && (
          <div
            style={{
              fontSize: "var(--fs-xs)",
              color: "var(--text-secondary)",
              marginTop: 5,
              lineHeight: 1.55,
            }}
          >
            {pa.reason}
          </div>
        )}

        {editing && (
          <textarea
            className="form-input mono"
            style={{
              height: 92,
              padding: 9,
              marginTop: 9,
              fontSize: "var(--fs-xs)",
              resize: "vertical",
            }}
            value={jsonDraft}
            onChange={(e) =>
              setEditingApproval((p) => ({ ...p, [pa.id]: e.target.value }))
            }
          />
        )}

        <div style={{ display: "flex", alignItems: "center", gap: 8, marginTop: 11 }}>
          <button
            className="primary-btn"
            style={{ height: 29 }}
            disabled={busy}
            onClick={() => {
              if (editing) {
                try {
                  onApproveToolDecision(convId, pa.id, "edit", JSON.parse(jsonDraft));
                } catch {
                  onNotify("error", "JSON 参数格式有误，请检查括号与引号");
                }
              } else {
                onApproveToolDecision(convId, pa.id, "approve");
              }
            }}
          >
            <Check size={13} />
            <span>{editing ? "按修改批准" : "批准执行"}</span>
          </button>
          <button
            className="ghost-pill"
            onClick={() =>
              setShowApprovalEditor((p) => ({ ...p, [pa.id]: !editing }))
            }
          >
            {editing ? "收起参数" : "编辑参数"}
          </button>
          <button
            className="ghost-pill"
            disabled={busy}
            onClick={() =>
              onApproveToolDecision(
                convId,
                pa.id,
                "reject",
                undefined,
                "暂不启用云端节点，保留本机 Bob 结果。"
              )
            }
          >
            拒绝
          </button>
        </div>
      </div>
    );
  };

  const previewThumb = resolveArtifactUrl(space?.preview_url);
  const msQuery = modelSearch.trim().toLowerCase();
  const showLiveStream = isStreaming ?? Boolean(liveRunId);

  return (
    <main className="agent-pane">
      {/* Top Bar with Project & Multi-Conversation Switcher (Works even when Left Sidebar is collapsed!) */}
      <header className="agent-topbar">
        <div
          style={{
            display: "flex",
            alignItems: "center",
            gap: 6,
            minWidth: 0,
            position: "relative",
          }}
        >
          {sidebarCollapsed && (
            <button
              className="icon-btn"
              title="展开项目与对话侧栏"
              onClick={onExpandSidebar}
            >
              <PanelLeftOpen size={16} strokeWidth={1.7} />
            </button>
          )}

          {/* Clickable Project / Conversation Breadcrumb Dropdown */}
          <button
            className="icon-btn"
            style={{
              height: 32,
              padding: "0 10px",
              gap: 7,
              minWidth: 0,
              flexShrink: 1,
              maxWidth: "min(440px, 48vw)",
            }}
            title="点击切换当前项目下的多个对话或切换项目"
            onClick={() => setShowTopThreadMenu((v) => !v)}
          >
            <FolderOpen size={14} style={{ opacity: 0.72, flexShrink: 0 }} />
            {space && (
              <span
                style={{
                  color: "var(--text-secondary)",
                  fontSize: "var(--fs-xs)",
                  overflow: "hidden",
                  textOverflow: "ellipsis",
                  whiteSpace: "nowrap",
                }}
              >
                {space.title}
              </span>
            )}
            <span style={{ color: "var(--text-muted)", flexShrink: 0 }}>/</span>
            {activeRun && (
              <Loader2
                size={13.5}
                className="spin-icon"
                style={{ color: "var(--accent-blue)", flexShrink: 0 }}
                aria-label="当前会话正在运行"
              />
            )}
            <span
              style={{
                fontWeight: 600,
                fontSize: "var(--fs-sm)",
                color: "var(--text-primary)",
                overflow: "hidden",
                textOverflow: "ellipsis",
                whiteSpace: "nowrap",
              }}
            >
              {conversationTitle}
            </span>
            <ChevronDown size={12.5} style={{ opacity: 0.6, flexShrink: 0 }} />
          </button>

          {activeRun && (
            <span
              className="phase-status-pill tabular"
              title={`${activeRun.focus_text || activeRun.phase_detail} (保活心跳 #${activeRun.heartbeat_seq})`}
            >
              <span>
                {activeRun.plan_steps && activeRun.plan_steps.length > 0
                  ? `${activeRun.phase_label} ${
                      activeRun.plan_steps.filter((s) => s.status === "done").length
                    }/${activeRun.plan_steps.length}`
                  : activeRun.phase_label}
              </span>
              <span style={{ opacity: 0.72 }}>
                · {Math.max(1, Math.floor((activeRun.elapsed_ms || 0) / 1000))}s
              </span>
            </span>
          )}

          <button
            className="icon-btn"
            style={{ height: 29, padding: "0 9px", whiteSpace: "nowrap", flexShrink: 0 }}
            title="在当前项目下新建对话"
            onClick={onCreateConversation}
          >
            <Plus size={14} style={{ flexShrink: 0 }} />
            <span>新对话</span>
          </button>

          {/* Topbar Project & Conversations Quick Switcher Popover */}
          {showTopThreadMenu && (
            <div
              style={{
                position: "absolute",
                top: 40,
                left: sidebarCollapsed ? 36 : 0,
                width: 320,
                maxHeight: 420,
                overflowY: "auto",
                background: "var(--bg-elevated)",
                border: "1px solid var(--border-strong)",
                borderRadius: 13,
                boxShadow: "var(--shadow-popover)",
                padding: 8,
                zIndex: 50,
              }}
            >
              <div
                style={{
                  padding: "4px 8px 6px",
                  fontSize: "var(--fs-2xs)",
                  fontWeight: 600,
                  color: "var(--text-muted)",
                  display: "flex",
                  justifyContent: "space-between",
                  alignItems: "center",
                }}
              >
                <span>当前项目对话 ({conversations.length})</span>
                <button
                  className="ghost-pill"
                  style={{ height: 22, padding: "0 8px", fontSize: "var(--fs-2xs)" }}
                  onClick={() => {
                    setShowTopThreadMenu(false);
                    onCreateConversation();
                  }}
                >
                  <Plus size={11} />
                  <span>新建对话</span>
                </button>
              </div>
              {conversations.map((c) => {
                const isRunningConv = Boolean(activeRunsByConv[c.id]);
                return (
                  <div
                    key={c.id}
                    className={`nav-item ${c.id === activeConversationId ? "active" : ""}`}
                    style={{ padding: "6px 10px" }}
                    onClick={() => {
                      setShowTopThreadMenu(false);
                      if (space) onSelectSpaceAndConversation(space.space_id, c.id);
                    }}
                  >
                    <div
                      style={{
                        display: "flex",
                        alignItems: "center",
                        gap: 7,
                        overflow: "hidden",
                      }}
                    >
                      {isRunningConv ? (
                        <Loader2
                          size={12.5}
                          className="spin-icon"
                          style={{ flexShrink: 0, color: "var(--accent-blue)" }}
                        />
                      ) : (
                        <MessageSquare size={12.5} style={{ flexShrink: 0, opacity: 0.7 }} />
                      )}
                      <span
                        style={{
                          overflow: "hidden",
                          textOverflow: "ellipsis",
                          whiteSpace: "nowrap",
                        }}
                      >
                        {c.title}
                      </span>
                    </div>
                    {c.id === activeConversationId && <Check size={13} />}
                  </div>
                );
              })}

              {spaces.length > 1 && (
                <>
                  <div
                    style={{
                      borderTop: "1px solid var(--border-subtle)",
                      margin: "6px 0 4px",
                      padding: "6px 8px 2px",
                      fontSize: "var(--fs-2xs)",
                      fontWeight: 600,
                      color: "var(--text-muted)",
                    }}
                  >
                    切换其他项目
                  </div>
                  {spaces
                    .filter((s) => s.id !== space?.space_id)
                    .map((s) => (
                      <div
                        key={s.id}
                        className="nav-item"
                        style={{ padding: "6px 10px" }}
                        onClick={() => {
                          setShowTopThreadMenu(false);
                          onSelectSpaceAndConversation(s.id);
                        }}
                      >
                        <span
                          style={{
                            overflow: "hidden",
                            textOverflow: "ellipsis",
                            whiteSpace: "nowrap",
                          }}
                        >
                          {s.title}
                        </span>
                        <span className="domain-tag">{s.cartridge_id === "pcb-eda" ? "PCB" : s.cartridge_id === "vibe-blood" ? "Blood" : "3D"}</span>
                      </div>
                    ))}
                </>
              )}
            </div>
          )}
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: 7, flexShrink: 0 }}>
          {transportTelemetry &&
            (transportTelemetry.last_ttft_ms || transportTelemetry.total_saved_bytes > 0) && (
              <span
                className="badge-emerald tabular"
                title="增量续传与首 Token 延迟遥测"
              >
                <Zap size={11} />
                {transportTelemetry.last_ttft_ms
                  ? `TTFT ${transportTelemetry.last_ttft_ms}ms`
                  : "增量已就绪"}
                {transportTelemetry.total_saved_bytes > 0 &&
                  ` · 省流 ${(transportTelemetry.total_saved_bytes / 1024).toFixed(1)}KB`}
              </span>
            )}

          {activeTasksCount > 0 && (
            <span className="ghost-pill tabular" style={{ cursor: "default" }}>
              <Loader2 size={12} className="spin-icon" style={{ color: "var(--accent-blue)" }} />
              <span>{activeTasksCount} 后台子任务</span>
            </span>
          )}

          <button
            className="icon-btn"
            title="压缩归档早期上下文 (/compact)"
            onClick={onCompactConversation}
          >
            <Minimize2 size={14} />
          </button>

          <button
            className={`ghost-pill ${artifactOpen ? "active" : ""}`}
            onClick={onToggleArtifact}
            title="展开或收起右侧 3D / 工程画布 (Ctrl+\)"
          >
            <Layers size={13.5} />
            <span>{artifactOpen ? "收起画布" : "打开画布"}</span>
          </button>
        </div>
      </header>

      {/* Main Centered Editorial Conversation Stream */}
      <div
        className="chat-scroll"
        onClick={() => {
          if (showTopThreadMenu) setShowTopThreadMenu(false);
        }}
      >
        <div className="chat-column">
          {/* Clean Centered Empty State */}
          {messages.length === 0 && !showLiveStream && (
            <div
              style={{
                marginTop: "7vh",
                display: "flex",
                flexDirection: "column",
                gap: 24,
              }}
            >
              <div>
                <div
                  style={{
                    width: 40,
                    height: 40,
                    borderRadius: 11,
                    background: "var(--bg-elevated)",
                    border: "1px solid var(--border-subtle)",
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "center",
                    marginBottom: 18,
                  }}
                >
                  <Box size={20} strokeWidth={1.7} />
                </div>
                <h1
                  style={{
                    margin: 0,
                    fontSize: "var(--fs-hero)",
                    fontWeight: 600,
                    letterSpacing: "-0.022em",
                    lineHeight: 1.28,
                  }}
                >
                  今天想构建或渲染什么？
                </h1>
                <p
                  style={{
                    margin: "8px 0 0",
                    color: "var(--text-secondary)",
                    fontSize: "var(--fs-base)",
                    lineHeight: 1.65,
                  }}
                >
                  当前项目：<strong>{space?.title || "3D 工作区"}</strong> · 支持在一个项目下开启多个独立对话协同迭代模型与动画。
                </p>
              </div>

              {providers.length === 0 && (
                <div
                  style={{
                    padding: "13px 16px",
                    borderRadius: 13,
                    background: "var(--bg-elevated)",
                    border: "1px solid var(--border-strong)",
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 12,
                    flexWrap: "wrap",
                  }}
                >
                  <div
                    style={{
                      display: "flex",
                      alignItems: "center",
                      gap: 10,
                      fontSize: "var(--fs-sm)",
                    }}
                  >
                    <KeyRound size={15} style={{ color: "var(--text-secondary)" }} />
                    <span>
                      {detectedLocalClis.length > 0
                        ? `检测到本机凭据 ${detectedLocalClis[0].source_label}`
                        : "接入 OpenCode Go (增量加速) / MiniMax / Codex OAuth / Claude 以启用自主 Agent"}
                    </span>
                  </div>
                  {detectedLocalClis.length > 0 ? (
                    <button
                      className="primary-btn"
                      style={{ height: 29 }}
                      onClick={() => onImportLocalCliAndRetry(detectedLocalClis[0].source_id)}
                    >
                      一键接入 {detectedLocalClis[0].detected_model}
                    </button>
                  ) : (
                    <button
                      className="primary-btn"
                      style={{ height: 29 }}
                      onClick={() => onOpenSettings("models")}
                    >
                      配置模型渠道
                    </button>
                  )}
                </div>
              )}

              <div
                style={{
                  display: "grid",
                  gridTemplateColumns: "repeat(auto-fit, minmax(260px, 1fr))",
                  gap: 12,
                }}
              >
                {STARTER_PROMPTS.map((item, idx) => (
                  <button
                    key={idx}
                    onClick={() => onSendPrompt(item.prompt, false)}
                    style={{
                      textAlign: "left",
                      padding: "13px 16px",
                      borderRadius: 13,
                      background: "var(--bg-elevated)",
                      border: "1px solid var(--border-subtle)",
                      color: "var(--text-primary)",
                      cursor: "pointer",
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                      gap: 12,
                      fontFamily: "inherit",
                      transition: "border-color 0.14s ease, background 0.14s ease",
                    }}
                  >
                    <div>
                      <div style={{ fontSize: "var(--fs-sm)", fontWeight: 500 }}>
                        {item.title}
                      </div>
                      <div
                        style={{
                          fontSize: "var(--fs-2xs)",
                          color: "var(--text-muted)",
                          marginTop: 3,
                        }}
                      >
                        {item.subtitle}
                      </div>
                    </div>
                    <ArrowRight
                      size={14}
                      style={{ color: "var(--text-muted)", flexShrink: 0 }}
                    />
                  </button>
                ))}
              </div>
            </div>
          )}

          {/* Conversation Turns */}
          {messages.map((m, idx) => {
            if (m.role === "user") {
              const isEditingThis = editingUserMsgId === m.id;
              return (
                <div
                  key={m.id}
                  className="user-turn"
                  style={{ flexDirection: "column", alignItems: "flex-end", gap: 5 }}
                >
                  {isEditingThis ? (
                    <div
                      style={{
                        width: "min(92%, 600px)",
                        padding: 12,
                        borderRadius: 16,
                        background: "var(--bg-elevated)",
                        border: "1px solid var(--border-focus)",
                        display: "flex",
                        flexDirection: "column",
                        gap: 8,
                      }}
                    >
                      <textarea
                        className="composer-textarea"
                        style={{ minHeight: 68 }}
                        value={editingUserText}
                        onChange={(e) => setEditingUserText(e.target.value)}
                        autoFocus
                      />
                      <div style={{ display: "flex", justifyContent: "flex-end", gap: 6 }}>
                        <button
                          className="ghost-pill"
                          onClick={() => setEditingUserMsgId(null)}
                        >
                          取消
                        </button>
                        <button
                          className="primary-btn"
                          style={{ height: 28 }}
                          disabled={busy || !editingUserText.trim()}
                          onClick={() => {
                            const txt = editingUserText.trim();
                            setEditingUserMsgId(null);
                            if (txt) onEditAndResend(m.id, txt);
                          }}
                        >
                          保存并重新生成
                        </button>
                      </div>
                    </div>
                  ) : (
                    <>
                      <div className="user-bubble">{m.content_text}</div>
                      <div className="turn-action-bar">
                        <button
                          className="icon-btn"
                          style={{ height: 23, padding: "0 6px", fontSize: "var(--fs-2xs)" }}
                          title="复制提问内容"
                          onClick={() => copyMessage(m.id, m.content_text)}
                        >
                          {copiedMsgId === m.id ? <Check size={11.5} /> : <Copy size={11.5} />}
                        </button>
                        <button
                          className="icon-btn"
                          style={{ height: 23, padding: "0 6px", fontSize: "var(--fs-2xs)" }}
                          title="编辑此消息并从此处重新生成"
                          disabled={busy}
                          onClick={() => {
                            setEditingUserMsgId(m.id);
                            setEditingUserText(m.content_text);
                          }}
                        >
                          <Pencil size={11.5} />
                          <span>编辑</span>
                        </button>
                      </div>
                    </>
                  )}
                </div>
              );
            }

            const thinkKey = `think_${m.id}`;
            const verifierKey = `ver_${m.id}`;
            const detectedClis = m.token_usage?.detected_local_clis || [];
            const precedingUser = [...messages.slice(0, idx)]
              .reverse()
              .find((x) => x.role === "user");
            const totalTok =
              (m.token_usage?.input_tokens || 0) + (m.token_usage?.output_tokens || 0);

            const mutatedScene =
              m.tool_calls?.some((t) =>
                [
                  "evaluate_workspace_script",
                  "execute_ptc_js",
                  "ws_run_code",
                  "aesthetic_sculptor",
                  "cinematographer_animator",
                  "spawn_parallel_speculative_fork",
                  "tool_invoke",
                ].includes(t.name)
              ) || !!m.verifier_report;

            return (
              <div key={m.id} className="agent-turn">
                {/* Chronologically Interleaved Segmented Thinking & Tool Step Timeline */}
                {((m.timeline_segments && m.timeline_segments.length > 0) ||
                  m.thinking_text ||
                  (m.tool_calls && m.tool_calls.length > 0) ||
                  m.verifier_report) && (
                  <div className="step-trace-list">
                    {m.timeline_segments && m.timeline_segments.length > 0 ? (
                      (() => {
                        const thinkCount = m.timeline_segments.filter(
                          (s) => s.kind === "thinking" && s.text.trim().length > 0
                        ).length;
                        let seenThink = 0;
                        return m.timeline_segments.map((seg: TurnTimelineSegment, sIdx: number) => {
                          if (seg.kind === "plan") {
                            return renderPlanChecklistCard(
                              seg.steps,
                              `m${m.id}_plan_${sIdx}`,
                              false
                            );
                          }
                          if (seg.kind === "narrative") {
                            return renderNarrativeRow(
                              seg,
                              `m${m.id}_${seg.segment_id || `nar_${sIdx}`}`
                            );
                          }
                          if (seg.kind === "thinking") {
                            if (!seg.text.trim()) return null;
                            seenThink += 1;
                            const segKey = `m${m.id}_${seg.segment_id || sIdx}`;
                            const segTitle =
                              thinkCount > 1
                                ? `已思考 · 第 ${seenThink} 段 (${m.model_used || "Agent"})`
                                : `已思考推理 (${m.model_used || "Agent"})`;
                            return (
                              <div key={segKey} className="step-row">
                                <button
                                  className="step-trigger"
                                  onClick={() => toggleStep(segKey)}
                                >
                                  {openSteps[segKey] ? (
                                    <ChevronDown size={13} />
                                  ) : (
                                    <ChevronRight size={13} />
                                  )}
                                  <Sparkles size={12.5} style={{ opacity: 0.75, flexShrink: 0 }} />
                                  <span>{segTitle}</span>
                                </button>
                                {openSteps[segKey] && (
                                  <div
                                    className="step-detail-box"
                                    style={{ whiteSpace: "pre-wrap" }}
                                  >
                                    {seg.text}
                                  </div>
                                )}
                              </div>
                            );
                          }
                          return renderStepRow(
                            {
                              id: seg.id,
                              name: seg.name,
                              arguments: seg.arguments,
                              status: seg.status,
                              progress: seg.progress,
                              digest: seg.digest,
                              elapsed_ms: seg.elapsed_ms,
                              output_preview: seg.output_preview,
                            },
                            `m${m.id}_${seg.id}`
                          );
                        });
                      })()
                    ) : (
                      <>
                        {m.thinking_text && (
                          <div className="step-row">
                            <button
                              className="step-trigger"
                              onClick={() => toggleStep(thinkKey)}
                            >
                              {openSteps[thinkKey] ? (
                                <ChevronDown size={13} />
                              ) : (
                                <ChevronRight size={13} />
                              )}
                              <Sparkles size={12.5} style={{ opacity: 0.75, flexShrink: 0 }} />
                              <span>已思考推理 ({m.model_used || "Agent"})</span>
                            </button>
                            {openSteps[thinkKey] && (
                              <div
                                className="step-detail-box"
                                style={{ whiteSpace: "pre-wrap" }}
                              >
                                {m.thinking_text}
                              </div>
                            )}
                          </div>
                        )}
                        {m.tool_calls?.map((tc) => renderStepRow(tc, `m${m.id}_${tc.id}`))}
                      </>
                    )}

                    {m.verifier_report && (
                      <div className="step-row">
                        <button
                          className="step-trigger tabular"
                          onClick={() => toggleStep(verifierKey)}
                        >
                          {openSteps[verifierKey] ? (
                            <ChevronDown size={13} />
                          ) : (
                            <ChevronRight size={13} />
                          )}
                          <ShieldCheck
                            size={13}
                            style={{
                              flexShrink: 0,
                              color: m.verifier_report.passed
                                ? "var(--accent-emerald)"
                                : "var(--accent-amber)",
                            }}
                          />
                          <span
                            style={{
                              color: m.verifier_report.passed
                                ? "var(--accent-emerald)"
                                : "var(--accent-amber)",
                              fontWeight: 500,
                            }}
                          >
                            {m.verifier_report.passed
                              ? "四视图对抗终审通过"
                              : "终审拦截反馈"}{" "}
                            · {Math.round((m.verifier_report.quality_score || 0) * 100)}%
                          </span>
                        </button>
                        {openSteps[verifierKey] && (
                          <div className="step-detail-box">
                            <div style={{ whiteSpace: "pre-wrap", marginBottom: 10 }}>
                              {m.verifier_report.critique}
                            </div>
                            {m.verifier_report.contact_sheet_url && (
                              <img
                                src={
                                  resolveArtifactUrl(
                                    m.verifier_report.contact_sheet_url
                                  ) || ""
                                }
                                alt="4-View Contact Sheet"
                                style={{
                                  maxWidth: 380,
                                  width: "100%",
                                  borderRadius: 9,
                                  border: "1px solid var(--border-subtle)",
                                }}
                              />
                            )}
                          </div>
                        )}
                      </div>
                    )}
                  </div>
                )}

                {/* Main Editorial Markdown Output */}
                {m.content_text ? (
                  <MarkdownRenderer content={m.content_text} />
                ) : (
                  (m.tool_calls?.length > 0 || m.thinking_text) && (
                    <div
                      style={{
                        padding: "10px 13px",
                        borderRadius: 11,
                        background: "var(--bg-elevated)",
                        border: "1px solid var(--border-strong)",
                        fontSize: "var(--fs-xs)",
                        color: "var(--text-secondary)",
                      }}
                    >
                      ⚡ 本轮已完成上方工具与子智能体步骤，但在生成最终汇总前中断。可点击下方「从断点继续执行」直接衔接已完成成果。
                    </div>
                  )
                )}

                {/* Durable WAL Checkpoint 1-Click Resume Card (Power Outage / Network Drop / Watchdog Protection) */}
                {(() => {
                  const isRecoverable =
                    Boolean(m.token_usage?.recoverable) ||
                    m.regime_used === "InterruptedCheckpoint" ||
                    (!m.content_text?.trim() &&
                      ((m.tool_calls && m.tool_calls.length > 0) ||
                        Boolean(m.thinking_text?.trim()))) ||
                    Boolean(m.content_text?.includes("流式传输中断")) ||
                    Boolean(m.content_text?.includes("从断点继续执行"));
                  if (!isRecoverable || !onResumeCheckpoint) return null;
                  const recRunId =
                    typeof m.token_usage?.recoverable_run_id === "string"
                      ? m.token_usage.recoverable_run_id
                      : undefined;
                  const salvagedCount =
                    typeof m.token_usage?.salvaged_tools === "number"
                      ? m.token_usage.salvaged_tools
                      : m.tool_calls?.length || 0;
                  return (
                    <div
                      style={{
                        marginTop: 10,
                        padding: "11px 14px",
                        borderRadius: 12,
                        background: "var(--bg-elevated)",
                        border: "1px solid var(--border-strong)",
                        display: "flex",
                        alignItems: "center",
                        justifyContent: "space-between",
                        gap: 12,
                        flexWrap: "wrap",
                      }}
                    >
                      <div
                        style={{
                          display: "flex",
                          alignItems: "center",
                          gap: 8,
                          fontSize: "var(--fs-xs)",
                          color: "var(--text-secondary)",
                        }}
                      >
                        <Zap
                          size={14}
                          style={{ color: "var(--accent-amber)", flexShrink: 0 }}
                        />
                        <span>
                          <strong>WAL 断点保护已就绪</strong> · 已保留{" "}
                          <strong>{salvagedCount}</strong> 项已完成工具/子智能体进度
                        </span>
                      </div>
                      <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                        <button
                          className="primary-btn"
                          style={{ height: 29, padding: "0 12px" }}
                          disabled={busy}
                          title="不重复消耗已完成子智能体/检索步骤的 Token，直接从中断处继续完成组装与渲染"
                          onClick={() => onResumeCheckpoint(m.id, recRunId)}
                        >
                          <Zap size={12.5} />
                          <span>从断点继续执行</span>
                        </button>
                        {precedingUser && (
                          <button
                            className="ghost-pill"
                            style={{ height: 29 }}
                            disabled={busy}
                            onClick={() =>
                              onRegenerateFromAssistant(m.id, precedingUser.content_text)
                            }
                          >
                            <RotateCcw size={12} />
                            <span>从头重跑</span>
                          </button>
                        )}
                      </div>
                    </div>
                  );
                })()}

                {/* Claude-Style Clickable Artifact Pill Card */}
                {mutatedScene && space && (
                  <div
                    className="artifact-inline-card"
                    onClick={() => {
                      if (!artifactOpen) onToggleArtifact();
                    }}
                  >
                    <div
                      style={{
                        display: "flex",
                        alignItems: "center",
                        gap: 13,
                        minWidth: 0,
                      }}
                    >
                      {previewThumb && space.cartridge_id === "3d-studio" ? (
                        <img
                          src={previewThumb}
                          alt="3D Preview"
                          style={{
                            width: 44,
                            height: 44,
                            borderRadius: 9,
                            objectFit: "cover",
                            border: "1px solid var(--border-subtle)",
                            flexShrink: 0,
                          }}
                        />
                      ) : (
                        <div
                          style={{
                            width: 42,
                            height: 42,
                            borderRadius: 9,
                            background: "var(--bg-hover)",
                            display: "flex",
                            alignItems: "center",
                            justifyContent: "center",
                            flexShrink: 0,
                          }}
                        >
                          <Box size={18} strokeWidth={1.6} />
                        </div>
                      )}
                      <div style={{ minWidth: 0 }}>
                        <div
                          style={{
                            fontWeight: 500,
                            fontSize: "var(--fs-sm)",
                            overflow: "hidden",
                            textOverflow: "ellipsis",
                            whiteSpace: "nowrap",
                          }}
                        >
                          {space.title}
                        </div>
                        <div
                          className="tabular"
                          style={{
                            fontSize: "var(--fs-xs)",
                            color: "var(--text-muted)",
                            marginTop: 2,
                          }}
                        >
                          {space.watertight_ok ? "WT=ok 闭合流形" : "待修复拓扑"} · Epoch
                          T{space.epochs.topo_epoch}
                        </div>
                      </div>
                    </div>
                    <span
                      style={{
                        fontSize: "var(--fs-xs)",
                        color: "var(--text-secondary)",
                        whiteSpace: "nowrap",
                        flexShrink: 0,
                      }}
                    >
                      {artifactOpen ? "画布已开" : "在画布打开 →"}
                    </span>
                  </div>
                )}

                {/* Assistant Turn Hover Action Bar (Copy / Regenerate / Model & Token Info) */}
                <div className="turn-action-bar">
                  {m.content_text && (
                    <button
                      className="icon-btn"
                      style={{ height: 24, padding: "0 7px", fontSize: "var(--fs-2xs)" }}
                      title="复制回答全文"
                      onClick={() => copyMessage(m.id, m.content_text)}
                    >
                      {copiedMsgId === m.id ? <Check size={12} /> : <Copy size={12} />}
                      <span>{copiedMsgId === m.id ? "已复制" : "复制"}</span>
                    </button>
                  )}
                  {precedingUser && (
                    <button
                      className="icon-btn"
                      style={{ height: 24, padding: "0 7px", fontSize: "var(--fs-2xs)" }}
                      title="使用当前所选模型重新生成此轮回答"
                      disabled={busy}
                      onClick={() =>
                        onRegenerateFromAssistant(m.id, precedingUser.content_text)
                      }
                    >
                      <RotateCcw size={12} />
                      <span>重试</span>
                    </button>
                  )}
                  {m.model_used && (
                    <span
                      className="mono tabular"
                      style={{
                        fontSize: "var(--fs-2xs)",
                        color: "var(--text-muted)",
                        marginLeft: 6,
                      }}
                    >
                      {m.model_used}
                      {totalTok > 0 ? ` · ${totalTok.toLocaleString()} tok` : ""}
                    </span>
                  )}
                </div>

                {/* Quick 1-Click Auth Import if Unconfigured */}
                {detectedClis.length > 0 && providers.length === 0 && (
                  <div
                    style={{
                      display: "flex",
                      gap: 8,
                      flexWrap: "wrap",
                      marginTop: 4,
                    }}
                  >
                    {detectedClis.map((cli) => (
                      <button
                        key={cli.source_id}
                        className="primary-btn"
                        onClick={() =>
                          onImportLocalCliAndRetry(cli.source_id, lastUserPrompt)
                        }
                      >
                        <KeyRound size={13} />
                        <span>一键导入 {cli.source_label} 并继续运行</span>
                      </button>
                    ))}
                  </div>
                )}

                {m.pending_approvals?.map((pa) =>
                  renderApprovalPrompt(m.conversation_id, pa)
                )}
              </div>
            );
          })}

          {/* Live Streaming Active Turn (Step Checklist + Chronologically Segmented Thinking + Status Narratives + Interleaved Tools) */}
          {(showLiveStream || Boolean(activeRun)) && (
            <div className="agent-turn">
              {activeRun?.plan_steps &&
                activeRun.plan_steps.length > 0 &&
                renderPlanChecklistCard(
                  activeRun.plan_steps,
                  `live_plan_${activeRun.run_id}`,
                  true
                )}

              <div className="step-trace-list">
                {activeRun && activeRun.segments.length > 0 ? (
                  (() => {
                    let liveThinkIdx = 0;
                    return activeRun.segments.map((seg, sIdx) => {
                      if (seg.kind === "plan") {
                        return null;
                      }
                      if (seg.kind === "narrative") {
                        return renderNarrativeRow(
                          seg,
                          `live_${activeRun.run_id}_${seg.segment_id || `nar_${sIdx}`}`
                        );
                      }
                      if (seg.kind === "thinking") {
                        if (!seg.text.trim()) return null;
                        liveThinkIdx += 1;
                        const segKey = `live_${activeRun.run_id}_${seg.segment_id || sIdx}`;
                        // Auto-collapse finished earlier thought segments when a tool starts, keeping the active thought expanded!
                        const isOpen = openSteps[segKey] ?? !seg.finished;
                        const charLen = seg.text.length;
                        const charTag =
                          charLen >= 1000
                            ? `${(charLen / 1000).toFixed(1)}k 字`
                            : `${charLen} 字`;
                        const boldMatches = Array.from(
                          seg.text.slice(-1400).matchAll(/\*\*([^*\n]{4,72})\*\*/g)
                        );
                        const latestHeading =
                          boldMatches.length > 0
                            ? boldMatches[boldMatches.length - 1][1].trim()
                            : "";
                        return (
                          <div key={segKey} className="step-row">
                            <button
                              className="step-trigger"
                              onClick={() => toggleStep(segKey)}
                            >
                              {!seg.finished ? (
                                <Loader2
                                  size={13}
                                  className="spin-icon"
                                  style={{ color: "var(--accent-blue)", flexShrink: 0 }}
                                />
                              ) : isOpen ? (
                                <ChevronDown size={13} />
                              ) : (
                                <ChevronRight size={13} />
                              )}
                              {seg.finished && (
                                <Sparkles size={12.5} style={{ opacity: 0.75, flexShrink: 0 }} />
                              )}
                              <span
                                style={{
                                  overflow: "hidden",
                                  textOverflow: "ellipsis",
                                  whiteSpace: "nowrap",
                                }}
                              >
                                {!seg.finished
                                  ? `正在思考 · 第 ${liveThinkIdx} 段${
                                      latestHeading ? ` · ${latestHeading}` : ""
                                    }`
                                  : `已完成第 ${liveThinkIdx} 段思考${
                                      latestHeading ? ` · ${latestHeading}` : ""
                                    }`}
                              </span>
                              <span
                                className="mono tabular"
                                style={{
                                  fontSize: "10.5px",
                                  opacity: 0.58,
                                  flexShrink: 0,
                                  marginLeft: "auto",
                                }}
                              >
                                {charTag}
                              </span>
                            </button>
                            {isOpen && (
                              <div
                                className="step-detail-box"
                                style={{
                                  whiteSpace: "pre-wrap",
                                  maxHeight: !seg.finished ? 210 : 340,
                                  overflowY: "auto",
                                }}
                              >
                                {seg.text}
                              </div>
                            )}
                          </div>
                        );
                      }
                      return renderStepRow(
                        {
                          id: seg.id,
                          name: seg.name,
                          arguments: seg.arguments,
                          status: seg.status,
                          progress: seg.progress,
                          digest: seg.digest,
                          elapsed_ms: seg.elapsed_ms,
                          output_preview: seg.output_preview,
                        },
                        `live_${activeRun.run_id}_${seg.id}`
                      );
                    });
                  })()
                ) : (
                  <>
                    {liveReasoning && (
                      <div className="step-row">
                        <button
                          className="step-trigger"
                          onClick={() => toggleStep("live_think")}
                        >
                          <Loader2
                            size={13}
                            className="spin-icon"
                            style={{ color: "var(--accent-blue)" }}
                          />
                          <span>正在思考…</span>
                        </button>
                        {(openSteps["live_think"] ?? true) && (
                          <div
                            className="step-detail-box"
                            style={{ whiteSpace: "pre-wrap" }}
                          >
                            {liveReasoning}
                          </div>
                        )}
                      </div>
                    )}
                    {liveTools.map((tc) => renderStepRow(tc, `live_${tc.id}`))}
                  </>
                )}
              </div>

              {(activeRun?.live_text || liveText) ? (
                <MarkdownRenderer content={activeRun?.live_text || liveText} />
              ) : (
                <div className="live-focus-banner">
                  <Loader2
                    size={13.5}
                    className="spin-icon"
                    style={{ color: "var(--accent-blue)", flexShrink: 0 }}
                  />
                  <span
                    style={{
                      overflow: "hidden",
                      textOverflow: "ellipsis",
                      whiteSpace: "nowrap",
                    }}
                  >
                    {activeRun
                      ? activeRun.focus_text ||
                        activeRun.phase_detail ||
                        `${activeRun.phase_label}…`
                      : liveRunId
                      ? "正在规划执行步骤…"
                      : "正在连接模型并发送请求…"}
                  </span>
                </div>
              )}
            </div>
          )}

          <div ref={endRef} />
        </div>
      </div>

      {/* Floating Minimalist Composer */}
      <div className="composer-outer">
        <div className="composer-card" style={{ position: "relative" }}>
          {/* Quick Provider & Discovered Model Catalog Switcher Popover */}
          {showModelMenu && (
            <div
              style={{
                position: "absolute",
                bottom: "calc(100% + 10px)",
                left: 0,
                width: 360,
                maxHeight: 420,
                display: "flex",
                flexDirection: "column",
                background: "var(--bg-elevated)",
                border: "1px solid var(--border-strong)",
                borderRadius: 14,
                boxShadow: "var(--shadow-popover)",
                padding: 8,
                zIndex: 35,
              }}
            >
              <div
                style={{
                  padding: "4px 10px 7px",
                  fontSize: "var(--fs-2xs)",
                  fontWeight: 600,
                  color: "var(--text-muted)",
                  display: "flex",
                  justifyContent: "space-between",
                  alignItems: "center",
                }}
              >
                <span>切换主协调模型渠道</span>
                <button
                  className="icon-btn"
                  style={{ height: 20, minWidth: 20, padding: 0 }}
                  onClick={() => setShowModelMenu(false)}
                >
                  <X size={12} />
                </button>
              </div>

              {providers.length > 0 && (
                <div style={{ padding: "0 6px 6px" }}>
                  <input
                    className="form-input"
                    style={{ height: 29, fontSize: "var(--fs-xs)" }}
                    placeholder="过滤已拉取的模型列表…"
                    value={modelSearch}
                    onChange={(e) => setModelSearch(e.target.value)}
                  />
                </div>
              )}

              <div style={{ overflowY: "auto", flex: 1 }}>
                {providers.length === 0 ? (
                  <div
                    style={{
                      padding: "10px",
                      fontSize: "var(--fs-xs)",
                      color: "var(--text-secondary)",
                    }}
                  >
                    尚未连接渠道，可接入 OpenCode Go (增量加速)、MiniMax、ChatGPT OAuth 或 DeepSeek。
                  </div>
                ) : (
                  providers.map((p) => {
                    const cat = providerCatalog.find((c) => c.slug === p.provider_slug);
                    const inc =
                      parseOpts(p.extra_options_json).incremental_mode ??
                      cat?.incremental_default ??
                      false;
                    const merged = Array.from(
                      new Set([
                        p.default_model,
                        ...(p.discovered_models || []),
                        ...(cat?.recommended_models || []),
                      ])
                    ).filter((m) => !msQuery || m.toLowerCase().includes(msQuery));

                    if (merged.length === 0) return null;

                    return (
                      <div key={p.provider_slug} style={{ marginBottom: 6 }}>
                        <div
                          style={{
                            padding: "4px 10px 2px",
                            fontSize: "var(--fs-2xs)",
                            color: "var(--text-muted)",
                            display: "flex",
                            alignItems: "center",
                            justifyContent: "space-between",
                          }}
                        >
                          <span>{p.display_name}</span>
                          {inc && cat?.supports_incremental && (
                            <span style={{ color: "var(--accent-emerald)" }}>⚡增量</span>
                          )}
                        </div>
                        {merged.slice(0, 25).map((mId) => {
                          const selected =
                            activeProviderSlug === p.provider_slug &&
                            activeModelName === mId;
                          const mTags = inferClientModalityTags(
                            p.provider_slug,
                            mId,
                            modelModalityCatalog,
                            p.extra_options_json
                          );
                          return (
                            <div
                              key={`${p.provider_slug}:${mId}`}
                              className={`nav-item ${selected ? "active" : ""}`}
                              style={{ padding: "5.5px 10px" }}
                              onClick={() => {
                                onSelectDirectorBinding(p.provider_slug, mId);
                                setShowModelMenu(false);
                              }}
                            >
                              <div
                                style={{
                                  display: "flex",
                                  alignItems: "center",
                                  gap: 6,
                                  overflow: "hidden",
                                }}
                              >
                                <span
                                  className="mono"
                                  style={{
                                    fontSize: "var(--fs-xs)",
                                    overflow: "hidden",
                                    textOverflow: "ellipsis",
                                  }}
                                >
                                  {mId}
                                </span>
                                {(mTags.includes("image") ||
                                  mTags.includes("video") ||
                                  mTags.includes("audio")) && (
                                  <span
                                    style={{
                                      fontSize: 10,
                                      opacity: 0.78,
                                      whiteSpace: "nowrap",
                                      color: "var(--accent-blue)",
                                    }}
                                    title={`模态标签: ${mTags.join(", ")}`}
                                  >
                                    {mTags.includes("image") ? "图" : ""}
                                    {mTags.includes("video") ? "·视" : ""}
                                    {mTags.includes("audio") ? "·音" : ""}
                                  </span>
                                )}
                              </div>
                              {selected && <Check size={13} />}
                            </div>
                          );
                        })}
                      </div>
                    );
                  })
                )}
              </div>

              <div
                style={{
                  borderTop: "1px solid var(--border-subtle)",
                  marginTop: 4,
                  paddingTop: 5,
                }}
              >
                <div
                  className="nav-item"
                  style={{ color: "var(--text-primary)", fontWeight: 500 }}
                  onClick={() => {
                    setShowModelMenu(false);
                    onOpenSettings("models");
                  }}
                >
                  <div style={{ display: "flex", alignItems: "center", gap: 7 }}>
                    <Plus size={13.5} />
                    <span>拉取厂商完整模型列表 / 管理渠道…</span>
                  </div>
                </div>
              </div>
            </div>
          )}

          {/* Built-in 3D Tools & Parametric Mini-Apps Popover */}
          {showToolsMenu && (
            <div
              style={{
                position: "absolute",
                bottom: "calc(100% + 10px)",
                left: 36,
                width: 350,
                background: "var(--bg-elevated)",
                border: "1px solid var(--border-strong)",
                borderRadius: 14,
                boxShadow: "var(--shadow-popover)",
                padding: 8,
                zIndex: 35,
              }}
            >
              <div
                style={{
                  padding: "4px 10px 7px",
                  fontSize: "var(--fs-2xs)",
                  fontWeight: 600,
                  color: "var(--text-muted)",
                  display: "flex",
                  justifyContent: "space-between",
                  alignItems: "center",
                }}
              >
                <span>内置参数化 Mini-Apps &amp; 快捷工具</span>
                <button
                  className="icon-btn"
                  style={{ height: 20, minWidth: 20, padding: 0 }}
                  onClick={() => setShowToolsMenu(false)}
                >
                  <X size={12} />
                </button>
              </div>
              {miniApps.map((ma) => (
                <div
                  key={ma.slug}
                  className="nav-item"
                  style={{
                    flexDirection: "column",
                    alignItems: "flex-start",
                    gap: 3,
                    padding: "8px 10px",
                  }}
                  onClick={() => {
                    setShowToolsMenu(false);
                    onInstantiateMiniApp(ma.slug);
                  }}
                >
                  <div
                    style={{
                      fontWeight: 500,
                      fontSize: "var(--fs-xs)",
                      color: "var(--text-primary)",
                    }}
                  >
                    {ma.title}
                  </div>
                  <div style={{ fontSize: "var(--fs-2xs)", color: "var(--text-muted)" }}>
                    {ma.description.slice(0, 52)}…
                  </div>
                </div>
              ))}
            </div>
          )}

          {(selectedPartName || isBtwMode || pendingAttachments.length > 0) && (
            <div
              style={{
                display: "flex",
                gap: 6,
                flexWrap: "wrap",
                marginBottom: 8,
              }}
            >
              {pendingAttachments.map((att, idx) => (
                <span
                  key={`${att.public_url}_${idx}`}
                  className="ghost-pill active"
                  style={{ height: 25 }}
                  title={`${att.mime_type} · ${(att.size_bytes / 1024).toFixed(1)} KB`}
                >
                  <Paperclip size={11.5} />
                  <span>
                    {att.media_kind === "image"
                      ? "🖼️ "
                      : att.media_kind === "video"
                      ? "🎬 "
                      : att.media_kind === "audio"
                      ? "🔊 "
                      : ""}
                    {att.filename}
                  </span>
                  <button
                    className="icon-btn"
                    style={{ height: 16, minWidth: 16, padding: 0 }}
                    onClick={() =>
                      setPendingAttachments((p) => p.filter((_, i) => i !== idx))
                    }
                  >
                    <X size={11} />
                  </button>
                </span>
              ))}
              {selectedPartName && (
                <span className="ghost-pill active" style={{ height: 25 }}>
                  <Target size={12} style={{ color: "var(--accent-emerald)" }} />
                  <span>@{selectedPartName}</span>
                  <button
                    className="icon-btn"
                    style={{ height: 16, minWidth: 16, padding: 0 }}
                    onClick={onClearSelectedPart}
                  >
                    <X size={11} />
                  </button>
                </span>
              )}
              {isBtwMode && (
                <span className="ghost-pill active" style={{ height: 25 }}>
                  <MessageSquareDashed size={12} />
                  <span>/btw 只读并发提问（不改动当前场景）</span>
                  <button
                    className="icon-btn"
                    style={{ height: 16, minWidth: 16, padding: 0 }}
                    onClick={() => setIsBtwMode(false)}
                  >
                    <X size={11} />
                  </button>
                </span>
              )}
            </div>
          )}

          <textarea
            ref={textareaRef}
            className="composer-textarea"
            rows={1}
            value={input}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                handleSend();
              }
            }}
            placeholder={
              isBtwMode
                ? "输入只读问题 (Enter 发送)..."
                : "描述想要建模、绑定动画或优化的 3D 场景... (Enter 发送，Shift+Enter 换行)"
            }
          />

          <div className="composer-toolbar">
            <div style={{ display: "flex", alignItems: "center", gap: 4, flexWrap: "wrap" }}>
              <button
                className={`ghost-pill ${showModelMenu ? "active" : ""}`}
                style={{ border: "none", padding: "0 9px", gap: 6 }}
                title="点击快速切换模型或拉取厂商模型列表"
                onClick={() => {
                  setShowToolsMenu(false);
                  setShowModelMenu((s) => !s);
                }}
              >
                <Cpu size={13.5} />
                <span className="mono">{activeModelName}</span>
                {(activeModalityTags.includes("image") ||
                  activeModalityTags.includes("video") ||
                  activeModalityTags.includes("audio")) && (
                  <span
                    style={{
                      fontSize: "var(--fs-2xs)",
                      color: "var(--accent-blue)",
                      opacity: 0.9,
                    }}
                    title={`当前模型支持模态标签: ${activeModalityTags.join(", ")}`}
                  >
                    {[
                      activeModalityTags.includes("image") ? "图" : null,
                      activeModalityTags.includes("video") ? "视" : null,
                      activeModalityTags.includes("audio") ? "音" : null,
                    ]
                      .filter(Boolean)
                      .join("/")}
                  </span>
                )}
                {activeIncrementalOn && activeCatalogEntry?.supports_incremental && (
                  <span
                    style={{
                      display: "inline-flex",
                      alignItems: "center",
                      gap: 2,
                      color: "var(--accent-emerald)",
                      fontSize: "var(--fs-2xs)",
                    }}
                    title="增量上下文续传已启用 (加速首 Token 延迟 & 节省流量)"
                  >
                    <Zap size={11.5} />
                    <span>增量</span>
                  </span>
                )}
                {policy?.aesthetic_protection_lock && (
                  <ShieldCheck
                    size={12.5}
                    style={{ color: "var(--accent-emerald)" }}
                  />
                )}
                <ChevronDown size={12} style={{ opacity: 0.6 }} />
              </button>

              <button
                className={`icon-btn ${showToolsMenu ? "active" : ""}`}
                title="内置 3D 参数化组件与工具箱"
                onClick={() => {
                  setShowModelMenu(false);
                  setShowToolsMenu(!showToolsMenu);
                }}
              >
                <Blocks size={15} />
              </button>

              <button
                className="icon-btn"
                style={{ padding: "0 7px", gap: 4 }}
                title="打开 Skills 技能库、GitHub 插件安装与 WebXtract 联网工作台"
                onClick={() => {
                  setShowModelMenu(false);
                  setShowToolsMenu(false);
                  onOpenExtensions("skills");
                }}
              >
                <Puzzle size={14.5} />
                <span style={{ fontSize: "var(--fs-2xs)" }}>
                  Skills ({skillsCount})
                  {pluginsCount > 0 ? ` · 插件 (${pluginsCount})` : ""}
                </span>
              </button>

              <input
                ref={fileInputRef}
                type="file"
                multiple
                accept="image/*,video/*,audio/*,.pdf,.glb,.stl,.obj"
                style={{ display: "none" }}
                onChange={(e) => void handleFilesSelected(e.target.files)}
              />
              <button
                className={`icon-btn ${pendingAttachments.length > 0 ? "active" : ""}`}
                disabled={uploadingMedia}
                title="上传图片、渲染图、视频 (.mp4) 或音频 (.wav/.mp3) 让 Agent 按模型模态标签分析"
                onClick={() => fileInputRef.current?.click()}
              >
                {uploadingMedia ? (
                  <Loader2 size={14.5} className="spin-icon" />
                ) : (
                  <Paperclip size={14.5} />
                )}
              </button>

              <button
                className={`icon-btn ${isBtwMode ? "active" : ""}`}
                title="切换 /btw 并发旁路问答"
                onClick={() => setIsBtwMode(!isBtwMode)}
              >
                <MessageSquareDashed size={15} />
              </button>
            </div>

            <div>
              {(activeRun?.run_id || liveRunId) && !isBtwMode ? (
                <button
                  className="send-circle-btn"
                  title="停止当前生成"
                  onClick={() => onStopRun((activeRun?.run_id || liveRunId)!)}
                >
                  <Square size={12} fill="currentColor" />
                </button>
              ) : (
                <button
                  className="send-circle-btn"
                  disabled={
                    (!input.trim() && pendingAttachments.length === 0) ||
                    (!isBtwMode && busy)
                  }
                  title="发送 (Enter)"
                  onClick={handleSend}
                >
                  <ArrowUp size={15} strokeWidth={2.2} />
                </button>
              )}
            </div>
          </div>
        </div>
      </div>
    </main>
  );
};
