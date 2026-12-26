import React, { useEffect, useRef, useState } from "react";
import { CheckCircle2, Info, X, XCircle } from "lucide-react";
import {
  apiGet,
  apiPost,
  getApiBaseUrl,
  openAgentEventStream,
  resolveArtifactUrl,
} from "./api/client";
import { AgentThreadView } from "./components/AgentThreadView";
import { ArtifactStudioDrawer } from "./components/ArtifactStudioDrawer";
import { ExtensionsModal } from "./components/ExtensionsModal";
import { SettingsModal } from "./components/SettingsModal";
import { SidebarRail } from "./components/SidebarRail";
import {
  BunnyTaskRecord,
  ConversationRecord,
  DetectedLocalCliAuth,
  FastColabStatusReport,
  IncrementalTransportTelemetry,
  LiveRunSnapshot,
  MiniAppRecord,
  PluginManifest,
  ProviderCatalogEntry,
  ProviderSummary,
  RoutingPolicyState,
  SkillSummary,
  SpaceSummary,
  SpaceView,
  StudioMessageRecord,
  ToastNotice,
  ToolCallTrace,
  TurnTimelineSegment,
  UploadedMediaAttachment,
} from "./types";

export default function App() {
  const [theme, setTheme] = useState<"dark" | "light">(() => {
    const saved = window.localStorage.getItem("omnirattle_theme");
    return saved === "light" ? "light" : "dark";
  });
  const [apiBaseUrl, setApiBase] = useState(getApiBaseUrl());
  const [apiConnected, setApiConnected] = useState(false);

  // Clean Layout & Resizable Split Drawer State
  const [sidebarCollapsed, setSidebarCollapsed] = useState(false);
  const [artifactOpen, setArtifactOpen] = useState(false);
  const [artifactMaximized, setArtifactMaximized] = useState(false);
  const [drawerWidth, setDrawerWidth] = useState<number>(() => {
    const saved = Number(window.localStorage.getItem("omnirattle_drawer_width"));
    return saved >= 380 && saved <= 1100
      ? saved
      : Math.min(640, Math.max(460, Math.round(window.innerWidth * 0.45)));
  });
  const [isDraggingSplit, setIsDraggingSplit] = useState(false);
  const [settingsTab, setSettingsTab] = useState<string | null>(null);
  const [extensionsTab, setExtensionsTab] = useState<
    "skills" | "plugins" | "webxtract" | null
  >(null);
  const [toasts, setToasts] = useState<ToastNotice[]>([]);

  // Domain Data State
  const [spaces, setSpaces] = useState<SpaceSummary[]>([]);
  const [space, setSpace] = useState<SpaceView | null>(null);
  const [conversations, setConversations] = useState<ConversationRecord[]>([]);
  const [conversationsBySpace, setConversationsBySpace] = useState<
    Record<number, ConversationRecord[]>
  >({});
  const [activeConversationId, setActiveConversationId] = useState("");
  const [messages, setMessages] = useState<StudioMessageRecord[]>([]);
  const [bunnyTasks, setBunnyTasks] = useState<BunnyTaskRecord[]>([]);
  const [miniApps, setMiniApps] = useState<MiniAppRecord[]>([]);
  const [skills, setSkills] = useState<SkillSummary[]>([]);
  const [installedPlugins, setInstalledPlugins] = useState<PluginManifest[]>([]);
  const [providers, setProviders] = useState<ProviderSummary[]>([]);
  const [providerCatalog, setProviderCatalog] = useState<ProviderCatalogEntry[]>([]);
  const [modelModalityCatalog, setModelModalityCatalog] = useState<
    Record<string, string[]>
  >({});
  const [transportTelemetry, setTransportTelemetry] =
    useState<IncrementalTransportTelemetry | null>(null);
  const [fastcolabStatus, setFastcolabStatus] = useState<FastColabStatusReport | null>(
    null
  );
  const [detectedLocalClis, setDetectedLocalClis] = useState<DetectedLocalCliAuth[]>([]);
  const [policy, setPolicy] = useState<RoutingPolicyState | null>(null);
  const [computeNodes, setComputeNodes] = useState<any[]>([]);
  const [colabJobs, setColabJobs] = useState<any[]>([]);

  // 3D Studio & Choreography Timeline Co-Editor State
  const [scriptDraft, setScriptDraft] = useState("");
  const [selectedPartName, setSelectedPartName] = useState<string | null>(null);
  const [frame, setFrame] = useState(0);
  const [totalFrames, setTotalFrames] = useState(1);
  const [playbackSpeed, setPlaybackSpeed] = useState(1);
  const [isPlaying, setIsPlaying] = useState(false);

  const syncTotalFramesFromScript = (scriptText?: string | null) => {
    const fm = /frames\s*=\s*(\d+)/.exec(scriptText || "");
    const parsed = fm ? Math.max(1, parseInt(fm[1], 10)) : 1;
    setTotalFrames(parsed);
    if (parsed <= 1) {
      setIsPlaying(false);
      setFrame(0);
    }
  };

  // Per-Conversation Deterministic Run State Machine & Keep-Alive Snapshots (supports concurrent conversations!)
  const [activeRunsByConv, setActiveRunsByConv] = useState<
    Record<string, LiveRunSnapshot>
  >({});
  const [busyMedia, setBusyMedia] = useState(false);
  const [btwBusyConvId, setBtwBusyConvId] = useState<string | null>(null);

  const activeSpaceIdRef = useRef<number>(1);
  const activeConvIdRef = useRef<string>("");
  const activeRunsRef = useRef<Record<string, LiveRunSnapshot>>({});
  activeRunsRef.current = activeRunsByConv;
  const messagesCacheRef = useRef<Record<string, StudioMessageRecord[]>>({});
  const spaceCacheRef = useRef<Record<number, SpaceView>>({});
  const prefetchingConvsRef = useRef<Set<string>>(new Set());
  const switchSeqRef = useRef<number>(0);

  const pushToast = (kind: "success" | "error" | "info", text: string) => {
    const id = `${Date.now()}_${Math.random().toString(36).slice(2, 7)}`;
    setToasts((prev) => [...prev.slice(-3), { id, kind, text }]);
    setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, 4200);
  };

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
    window.localStorage.setItem("omnirattle_theme", theme);
  }, [theme]);

  // Keyboard shortcuts: Ctrl+\ toggles Right 3D Canvas, Ctrl+B toggles Left Project Tree
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === "\\") {
        e.preventDefault();
        setArtifactOpen((o) => !o);
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "b") {
        e.preventDefault();
        setSidebarCollapsed((c) => !c);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Draggable Split Resizer Mouse Listeners
  useEffect(() => {
    if (!isDraggingSplit) return;
    const onMove = (ev: MouseEvent) => {
      const next = Math.max(
        380,
        Math.min(window.innerWidth - 380, window.innerWidth - ev.clientX)
      );
      setDrawerWidth(next);
      window.localStorage.setItem("omnirattle_drawer_width", String(next));
    };
    const onUp = () => setIsDraggingSplit(false);
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
  }, [isDraggingSplit]);

  const applyActiveRunsArray = (runs: LiveRunSnapshot[]) => {
    const map: Record<string, LiveRunSnapshot> = {};
    for (const r of runs) {
      if (r && r.conversation_id) {
        map[r.conversation_id] = r;
      }
    }
    setActiveRunsByConv(map);
  };

  const refreshCompletedConversation = async (convId: string, spaceId?: number) => {
    if (!convId) return;
    try {
      const th = await apiGet(
        `/api/conversations/thread?conversation_id=${encodeURIComponent(convId)}`
      );
      if (th?.ok && Array.isArray(th.messages)) {
        messagesCacheRef.current[convId] = th.messages;
        if (activeConvIdRef.current === convId) {
          setMessages(th.messages);
        }
      }
      if (spaceId && spaceId === activeSpaceIdRef.current) {
        const sw = await apiGet(
          `/api/spaces/switch?space_id=${spaceId}&conversation_id=${encodeURIComponent(
            activeConvIdRef.current || convId
          )}`
        );
        if (sw?.ok && sw.space) {
          spaceCacheRef.current[sw.space.space_id] = sw.space;
          setSpace(sw.space);
          setScriptDraft(sw.space.primary_script || "");
          syncTotalFramesFromScript(sw.space.primary_script);
          if (Array.isArray(sw.conversations)) {
            setConversations(sw.conversations);
            setConversationsBySpace((prev) => ({
              ...prev,
              [spaceId]: sw.conversations,
            }));
          }
          if (sw.bunny_tasks) setBunnyTasks(sw.bunny_tasks);
          if (sw.colab_jobs) setColabJobs(sw.colab_jobs);
        }
      }
    } catch {
      // ignore transient error
    }
  };

  const prefetchConversationThread = async (_spaceId: number, convId: string) => {
    if (!convId || messagesCacheRef.current[convId] || prefetchingConvsRef.current.has(convId)) {
      return;
    }
    prefetchingConvsRef.current.add(convId);
    try {
      const d = await apiGet(
        `/api/conversations/thread?conversation_id=${encodeURIComponent(convId)}`
      );
      if (d?.ok && Array.isArray(d.messages)) {
        messagesCacheRef.current[convId] = d.messages;
      }
    } catch {
      // background prefetch best-effort
    } finally {
      prefetchingConvsRef.current.delete(convId);
    }
  };

  const selectSpaceAndConversationFast = async (targetSpaceId: number, targetConvId?: string) => {
    setSelectedPartName(null);
    const sameSpace = space && targetSpaceId === activeSpaceIdRef.current;

    // Fast Path A: Switching between conversations inside the SAME project (0ms optimistic UI, Three.js untouched!)
    if (sameSpace) {
      const resolvedCid =
        targetConvId ||
        conversations[0]?.id ||
        conversationsBySpace[targetSpaceId]?.[0]?.id ||
        "";
      if (!resolvedCid || resolvedCid === activeConvIdRef.current) return;

      const seq = ++switchSeqRef.current;
      activeConvIdRef.current = resolvedCid;
      setActiveConversationId(resolvedCid);
      setMessages(messagesCacheRef.current[resolvedCid] || []);

      try {
        const d = await apiGet(
          `/api/conversations/thread?conversation_id=${encodeURIComponent(resolvedCid)}`
        );
        if (d?.ok && Array.isArray(d.messages)) {
          messagesCacheRef.current[resolvedCid] = d.messages;
          if (d.active_run && d.active_run.conversation_id) {
            setActiveRunsByConv((prev) => ({
              ...prev,
              [d.active_run.conversation_id]: d.active_run,
            }));
          }
          if (switchSeqRef.current === seq && activeConvIdRef.current === resolvedCid) {
            setMessages(d.messages);
          }
        }
      } catch (e) {
        console.warn("Fast thread switch error:", e);
      }
      return;
    }

    // Fast Path B: Switching to a DIFFERENT project (0ms optimistic UI + ~1.5ms cached `/api/spaces/switch`)
    const seq = ++switchSeqRef.current;
    const knownConvs = conversationsBySpace[targetSpaceId] || [];
    const optimisticCid = targetConvId || knownConvs[0]?.id || "";
    activeSpaceIdRef.current = targetSpaceId;
    if (knownConvs.length > 0) setConversations(knownConvs);
    if (optimisticCid) {
      activeConvIdRef.current = optimisticCid;
      setActiveConversationId(optimisticCid);
      setMessages(messagesCacheRef.current[optimisticCid] || []);
    }
    const cachedSpace = spaceCacheRef.current[targetSpaceId];
    if (cachedSpace) {
      setSpace(cachedSpace);
      setScriptDraft(cachedSpace.primary_script || "");
    }

    try {
      const qs = new URLSearchParams({ space_id: String(targetSpaceId) });
      if (targetConvId) qs.set("conversation_id", targetConvId);
      const d = await apiGet(`/api/spaces/switch?${qs.toString()}`);
      if (!d?.ok) return;
      if (d.space) {
        spaceCacheRef.current[d.space.space_id] = d.space;
      }
      if (d.active_conversation_id && Array.isArray(d.messages)) {
        messagesCacheRef.current[d.active_conversation_id] = d.messages;
      }
      if (switchSeqRef.current !== seq) return;

      if (d.space) {
        setIsPlaying(false);
        setFrame(0);
        setSpace(d.space);
        activeSpaceIdRef.current = d.space.space_id;
        setScriptDraft(d.space.primary_script || "");
        syncTotalFramesFromScript(d.space.primary_script);
      }
      if (Array.isArray(d.conversations)) {
        setConversations(d.conversations);
        setConversationsBySpace((prev) => ({
          ...prev,
          [targetSpaceId]: d.conversations,
        }));
      }
      if (d.active_conversation_id) {
        setActiveConversationId(d.active_conversation_id);
        activeConvIdRef.current = d.active_conversation_id;
      }
      setMessages(d.messages || []);
      if (d.bunny_tasks) setBunnyTasks(d.bunny_tasks);
      if (d.routing_policy) setPolicy(d.routing_policy);
      if (d.colab_jobs) setColabJobs(d.colab_jobs);
    } catch (e) {
      console.warn("Fast space switch error:", e);
    }
  };

  const loadBootstrap = async (targetSpaceId?: number, targetConvId?: string) => {
    try {
      const qs = new URLSearchParams();
      if (targetSpaceId) qs.set("space_id", String(targetSpaceId));
      if (targetConvId) qs.set("conversation_id", targetConvId);
      const data = await apiGet(`/api/bootstrap?${qs.toString()}`);
      setApiConnected(true);
      setSpaces(data.spaces || []);
      if (data.space) {
        spaceCacheRef.current[data.space.space_id] = data.space;
        setSpace(data.space);
        activeSpaceIdRef.current = data.space.space_id;
        setScriptDraft(data.space.primary_script || "");
        syncTotalFramesFromScript(data.space.primary_script);
      }
      setConversations(data.conversations || []);
      if (data.conversations_by_space) {
        setConversationsBySpace(data.conversations_by_space);
      }
      if (Array.isArray(data.active_runs)) {
        applyActiveRunsArray(data.active_runs);
      }
      if (Array.isArray(data.skills)) setSkills(data.skills);
      if (Array.isArray(data.installed_plugins)) {
        setInstalledPlugins(data.installed_plugins);
      }
      if (data.active_conversation_id) {
        setActiveConversationId(data.active_conversation_id);
        activeConvIdRef.current = data.active_conversation_id;
        messagesCacheRef.current[data.active_conversation_id] = data.messages || [];
      }
      setMessages(data.messages || []);
      const siblingList: ConversationRecord[] = data.conversations || [];
      for (const c of siblingList) {
        if (c.id !== data.active_conversation_id) {
          void prefetchConversationThread(data.space?.space_id || 1, c.id);
        }
      }
      setBunnyTasks(data.bunny_tasks || []);
      setMiniApps(data.mini_apps || []);
      setProviders(data.providers || []);
      if (data.provider_catalog) setProviderCatalog(data.provider_catalog);
      if (data.model_modality_catalog) {
        setModelModalityCatalog(data.model_modality_catalog);
      }
      if (data.transport_telemetry) setTransportTelemetry(data.transport_telemetry);
      if (data.fastcolab_status) setFastcolabStatus(data.fastcolab_status);
      setDetectedLocalClis(data.detected_local_clis || []);
      setPolicy(data.routing_policy || null);
      setComputeNodes(data.compute_nodes || []);
      setColabJobs(data.colab_jobs || []);
    } catch (e) {
      setApiConnected(false);
      console.warn("Decoupled API fetch error:", e);
    }
  };

  useEffect(() => {
    void loadBootstrap();
  }, [apiBaseUrl]);

  // Resilient SSE Event Stream + Automatic Reconnect + Keep-Alive Heartbeat Watchdog
  useEffect(() => {
    let es: EventSource | null = null;
    let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
    let closedByCleanup = false;
    let hadDisconnect = false;

    const connectSse = () => {
      if (closedByCleanup) return;
      es = openAgentEventStream();
      es.onopen = () => {
        setApiConnected(true);
        if (hadDisconnect) {
          hadDisconnect = false;
          // Backend recovered after network drop, restart, or power-outage reboot — reconcile full WAL state!
          void loadBootstrap(activeSpaceIdRef.current, activeConvIdRef.current);
        }
      };
      es.onerror = () => {
        hadDisconnect = true;
        setApiConnected(false);
        try {
          es?.close();
        } catch {
          // ignore
        }
        if (!closedByCleanup && !reconnectTimer) {
          reconnectTimer = setTimeout(() => {
            reconnectTimer = null;
            connectSse();
          }, 2200);
        }
      };

      es.addEventListener("studio_event", (raw: MessageEvent) => {
        try {
          const ev = JSON.parse(raw.data);
          const evKind = ev.event || ev.event_type;
          if (
            (evKind === "agent_transport_telemetry" ||
              evKind === "agent.transport_telemetry") &&
            ev.payload
          ) {
            setTransportTelemetry(ev.payload);
            return;
          }
          if (
            evKind === "fastcolab_auth_completed" ||
            evKind === "fastcolab.auth_completed"
          ) {
            pushToast("success", "FastColab Google OAuth 授权登录已完成");
            void loadBootstrap(activeSpaceIdRef.current, activeConvIdRef.current);
            return;
          }
          if (
            evKind === "model_oauth_completed" ||
            evKind === "model.oauth_completed"
          ) {
            const label = ev.account_label ? ` (${ev.account_label})` : "";
            pushToast(
              "success",
              `模型渠道 OAuth 授权成功：${ev.display_name || ev.provider_slug}${label}`
            );
            void loadBootstrap(activeSpaceIdRef.current, activeConvIdRef.current);
            return;
          }

          switch (evKind) {
            case "active_runs_snapshot":
              if (Array.isArray(ev.runs)) {
                applyActiveRunsArray(ev.runs);
              }
              break;

            case "run_started":
              if (ev.conversation_id) {
                const now = Date.now();
                setActiveRunsByConv((prev) => ({
                  ...prev,
                  [ev.conversation_id]: {
                    run_id: ev.run_id,
                    space_id: ev.space_id,
                    conversation_id: ev.conversation_id,
                    phase: "planning",
                    phase_label: "规划上下文",
                    phase_detail: "正在规划推理步骤",
                    focus_text: prev[ev.conversation_id]?.focus_text || "正在分析需求并规划执行阶段…",
                    plan_steps: prev[ev.conversation_id]?.plan_steps || [],
                    step_index: 0,
                    model_used: ev.model_used || "",
                    regime_used: ev.regime_used || "Auto",
                    started_at_ms: prev[ev.conversation_id]?.started_at_ms || now,
                    last_activity_ms: now,
                    last_heartbeat_ms: now,
                    elapsed_ms: 0,
                    heartbeat_seq: 0,
                    segments: prev[ev.conversation_id]?.segments || [],
                    live_text: prev[ev.conversation_id]?.live_text || "",
                  },
                }));
              }
              break;

            case "run_phase_changed":
              if (ev.conversation_id) {
                setActiveRunsByConv((prev) => {
                  const cur = prev[ev.conversation_id];
                  if (!cur) return prev;
                  const sealedSegs: TurnTimelineSegment[] =
                    ev.phase !== "reasoning"
                      ? cur.segments.map((s) =>
                          s.kind === "thinking" ? { ...s, finished: true } : s
                        )
                      : cur.segments;
                  return {
                    ...prev,
                    [ev.conversation_id]: {
                      ...cur,
                      phase: ev.phase,
                      phase_label: ev.phase_label || cur.phase_label,
                      phase_detail: ev.phase_detail || cur.phase_detail,
                      step_index: ev.step_index ?? cur.step_index,
                      last_activity_ms: Date.now(),
                      segments: sealedSegs,
                    },
                  };
                });
              }
              break;

            case "run_heartbeat":
              if (ev.conversation_id) {
                setActiveRunsByConv((prev) => {
                  const cur = prev[ev.conversation_id];
                  const base: LiveRunSnapshot = cur || {
                    run_id: ev.run_id,
                    space_id: ev.space_id,
                    conversation_id: ev.conversation_id,
                    phase: ev.phase || "reasoning",
                    phase_label: ev.phase_label || "运行中",
                    phase_detail: ev.phase_detail || "运行中",
                    step_index: ev.step_index || 0,
                    model_used: "",
                    regime_used: "Auto",
                    started_at_ms: Date.now() - (ev.elapsed_ms || 0),
                    last_activity_ms: Date.now(),
                    last_heartbeat_ms: Date.now(),
                    elapsed_ms: ev.elapsed_ms || 0,
                    heartbeat_seq: ev.heartbeat_seq || 1,
                    segments: [],
                    live_text: "",
                  };
                    return {
                      ...prev,
                      [ev.conversation_id]: {
                        ...base,
                        phase: ev.phase || base.phase,
                        phase_label: ev.phase_label || base.phase_label,
                        phase_detail: ev.phase_detail || base.phase_detail,
                        focus_text: ev.focus_text || base.focus_text,
                        step_index: ev.step_index ?? base.step_index,
                        elapsed_ms: ev.elapsed_ms ?? base.elapsed_ms,
                        heartbeat_seq: ev.heartbeat_seq ?? base.heartbeat_seq,
                        last_heartbeat_ms: Date.now(),
                      },
                    };
                  });
                }
                break;

              case "progress_updated":
                if (ev.conversation_id) {
                  setActiveRunsByConv((prev) => {
                    const now = Date.now();
                    const cur: LiveRunSnapshot = prev[ev.conversation_id] || {
                      run_id: ev.run_id,
                      space_id: ev.space_id || activeSpaceIdRef.current,
                      conversation_id: ev.conversation_id,
                      phase: "reasoning",
                      phase_label: "执行中",
                      phase_detail: ev.focus_text || "执行中",
                      focus_text: ev.focus_text || "",
                      plan_steps: [],
                      step_index: 0,
                      model_used: "",
                      regime_used: "Auto",
                      started_at_ms: now,
                      last_activity_ms: now,
                      last_heartbeat_ms: now,
                      elapsed_ms: 0,
                      heartbeat_seq: 0,
                      segments: [],
                      live_text: "",
                    };
                    const nextSegs: TurnTimelineSegment[] = cur.segments.map((s) =>
                      s.kind === "thinking" ? { ...s, finished: true } : s
                    );
                    if (ev.narrative && ev.narrative.kind === "narrative") {
                      const alreadyHas = nextSegs.some(
                        (s) =>
                          s.kind === "narrative" &&
                          s.segment_id === ev.narrative.segment_id
                      );
                      if (!alreadyHas) {
                        nextSegs.push(ev.narrative);
                      }
                    }
                    return {
                      ...prev,
                      [ev.conversation_id]: {
                        ...cur,
                        focus_text: ev.focus_text || cur.focus_text,
                        phase_detail: ev.focus_text || cur.phase_detail,
                        plan_steps: Array.isArray(ev.plan_steps)
                          ? ev.plan_steps
                          : cur.plan_steps,
                        last_activity_ms: now,
                        segments: nextSegs,
                        live_text: ev.clear_live_text ? "" : cur.live_text,
                      },
                    };
                  });
                }
                break;

            case "reasoning_delta":
              if (ev.conversation_id) {
                setActiveRunsByConv((prev) => {
                  const now = Date.now();
                  const cur: LiveRunSnapshot = prev[ev.conversation_id] || {
                    run_id: ev.run_id,
                    space_id: activeSpaceIdRef.current,
                    conversation_id: ev.conversation_id,
                    phase: "reasoning",
                    phase_label: "深度思考中",
                    phase_detail: "深度思考中",
                    step_index: ev.step_index || 0,
                    model_used: "",
                    regime_used: "Auto",
                    started_at_ms: now,
                    last_activity_ms: now,
                    last_heartbeat_ms: now,
                    elapsed_ms: 0,
                    heartbeat_seq: 0,
                    segments: [],
                    live_text: "",
                  };
                  const segId = ev.segment_id || `think_${ev.step_index || 0}`;
                  const nextSegs = [...cur.segments];
                  const lastSeg = nextSegs[nextSegs.length - 1];
                  if (
                    lastSeg &&
                    lastSeg.kind === "thinking" &&
                    !lastSeg.finished &&
                    lastSeg.segment_id === segId
                  ) {
                    nextSegs[nextSegs.length - 1] = {
                      ...lastSeg,
                      text: lastSeg.text + ev.delta,
                    };
                  } else {
                    // Seal any earlier thinking segments and start a brand-new interleaved thinking segment!
                    for (let i = 0; i < nextSegs.length; i++) {
                      const s = nextSegs[i];
                      if (s.kind === "thinking" && !s.finished) {
                        nextSegs[i] = { ...s, finished: true };
                      }
                    }
                    nextSegs.push({
                      kind: "thinking",
                      segment_id: segId,
                      step_index: ev.step_index ?? 0,
                      text: ev.delta,
                      finished: false,
                    });
                  }
                  return {
                    ...prev,
                    [ev.conversation_id]: {
                      ...cur,
                      phase: "reasoning",
                      phase_label: "深度思考中",
                      last_activity_ms: now,
                      segments: nextSegs,
                    },
                  };
                });
              }
              break;

            case "tool_call_started":
              if (ev.conversation_id) {
                setActiveRunsByConv((prev) => {
                  const now = Date.now();
                  const cur = prev[ev.conversation_id];
                  if (!cur) return prev;
                  const sealed = cur.segments.map((s) =>
                    s.kind === "thinking" ? { ...s, finished: true } : s
                  );
                  sealed.push({
                    kind: "tool",
                    id: ev.call_id,
                    name: ev.tool_name,
                    arguments: ev.arguments,
                    status: "running",
                  });
                  return {
                    ...prev,
                    [ev.conversation_id]: {
                      ...cur,
                      phase: "executing_tools",
                      phase_label: "执行工具中",
                      phase_detail: `执行 ${ev.tool_name}`,
                      last_activity_ms: now,
                      segments: sealed,
                    },
                  };
                });
              }
              break;

            case "tool_progress":
              if (ev.conversation_id) {
                setActiveRunsByConv((prev) => {
                  const cur = prev[ev.conversation_id];
                  if (!cur) return prev;
                  const nextSegs = cur.segments.map((s) =>
                    s.kind === "tool" && s.id === ev.call_id
                      ? { ...s, progress: ev.message }
                      : s
                  );
                  return {
                    ...prev,
                    [ev.conversation_id]: {
                      ...cur,
                      last_activity_ms: Date.now(),
                      segments: nextSegs,
                    },
                  };
                });
              }
              break;

            case "tool_call_finished":
              if (ev.conversation_id) {
                setActiveRunsByConv((prev) => {
                  const cur = prev[ev.conversation_id];
                  if (!cur) return prev;
                  const nextSegs = cur.segments.map((s) =>
                    s.kind === "tool" && s.id === ev.call_id
                      ? {
                          ...s,
                          status: ev.failed ? "failed" : "completed",
                          digest: ev.digest ?? s.digest,
                          elapsed_ms: ev.elapsed_ms ?? s.elapsed_ms,
                          output_preview: ev.output_preview,
                        }
                      : s
                  );
                  return {
                    ...prev,
                    [ev.conversation_id]: {
                      ...cur,
                      last_activity_ms: Date.now(),
                      segments: nextSegs,
                    },
                  };
                });
              }
              break;

            case "text_delta":
              if (ev.conversation_id) {
                setActiveRunsByConv((prev) => {
                  const cur = prev[ev.conversation_id];
                  if (!cur) return prev;
                  const sealed = cur.segments.map((s) =>
                    s.kind === "thinking" ? { ...s, finished: true } : s
                  );
                  return {
                    ...prev,
                    [ev.conversation_id]: {
                      ...cur,
                      last_activity_ms: Date.now(),
                      segments: sealed,
                      live_text: cur.live_text + ev.delta,
                    },
                  };
                });
              }
              break;

            case "scene_artifact_updated":
              if (ev.space_id === activeSpaceIdRef.current) {
                setArtifactOpen(true);
                setIsPlaying(false);
                setFrame(0);
                setSpace((prev) => {
                  if (!prev) return prev;
                  const nextSpace = {
                    ...prev,
                    potential_score: ev.phi_total,
                    watertight_ok: ev.watertight_ok,
                    compact_observation: ev.compact_observation,
                    glb_url: ev.glb_url ?? prev.glb_url,
                    preview_url: ev.preview_url ?? prev.preview_url,
                  };
                  spaceCacheRef.current[nextSpace.space_id] = nextSpace;
                  return nextSpace;
                });
              }
              break;

            case "subagent_task_updated":
              if (ev.space_id === activeSpaceIdRef.current && ev.task) {
                setBunnyTasks((prev) => [
                  ev.task,
                  ...prev.filter((x) => x.id !== ev.task.id),
                ]);
              }
              break;

            case "run_finished":
            case "run_error":
            case "approval_paused":
            case "setup_required":
              if (ev.conversation_id) {
                if (evKind === "run_error" && ev.error) {
                  pushToast("error", `执行异常: ${ev.error}`);
                }
                setActiveRunsByConv((prev) => {
                  const copy = { ...prev };
                  delete copy[ev.conversation_id];
                  return copy;
                });
                void refreshCompletedConversation(
                  ev.conversation_id,
                  ev.space_id || activeSpaceIdRef.current
                );
              }
              break;
          }
        } catch {
          // ignore keepalive frame
        }
      });
    };

    connectSse();

    const handleOnlineOrWake = () => {
      if (document.visibilityState === "hidden") return;
      void loadBootstrap(activeSpaceIdRef.current, activeConvIdRef.current);
    };
    window.addEventListener("online", handleOnlineOrWake);

    return () => {
      closedByCleanup = true;
      window.removeEventListener("online", handleOnlineOrWake);
      if (reconnectTimer) clearTimeout(reconnectTimer);
      es?.close();
    };
  }, [apiBaseUrl]);

  // Keep-Alive Polling Watchdog: If any conversation is running and SSE missed a heartbeat > 5s (e.g. Wi-Fi/proxy blip),
  // reconcile against `/api/agent/runs/active` and auto-sync completed threads!
  useEffect(() => {
    const runningIds = Object.keys(activeRunsByConv);
    if (runningIds.length === 0) return;

    const timer = setInterval(async () => {
      const now = Date.now();
      const anyStale = Object.values(activeRunsRef.current).some(
        (r) => now - (r.last_heartbeat_ms || r.started_at_ms) > 5000
      );
      if (!anyStale) return;

      try {
        const res = await apiGet("/api/agent/runs/active");
        if (!res?.ok || !Array.isArray(res.runs)) return;
        const prevConvs = Object.keys(activeRunsRef.current);
        const serverMap: Record<string, LiveRunSnapshot> = {};
        for (const sr of res.runs as LiveRunSnapshot[]) {
          serverMap[sr.conversation_id] = { ...sr, last_heartbeat_ms: Date.now() };
        }
        setActiveRunsByConv(serverMap);

        for (const cid of prevConvs) {
          if (!serverMap[cid]) {
            void refreshCompletedConversation(cid, activeSpaceIdRef.current);
          }
        }
      } catch {
        // retry next tick
      }
    }, 3000);

    return () => clearInterval(timer);
  }, [Object.keys(activeRunsByConv).join(",")]);

  useEffect(() => {
    if (!isPlaying || totalFrames <= 1) return;
    const fps = space?.choreography?.fps || 24;
    const intervalMs = Math.max(16, Math.round(1000 / (fps * playbackSpeed)));
    const timer = setInterval(() => {
      setFrame((f) => (f + 1) % (totalFrames + 1));
    }, intervalMs);
    return () => clearInterval(timer);
  }, [isPlaying, totalFrames, playbackSpeed, space?.choreography?.fps]);

  // ==================== Actions ====================

  const handleSendPrompt = async (
    prompt: string,
    isBtw: boolean,
    uploadedMedia?: UploadedMediaAttachment[]
  ) => {
    if (!space) return;
    const targetSpaceId = space.space_id;
    const targetConvId = activeConvIdRef.current || activeConversationId;
    const attachNote =
      uploadedMedia && uploadedMedia.length > 0
        ? ` [📎 附件: ${uploadedMedia.map((u) => u.filename).join(", ")}]`
        : "";
    const displayText = selectedPartName
      ? `[🎯 选中部件 \`${selectedPartName}\`] ${prompt}${attachNote}`
      : `${prompt}${attachNote}`;

    // 1. Optimistically render the user's message immediately (0 ms latency!)
    const optimisticUserMsg: StudioMessageRecord = {
      id: -Date.now(),
      conversation_id: targetConvId,
      space_id: targetSpaceId,
      role: "user",
      agent_name: "User",
      model_used: "",
      regime_used: isBtw ? "btw" : "",
      thinking_text: "",
      content_text: isBtw ? `[侧边提问 /btw] ${prompt}` : displayText,
      tool_calls: [],
      subagent_runs: [],
      timeline_segments: [],
      verifier_report: null,
      pending_approvals: [],
      step_reward: 0,
      token_usage: {},
      is_compacted: false,
      created_at: new Date().toISOString(),
    };

    setMessages((prev) => {
      const next = [...prev, optimisticUserMsg];
      if (targetConvId) {
        messagesCacheRef.current[targetConvId] = next;
      }
      return next;
    });

    if (isBtw) {
      setBtwBusyConvId(targetConvId);
      try {
        const data = await apiPost("/api/agent/btw", {
          space_id: targetSpaceId,
          conversation_id: targetConvId,
          question: prompt,
        });
        if (!data.ok && data.error) pushToast("error", data.error);
        await refreshCompletedConversation(targetConvId, targetSpaceId);
      } finally {
        setBtwBusyConvId(null);
      }
      return;
    }

    // 2. Optimistically register `Queued` state for THIS conversation (0 ms title spinner!)
    const now = Date.now();
    const optimisticRunId = `pending_${now}`;
    setActiveRunsByConv((prev) => ({
      ...prev,
      [targetConvId]: {
        run_id: optimisticRunId,
        space_id: targetSpaceId,
        conversation_id: targetConvId,
        phase: "queued",
        phase_label: "排队就绪",
        phase_detail: "正在启动多智能体回路",
        step_index: 0,
        model_used: policy?.matrix?.director_coordinator?.model_id || "",
        regime_used: "Auto",
        started_at_ms: now,
        last_activity_ms: now,
        last_heartbeat_ms: now,
        elapsed_ms: 0,
        heartbeat_seq: 0,
        segments: [],
        live_text: "",
      },
    }));

    // 3. Non-blocking `async_dispatch: true` submission (<5 ms HTTP response; immune to 5-min proxy timeouts!)
    try {
      const data = await apiPost("/api/agent/run", {
        space_id: targetSpaceId,
        conversation_id: targetConvId,
        cartridge_id: space.cartridge_id,
        prompt,
        current_script: scriptDraft,
        target_part: selectedPartName,
        uploaded_media: (uploadedMedia || []).map((u) => u.public_url),
        async_dispatch: true,
      });

      if (!data?.ok) {
        setActiveRunsByConv((prev) => {
          const copy = { ...prev };
          delete copy[targetConvId];
          return copy;
        });
        if (data?.error) pushToast("error", data.error);
        return;
      }

      const resolvedCid = data.conversation_id || targetConvId;
      if (data.run_id) {
        setActiveRunsByConv((prev) => {
          const existing = prev[resolvedCid] || prev[targetConvId];
          if (!existing) return prev;
          return {
            ...prev,
            [resolvedCid]: {
              ...existing,
              run_id: data.run_id,
              conversation_id: resolvedCid,
            },
          };
        });
      }
      if (data.conversations && activeSpaceIdRef.current === targetSpaceId) {
        setConversations(data.conversations);
      }
      if (data.conversations_by_space) {
        setConversationsBySpace(data.conversations_by_space);
      }
    } catch (err: any) {
      setActiveRunsByConv((prev) => {
        const copy = { ...prev };
        delete copy[targetConvId];
        return copy;
      });
      pushToast("error", `请求发送失败: ${err?.message || err}`);
    }
  };

  const handleResumeCheckpointRun = async (
    assistantMessageId: number,
    recoverableRunId?: string
  ) => {
    if (!space) return;
    const targetSpaceId = space.space_id;
    const targetConvId = activeConvIdRef.current || activeConversationId;
    const now = Date.now();
    const optimisticRunId = `resume_pending_${now}`;

    setActiveRunsByConv((prev) => ({
      ...prev,
      [targetConvId]: {
        run_id: optimisticRunId,
        space_id: targetSpaceId,
        conversation_id: targetConvId,
        phase: "planning",
        phase_label: "断点续跑",
        phase_detail: "正在从本地 WAL 检查点恢复已完成子智能体与工具成果…",
        focus_text: "⚡ 正在加载 WAL 检查点成果并从中断步骤继续执行…",
        plan_steps: [],
        step_index: 0,
        model_used: policy?.matrix?.director_coordinator?.model_id || "",
        regime_used: "CheckpointResume",
        started_at_ms: now,
        last_activity_ms: now,
        last_heartbeat_ms: now,
        elapsed_ms: 0,
        heartbeat_seq: 0,
        segments: [],
        live_text: "",
      },
    }));

    try {
      const data = await apiPost("/api/agent/runs/resume", {
        space_id: targetSpaceId,
        conversation_id: targetConvId,
        run_id: recoverableRunId,
        message_id: assistantMessageId,
        async_mode: true,
      });
      if (!data?.ok) {
        setActiveRunsByConv((prev) => {
          const copy = { ...prev };
          delete copy[targetConvId];
          return copy;
        });
        pushToast("error", data?.error || "无法从断点恢复运行");
        return;
      }
      if (data.run_id) {
        setActiveRunsByConv((prev) => {
          const cur = prev[targetConvId];
          if (!cur) return prev;
          return {
            ...prev,
            [targetConvId]: {
              ...cur,
              run_id: data.run_id,
            },
          };
        });
      }
      pushToast("info", "已从本地 WAL 检查点恢复进度并继续执行");
    } catch (err: any) {
      setActiveRunsByConv((prev) => {
        const copy = { ...prev };
        delete copy[targetConvId];
        return copy;
      });
      pushToast("error", `断点续跑请求失败: ${err?.message || err}`);
    }
  };

  const handleCreateConversationInSpace = async (targetSpaceId: number) => {
    const d = await apiPost("/api/conversations/create", {
      space_id: targetSpaceId,
    });
    if (d.ok && d.conversation) {
      const newConv: ConversationRecord = d.conversation;
      messagesCacheRef.current[newConv.id] = [];
      setConversationsBySpace((prev) => ({
        ...prev,
        [targetSpaceId]: [newConv, ...(prev[targetSpaceId] || [])],
      }));
      if (targetSpaceId === activeSpaceIdRef.current) {
        setConversations((prev) => [newConv, ...prev]);
        activeConvIdRef.current = newConv.id;
        setActiveConversationId(newConv.id);
        setMessages([]);
      } else {
        await selectSpaceAndConversationFast(targetSpaceId, newConv.id);
      }
      pushToast("success", `已新建对话「${newConv.title}」`);
    }
  };

  const handleDirectEval = async (withPreview: boolean) => {
    if (!space) return;
    setBusyMedia(true);
    try {
      const data = await apiPost("/api/studio/eval", {
        space_id: space.space_id,
        cartridge_id: space.cartridge_id,
        script: scriptDraft,
        generate_preview: withPreview,
      });
      if (data.space) {
        setIsPlaying(false);
        setFrame(0);
        setSpace(data.space);
        syncTotalFramesFromScript(data.space.primary_script);
        pushToast(
          data.space.watertight_ok ? "success" : "info",
          data.space.watertight_ok
            ? "几何编译与渲染完成 (WT=ok)"
            : "已编译场景，请检查拓扑提示"
        );
      }
    } finally {
      setBusyMedia(false);
    }
  };

  const activeConv = conversations.find((c) => c.id === activeConversationId);
  const activeRunForCurrentConv = activeRunsByConv[activeConversationId] || null;
  const isCurrentConvBusy =
    Boolean(activeRunForCurrentConv) || btwBusyConvId === activeConversationId;
  const activeTasksCount = bunnyTasks.filter(
    (t) => t.status === "running" || t.status === "verifying"
  ).length;

  return (
    <div className="app-shell">
      {/* Non-Blocking Toast Notifications */}
      {toasts.length > 0 && (
        <div className="toast-stack">
          {toasts.map((t) => (
            <div key={t.id} className="toast-item">
              {t.kind === "success" && (
                <CheckCircle2 size={15} style={{ color: "var(--accent-emerald)", flexShrink: 0 }} />
              )}
              {t.kind === "error" && (
                <XCircle size={15} style={{ color: "var(--accent-danger)", flexShrink: 0 }} />
              )}
              {t.kind === "info" && (
                <Info size={15} style={{ color: "var(--accent-blue)", flexShrink: 0 }} />
              )}
              <span style={{ flex: 1 }}>{t.text}</span>
              <button
                className="icon-btn"
                style={{ height: 18, minWidth: 18, padding: 0 }}
                onClick={() => setToasts((p) => p.filter((x) => x.id !== t.id))}
              >
                <X size={11} />
              </button>
            </div>
          ))}
        </div>
      )}

      {/* 1. Hierarchical Project -> Multi-Conversations Left Sidebar */}
      {!sidebarCollapsed && !artifactMaximized && (
        <SidebarRail
          theme={theme}
          apiConnected={apiConnected}
          apiBaseUrl={apiBaseUrl}
          spaces={spaces}
          activeSpace={space}
          conversationsBySpace={conversationsBySpace}
          activeConversationId={activeConversationId}
          activeRunsByConv={activeRunsByConv}
          onToggleTheme={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
          onCollapse={() => setSidebarCollapsed(true)}
          onOpenSettings={(tab) => setSettingsTab(tab || "models")}
          onOpenExtensions={(tab) => setExtensionsTab(tab || "skills")}
          onSelectSpaceAndConversation={(sid, cid) => {
            void selectSpaceAndConversationFast(sid, cid);
          }}
          onPrefetchConversation={(sid, cid) => {
            void prefetchConversationThread(sid, cid);
          }}
          onCreateSpace={async (title, cartridge_id) => {
            const d = await apiPost("/api/spaces/create", { title, cartridge_id });
            if (d.ok && d.space) {
              pushToast("success", `已创建项目「${title}」`);
              setArtifactOpen(true);
              void loadBootstrap(d.space.space_id);
            }
          }}
          onDuplicateSpace={async (space_id) => {
            const d = await apiPost("/api/spaces/duplicate", { space_id });
            if (d.ok && d.space) {
              pushToast("success", `已克隆项目「${d.space.title}」`);
              void loadBootstrap(d.space.space_id);
            }
          }}
          onRenameSpace={async (space_id, title) => {
            setSpaces((prev) =>
              prev.map((s) => (s.id === space_id ? { ...s, title } : s))
            );
            if (space?.space_id === space_id) {
              setSpace((prev) => (prev ? { ...prev, title } : prev));
            }
            await apiPost("/api/spaces/rename", { space_id, title });
          }}
          onDeleteSpace={async (space_id) => {
            delete spaceCacheRef.current[space_id];
            await apiPost("/api/spaces/delete", { space_id });
            pushToast("info", "项目已删除");
            void loadBootstrap();
          }}
          onCreateConversationInSpace={handleCreateConversationInSpace}
          onRenameConversation={async (conversation_id, title) => {
            setConversations((prev) =>
              prev.map((c) => (c.id === conversation_id ? { ...c, title } : c))
            );
            setConversationsBySpace((prev) => {
              const next: Record<number, ConversationRecord[]> = {};
              for (const [k, list] of Object.entries(prev)) {
                next[Number(k)] = list.map((c) =>
                  c.id === conversation_id ? { ...c, title } : c
                );
              }
              return next;
            });
            await apiPost("/api/conversations/rename", { conversation_id, title });
          }}
          onDeleteConversation={async (space_id, conversation_id) => {
            delete messagesCacheRef.current[conversation_id];
            setConversationsBySpace((prev) => ({
              ...prev,
              [space_id]: (prev[space_id] || []).filter((c) => c.id !== conversation_id),
            }));
            if (space_id === activeSpaceIdRef.current) {
              setConversations((prev) => prev.filter((c) => c.id !== conversation_id));
            }
            const d = await apiPost("/api/conversations/delete", {
              space_id,
              conversation_id,
            });
            pushToast("info", "对话已删除");
            if (d.active_conversation) {
              setConversationsBySpace((prev) => {
                const cur = prev[space_id] || [];
                const exists = cur.some((c) => c.id === d.active_conversation.id);
                return exists
                  ? prev
                  : { ...prev, [space_id]: [d.active_conversation, ...cur] };
              });
            }
            if (conversation_id === activeConversationId && d.active_conversation?.id) {
              void selectSpaceAndConversationFast(space_id, d.active_conversation.id);
            }
          }}
        />
      )}

      {/* 2. Primary Agent Workspace + Draggable Split Resizer + Right 3D Artifact Studio */}
      <div className="workspace-main">
        {!artifactMaximized && (
          <AgentThreadView
            sidebarCollapsed={sidebarCollapsed}
            artifactOpen={artifactOpen}
            spaces={spaces}
            space={space}
            conversations={conversations}
            activeConversationId={activeConversationId}
            conversationTitle={activeConv?.title || "主协调对话"}
            messages={messages}
            policy={policy}
            providers={providers}
            providerCatalog={providerCatalog}
            modelModalityCatalog={modelModalityCatalog}
            transportTelemetry={transportTelemetry}
            detectedLocalClis={detectedLocalClis}
            miniApps={miniApps.filter(
              (m) => !space || m.cartridge_id === space.cartridge_id
            )}
            activeTasksCount={activeTasksCount}
            activeRunsByConv={activeRunsByConv}
            activeRun={activeRunForCurrentConv}
            skillsCount={skills.filter((s) => s.enabled).length}
            pluginsCount={installedPlugins.filter((p) => p.enabled).length}
            liveRunId={activeRunForCurrentConv?.run_id || null}
            liveReasoning=""
            liveText={activeRunForCurrentConv?.live_text || ""}
            liveTools={[] as ToolCallTrace[]}
            selectedPartName={selectedPartName}
            busy={isCurrentConvBusy}
            isStreaming={Boolean(activeRunForCurrentConv)}
            onExpandSidebar={() => setSidebarCollapsed(false)}
            onToggleArtifact={() => setArtifactOpen((o) => !o)}
            onOpenSettings={(tab) => setSettingsTab(tab || "models")}
            onOpenExtensions={(tab) => setExtensionsTab(tab || "skills")}
            onSelectSpaceAndConversation={(sid, cid) => {
              void selectSpaceAndConversationFast(sid, cid);
            }}
            onCreateConversation={() => {
              if (space) void handleCreateConversationInSpace(space.space_id);
            }}
            onSelectDirectorBinding={async (providerSlug, modelId) => {
              if (!policy) return;
              const lowerMod = modelId.toLowerCase();
              const isAestheticCert =
                lowerMod.includes("astra") || lowerMod.includes("opus-5");
              const newBind = {
                provider_slug: providerSlug,
                model_id: modelId,
              };
              const nextPolicy: RoutingPolicyState = {
                ...policy,
                space_id: space?.space_id,
                aesthetic_protection_lock: isAestheticCert
                  ? policy.aesthetic_protection_lock
                  : false,
                matrix: {
                  director_coordinator: newBind,
                  aesthetic_sculptor: newBind,
                  cinematographer_animator: newBind,
                  rattle_formal_prover: newBind,
                  explore_indexer: newBind,
                  adversarial_verifier: newBind,
                },
              };
              setPolicy(nextPolicy);
              await apiPost("/api/models/routing-policy", nextPolicy);
              pushToast("info", `已切换主智能体与子智能体模型为 ${modelId}`);
            }}
            onClearSelectedPart={() => setSelectedPartName(null)}
            onSendPrompt={handleSendPrompt}
            onEditAndResend={async (fromMessageId, editedPrompt) => {
              if (!space) return;
              await apiPost("/api/conversations/truncate", {
                conversation_id: activeConversationId,
                from_message_id: fromMessageId,
              });
              setMessages((prev) => {
                const kept = prev.filter((m) => m.id > 0 && m.id < fromMessageId);
                messagesCacheRef.current[activeConversationId] = kept;
                return kept;
              });
              await handleSendPrompt(editedPrompt, false);
            }}
            onRegenerateFromAssistant={async (assistantMsgId, precedingPrompt) => {
              if (!space) return;
              const precedingUserIdx = messages.findIndex((m) => m.id === assistantMsgId);
              const cutFromId =
                precedingUserIdx > 0 && messages[precedingUserIdx - 1]?.role === "user"
                  ? messages[precedingUserIdx - 1].id
                  : assistantMsgId;
              await apiPost("/api/conversations/truncate", {
                conversation_id: activeConversationId,
                from_message_id: cutFromId,
              });
              setMessages((prev) => {
                const kept = prev.filter((m) => m.id > 0 && m.id < cutFromId);
                messagesCacheRef.current[activeConversationId] = kept;
                return kept;
              });
              await handleSendPrompt(precedingPrompt, false);
            }}
            onResumeCheckpoint={handleResumeCheckpointRun}
            onStopRun={async (runId) => {
              await apiPost("/api/agent/steer", { run_id: runId, cancel: true, action: "stop" });
              pushToast("info", "已发送停止生成指令");
            }}
            onCompactConversation={async () => {
              if (!space) return;
              await apiPost("/api/agent/compact", {
                space_id: space.space_id,
                conversation_id: activeConversationId,
              });
              pushToast("success", "已完成早期对话压缩归档");
              void loadBootstrap(space.space_id, activeConversationId);
            }}
            onInstantiateMiniApp={async (slug) => {
              if (!space) return;
              setBusyMedia(true);
              try {
                const d = await apiPost("/api/studio/miniapps/instantiate", {
                  space_id: space.space_id,
                  slug,
                  params: {},
                });
                if (d.space) {
                  setSpace(d.space);
                  setScriptDraft(d.space.primary_script || "");
                  setArtifactOpen(true);
                  pushToast("success", "已载入参数化组件模板");
                }
              } finally {
                setBusyMedia(false);
              }
            }}
            onImportLocalCliAndRetry={async (sourceId, retryPrompt) => {
              await apiPost("/api/models/import-local-cli", { source_id: sourceId });
              pushToast("success", "本机凭据已导入加密库");
              await loadBootstrap(space?.space_id, activeConversationId);
              if (retryPrompt) {
                void handleSendPrompt(retryPrompt, false);
              }
            }}
            onApproveToolDecision={async (
              conversationId,
              callId,
              action,
              editedArgs,
              rejectReason
            ) => {
              if (!space) return;
              const d = await apiPost("/api/agent/approve-tool", {
                space_id: space.space_id,
                conversation_id: conversationId,
                tool_call_id: callId,
                action,
                edited_arguments: editedArgs,
                reject_reason: rejectReason,
              });
              if (d.space) setSpace(d.space);
              if (d.messages) {
                messagesCacheRef.current[conversationId] = d.messages;
                if (activeConvIdRef.current === conversationId) {
                  setMessages(d.messages);
                }
              }
              if (d.colab_jobs) setColabJobs(d.colab_jobs);
            }}
            onNotify={pushToast}
          />
        )}

        {artifactOpen && space && !artifactMaximized && (
          <div
            className={`split-resizer ${isDraggingSplit ? "dragging" : ""}`}
            title="拖拽调整对话与 3D 画布分栏宽度"
            onMouseDown={(e) => {
              e.preventDefault();
              setIsDraggingSplit(true);
            }}
          />
        )}

        {artifactOpen && space && (
          <ArtifactStudioDrawer
            theme={theme}
            drawerWidth={drawerWidth}
            space={space}
            scriptDraft={scriptDraft}
            frame={frame}
            totalFrames={totalFrames}
            playbackSpeed={playbackSpeed}
            isPlaying={isPlaying}
            selectedPartName={selectedPartName}
            bunnyTasks={bunnyTasks}
            busyMedia={busyMedia}
            maximized={artifactMaximized}
            onToggleMaximize={() => setArtifactMaximized((m) => !m)}
            onClose={() => {
              setArtifactMaximized(false);
              setArtifactOpen(false);
            }}
            onChangeScript={setScriptDraft}
            onDirectEval={handleDirectEval}
            onRestoreRevision={async (revisionId) => {
              const d = await apiPost("/api/spaces/restore-revision", {
                space_id: space.space_id,
                revision_id: revisionId,
              });
              if (d.space) {
                setSpace(d.space);
                setScriptDraft(d.space.primary_script || "");
                pushToast("success", "已回滚至所选历史版本");
              }
            }}
            onTogglePlay={() => setIsPlaying((p) => !p)}
            onScrubFrame={(f) => {
              setIsPlaying(false);
              setFrame(f);
            }}
            onChangePlaybackSpeed={setPlaybackSpeed}
            onLockHumanAnchor={async () => {
              const nextAnchors = [
                ...(space.human_anchors || []),
                {
                  frame,
                  part: selectedPartName || "camera",
                  locked_at: new Date().toISOString(),
                },
              ];
              await apiPost("/api/studio/tracks", {
                space_id: space.space_id,
                tracks: space.track_keyframes || [],
                human_anchors: nextAnchors,
              });
              pushToast("success", `已在第 ${frame} 帧锁定抗压缩锚点`);
              void loadBootstrap(space.space_id, activeConversationId);
            }}
            onSelectPart={setSelectedPartName}
            onRequestContactSheet={async () => {
              setBusyMedia(true);
              try {
                const d = await apiPost("/api/studio/contact-sheet", {
                  space_id: space.space_id,
                  script: scriptDraft,
                });
                if (d?.ok && d.contact_sheet_url) {
                  setSpace((prev) =>
                    prev ? { ...prev, contact_sheet_url: d.contact_sheet_url } : prev
                  );
                  pushToast("success", "2x2 四视角接触表渲染完成");
                }
              } finally {
                setBusyMedia(false);
              }
            }}
            onRequestFilmstrip={async () => {
              setBusyMedia(true);
              try {
                const d = await apiPost("/api/studio/filmstrip", {
                  space_id: space.space_id,
                  script: scriptDraft,
                  sample_count: 6,
                });
                if (d?.ok && d.filmstrip_url) {
                  setSpace((prev) =>
                    prev
                      ? {
                          ...prev,
                          filmstrip_url: d.filmstrip_url,
                          choreography: d.choreography ?? prev.choreography,
                        }
                      : prev
                  );
                  const pen = d.kinematics_audit?.penetration_events ?? 0;
                  pushToast(
                    pen === 0 ? "success" : "info",
                    pen === 0
                      ? "6 帧 3x2 动画分镜条渲染完成 · 连续运动零穿模"
                      : `动画分镜条已生成 · 检测到 ${pen} 处运动重叠提示`
                  );
                } else if (d?.error) {
                  pushToast("error", d.error);
                }
              } finally {
                setBusyMedia(false);
              }
            }}
            onRequestLocalVideo={async () => {
              setBusyMedia(true);
              try {
                const d = await apiPost("/api/studio/render-local-video", {
                  space_id: space.space_id,
                  script: scriptDraft,
                  frames: Math.min(totalFrames, 48),
                  fps: space.choreography?.fps || 24,
                  size: 512,
                  spp: 16,
                });
                if (d?.ok && d.media_url) {
                  setSpace((prev) =>
                    prev
                      ? {
                          ...prev,
                          anim_mp4_url:
                            d.format === "mp4" ? d.media_url : prev.anim_mp4_url,
                          anim_gif_url:
                            d.format === "gif" ? d.media_url : prev.anim_gif_url,
                        }
                      : prev
                  );
                  pushToast("success", `本机 GPU ${String(d.format || "mp4").toUpperCase()} 动画渲染完成`);
                } else if (d?.error) {
                  pushToast("error", d.error);
                }
              } finally {
                setBusyMedia(false);
              }
            }}
            onRunManualVerifier={async () => {
              setBusyMedia(true);
              try {
                await apiPost("/api/studio/verify", {
                  space_id: space.space_id,
                  cartridge_id: space.cartridge_id,
                  goal: "执行当前场景四视图多模态几何与美学终审",
                });
                pushToast("success", "四视图零信任终审已完成");
                void loadBootstrap(space.space_id, activeConversationId);
              } finally {
                setBusyMedia(false);
              }
            }}
            onExportCad={async (format) => {
              const d = await apiPost("/api/studio/export-cad", {
                space_id: space.space_id,
                script: scriptDraft,
                format,
              });
              if (d.ok && d.download_url) {
                const full = resolveArtifactUrl(d.download_url);
                if (full) window.open(full, "_blank", "noopener,noreferrer");
                pushToast("success", `已导出 .${format.toUpperCase()} 文件`);
              }
            }}
            onRefreshSpace={(nextSpace) => {
              if (nextSpace) {
                spaceCacheRef.current[nextSpace.space_id] = nextSpace;
                setSpace(nextSpace);
                setScriptDraft(nextSpace.primary_script || "");
                syncTotalFramesFromScript(nextSpace.primary_script);
              } else {
                void loadBootstrap(space.space_id, activeConversationId);
              }
            }}
          />
        )}
      </div>

      {/* 3. Skills, GitHub Plugin Installer & Built-in WebXtract Hub */}
      {extensionsTab && (
        <ExtensionsModal
          initialTab={extensionsTab}
          onClose={() => {
            setExtensionsTab(null);
            void loadBootstrap(space?.space_id, activeConversationId);
          }}
          onNotify={pushToast}
        />
      )}

      {/* 4. Unified Preferences & Credentials Modal */}
      {settingsTab && (
        <SettingsModal
          initialTab={settingsTab}
          spaceId={space?.space_id || 1}
          providers={providers}
          providerCatalog={providerCatalog}
          transportTelemetry={transportTelemetry}
          fastcolabStatus={fastcolabStatus}
          detectedLocalClis={detectedLocalClis}
          policy={policy}
          constraints={space?.active_constraints || []}
          computeNodes={computeNodes}
          colabJobs={colabJobs}
          onClose={() => setSettingsTab(null)}
          onRefresh={() => void loadBootstrap(space?.space_id, activeConversationId)}
          onReconnectApiBase={(newUrl) => setApiBase(newUrl)}
          onSavePolicy={async (next) => {
            const payload = { ...next, space_id: space?.space_id || 1 };
            setPolicy(payload);
            await apiPost("/api/models/routing-policy", payload);
          }}
          onNotify={pushToast}
        />
      )}
    </div>
  );
}
