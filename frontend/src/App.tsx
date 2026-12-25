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
import { SettingsModal } from "./components/SettingsModal";
import { SidebarRail } from "./components/SidebarRail";
import {
  BunnyTaskRecord,
  ConversationRecord,
  DetectedLocalCliAuth,
  FastColabStatusReport,
  IncrementalTransportTelemetry,
  MiniAppRecord,
  ProviderCatalogEntry,
  ProviderSummary,
  RoutingPolicyState,
  SpaceSummary,
  SpaceView,
  StudioMessageRecord,
  ToastNotice,
  ToolCallTrace,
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
  const [providers, setProviders] = useState<ProviderSummary[]>([]);
  const [providerCatalog, setProviderCatalog] = useState<ProviderCatalogEntry[]>([]);
  const [transportTelemetry, setTransportTelemetry] =
    useState<IncrementalTransportTelemetry | null>(null);
  const [fastcolabStatus, setFastcolabStatus] = useState<FastColabStatusReport | null>(
    null
  );
  const [detectedLocalClis, setDetectedLocalClis] = useState<DetectedLocalCliAuth[]>([]);
  const [policy, setPolicy] = useState<RoutingPolicyState | null>(null);
  const [computeNodes, setComputeNodes] = useState<any[]>([]);
  const [colabJobs, setColabJobs] = useState<any[]>([]);

  // 3D Studio & Timeline Co-Editor State
  const [scriptDraft, setScriptDraft] = useState("");
  const [selectedPartName, setSelectedPartName] = useState<string | null>(null);
  const [frame, setFrame] = useState(0);
  const [totalFrames, setTotalFrames] = useState(72);
  const [isPlaying, setIsPlaying] = useState(false);

  // Live Streaming State
  const [busy, setBusy] = useState(false);
  const [busyMedia, setBusyMedia] = useState(false);
  const [streamingConvId, setStreamingConvId] = useState<string | null>(null);
  const [liveRunId, setLiveRunId] = useState<string | null>(null);
  const [liveReasoning, setLiveReasoning] = useState("");
  const [liveText, setLiveText] = useState("");
  const [liveTools, setLiveTools] = useState<ToolCallTrace[]>([]);

  const activeSpaceIdRef = useRef<number>(1);
  const activeConvIdRef = useRef<string>("");
  const streamingConvIdRef = useRef<string | null>(null);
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

  const prefetchConversationThread = async (_spaceId: number, convId: string) => {
    if (!convId || messagesCacheRef.current[convId] || prefetchingConvsRef.current.has(convId)) {
      return;
    }
    prefetchingConvsRef.current.add(convId);
    try {
      const d = await apiGet(`/api/conversations/thread?conversation_id=${encodeURIComponent(convId)}`);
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
        setSpace(d.space);
        activeSpaceIdRef.current = d.space.space_id;
        setScriptDraft(d.space.primary_script || "");
        const fm = /frames\s*=\s*(\d+)/.exec(d.space.primary_script || "");
        if (fm) setTotalFrames(Math.max(12, parseInt(fm[1], 10)));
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
        const fm = /frames\s*=\s*(\d+)/.exec(data.space.primary_script || "");
        if (fm) setTotalFrames(Math.max(12, parseInt(fm[1], 10)));
      }
      setConversations(data.conversations || []);
      if (data.conversations_by_space) {
        setConversationsBySpace(data.conversations_by_space);
      }
      if (data.active_conversation_id) {
        setActiveConversationId(data.active_conversation_id);
        activeConvIdRef.current = data.active_conversation_id;
        messagesCacheRef.current[data.active_conversation_id] = data.messages || [];
      }
      setMessages(data.messages || []);
      // Background pre-warm sibling conversations of the active project for 0ms clicks!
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
    loadBootstrap();
  }, [apiBaseUrl]);

  // Cross-Origin SSE Event Stream from Headless Rust Agent Server
  useEffect(() => {
    const es = openAgentEventStream();
    es.onopen = () => setApiConnected(true);
    es.onerror = () => setApiConnected(false);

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
          loadBootstrap(activeSpaceIdRef.current, activeConvIdRef.current);
          return;
        }
        switch (evKind) {
          case "run_started":
            if (
              ev.space_id === activeSpaceIdRef.current &&
              (!ev.conversation_id ||
                ev.conversation_id === activeConvIdRef.current ||
                ev.conversation_id === streamingConvIdRef.current)
            ) {
              setLiveRunId(ev.run_id);
              setLiveReasoning("");
              setLiveText("");
              setLiveTools([]);
            }
            break;
          case "reasoning_delta":
            if (ev.conversation_id === activeConvIdRef.current) {
              setLiveReasoning((p) => p + ev.delta);
            }
            break;
          case "text_delta":
            if (ev.conversation_id === activeConvIdRef.current) {
              setLiveText((p) => p + ev.delta);
            }
            break;
          case "tool_call_started":
            if (ev.conversation_id === activeConvIdRef.current) {
              setLiveTools((prev) => [
                ...prev,
                {
                  id: ev.call_id,
                  name: ev.tool_name,
                  arguments: ev.arguments,
                  status: "running",
                },
              ]);
            }
            break;
          case "tool_progress":
            if (ev.conversation_id === activeConvIdRef.current) {
              setLiveTools((prev) =>
                prev.map((t) =>
                  t.id === ev.call_id ? { ...t, progress: ev.message } : t
                )
              );
            }
            break;
          case "tool_call_finished":
            if (ev.conversation_id === activeConvIdRef.current) {
              setLiveTools((prev) =>
                prev.map((t) =>
                  t.id === ev.call_id
                    ? {
                        ...t,
                        status: ev.failed ? "failed" : "completed",
                        output_preview: ev.output_preview,
                      }
                    : t
                )
              );
            }
            break;
          case "scene_artifact_updated":
            if (ev.space_id === activeSpaceIdRef.current) {
              setArtifactOpen(true);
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
            if (ev.conversation_id && ev.conversation_id === activeConvIdRef.current) {
              // Resilient SSE sync: ensures long multi-subagent runs update immediately even if an intermediate HTTP proxy timed out
              void apiGet(
                `/api/conversations/thread?conversation_id=${encodeURIComponent(ev.conversation_id)}`
              ).then((th) => {
                if (th?.ok && Array.isArray(th.messages)) {
                  messagesCacheRef.current[ev.conversation_id] = th.messages;
                  if (activeConvIdRef.current === ev.conversation_id) {
                    setMessages(th.messages);
                    setLiveRunId(null);
                    setStreamingConvId(null);
                    setBusy(false);
                  }
                }
              });
            } else if (ev.conversation_id && ev.conversation_id !== activeConvIdRef.current) {
              delete messagesCacheRef.current[ev.conversation_id];
              void prefetchConversationThread(ev.space_id || activeSpaceIdRef.current, ev.conversation_id);
            }
            break;
        }
      } catch {
        // ignore keepalive
      }
    });

    return () => es.close();
  }, [apiBaseUrl]);

  useEffect(() => {
    if (!isPlaying) return;
    const timer = setInterval(() => {
      setFrame((f) => (f + 1) % (totalFrames + 1));
    }, 1000 / 24);
    return () => clearInterval(timer);
  }, [isPlaying, totalFrames]);

  // ==================== Actions ====================

  const handleSendPrompt = async (prompt: string, isBtw: boolean) => {
    if (!space) return;
    const targetSpaceId = space.space_id;
    const targetConvId = activeConvIdRef.current || activeConversationId;
    const displayText = selectedPartName
      ? `[🎯 选中部件 \`${selectedPartName}\`] ${prompt}`
      : prompt;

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
      setBusy(true);
      streamingConvIdRef.current = targetConvId;
      setStreamingConvId(targetConvId);
      try {
        const data = await apiPost("/api/agent/btw", {
          space_id: targetSpaceId,
          conversation_id: targetConvId,
          question: prompt,
        });
        if (!data.ok && data.error) pushToast("error", data.error);
        const th = await apiGet(
          `/api/conversations/thread?conversation_id=${encodeURIComponent(targetConvId)}`
        );
        if (th?.ok && Array.isArray(th.messages)) {
          messagesCacheRef.current[targetConvId] = th.messages;
          if (activeConvIdRef.current === targetConvId) {
            setMessages(th.messages);
          }
        }
      } finally {
        streamingConvIdRef.current = null;
        setStreamingConvId(null);
        setBusy(false);
      }
      return;
    }

    setBusy(true);
    streamingConvIdRef.current = targetConvId;
    setStreamingConvId(targetConvId);
    setLiveReasoning("");
    setLiveText("");
    setLiveTools([]);

    try {
      const data = await apiPost("/api/agent/run", {
        space_id: targetSpaceId,
        conversation_id: targetConvId,
        cartridge_id: space.cartridge_id,
        prompt,
        current_script: scriptDraft,
        target_part: selectedPartName,
      });
      const resolvedConvId = data.conversation_id || targetConvId;
      if (data.space) {
        spaceCacheRef.current[data.space.space_id] = data.space;
        if (activeSpaceIdRef.current === data.space.space_id) {
          setSpace(data.space);
          setScriptDraft(data.space.primary_script || "");
        }
      }
      if (data.conversations && activeSpaceIdRef.current === targetSpaceId) {
        setConversations(data.conversations);
      }
      if (data.conversations_by_space) {
        setConversationsBySpace(data.conversations_by_space);
      }
      if (Array.isArray(data.messages)) {
        messagesCacheRef.current[resolvedConvId] = data.messages;
        if (activeConvIdRef.current === resolvedConvId) {
          setMessages(data.messages);
        }
      }
      if (data.colab_jobs) setColabJobs(data.colab_jobs);
      if (data.bunny_tasks) setBunnyTasks(data.bunny_tasks);
      if (!data.ok && data.error) pushToast("error", data.error);
    } catch (err: any) {
      pushToast("error", `请求发送失败: ${err?.message || err}`);
    } finally {
      setLiveRunId(null);
      setLiveReasoning("");
      setLiveText("");
      setLiveTools([]);
      streamingConvIdRef.current = null;
      setStreamingConvId(null);
      setBusy(false);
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
        setSpace(data.space);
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
          onToggleTheme={() => setTheme((t) => (t === "dark" ? "light" : "dark"))}
          onCollapse={() => setSidebarCollapsed(true)}
          onOpenSettings={(tab) => setSettingsTab(tab || "models")}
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
              loadBootstrap(d.space.space_id);
            }
          }}
          onDuplicateSpace={async (space_id) => {
            const d = await apiPost("/api/spaces/duplicate", { space_id });
            if (d.ok && d.space) {
              pushToast("success", `已克隆项目「${d.space.title}」`);
              loadBootstrap(d.space.space_id);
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
            loadBootstrap();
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
            transportTelemetry={transportTelemetry}
            detectedLocalClis={detectedLocalClis}
            miniApps={miniApps.filter(
              (m) => !space || m.cartridge_id === space.cartridge_id
            )}
            activeTasksCount={activeTasksCount}
            liveRunId={liveRunId}
            liveReasoning={liveReasoning}
            liveText={liveText}
            liveTools={liveTools}
            selectedPartName={selectedPartName}
            busy={busy}
            isStreaming={
              Boolean(busy || liveRunId) &&
              (!streamingConvId || streamingConvId === activeConversationId)
            }
            onExpandSidebar={() => setSidebarCollapsed(false)}
            onToggleArtifact={() => setArtifactOpen((o) => !o)}
            onOpenSettings={(tab) => setSettingsTab(tab || "models")}
            onSelectSpaceAndConversation={(sid, cid) => {
              void selectSpaceAndConversationFast(sid, cid);
            }}
            onCreateConversation={() => {
              if (space) handleCreateConversationInSpace(space.space_id);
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
                // Disable automatic Astra/Opus override when the user explicitly selects another primary model (e.g. DeepSeek / MiniMax / Kimi)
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
            onStopRun={async (runId) => {
              await apiPost("/api/agent/steer", { run_id: runId, action: "stop" });
              pushToast("info", "已发送停止生成指令");
            }}
            onCompactConversation={async () => {
              if (!space) return;
              await apiPost("/api/agent/compact", {
                space_id: space.space_id,
                conversation_id: activeConversationId,
              });
              pushToast("success", "已完成早期对话压缩归档");
              loadBootstrap(space.space_id, activeConversationId);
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
                handleSendPrompt(retryPrompt, false);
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
              setBusy(true);
              try {
                const d = await apiPost("/api/agent/approve-tool", {
                  space_id: space.space_id,
                  conversation_id: conversationId,
                  tool_call_id: callId,
                  action,
                  edited_arguments: editedArgs,
                  reject_reason: rejectReason,
                });
                if (d.space) setSpace(d.space);
                if (d.messages) setMessages(d.messages);
                if (d.colab_jobs) setColabJobs(d.colab_jobs);
              } finally {
                setBusy(false);
              }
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
              loadBootstrap(space.space_id, activeConversationId);
            }}
            onSelectPart={setSelectedPartName}
            onRequestContactSheet={async () => {
              setBusyMedia(true);
              try {
                const d = await apiPost("/api/studio/contact-sheet", {
                  space_id: space.space_id,
                  script: scriptDraft,
                });
                if (d.space) {
                  setSpace(d.space);
                  pushToast("success", "2x2 四视角接触表渲染完成");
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
                  frames: Math.min(totalFrames, 36),
                  fps: 24,
                  width: 512,
                  height: 512,
                  spp: 16,
                });
                if (d.space) {
                  setSpace(d.space);
                  pushToast("success", "本机 GPU MP4 动画渲染完成");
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
                  conversation_id: activeConversationId,
                  user_goal: "执行当前场景四视图多模态几何与美学终审",
                });
                pushToast("success", "四视图零信任终审已完成");
                loadBootstrap(space.space_id, activeConversationId);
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
            onRefreshSpace={() => loadBootstrap(space.space_id, activeConversationId)}
          />
        )}
      </div>

      {/* 3. Unified Preferences & Credentials Modal */}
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
          onRefresh={() => loadBootstrap(space?.space_id, activeConversationId)}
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
