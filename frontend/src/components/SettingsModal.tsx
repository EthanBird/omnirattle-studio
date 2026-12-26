import React, { useEffect, useState } from "react";
import {
  BookLock,
  Check,
  Cpu,
  ExternalLink,
  Globe,
  KeyRound,
  ListFilter,
  Loader2,
  LogIn,
  RefreshCw,
  ShieldCheck,
  SlidersHorizontal,
  Terminal,
  X,
  Zap,
} from "lucide-react";
import {
  ColabCuStatus,
  ConstraintRecord,
  DetectedLocalCliAuth,
  FastColabStatusReport,
  IncrementalTransportTelemetry,
  ProviderCatalogEntry,
  ProviderSummary,
  ProviderTransportOptions,
  RoutingPolicyState,
  inferClientModalityTags,
} from "../types";
import { apiGet, apiPost, getApiBaseUrl, setApiBaseUrl } from "../api/client";

interface SettingsModalProps {
  initialTab: string;
  spaceId: number;
  providers: ProviderSummary[];
  providerCatalog: ProviderCatalogEntry[];
  transportTelemetry: IncrementalTransportTelemetry | null;
  fastcolabStatus: FastColabStatusReport | null;
  detectedLocalClis: DetectedLocalCliAuth[];
  policy: RoutingPolicyState | null;
  constraints: ConstraintRecord[];
  computeNodes: any[];
  colabJobs: any[];
  onClose: () => void;
  onRefresh: () => void;
  onReconnectApiBase: (newUrl: string) => void;
  onSavePolicy: (next: RoutingPolicyState) => void;
  onNotify: (kind: "success" | "error" | "info", text: string) => void;
}

function parseProviderOpts(
  raw?: string,
  fallbackIncremental = false
): ProviderTransportOptions {
  if (!raw || raw === "{}") {
    return {
      incremental_mode: fallbackIncremental,
      wire_protocol: "auto",
      session_cache_affinity: true,
    };
  }
  try {
    const parsed = JSON.parse(raw);
    return {
      incremental_mode: parsed.incremental_mode ?? fallbackIncremental,
      wire_protocol: parsed.wire_protocol || "auto",
      session_cache_affinity: parsed.session_cache_affinity ?? true,
      modality_tags: parsed.modality_tags,
      model_modality_overrides: parsed.model_modality_overrides,
      model_quotas: parsed.model_quotas,
    };
  } catch {
    return {
      incremental_mode: fallbackIncremental,
      wire_protocol: "auto",
      session_cache_affinity: true,
    };
  }
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  initialTab,
  spaceId,
  providers,
  providerCatalog,
  transportTelemetry,
  fastcolabStatus,
  detectedLocalClis,
  policy,
  constraints,
  computeNodes,
  colabJobs,
  onClose,
  onRefresh,
  onReconnectApiBase,
  onSavePolicy,
  onNotify,
}) => {
  const [tab, setTab] = useState(initialTab || "models");

  // Decoupled Backend API URL state
  const [serverUrlDraft, setServerUrlDraft] = useState(getApiBaseUrl());
  const [serverPingMsg, setServerPingMsg] = useState("");

  // Protocol-level OAuth 2.0 PKCE / DPoP flow state (`antigravity-oauth` | `google-ai-plan` | `chatgpt-oauth`)
  const [oauthFlow, setOauthFlow] = useState<{
    provider_slug: string;
    authorize_url: string;
    redirect_uri?: string;
    callback_port?: number;
    auto_loopback?: boolean;
    notice?: string;
    state: string;
  } | null>(null);
  const [startingOauthSlug, setStartingOauthSlug] = useState<string | null>(null);
  const [oauthClientCfgSlug, setOauthClientCfgSlug] = useState<string | null>(null);
  const [oauthClientIdDraft, setOauthClientIdDraft] = useState("");
  const [oauthClientSecretDraft, setOauthClientSecretDraft] = useState("");
  const [pastedCallback, setPastedCallback] = useState("");
  const [pingMap, setPingMap] = useState<Record<string, string>>({});
  const [fetchingProviderSlug, setFetchingProviderSlug] = useState<string | null>(null);

  // Add Provider Form + Live Model List Discovery State
  const defaultGo = providerCatalog.find((c) => c.slug === "opencode-go");
  const [keyForm, setKeyForm] = useState({
    provider_slug: "opencode-go",
    base_url: defaultGo?.default_base_url || "https://opencode.ai/zen/go/v1",
    default_model: defaultGo?.default_model || "kimi-k2.5",
    api_key: "",
    incremental_mode: true,
    wire_protocol: "auto" as "auto" | "responses" | "chat_completions",
    session_cache_affinity: true,
  });
  const [formFetchedModels, setFormFetchedModels] = useState<string[]>([]);
  const [formModelFilter, setFormModelFilter] = useState("");
  const [fetchingFormModels, setFetchingFormModels] = useState(false);

  // Compute, FastColab & Structured Colab CU Status
  const [localHw, setLocalHw] = useState<any>(null);
  const [colabCu, setColabCu] = useState<ColabCuStatus | null>(null);
  const [loadingCu, setLoadingCu] = useState(false);
  const [releasingGpu, setReleasingGpu] = useState(false);
  const [fcStatus, setFcStatus] = useState<FastColabStatusReport | null>(fastcolabStatus);
  const [fcLoginSession, setFcLoginSession] = useState<{
    authorize_url: string;
    redirect_uri: string;
    callback_port: number;
  } | null>(null);
  const [fcCallbackPaste, setFcCallbackPaste] = useState("");
  const [fcSyncMsg, setFcSyncMsg] = useState("");

  const [sshProbe, setSshProbe] = useState("");
  const [sshForm, setSshForm] = useState({
    node_name: "linux-rattle-01",
    ssh_host: "192.168.1.100",
    ssh_port: 22,
    ssh_username: "ubuntu",
    remote_workspace_dir: "/var/lib/omnirattle",
  });

  const [ruleCat, setRuleCat] = useState("geometry_tol");
  const [ruleText, setRuleText] = useState("");

  useEffect(() => {
    setFcStatus(fastcolabStatus);
  }, [fastcolabStatus]);

  useEffect(() => {
    if (
      oauthFlow &&
      oauthFlow.auto_loopback &&
      providers.some((p) => p.provider_slug === oauthFlow.provider_slug && p.is_connected)
    ) {
      setOauthFlow(null);
      setPastedCallback("");
    }
  }, [providers, oauthFlow]);

  useEffect(() => {
    if (tab === "compute") {
      apiGet("/api/compute/local-hardware").then(setLocalHw).catch(() => {});
      apiGet("/api/compute/fastcolab/status")
        .then((r) => {
          if (r.ok && r.status) setFcStatus(r.status);
        })
        .catch(() => {});
      queryColabCu(true);
    }
  }, [tab]);

  const queryColabCu = async (silent = false) => {
    setLoadingCu(true);
    try {
      const res: ColabCuStatus = await apiGet("/api/colab/status");
      setColabCu(res);
      if (!silent) {
        if (res.ok && res.paid_cu_balance != null) {
          onNotify(
            "success",
            `Colab 余额: ${res.paid_cu_balance} CU · 费率: ${res.burn_rate_hourly ?? 0} CU/h`
          );
        } else if (!res.ok) {
          onNotify("error", res.error || "查询 Colab CU 失败");
        }
      }
    } finally {
      setLoadingCu(false);
    }
  };

  const selectedCatalog = providerCatalog.find(
    (c) => c.slug === keyForm.provider_slug
  );

  const selectCatalogProvider = (slug: string) => {
    setFormFetchedModels([]);
    setFormModelFilter("");
    const entry = providerCatalog.find((c) => c.slug === slug);
    if (entry) {
      setKeyForm({
        provider_slug: entry.slug,
        base_url: entry.default_base_url,
        default_model: entry.default_model,
        api_key: "",
        incremental_mode: entry.incremental_default,
        wire_protocol: "auto",
        session_cache_affinity: true,
      });
    } else {
      setKeyForm({
        provider_slug: "custom",
        base_url: "http://127.0.0.1:8000/v1",
        default_model: "custom-model",
        api_key: "",
        incremental_mode: false,
        wire_protocol: "auto",
        session_cache_affinity: false,
      });
    }
  };

  const roleList: {
    key: keyof RoutingPolicyState["matrix"];
    label: string;
    aesthetic: boolean;
  }[] = [
    { key: "director_coordinator", label: "主协调器 (DirectorBunny)", aesthetic: true },
    { key: "aesthetic_sculptor", label: "3D 雕塑与布光师", aesthetic: true },
    { key: "cinematographer_animator", label: "骨骼与镜头动画师", aesthetic: true },
    { key: "adversarial_verifier", label: "四视图零信任终审", aesthetic: true },
    { key: "rattle_formal_prover", label: "Rattle 形式化定理证明", aesthetic: false },
    { key: "explore_indexer", label: "快速检索与 /btw 问答", aesthetic: false },
  ];

  const candidateModelsForForm = Array.from(
    new Set([
      ...formFetchedModels,
      ...(selectedCatalog?.recommended_models || []),
    ])
  ).filter(
    (m) =>
      !formModelFilter.trim() ||
      m.toLowerCase().includes(formModelFilter.trim().toLowerCase())
  );

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="settings-modal" onClick={(e) => e.stopPropagation()}>
        {/* Left Navigation */}
        <nav className="settings-nav">
          <div
            style={{
              fontWeight: 600,
              fontSize: "var(--fs-sm)",
              padding: "2px 11px 12px",
              color: "var(--text-primary)",
            }}
          >
            偏好设置
          </div>
          {[
            { id: "models", label: "模型与多厂商鉴权", icon: <KeyRound size={14} /> },
            { id: "routing", label: "Agent 路由与阈值", icon: <SlidersHorizontal size={14} /> },
            { id: "compute", label: "FastColab 与算力", icon: <Cpu size={14} /> },
            { id: "constraints", label: "持久约束账本", icon: <BookLock size={14} /> },
            { id: "server", label: "前后端连接", icon: <Globe size={14} /> },
          ].map((item) => (
            <div
              key={item.id}
              className={`nav-item ${tab === item.id ? "active" : ""}`}
              onClick={() => setTab(item.id)}
            >
              <div style={{ display: "flex", alignItems: "center", gap: 9 }}>
                {item.icon}
                <span>{item.label}</span>
              </div>
            </div>
          ))}
        </nav>

        {/* Right Content Body */}
        <div className="settings-body">
          <div
            style={{
              display: "flex",
              justifyContent: "space-between",
              alignItems: "center",
              marginBottom: 20,
            }}
          >
            <h3 style={{ margin: 0, fontSize: "var(--fs-lg)", fontWeight: 600 }}>
              {tab === "models" && "多厂商模型接入与实时模型列表拉取"}
              {tab === "routing" && "3D 空间美学保护锁与动态多智能体阈值"}
              {tab === "compute" && "FastColab 云端 GPU 登录、CU 监控与算力节点"}
              {tab === "constraints" && "抗上下文压缩持久约束账本 (≤ 500 Tokens)"}
              {tab === "server" && "前后端分离 API 端点配置"}
            </h3>
            <button className="icon-btn" onClick={onClose}>
              <X size={16} />
            </button>
          </div>

          {/* ==================== 1. MODELS & LIVE MODEL CATALOG DISCOVERY ==================== */}
          {tab === "models" && (
            <div style={{ display: "flex", flexDirection: "column", gap: 18 }}>
              {/* Incremental Transport Live Telemetry Banner */}
              {transportTelemetry && (
                <div
                  className="settings-card"
                  style={{
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 14,
                    flexWrap: "wrap",
                  }}
                >
                  <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                    <Zap size={16} style={{ color: "var(--accent-emerald)", flexShrink: 0 }} />
                    <div>
                      <div style={{ fontWeight: 500, fontSize: "var(--fs-sm)" }}>
                        增量上下文续传与 KV 亲和引擎 (OpenCode Go / Responses)
                      </div>
                      <div style={{ fontSize: "var(--fs-xs)", color: "var(--text-secondary)" }}>
                        通过 `previous_response_id` 仅传输单步新增工具 Delta，避免多步建模重复重传完整对话
                      </div>
                    </div>
                  </div>
                  <div
                    className="tabular"
                    style={{
                      display: "flex",
                      gap: 14,
                      fontSize: "var(--fs-xs)",
                      color: "var(--text-secondary)",
                    }}
                  >
                    <span>
                      请求 <strong style={{ color: "var(--text-primary)" }}>{transportTelemetry.total_requests}</strong>
                    </span>
                    <span>
                      增量命中{" "}
                      <strong style={{ color: "var(--accent-emerald)" }}>
                        {transportTelemetry.incremental_delta_hits}
                      </strong>
                    </span>
                    <span>
                      省流{" "}
                      <strong style={{ color: "var(--accent-emerald)" }}>
                        {(transportTelemetry.total_saved_bytes / 1024).toFixed(1)} KB
                      </strong>
                    </span>
                    {transportTelemetry.last_ttft_ms != null && (
                      <span>
                        首 Token{" "}
                        <strong style={{ color: "var(--text-primary)" }}>
                          {transportTelemetry.last_ttft_ms} ms
                        </strong>
                      </span>
                    )}
                  </div>
                </div>
              )}

              {/* Detected Local CLI Credentials */}
              {detectedLocalClis.length > 0 && (
                <div className="settings-card">
                  <div style={{ fontWeight: 500, fontSize: "var(--fs-sm)", marginBottom: 10 }}>
                    本机已登录 CLI / jcode 凭据一键导入（AES-256-GCM 加密入库）
                  </div>
                  <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                    {detectedLocalClis.map((cli) => (
                      <div
                        key={cli.source_id}
                        style={{
                          display: "flex",
                          justifyContent: "space-between",
                          alignItems: "center",
                          gap: 12,
                          padding: "6px 0",
                          borderTop: "1px solid var(--border-subtle)",
                        }}
                      >
                        <div>
                          <div style={{ fontSize: "var(--fs-sm)", fontWeight: 500 }}>
                            {cli.source_label}
                          </div>
                          <div style={{ fontSize: "var(--fs-xs)", color: "var(--text-muted)" }}>
                            默认模型 <span className="mono">{cli.detected_model}</span> ·{" "}
                            <span className="mono">{cli.masked_preview}</span>
                          </div>
                        </div>
                        <button
                          className="primary-btn"
                          style={{ height: 29 }}
                          onClick={async () => {
                            await apiPost("/api/models/import-local-cli", {
                              source_id: cli.source_id,
                            });
                            onNotify("success", `已导入 ${cli.display_name}`);
                            onRefresh();
                          }}
                        >
                          一键导入
                        </button>
                      </div>
                    ))}
                  </div>
                </div>
              )}

              {/* Connected Vault Providers with Live Model List Fetcher & Model Selector */}
              {providers.length > 0 && (
                <div className="settings-card">
                  <div style={{ fontWeight: 500, fontSize: "var(--fs-sm)", marginBottom: 10 }}>
                    已连接厂商渠道 ({providers.length})
                  </div>
                  <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
                    {providers.map((p) => {
                      const cat = providerCatalog.find((c) => c.slug === p.provider_slug);
                      const opts = parseProviderOpts(
                        p.extra_options_json,
                        cat?.incremental_default ?? false
                      );
                      const availableModels = Array.from(
                        new Set([
                          p.default_model,
                          ...(p.discovered_models || []),
                          ...(cat?.recommended_models || []),
                        ])
                      );
                      const isFetchingThis = fetchingProviderSlug === p.provider_slug;

                      return (
                        <div
                          key={p.provider_slug}
                          style={{
                            padding: "11px 13px",
                            borderRadius: 10,
                            border: "1px solid var(--border-subtle)",
                            background: "var(--bg-app)",
                            display: "flex",
                            flexDirection: "column",
                            gap: 9,
                          }}
                        >
                          <div
                            style={{
                              display: "flex",
                              justifyContent: "space-between",
                              alignItems: "center",
                              gap: 10,
                              flexWrap: "wrap",
                            }}
                          >
                            <div>
                              <div
                                style={{
                                  display: "flex",
                                  alignItems: "center",
                                  gap: 8,
                                  flexWrap: "wrap",
                                  fontSize: "var(--fs-sm)",
                                  fontWeight: 500,
                                }}
                              >
                                <span>{p.display_name}</span>
                                {p.provider_slug === "antigravity-oauth" && (
                                  <span className="domain-tag">Cloud Code v1internal</span>
                                )}
                                {p.provider_slug === "google-ai-plan" && (
                                  <span className="badge-emerald">DPoP · OpenCode 独立额度</span>
                                )}
                                {p.account_id && p.account_id.includes("@") && (
                                  <span className="domain-tag mono">
                                    {p.account_id.split("|")[0]}
                                  </span>
                                )}
                                {opts.model_quotas?.[p.default_model]?.remaining_pct != null && (
                                  <span
                                    className="badge-emerald tabular"
                                    title={
                                      opts.model_quotas[p.default_model]?.reset_time
                                        ? `重置时间: ${opts.model_quotas[p.default_model].reset_time}`
                                        : "Antigravity 模型剩余配额百分比"
                                    }
                                  >
                                    配额 {opts.model_quotas[p.default_model].remaining_pct}%
                                  </span>
                                )}
                                {cat?.supports_incremental && opts.incremental_mode && (
                                  <span className="badge-emerald">
                                    <Zap size={10.5} />
                                    增量开启
                                  </span>
                                )}
                                {p.discovered_models && p.discovered_models.length > 0 && (
                                  <span className="domain-tag">
                                    {p.discovered_models.length} 模型已同步
                                  </span>
                                )}
                              </div>
                              <div
                                className="mono"
                                style={{
                                  fontSize: "var(--fs-2xs)",
                                  color: "var(--text-muted)",
                                  marginTop: 3,
                                }}
                              >
                                {p.base_url} · {p.masked_credential}
                                {pingMap[p.provider_slug]
                                  ? ` · ${pingMap[p.provider_slug]}`
                                  : ""}
                              </div>
                            </div>

                            <div
                              style={{
                                display: "flex",
                                alignItems: "center",
                                gap: 6,
                                flexWrap: "wrap",
                              }}
                            >
                              {/* Live Model Dropdown right on Connected Provider Row */}
                              <select
                                className="form-select mono"
                                style={{
                                  width: 210,
                                  height: 29,
                                  fontSize: "var(--fs-xs)",
                                  background: "var(--bg-elevated)",
                                }}
                                value={p.default_model}
                                onChange={async (e) => {
                                  const nextModel = e.target.value;
                                  await apiPost("/api/models/options", {
                                    provider_slug: p.provider_slug,
                                    extra_options: opts,
                                    default_model: nextModel,
                                  });
                                  onNotify("success", `默认模型已切换为 ${nextModel}`);
                                  onRefresh();
                                }}
                              >
                                {availableModels.map((mId) => {
                                  const qPct = opts.model_quotas?.[mId]?.remaining_pct;
                                  return (
                                    <option key={mId} value={mId}>
                                      {qPct != null ? `${mId} (${qPct}%)` : mId}
                                    </option>
                                  );
                                })}
                              </select>

                              {/* Fetch Live `/models` Catalog Button */}
                              <button
                                className="ghost-pill"
                                disabled={isFetchingThis}
                                title="从该厂商 API 端点实时拉取可用模型列表"
                                onClick={async () => {
                                  setFetchingProviderSlug(p.provider_slug);
                                  try {
                                    const res = await apiPost("/api/models/fetch-models", {
                                      provider_slug: p.provider_slug,
                                    });
                                    if (res.ok) {
                                      onNotify(
                                        "success",
                                        res.note || `已拉取 ${res.count} 个模型`
                                      );
                                      onRefresh();
                                    } else {
                                      onNotify("error", res.error || "获取模型列表失败");
                                    }
                                  } finally {
                                    setFetchingProviderSlug(null);
                                  }
                                }}
                              >
                                {isFetchingThis ? (
                                  <Loader2 size={12} className="pulse-dot" />
                                ) : (
                                  <RefreshCw size={12} />
                                )}
                                <span>获取模型列表</span>
                              </button>

                              {cat?.supports_incremental && (
                                <button
                                  className={`ghost-pill ${
                                    opts.incremental_mode ? "active" : ""
                                  }`}
                                  title="切换增量请求模式"
                                  onClick={async () => {
                                    const nextOpts = {
                                      ...opts,
                                      incremental_mode: !opts.incremental_mode,
                                    };
                                    await apiPost("/api/models/options", {
                                      provider_slug: p.provider_slug,
                                      extra_options: nextOpts,
                                    });
                                    onRefresh();
                                  }}
                                >
                                  <Zap
                                    size={12}
                                    style={{
                                      color: opts.incremental_mode
                                        ? "var(--accent-emerald)"
                                        : "var(--text-muted)",
                                    }}
                                  />
                                  <span>
                                    {opts.incremental_mode ? "增量已开" : "开启增量"}
                                  </span>
                                </button>
                              )}

                              {cat?.alt_base_url && (
                                <button
                                  className="ghost-pill"
                                  title="在国际站与国内站端点间切换"
                                  onClick={async () => {
                                    const nextUrl =
                                      p.base_url === cat.default_base_url
                                        ? cat.alt_base_url
                                        : cat.default_base_url;
                                    await apiPost("/api/models/options", {
                                      provider_slug: p.provider_slug,
                                      extra_options: opts,
                                      base_url: nextUrl,
                                    });
                                    onNotify("info", `已切换端点至 ${nextUrl}`);
                                    onRefresh();
                                  }}
                                >
                                  切换站点
                                </button>
                              )}

                              <button
                                className="ghost-pill"
                                onClick={async () => {
                                  setPingMap((m) => ({
                                    ...m,
                                    [p.provider_slug]: "测速中…",
                                  }));
                                  const res = await apiPost("/api/models/test", {
                                    provider_slug: p.provider_slug,
                                  });
                                  setPingMap((m) => ({
                                    ...m,
                                    [p.provider_slug]: res.ok
                                      ? `✓ ${res.latency_ms}ms (${res.model})`
                                      : `✗ ${res.error}`,
                                  }));
                                }}
                              >
                                测速
                              </button>

                              <button
                                className="ghost-pill"
                                onClick={async () => {
                                  await apiPost("/api/models/disconnect", {
                                    provider_slug: p.provider_slug,
                                  });
                                  onNotify("info", `已移除渠道 ${p.display_name}`);
                                  onRefresh();
                                }}
                              >
                                移除
                              </button>
                            </div>
                          </div>

                          {/* Model Modality Capability Tags (`image` / `video` / `audio`) */}
                          {(() => {
                            const curTags = inferClientModalityTags(
                              p.provider_slug,
                              p.default_model,
                              null,
                              p.extra_options_json
                            );
                            const toggleModTag = async (tag: string) => {
                              const nextSet = new Set(curTags.length ? curTags : ["text"]);
                              nextSet.add("text");
                              if (nextSet.has(tag)) nextSet.delete(tag);
                              else nextSet.add(tag);
                              const nextTags = Array.from(nextSet);
                              const nextOverrides = {
                                ...(opts.model_modality_overrides || {}),
                                [p.default_model]: nextTags,
                              };
                              await apiPost("/api/models/options", {
                                provider_slug: p.provider_slug,
                                extra_options: {
                                  ...opts,
                                  model_modality_overrides: nextOverrides,
                                },
                              });
                              onNotify(
                                "info",
                                `已更新 ${p.default_model} 模态标签: ${nextTags.join(", ")}`
                              );
                              onRefresh();
                            };
                            return (
                              <div
                                style={{
                                  display: "flex",
                                  alignItems: "center",
                                  gap: 8,
                                  flexWrap: "wrap",
                                  marginTop: 9,
                                  paddingTop: 8,
                                  borderTop: "1px dashed var(--border-subtle)",
                                  fontSize: "var(--fs-2xs)",
                                  color: "var(--text-muted)",
                                }}
                              >
                                <span>
                                  当前模型 <code className="mono">{p.default_model}</code> 模态标签（决定{" "}
                                  <code className="mono">inspect_media</code> 图/视/音能力路由）：
                                </span>
                                {[
                                  { id: "image", label: "🖼️ 图像分析" },
                                  { id: "video", label: "🎬 视频分析" },
                                  { id: "audio", label: "🔊 音频分析" },
                                ].map((mt) => {
                                  const enabled = curTags.includes(mt.id);
                                  return (
                                    <button
                                      key={mt.id}
                                      className={`ghost-pill ${enabled ? "active" : ""}`}
                                      style={{
                                        height: 22,
                                        padding: "0 8px",
                                        fontSize: "var(--fs-2xs)",
                                        opacity: enabled ? 1 : 0.62,
                                      }}
                                      title="点击切换该模型的多模态能力标签"
                                      onClick={() => void toggleModTag(mt.id)}
                                    >
                                      <span>{mt.label}</span>
                                      {enabled && <Check size={10.5} />}
                                    </button>
                                  );
                                })}
                              </div>
                            );
                          })()}
                        </div>
                      );
                    })}
                  </div>
                </div>
              )}

              {/* Protocol-Level OAuth 2.0 Subscription Channels (AGY, Google AI Plan / OpenCode Independent Quota, ChatGPT Codex) */}
              <div className="settings-card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "baseline", flexWrap: "wrap", gap: 8 }}>
                  <div style={{ fontWeight: 500, fontSize: "var(--fs-sm)" }}>
                    协议级 OAuth 2.0 订阅直连（支持浏览器自动回调与无头服务器回调粘贴）
                  </div>
                  <span style={{ fontSize: "var(--fs-2xs)", color: "var(--text-muted)" }}>
                    纯 Rust 原生协议握手 · 零 CLI 子进程依赖 · AES-256-GCM 令牌加密
                  </span>
                </div>

                {[
                  {
                    slug: "antigravity-oauth",
                    title: "Google Antigravity (AGY) Gemini OAuth",
                    badge: "Cloud Code v1internal SSE",
                    desc: "协议级直连 Google Antigravity 后端 (Gemini 4 Neon / Carbon / Hydrogen / 3.1 Pro)，支持实时拉取各模型剩余配额百分比与原生思维链。",
                    btnLabel: "授权登录 AGY",
                    placeholder: "远程部署时可粘贴 http://127.0.0.1:51121/oauth-callback?code=...",
                  },
                  {
                    slug: "google-ai-plan",
                    title: "Google AI Plan · OpenCode 独立额度 OAuth",
                    badge: "RFC 9449 DPoP · Interactions 独立配额",
                    desc: "协议级复刻 OpenCode 官方 Google AI Ultra 独立额度通道 (/v1beta/interactions:createPerUserQuota)，使用第三方编码工具专属月度额度（不扣减 AGY 额度）。",
                    btnLabel: "授权登录独立额度",
                    placeholder: "远程部署时可粘贴 http://127.0.0.1:<port>/oauth2callback?code=...",
                  },
                  {
                    slug: "chatgpt-oauth",
                    title: "ChatGPT / Codex OAuth 2.0 PKCE",
                    badge: "Codex Responses SSE",
                    desc: "支持浏览器 PKCE 授权与无头 Linux 远程回调 URL 粘贴绑定 (gpt-6.3-astra / gpt-6.2-sol)。",
                    btnLabel: "拉起 ChatGPT 授权",
                    placeholder: "粘贴回调 http://localhost:1455/auth/callback?code=...",
                  },
                ].map((ch) => {
                  const connectedEntry = providers.find(
                    (p) => p.provider_slug === ch.slug && p.is_connected
                  );
                  const isActiveFlow = oauthFlow?.provider_slug === ch.slug;
                  const isStarting = startingOauthSlug === ch.slug;
                  const connectedEmail =
                    connectedEntry?.account_id && connectedEntry.account_id.includes("@")
                      ? connectedEntry.account_id.split("|")[0]
                      : null;

                  return (
                    <div
                      key={ch.slug}
                      style={{
                        padding: "11px 13px",
                        borderRadius: 10,
                        border: isActiveFlow
                          ? "1px solid var(--accent-emerald-border)"
                          : "1px solid var(--border-subtle)",
                        background: "var(--bg-app)",
                        display: "flex",
                        flexDirection: "column",
                        gap: 9,
                      }}
                    >
                      <div
                        style={{
                          display: "flex",
                          justifyContent: "space-between",
                          alignItems: "center",
                          gap: 12,
                          flexWrap: "wrap",
                        }}
                      >
                        <div style={{ flex: 1, minWidth: 240 }}>
                          <div
                            style={{
                              display: "flex",
                              alignItems: "center",
                              gap: 8,
                              flexWrap: "wrap",
                              fontWeight: 500,
                              fontSize: "var(--fs-sm)",
                            }}
                          >
                            <span>{ch.title}</span>
                            <span className="domain-tag">{ch.badge}</span>
                            {connectedEntry && (
                              <span className="badge-emerald">
                                <Check size={10.5} />
                                {connectedEmail ? `已连接 ${connectedEmail}` : "已授权"}
                              </span>
                            )}
                          </div>
                          <div
                            style={{
                              fontSize: "var(--fs-xs)",
                              color: "var(--text-muted)",
                              marginTop: 3,
                              lineHeight: 1.5,
                            }}
                          >
                            {ch.desc}
                          </div>
                        </div>

                        <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
                          {ch.slug !== "chatgpt-oauth" && (
                            <button
                              type="button"
                              className={`ghost-pill ${oauthClientCfgSlug === ch.slug ? "active" : ""}`}
                              style={{ height: 31 }}
                              title="配置自定义 Google Desktop OAuth Client ID / Secret"
                              onClick={() =>
                                setOauthClientCfgSlug((cur) => (cur === ch.slug ? null : ch.slug))
                              }
                            >
                              <span>Client 配置</span>
                            </button>
                          )}
                          <button
                            className={connectedEntry ? "ghost-pill" : "primary-btn"}
                            style={{ height: 31 }}
                            disabled={isStarting}
                            onClick={async () => {
                              setStartingOauthSlug(ch.slug);
                              try {
                                const payload: Record<string, string> = { provider_slug: ch.slug };
                                if (
                                  oauthClientCfgSlug === ch.slug &&
                                  oauthClientIdDraft.trim() &&
                                  oauthClientSecretDraft.trim()
                                ) {
                                  payload.client_id = oauthClientIdDraft.trim();
                                  payload.client_secret = oauthClientSecretDraft.trim();
                                }
                                const d = await apiPost("/api/models/oauth/start", payload);
                                if (d?.ok === false) {
                                  if (d.missing_oauth_client) {
                                    setOauthClientCfgSlug(ch.slug);
                                  }
                                  onNotify("error", d.error || "启动 OAuth 授权失败");
                                  return;
                                }
                                setOauthClientCfgSlug(null);
                                setOauthFlow({
                                  provider_slug: ch.slug,
                                  authorize_url: d.authorize_url,
                                  redirect_uri: d.redirect_uri,
                                  callback_port: d.callback_port,
                                  auto_loopback: d.auto_loopback,
                                  notice: d.notice,
                                  state: d.state,
                                });
                                setPastedCallback("");
                                window.open(d.authorize_url, "_blank", "noopener,noreferrer");
                              } finally {
                                setStartingOauthSlug(null);
                              }
                            }}
                          >
                            {isStarting ? (
                              <Loader2 size={12.5} className="pulse-dot" />
                            ) : (
                              <LogIn size={12.5} />
                            )}
                            <span>{connectedEntry ? "重新授权" : ch.btnLabel}</span>
                          </button>
                        </div>
                      </div>

                      {oauthClientCfgSlug === ch.slug && (
                        <div
                          style={{
                            display: "grid",
                            gridTemplateColumns: "1fr 1fr",
                            gap: 8,
                            paddingTop: 8,
                            borderTop: "1px dashed var(--border-subtle)",
                          }}
                        >
                          <input
                            className="form-input mono"
                            placeholder="Google Desktop OAuth Client ID"
                            value={oauthClientIdDraft}
                            onChange={(e) => setOauthClientIdDraft(e.target.value)}
                          />
                          <input
                            className="form-input mono"
                            type="password"
                            placeholder="Google Desktop OAuth Client Secret"
                            value={oauthClientSecretDraft}
                            onChange={(e) => setOauthClientSecretDraft(e.target.value)}
                          />
                        </div>
                      )}

                      {isActiveFlow && oauthFlow && (
                        <div
                          style={{
                            display: "flex",
                            flexDirection: "column",
                            gap: 8,
                            paddingTop: 8,
                            borderTop: "1px dashed var(--border-subtle)",
                          }}
                        >
                          <div
                            style={{
                              display: "flex",
                              justifyContent: "space-between",
                              alignItems: "center",
                              gap: 8,
                              flexWrap: "wrap",
                              fontSize: "var(--fs-2xs)",
                              color: "var(--text-secondary)",
                            }}
                          >
                            <span>
                              {oauthFlow.auto_loopback
                                ? `已在本地 127.0.0.1:${oauthFlow.callback_port} 启动自动回调监听，浏览器点击同意后将自动入库；若部署在远程 Linux 主机，可粘贴跳转后的回调 URL：`
                                : "请在打开的浏览器完成授权，并将跳转后的回调 URL 粘贴至下方："}
                            </span>
                            <div style={{ display: "flex", gap: 6 }}>
                              <button
                                type="button"
                                className="ghost-pill"
                                style={{ height: 23, fontSize: "var(--fs-2xs)" }}
                                onClick={() => {
                                  navigator.clipboard?.writeText(oauthFlow.authorize_url);
                                  onNotify("info", "已复制 OAuth 授权链接到剪贴板");
                                }}
                              >
                                复制授权链接
                              </button>
                              <button
                                type="button"
                                className="ghost-pill"
                                style={{ height: 23, fontSize: "var(--fs-2xs)" }}
                                onClick={() => {
                                  setOauthFlow(null);
                                  setPastedCallback("");
                                }}
                              >
                                收起
                              </button>
                            </div>
                          </div>
                          <div style={{ display: "flex", gap: 8 }}>
                            <input
                              className="form-input mono"
                              placeholder={ch.placeholder}
                              value={pastedCallback}
                              onChange={(e) => setPastedCallback(e.target.value)}
                            />
                            <button
                              className="primary-btn"
                              disabled={!pastedCallback.trim()}
                              onClick={async () => {
                                const r = await apiPost("/api/models/oauth/complete", {
                                  provider_slug: ch.slug,
                                  callback_url_or_code: pastedCallback,
                                });
                                if (!r.ok) {
                                  onNotify("error", r.error || "OAuth 绑定失败");
                                } else {
                                  setOauthFlow(null);
                                  setPastedCallback("");
                                  onNotify(
                                    "success",
                                    `${ch.title} 授权绑定成功${
                                      r.account_label ? ` (${r.account_label})` : ""
                                    }`
                                  );
                                  onRefresh();
                                }
                              }}
                            >
                              完成绑定
                            </button>
                          </div>
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>

              {/* Add Any jcode-Compatible Provider + Live Model List Fetcher */}
              <div className="settings-card">
                <div
                  style={{
                    display: "flex",
                    justifyContent: "space-between",
                    alignItems: "baseline",
                    marginBottom: 12,
                    flexWrap: "wrap",
                    gap: 8,
                  }}
                >
                  <div style={{ fontWeight: 500, fontSize: "var(--fs-sm)" }}>
                    添加厂商渠道 (支持一键拉取远端模型列表)
                  </div>
                  {selectedCatalog && (
                    <span style={{ fontSize: "var(--fs-2xs)", color: "var(--text-muted)" }}>
                      环境变量 `{selectedCatalog.env_key}` · jcode `{selectedCatalog.jcode_env_file}`
                    </span>
                  )}
                </div>

                {/* Quick Popular Provider Pills */}
                <div style={{ display: "flex", gap: 6, flexWrap: "wrap", marginBottom: 12 }}>
                  {[
                    "opencode-go",
                    "minimax",
                    "opencode",
                    "deepseek",
                    "anthropic",
                    "kimi",
                    "zai",
                    "openrouter",
                    "ollama",
                  ].map((slug) => {
                    const entry = providerCatalog.find((c) => c.slug === slug);
                    if (!entry) return null;
                    return (
                      <button
                        key={slug}
                        className={`ghost-pill ${
                          keyForm.provider_slug === slug ? "active" : ""
                        }`}
                        onClick={() => selectCatalogProvider(slug)}
                      >
                        <span>{entry.display_name}</span>
                        {entry.supports_incremental && entry.incremental_default && (
                          <Zap size={11} style={{ color: "var(--accent-emerald)" }} />
                        )}
                      </button>
                    );
                  })}
                </div>

                <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 10 }}>
                  <select
                    className="form-select"
                    value={keyForm.provider_slug}
                    onChange={(e) => selectCatalogProvider(e.target.value)}
                  >
                    {providerCatalog
                      .filter(
                        (c) =>
                          c.slug !== "chatgpt-oauth" &&
                          c.slug !== "antigravity-oauth" &&
                          c.slug !== "google-ai-plan"
                      )
                      .map((c) => (
                        <option key={c.slug} value={c.slug}>
                          {c.display_name}
                        </option>
                      ))}
                    <option value="custom">Custom OpenAI-Compatible</option>
                  </select>

                  {/* Model Input + Live Fetch Models Button */}
                  <div style={{ display: "flex", gap: 6 }}>
                    <input
                      className="form-input mono"
                      value={keyForm.default_model}
                      onChange={(e) =>
                        setKeyForm({ ...keyForm, default_model: e.target.value })
                      }
                      placeholder="默认模型 ID"
                    />
                    <button
                      type="button"
                      className="ghost-pill"
                      style={{ height: 36, padding: "0 11px", borderRadius: 8.5 }}
                      disabled={fetchingFormModels}
                      title="填写 API Key 后点击，从该端点实时获取完整模型列表"
                      onClick={async () => {
                        setFetchingFormModels(true);
                        try {
                          const res = await apiPost("/api/models/fetch-models", {
                            provider_slug: keyForm.provider_slug,
                            base_url: keyForm.base_url,
                            api_key: keyForm.api_key.trim() || undefined,
                          });
                          if (res.ok && Array.isArray(res.models)) {
                            setFormFetchedModels(res.models);
                            if (res.models.length > 0 && !keyForm.default_model) {
                              setKeyForm((f) => ({ ...f, default_model: res.models[0] }));
                            }
                            onNotify(
                              "success",
                              res.note || `成功获取 ${res.models.length} 个模型`
                            );
                          } else {
                            onNotify("error", res.error || "获取模型列表失败");
                          }
                        } finally {
                          setFetchingFormModels(false);
                        }
                      }}
                    >
                      {fetchingFormModels ? (
                        <Loader2 size={13} className="pulse-dot" />
                      ) : (
                        <ListFilter size={13} />
                      )}
                      <span>
                        {formFetchedModels.length > 0
                          ? `已拉取 (${formFetchedModels.length})`
                          : "获取模型列表"}
                      </span>
                    </button>
                  </div>

                  {/* Searchable Fetched / Recommended Model Picker */}
                  {candidateModelsForForm.length > 0 && (
                    <div
                      style={{
                        gridColumn: "span 2",
                        display: "flex",
                        flexDirection: "column",
                        gap: 7,
                        padding: "9px 11px",
                        borderRadius: 9,
                        background: "var(--bg-app)",
                        border: "1px solid var(--border-subtle)",
                      }}
                    >
                      <div
                        style={{
                          display: "flex",
                          justifyContent: "space-between",
                          alignItems: "center",
                          gap: 8,
                        }}
                      >
                        <span style={{ fontSize: "var(--fs-2xs)", color: "var(--text-muted)" }}>
                          {formFetchedModels.length > 0
                            ? `远端可用模型 (${formFetchedModels.length}) · 点击选择：`
                            : "推荐模型 · 点击选择："}
                        </span>
                        {formFetchedModels.length > 8 && (
                          <input
                            className="form-input"
                            style={{ width: 190, height: 25, fontSize: "var(--fs-2xs)" }}
                            placeholder="搜索过滤模型 ID…"
                            value={formModelFilter}
                            onChange={(e) => setFormModelFilter(e.target.value)}
                          />
                        )}
                      </div>
                      <div
                        style={{
                          display: "flex",
                          gap: 6,
                          flexWrap: "wrap",
                          maxHeight: 112,
                          overflowY: "auto",
                        }}
                      >
                        {candidateModelsForForm.slice(0, 60).map((m) => (
                          <button
                            key={m}
                            type="button"
                            className={`ghost-pill mono ${
                              keyForm.default_model === m ? "active" : ""
                            }`}
                            style={{
                              height: 24,
                              padding: "0 8px",
                              fontSize: "var(--fs-2xs)",
                            }}
                            onClick={() => setKeyForm({ ...keyForm, default_model: m })}
                          >
                            {m}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  <div
                    style={{
                      gridColumn: "span 2",
                      display: "flex",
                      gap: 8,
                    }}
                  >
                    <input
                      className="form-input mono"
                      value={keyForm.base_url}
                      onChange={(e) =>
                        setKeyForm({ ...keyForm, base_url: e.target.value })
                      }
                      placeholder="API Base URL"
                    />
                    {selectedCatalog?.alt_base_url && (
                      <button
                        type="button"
                        className="ghost-pill"
                        style={{ height: 36, padding: "0 12px" }}
                        onClick={() =>
                          setKeyForm({
                            ...keyForm,
                            base_url:
                              keyForm.base_url === selectedCatalog.default_base_url
                                ? selectedCatalog.alt_base_url!
                                : selectedCatalog.default_base_url,
                          })
                        }
                      >
                        切换国际/国内站
                      </button>
                    )}
                  </div>

                  {selectedCatalog?.requires_api_key !== false && (
                    <input
                      className="form-input mono"
                      style={{ gridColumn: "span 2" }}
                      type="password"
                      value={keyForm.api_key}
                      onChange={(e) =>
                        setKeyForm({ ...keyForm, api_key: e.target.value })
                      }
                      placeholder={`输入 ${
                        selectedCatalog?.display_name || "API"
                      } Key（支持先填 Key 再点击右上角「获取模型列表」）...`}
                    />
                  )}
                </div>

                {/* OpenCode Go / Responses Incremental Option Panel */}
                {selectedCatalog?.supports_incremental && (
                  <div
                    style={{
                      marginTop: 12,
                      padding: "11px 13px",
                      borderRadius: 10,
                      border: "1px solid var(--accent-emerald-border)",
                      background: "var(--accent-emerald-bg)",
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                      gap: 12,
                      flexWrap: "wrap",
                    }}
                  >
                    <label
                      style={{
                        display: "flex",
                        alignItems: "center",
                        gap: 9,
                        cursor: "pointer",
                        flex: 1,
                      }}
                    >
                      <input
                        type="checkbox"
                        checked={keyForm.incremental_mode}
                        onChange={(e) =>
                          setKeyForm({ ...keyForm, incremental_mode: e.target.checked })
                        }
                      />
                      <div>
                        <div
                          style={{
                            fontWeight: 600,
                            fontSize: "var(--fs-xs)",
                            color: "var(--text-primary)",
                          }}
                        >
                          启用增量上下文续传 (加速首 Token 延迟 TTFT &amp; 节省流量)
                        </div>
                        <div
                          style={{
                            fontSize: "var(--fs-2xs)",
                            color: "var(--text-secondary)",
                          }}
                        >
                          Responses 模型通过 `previous_response_id` 仅发增量工具结果；Chat 模型启用 `x-opencode-session` KV 缓存断点亲和
                        </div>
                      </div>
                    </label>

                    <select
                      className="form-select"
                      style={{ width: 175, height: 30, fontSize: "var(--fs-xs)" }}
                      value={keyForm.wire_protocol}
                      onChange={(e) =>
                        setKeyForm({
                          ...keyForm,
                          wire_protocol: e.target.value as any,
                        })
                      }
                    >
                      <option value="auto">协议: 自动识别 (推荐)</option>
                      <option value="responses">强制 /responses 增量</option>
                      <option value="chat_completions">强制 /chat/completions</option>
                    </select>
                  </div>
                )}

                {selectedCatalog?.setup_hint && (
                  <div
                    style={{
                      marginTop: 10,
                      fontSize: "var(--fs-xs)",
                      color: "var(--text-muted)",
                    }}
                  >
                    {selectedCatalog.setup_hint}
                  </div>
                )}

                <div style={{ marginTop: 12 }}>
                  <button
                    className="primary-btn"
                    onClick={async () => {
                      const needsKey = selectedCatalog?.requires_api_key !== false;
                      if (needsKey && !keyForm.api_key.trim()) {
                        onNotify("error", "请先填写该渠道的 API Key");
                        return;
                      }
                      await apiPost("/api/models/credentials", {
                        provider_slug: keyForm.provider_slug,
                        display_name: selectedCatalog?.display_name,
                        auth_kind: selectedCatalog?.auth_kind || "api_key",
                        base_url: keyForm.base_url,
                        default_model: keyForm.default_model,
                        api_key: keyForm.api_key.trim(),
                        extra_options: {
                          incremental_mode: keyForm.incremental_mode,
                          wire_protocol: keyForm.wire_protocol,
                          session_cache_affinity: keyForm.session_cache_affinity,
                        },
                      });
                      if (formFetchedModels.length > 0) {
                        await apiPost("/api/models/fetch-models", {
                          provider_slug: keyForm.provider_slug,
                        });
                      }
                      setKeyForm({ ...keyForm, api_key: "" });
                      onNotify("success", "渠道凭据已加密保存");
                      onRefresh();
                    }}
                  >
                    保存至加密凭据库
                  </button>
                </div>
              </div>
            </div>
          )}

          {/* ==================== 2. AGENT ROUTING & DYNAMIC THRESHOLDS ==================== */}
          {tab === "routing" && policy && (
            <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
              <div className="settings-card">
                <label
                  style={{
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 16,
                    cursor: "pointer",
                  }}
                >
                  <div>
                    <div style={{ fontWeight: 500, fontSize: "var(--fs-sm)" }}>
                      3D 空间美学保护锁
                    </div>
                    <div
                      style={{
                        fontSize: "var(--fs-xs)",
                        color: "var(--text-muted)",
                        marginTop: 3,
                      }}
                    >
                      将空间雕塑、运镜与四视图终审优先锁定在旗舰美学模型（gpt-6.3-astra / claude-opus-5-5/5-6），允许定理证明与检索分流至高性价比渠道
                    </div>
                  </div>
                  <input
                    type="checkbox"
                    checked={policy.aesthetic_protection_lock}
                    onChange={(e) =>
                      onSavePolicy({
                        ...policy,
                        aesthetic_protection_lock: e.target.checked,
                      })
                    }
                  />
                </label>
              </div>

              <div
                className="settings-card"
                style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 14 }}
              >
                <div>
                  <div style={labelSm}>多智能体体制</div>
                  <select
                    className="form-select"
                    value={policy.regime_mode}
                    onChange={(e) =>
                      onSavePolicy({ ...policy, regime_mode: e.target.value as any })
                    }
                  >
                    <option value="auto">Auto (按子任务耦合度自适应)</option>
                    <option value="force_solo">ForceSolo (单核零协调税)</option>
                    <option value="force_swarm">ForceSwarm (多专员并行蜂群)</option>
                  </select>
                </div>

                <div>
                  <div style={labelSm}>首选 FastColab GPU 档位</div>
                  <select
                    className="form-select"
                    value={policy.preferred_colab_tier}
                    onChange={(e) =>
                      onSavePolicy({ ...policy, preferred_colab_tier: e.target.value })
                    }
                  >
                    <option value="G4">G4 (96GB Blackwell)</option>
                    <option value="H100">H100 (80GB)</option>
                    <option value="A100">A100 (80GB --high-mem)</option>
                    <option value="L4">L4 (24GB)</option>
                  </select>
                </div>

                <div>
                  <div style={labelSm}>
                    蜂群启动最小子任务数 K = {policy.min_subtasks_for_swarm}
                  </div>
                  <input
                    type="range"
                    min={1}
                    max={8}
                    value={policy.min_subtasks_for_swarm}
                    onChange={(e) =>
                      onSavePolicy({
                        ...policy,
                        min_subtasks_for_swarm: Number(e.target.value),
                      })
                    }
                    style={{ width: "100%" }}
                  />
                </div>

                <div>
                  <div style={labelSm}>
                    Tier-3 并行投机分支 M = {policy.speculative_fork_branches} (
                    {policy.enable_tier3_speculative_fork ? "已启用" : "已关闭"})
                  </div>
                  <input
                    type="range"
                    min={2}
                    max={5}
                    value={policy.speculative_fork_branches}
                    onChange={(e) =>
                      onSavePolicy({
                        ...policy,
                        speculative_fork_branches: Number(e.target.value),
                      })
                    }
                    style={{ width: "100%" }}
                  />
                </div>
              </div>

              <div className="settings-card">
                <div style={{ fontWeight: 500, fontSize: "var(--fs-sm)", marginBottom: 12 }}>
                  6 角色模型矩阵绑定
                </div>
                <div style={{ display: "flex", flexDirection: "column", gap: 9 }}>
                  {roleList.map((r) => {
                    const bind = policy.matrix[r.key];
                    const matchedVault = providers.find(
                      (p) => p.provider_slug === bind.provider_slug
                    );
                    const cat = providerCatalog.find(
                      (c) => c.slug === bind.provider_slug
                    );
                    const roleModelOptions = Array.from(
                      new Set([
                        bind.model_id,
                        ...(matchedVault?.discovered_models || []),
                        ...(cat?.recommended_models || []),
                      ])
                    );

                    return (
                      <div
                        key={r.key}
                        style={{
                          display: "grid",
                          gridTemplateColumns: "1.2fr 0.85fr 1.05fr",
                          gap: 8,
                          alignItems: "center",
                          fontSize: "var(--fs-xs)",
                        }}
                      >
                        <span>{r.label}</span>
                        <select
                          className="form-select"
                          style={{ height: 32, fontSize: "var(--fs-xs)" }}
                          value={bind.provider_slug}
                          onChange={(e) => {
                            const slug = e.target.value;
                            const nextCat = providerCatalog.find((c) => c.slug === slug);
                            const nextVault = providers.find((p) => p.provider_slug === slug);
                            onSavePolicy({
                              ...policy,
                              matrix: {
                                ...policy.matrix,
                                [r.key]: {
                                  provider_slug: slug,
                                  model_id:
                                    nextVault?.default_model ||
                                    nextCat?.default_model ||
                                    bind.model_id,
                                },
                              },
                            });
                          }}
                        >
                          {providerCatalog.map((c) => (
                            <option key={c.slug} value={c.slug}>
                              {c.slug}
                            </option>
                          ))}
                        </select>

                        {roleModelOptions.length > 1 ? (
                          <select
                            className="form-select mono"
                            style={{ height: 32, fontSize: "var(--fs-xs)" }}
                            value={bind.model_id}
                            onChange={(e) =>
                              onSavePolicy({
                                ...policy,
                                matrix: {
                                  ...policy.matrix,
                                  [r.key]: { ...bind, model_id: e.target.value },
                                },
                              })
                            }
                          >
                            {roleModelOptions.map((mId) => (
                              <option key={mId} value={mId}>
                                {mId}
                              </option>
                            ))}
                          </select>
                        ) : (
                          <input
                            className="form-input mono"
                            style={{ height: 32, fontSize: "var(--fs-xs)" }}
                            value={bind.model_id}
                            onChange={(e) =>
                              onSavePolicy({
                                ...policy,
                                matrix: {
                                  ...policy.matrix,
                                  [r.key]: { ...bind, model_id: e.target.value },
                                },
                              })
                            }
                          />
                        )}
                      </div>
                    );
                  })}
                </div>
              </div>
            </div>
          )}

          {/* ==================== 3. FASTCOLAB + STRUCTURED COLAB CU MONITOR ==================== */}
          {tab === "compute" && (
            <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
              {/* Structured Google Colab CU Balance & GPU Instant Release Dashboard */}
              <div className="settings-card">
                <div
                  style={{
                    display: "flex",
                    justifyContent: "space-between",
                    alignItems: "center",
                    marginBottom: 12,
                    gap: 10,
                    flexWrap: "wrap",
                  }}
                >
                  <div style={{ fontWeight: 600, fontSize: "var(--fs-sm)" }}>
                    Google Colab 计算单元 (CU) 余额与云端 GPU 即用即释
                  </div>
                  <div style={{ display: "flex", gap: 7 }}>
                    <button
                      className="ghost-pill"
                      disabled={loadingCu}
                      onClick={() => queryColabCu(false)}
                    >
                      {loadingCu ? (
                        <Loader2 size={12} className="pulse-dot" />
                      ) : (
                        <RefreshCw size={12} />
                      )}
                      <span>刷新 CU 余额</span>
                    </button>
                    <button
                      className="ghost-pill"
                      disabled={releasingGpu}
                      onClick={async () => {
                        setReleasingGpu(true);
                        try {
                          const r = await apiPost("/api/colab/emergency-release");
                          if (r.ok) {
                            const cnt = r.result?.released_gpu_endpoints?.length || 0;
                            const cpu = r.result?.protected_cpu_preserved ?? 0;
                            onNotify(
                              "success",
                              `已释放 ${cnt} 个云端 GPU 实例（保留保护 ${cpu} 个常驻 CPU 会话）`
                            );
                            queryColabCu(true);
                          } else {
                            onNotify("error", r.error || "释放 GPU 失败");
                          }
                        } finally {
                          setReleasingGpu(false);
                        }
                      }}
                    >
                      <span>释放云端 GPU 实例 (保护常驻 CPU)</span>
                    </button>
                  </div>
                </div>

                {/* 3 Crisp Metric Cards */}
                <div
                  className="tabular"
                  style={{
                    display: "grid",
                    gridTemplateColumns: "repeat(3, 1fr)",
                    gap: 10,
                  }}
                >
                  <div
                    style={{
                      padding: "11px 14px",
                      borderRadius: 10,
                      background: "var(--bg-app)",
                      border: "1px solid var(--border-subtle)",
                    }}
                  >
                    <div style={{ fontSize: "var(--fs-2xs)", color: "var(--text-muted)" }}>
                      可用计算单元余额
                    </div>
                    <div
                      style={{
                        fontSize: "var(--fs-lg)",
                        fontWeight: 600,
                        marginTop: 4,
                        color: "var(--text-primary)",
                      }}
                    >
                      {colabCu?.paid_cu_balance != null
                        ? `${colabCu.paid_cu_balance.toFixed(2)} CU`
                        : loadingCu
                        ? "查询中…"
                        : "—"}
                    </div>
                  </div>

                  <div
                    style={{
                      padding: "11px 14px",
                      borderRadius: 10,
                      background: "var(--bg-app)",
                      border: "1px solid var(--border-subtle)",
                    }}
                  >
                    <div style={{ fontSize: "var(--fs-2xs)", color: "var(--text-muted)" }}>
                      当前实时消耗速率
                    </div>
                    <div
                      style={{
                        fontSize: "var(--fs-lg)",
                        fontWeight: 600,
                        marginTop: 4,
                        color:
                          (colabCu?.burn_rate_hourly || 0) > 0.5
                            ? "var(--accent-amber)"
                            : "var(--accent-emerald)",
                      }}
                    >
                      {colabCu?.burn_rate_hourly != null
                        ? `${colabCu.burn_rate_hourly.toFixed(2)} CU/h`
                        : loadingCu
                        ? "查询中…"
                        : "—"}
                    </div>
                  </div>

                  <div
                    style={{
                      padding: "11px 14px",
                      borderRadius: 10,
                      background: "var(--bg-app)",
                      border: "1px solid var(--border-subtle)",
                    }}
                  >
                    <div style={{ fontSize: "var(--fs-2xs)", color: "var(--text-muted)" }}>
                      活跃云端运行时
                    </div>
                    <div
                      style={{
                        fontSize: "var(--fs-base)",
                        fontWeight: 600,
                        marginTop: 5,
                        color: "var(--text-primary)",
                      }}
                    >
                      {colabCu?.active_assignments != null ? (
                        <>
                          {colabCu.active_assignments} 个{" "}
                          <span
                            style={{
                              fontSize: "var(--fs-2xs)",
                              fontWeight: 400,
                              color: "var(--text-muted)",
                            }}
                          >
                            (GPU {colabCu.active_gpu_sessions ?? 0} / 常驻CPU{" "}
                            {colabCu.protected_cpu_sessions ?? 0})
                          </span>
                        </>
                      ) : loadingCu ? (
                        "查询中…"
                      ) : (
                        "—"
                      )}
                    </div>
                  </div>
                </div>

                {colabCu && !colabCu.ok && colabCu.error && (
                  <div
                    style={{
                      marginTop: 10,
                      fontSize: "var(--fs-xs)",
                      color: "var(--accent-danger)",
                    }}
                  >
                    {colabCu.error}
                  </div>
                )}

                {colabJobs.length > 0 && (
                  <div style={{ marginTop: 10 }}>
                    {colabJobs.map((j) => (
                      <div
                        key={j.job_id}
                        className="tabular"
                        style={{
                          display: "flex",
                          justifyContent: "space-between",
                          fontSize: "var(--fs-xs)",
                          padding: "6px 0",
                          borderTop: "1px solid var(--border-subtle)",
                        }}
                      >
                        <span>
                          {j.job_id} · {j.requested_tier} (~{j.estimated_cu} CU)
                        </span>
                        <span style={{ color: "var(--text-muted)" }}>{j.status}</span>
                      </div>
                    ))}
                  </div>
                )}
              </div>

              {/* EthanBird/fastcolab Native Rust Engine & Manual Web OAuth Login */}
              <div className="settings-card">
                <div
                  style={{
                    display: "flex",
                    justifyContent: "space-between",
                    alignItems: "flex-start",
                    gap: 12,
                    flexWrap: "wrap",
                  }}
                >
                  <div>
                    <div
                      style={{
                        display: "flex",
                        alignItems: "center",
                        gap: 8,
                        fontWeight: 600,
                        fontSize: "var(--fs-sm)",
                      }}
                    >
                      <Terminal size={15} />
                      <span>FastColab 原生 Rust 极速通道 (EthanBird/fastcolab)</span>
                      {fcStatus?.oauth_authenticated ? (
                        <span className="badge-emerald">
                          <ShieldCheck size={11} />
                          已授权登录
                        </span>
                      ) : (
                        <span className="domain-tag">未登录</span>
                      )}
                    </div>
                    <div
                      style={{
                        fontSize: "var(--fs-xs)",
                        color: "var(--text-secondary)",
                        marginTop: 5,
                        lineHeight: 1.55,
                      }}
                    >
                      原生 Rust WebSocket 与无重定向 Jupyter Contents API 直连云端 GPU，跳过 Python 启动开销，且 `--env` 注入密钥不写入历史记录。
                    </div>
                  </div>

                  <div style={{ display: "flex", gap: 7, flexWrap: "wrap" }}>
                    <button
                      className="primary-btn"
                      onClick={async () => {
                        const r = await apiPost("/api/compute/fastcolab/auth/start");
                        if (!r.ok) {
                          onNotify("error", r.error || "启动登录失败");
                          return;
                        }
                        setFcLoginSession({
                          authorize_url: r.authorize_url,
                          redirect_uri: r.redirect_uri,
                          callback_port: r.callback_port,
                        });
                        window.open(r.authorize_url, "_blank", "noopener,noreferrer");
                      }}
                    >
                      <LogIn size={13.5} />
                      <span>从 Web 拉起 Colab 登录页</span>
                    </button>

                    <button
                      className="ghost-pill"
                      onClick={async () => {
                        setFcSyncMsg("读取本地快照…");
                        const r = await apiPost("/api/compute/fastcolab/sync", {
                          online_sync: false,
                        });
                        if (r.status) setFcStatus(r.status);
                        setFcSyncMsg(
                          r.ok
                            ? `Rust 极速快照完成 (${r.elapsed_ms}ms)`
                            : `提示: ${r.error || r.stderr}`
                        );
                      }}
                    >
                      <Zap size={12} />
                      <span>本地快照</span>
                    </button>

                    <button
                      className="ghost-pill"
                      onClick={async () => {
                        setFcSyncMsg("正在与 Google Colab 云端同步会话…");
                        const r = await apiPost("/api/compute/fastcolab/sync", {
                          online_sync: true,
                        });
                        if (r.status) setFcStatus(r.status);
                        setFcSyncMsg(
                          r.ok
                            ? `云端同步完成 (${r.elapsed_ms}ms)`
                            : `同步返回: ${r.error || r.stderr}`
                        );
                      }}
                    >
                      <RefreshCw size={12} />
                      <span>云端同步</span>
                    </button>
                  </div>
                </div>

                {fcLoginSession && (
                  <div
                    style={{
                      marginTop: 12,
                      padding: "11px 13px",
                      borderRadius: 10,
                      border: "1px solid var(--border-strong)",
                      background: "var(--bg-app)",
                    }}
                  >
                    <div
                      style={{
                        fontSize: "var(--fs-xs)",
                        color: "var(--text-secondary)",
                        marginBottom: 8,
                      }}
                    >
                      已拉起 Google OAuth 授权页（本机监听端口{" "}
                      <span className="mono">{fcLoginSession.callback_port}</span>{" "}
                      将自动接收回调）。若后端部署在远程 Linux 服务器，请粘贴回调 URL 完成绑定：
                    </div>
                    <div style={{ display: "flex", gap: 8 }}>
                      <input
                        className="form-input mono"
                        placeholder={`http://localhost:${fcLoginSession.callback_port}/?code=...`}
                        value={fcCallbackPaste}
                        onChange={(e) => setFcCallbackPaste(e.target.value)}
                      />
                      <button
                        className="primary-btn"
                        onClick={async () => {
                          const r = await apiPost("/api/compute/fastcolab/auth/complete", {
                            callback_url_or_code: fcCallbackPaste,
                          });
                          if (!r.ok) {
                            onNotify("error", r.error || "绑定失败");
                          } else {
                            if (r.status) setFcStatus(r.status);
                            setFcLoginSession(null);
                            setFcCallbackPaste("");
                            onNotify("success", "FastColab OAuth 登录绑定成功");
                            onRefresh();
                          }
                        }}
                      >
                        完成绑定
                      </button>
                    </div>
                  </div>
                )}

                {fcStatus && (
                  <div
                    className="mono"
                    style={{
                      marginTop: 12,
                      padding: "9px 12px",
                      borderRadius: 9,
                      background: "var(--bg-app)",
                      border: "1px solid var(--border-subtle)",
                      fontSize: "var(--fs-2xs)",
                      color: "var(--text-secondary)",
                      display: "flex",
                      flexDirection: "column",
                      gap: 4,
                    }}
                  >
                    <div>
                      Engine:{" "}
                      {fcStatus.fastcolab_version ||
                        (fcStatus.fastcolab_available ? "fastcolab ready" : "building...")}{" "}
                      · Upstream:{" "}
                      {fcStatus.upstream_colab_available ? "colab-cli 0.8.1 ✓" : "not found"}
                    </div>
                    <div>
                      Account:{" "}
                      {fcStatus.oauth_authenticated
                        ? `${fcStatus.account_email || "Authorized User"} (Refresh Token: ${
                            fcStatus.has_refresh_token ? "✓" : "—"
                          })`
                        : "尚未登录 — 点击上方「从 Web 拉起 Colab 登录页」"}
                      {fcSyncMsg ? ` · ${fcSyncMsg}` : ""}
                    </div>
                  </div>
                )}

                {fcStatus && fcStatus.local_sessions.length > 0 && (
                  <div style={{ marginTop: 12, display: "flex", flexDirection: "column", gap: 6 }}>
                    {fcStatus.local_sessions.map((s) => (
                      <div
                        key={s.name}
                        style={{
                          padding: "8px 11px",
                          borderRadius: 9,
                          background: "var(--bg-app)",
                          border: "1px solid var(--border-subtle)",
                          display: "flex",
                          justifyContent: "space-between",
                          alignItems: "center",
                          gap: 10,
                          fontSize: "var(--fs-xs)",
                        }}
                      >
                        <div>
                          <span className="mono" style={{ fontWeight: 600 }}>
                            [{s.name}]
                          </span>{" "}
                          <span>
                            {s.hardware} · {s.shape} · {s.status}
                          </span>
                        </div>
                        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                          {s.is_protected_cpu_resident ? (
                            <span className="domain-tag" title="常驻 CPU 守护会话，严格隔离保护">
                              CPU 常驻保护
                            </span>
                          ) : (
                            <a
                              href={s.colab_web_url}
                              target="_blank"
                              rel="noreferrer"
                              className="ghost-pill"
                              style={{ textDecoration: "none", height: 25 }}
                            >
                              <ExternalLink size={11.5} />
                              <span>打开运行时</span>
                            </a>
                          )}
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </div>

              {/* Local Hardware Acceleration */}
              <div className="settings-card">
                <div style={{ fontWeight: 500, fontSize: "var(--fs-sm)", marginBottom: 6 }}>
                  本机 Bob-GPU CUDA 光追与 FFmpeg 视频母带环境
                </div>
                <pre
                  className="mono"
                  style={{
                    margin: 0,
                    fontSize: "var(--fs-2xs)",
                    whiteSpace: "pre-wrap",
                    color: "var(--text-secondary)",
                  }}
                >
                  {localHw
                    ? `${localHw.bob_gpu_devices}\n${localHw.ffmpeg_version}`
                    : "正在读取本机设备…"}
                </pre>
              </div>

              {/* Remote SSH Rattle Builders */}
              <div className="settings-card">
                <div style={{ fontWeight: 500, fontSize: "var(--fs-sm)", marginBottom: 10 }}>
                  远程 Linux SSH Rattle / Bazel 编译节点
                </div>
                <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 9 }}>
                  <input
                    className="form-input"
                    value={sshForm.node_name}
                    onChange={(e) =>
                      setSshForm({ ...sshForm, node_name: e.target.value })
                    }
                    placeholder="节点名"
                  />
                  <input
                    className="form-input mono"
                    value={sshForm.ssh_host}
                    onChange={(e) =>
                      setSshForm({ ...sshForm, ssh_host: e.target.value })
                    }
                    placeholder="IP / Host"
                  />
                  <input
                    className="form-input"
                    value={sshForm.ssh_username}
                    onChange={(e) =>
                      setSshForm({ ...sshForm, ssh_username: e.target.value })
                    }
                    placeholder="用户名"
                  />
                  <input
                    className="form-input mono"
                    value={sshForm.remote_workspace_dir}
                    onChange={(e) =>
                      setSshForm({
                        ...sshForm,
                        remote_workspace_dir: e.target.value,
                      })
                    }
                    placeholder="远端目录"
                  />
                </div>
                <div style={{ display: "flex", gap: 8, marginTop: 11 }}>
                  <button
                    className="primary-btn"
                    onClick={async () => {
                      await apiPost("/api/compute/ssh-nodes", sshForm);
                      onNotify("success", `已保存 SSH 节点 ${sshForm.node_name}`);
                      onRefresh();
                    }}
                  >
                    保存节点
                  </button>
                  <button
                    className="ghost-pill"
                    onClick={async () => {
                      setSshProbe("探测中…");
                      const r = await apiPost("/api/compute/ssh-test", sshForm);
                      setSshProbe(
                        r.ok
                          ? `连通 (${r.latency_ms}ms): ${r.probe_output}`
                          : `失败: ${r.error}`
                      );
                    }}
                  >
                    测试连通性
                  </button>
                </div>
                {sshProbe && (
                  <div
                    style={{
                      fontSize: "var(--fs-xs)",
                      color: "var(--text-secondary)",
                      marginTop: 7,
                    }}
                  >
                    {sshProbe}
                  </div>
                )}
                {computeNodes.length > 0 && (
                  <div
                    style={{
                      marginTop: 8,
                      fontSize: "var(--fs-xs)",
                      color: "var(--text-muted)",
                    }}
                  >
                    已启用节点：{computeNodes.map((n) => n.node_name).join(" , ")}
                  </div>
                )}
              </div>
            </div>
          )}

          {/* ==================== 4. CONSTRAINTS LEDGER ==================== */}
          {tab === "constraints" && (
            <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
              <div className="settings-card">
                <div style={{ display: "flex", gap: 8 }}>
                  <select
                    className="form-select"
                    style={{ width: 175 }}
                    value={ruleCat}
                    onChange={(e) => setRuleCat(e.target.value)}
                  >
                    <option value="geometry_tol">几何水密/公差</option>
                    <option value="fps_timing">帧率与时间轴</option>
                    <option value="material_optics">材质与光学</option>
                    <option value="human_anchor">关键帧锚点</option>
                  </select>
                  <input
                    className="form-input"
                    placeholder="输入不可违背的全局约束规则…"
                    value={ruleText}
                    onChange={(e) => setRuleText(e.target.value)}
                  />
                  <button
                    className="primary-btn"
                    onClick={async () => {
                      if (!ruleText.trim()) return;
                      await apiPost("/api/studio/constraints", {
                        space_id: spaceId,
                        category: ruleCat,
                        verbatim_rule: ruleText.trim(),
                      });
                      setRuleText("");
                      onNotify("success", "已写入持久约束账本");
                      onRefresh();
                    }}
                  >
                    添加
                  </button>
                </div>
              </div>

              {constraints.map((c) => (
                <div
                  key={c.id}
                  className="settings-card"
                  style={{
                    display: "flex",
                    justifyContent: "space-between",
                    alignItems: "center",
                    gap: 12,
                  }}
                >
                  <div>
                    <span className="domain-tag" style={{ marginRight: 9 }}>
                      {c.category}
                    </span>
                    <span style={{ fontSize: "var(--fs-sm)" }}>{c.verbatim_rule}</span>
                  </div>
                  <button
                    className="ghost-pill"
                    onClick={async () => {
                      await apiPost("/api/studio/constraints/close", {
                        constraint_id: c.id,
                      });
                      onRefresh();
                    }}
                  >
                    移除
                  </button>
                </div>
              ))}
            </div>
          )}

          {/* ==================== 5. DECOUPLED BACKEND API SERVER ==================== */}
          {tab === "server" && (
            <div className="settings-card">
              <div style={{ fontWeight: 500, fontSize: "var(--fs-sm)", marginBottom: 6 }}>
                独立后端 Agent API 服务地址 (CORS 前后端完全分离)
              </div>
              <p
                style={{
                  fontSize: "var(--fs-xs)",
                  color: "var(--text-secondary)",
                  margin: "0 0 14px",
                  lineHeight: 1.6,
                }}
              >
                前端作为独立静态 Web 应用运行（如 <code>localhost:5173</code>），可自由指向本机或远程 Linux 服务器上的无头 Rust Agent 守护进程（默认 <code>http://127.0.0.1:8787</code>）。
              </p>
              <div style={{ display: "flex", gap: 8 }}>
                <input
                  className="form-input mono"
                  value={serverUrlDraft}
                  onChange={(e) => setServerUrlDraft(e.target.value)}
                  placeholder="http://127.0.0.1:8787"
                />
                <button
                  className="primary-btn"
                  onClick={async () => {
                    setApiBaseUrl(serverUrlDraft);
                    try {
                      const h = await apiGet("/api/health");
                      const msg = `已连接 ${h.service} v${h.version} (${h.deferred_tools_count} 内置工具)`;
                      setServerPingMsg(`✓ ${msg}`);
                      onNotify("success", msg);
                      onReconnectApiBase(getApiBaseUrl());
                    } catch (e: any) {
                      setServerPingMsg(`✗ 无法连接: ${String(e)}`);
                      onNotify("error", `无法连接到后端: ${serverUrlDraft}`);
                    }
                  }}
                >
                  <Check size={14} />
                  <span>保存并连接</span>
                </button>
              </div>
              {serverPingMsg && (
                <div
                  style={{
                    marginTop: 10,
                    fontSize: "var(--fs-xs)",
                    color: "var(--text-secondary)",
                  }}
                >
                  {serverPingMsg}
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};

const labelSm: React.CSSProperties = {
  fontSize: "var(--fs-xs)",
  color: "var(--text-secondary)",
  marginBottom: 6,
};
