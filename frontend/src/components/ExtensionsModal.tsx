import React, { useEffect, useState } from "react";
import {
  BookOpen,
  Check,
  Download,
  ExternalLink,
  FileCode2,
  Globe,
  Loader2,
  Plus,
  Puzzle,
  Search,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import { apiGet, apiPost } from "../api/client";
import {
  FeaturedCatalogPlugin,
  PluginManifest,
  SkillSummary,
} from "../types";
import { MarkdownRenderer } from "./MarkdownRenderer";

interface ExtensionsModalProps {
  initialTab?: "skills" | "plugins" | "webxtract";
  onClose: () => void;
  onNotify: (kind: "success" | "error" | "info", text: string) => void;
}

export const ExtensionsModal: React.FC<ExtensionsModalProps> = ({
  initialTab = "skills",
  onClose,
  onNotify,
}) => {
  const [tab, setTab] = useState<"skills" | "plugins" | "webxtract">(initialTab);
  const [loading, setLoading] = useState(false);

  const [skills, setSkills] = useState<SkillSummary[]>([]);
  const [installedPlugins, setInstalledPlugins] = useState<PluginManifest[]>([]);
  const [featuredCatalog, setFeaturedCatalog] = useState<FeaturedCatalogPlugin[]>([]);
  const [webxtractReady, setWebxtractReady] = useState(true);

  // Skill Inspector & Custom Creator
  const [selectedSkillSlug, setSelectedSkillSlug] = useState<string | null>(null);
  const [selectedSkillMd, setSelectedSkillMd] = useState<string>("");
  const [showNewSkillForm, setShowNewSkillForm] = useState(false);
  const [newSkillForm, setNewSkillForm] = useState({
    slug: "",
    title: "",
    description: "",
    category: "3d-animation",
    markdown_body: "# 自定义领域技能规范\n\n在此编写给 DirectorBunny 与子智能体的操作准则、公式或代码模板。",
  });

  // GitHub / URL Installer
  const [installSource, setInstallSource] = useState("");
  const [installingId, setInstallingId] = useState<string | null>(null);

  // Live Web Search / Docs / WebXtract Workbench
  const [webMode, setWebMode] = useState<"extract" | "search" | "docs">("extract");
  const [webInputA, setWebInputA] = useState("https://github.com/taehnkim/webxtract");
  const [webInputB, setWebInputB] = useState("");
  const [webBusy, setWebBusy] = useState(false);
  const [webResult, setWebResult] = useState<any>(null);

  const loadCatalog = async () => {
    setLoading(true);
    try {
      const d = await apiGet("/api/extensions/catalog");
      if (d?.ok) {
        setSkills(d.skills || []);
        setInstalledPlugins(d.installed_plugins || []);
        setFeaturedCatalog(d.featured_catalog || []);
        setWebxtractReady(Boolean(d.webxtract_ready));
      }
    } catch (e: any) {
      onNotify("error", `加载扩展中心失败: ${e?.message || e}`);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void loadCatalog();
  }, []);

  const inspectSkill = async (slug: string) => {
    if (selectedSkillSlug === slug) {
      setSelectedSkillSlug(null);
      return;
    }
    setSelectedSkillSlug(slug);
    setSelectedSkillMd("正在读取 SKILL.md…");
    try {
      const d = await apiGet(`/api/skills/detail?slug=${encodeURIComponent(slug)}`);
      if (d?.ok && d.skill) {
        setSelectedSkillMd(d.skill.markdown_body || d.skill.raw_markdown || "");
      } else {
        setSelectedSkillMd(d?.error || "读取失败");
      }
    } catch (e: any) {
      setSelectedSkillMd(String(e));
    }
  };

  const handleToggleSkill = async (slug: string, enabled: boolean) => {
    const d = await apiPost("/api/skills/toggle", { slug, enabled });
    if (d?.ok && Array.isArray(d.skills)) {
      setSkills(d.skills);
      onNotify("info", `技能 ${slug} 已${enabled ? "启用" : "停用"}`);
    }
  };

  const handleSaveSkill = async () => {
    if (!newSkillForm.slug.trim() || !newSkillForm.markdown_body.trim()) {
      onNotify("error", "请填写技能标识 (slug) 与 Markdown 正文");
      return;
    }
    const d = await apiPost("/api/skills/save", newSkillForm);
    if (d?.ok) {
      setSkills(d.skills || []);
      setShowNewSkillForm(false);
      setNewSkillForm({
        slug: "",
        title: "",
        description: "",
        category: "3d-animation",
        markdown_body: "",
      });
      onNotify("success", `已保存自定义技能 ${d.skill?.slug}`);
    } else {
      onNotify("error", d?.error || "保存技能失败");
    }
  };

  const handleDeleteSkill = async (slug: string) => {
    const d = await apiPost("/api/skills/delete", { slug });
    if (d?.ok) {
      setSkills(d.skills || []);
      if (selectedSkillSlug === slug) setSelectedSkillSlug(null);
      onNotify("info", `已移除自定义技能 ${slug}`);
    } else {
      onNotify("error", d?.error || "删除失败");
    }
  };

  const handleInstallFromSource = async (source: string) => {
    const clean = source.trim();
    if (!clean) return;
    setInstallingId(clean);
    try {
      const d = await apiPost("/api/plugins/install", { source: clean });
      if (d?.ok) {
        setSkills(d.skills || []);
        setInstalledPlugins(d.installed_plugins || []);
        setFeaturedCatalog(d.featured_catalog || []);
        setInstallSource("");
        onNotify("success", "扩展安装成功，Agent 已即时热加载新技能与工具");
      } else {
        onNotify("error", d?.error || "安装失败");
      }
    } catch (e: any) {
      onNotify("error", `安装异常: ${e?.message || e}`);
    } finally {
      setInstallingId(null);
    }
  };

  const handleTogglePlugin = async (pluginId: string, enabled: boolean) => {
    const d = await apiPost("/api/plugins/toggle", { plugin_id: pluginId, enabled });
    if (d?.ok) {
      setSkills(d.skills || []);
      setInstalledPlugins(d.installed_plugins || []);
      onNotify("info", `插件 ${pluginId} 已${enabled ? "启用" : "停用"}`);
    }
  };

  const handleUninstallPlugin = async (pluginId: string) => {
    const d = await apiPost("/api/plugins/uninstall", { plugin_id: pluginId });
    if (d?.ok) {
      setSkills(d.skills || []);
      setInstalledPlugins(d.installed_plugins || []);
      setFeaturedCatalog(d.featured_catalog || []);
      onNotify("info", `插件 ${pluginId} 已卸载`);
    }
  };

  const handleRunWebTest = async () => {
    if (!webInputA.trim()) return;
    setWebBusy(true);
    setWebResult(null);
    try {
      if (webMode === "extract") {
        const d = await apiPost("/api/web/extract", {
          url: webInputA.trim(),
          focus_query: webInputB.trim() || undefined,
        });
        setWebResult(d);
      } else if (webMode === "search") {
        const d = await apiPost("/api/web/search", {
          query: webInputA.trim(),
          domain_filter: webInputB.trim() || undefined,
          max_results: 6,
        });
        setWebResult(d);
      } else {
        const d = await apiPost("/api/web/docs", {
          library_or_topic: webInputA.trim(),
          query: webInputB.trim() || "overview",
        });
        setWebResult(d);
      }
    } catch (e: any) {
      setWebResult({ ok: false, error: e?.message || String(e) });
    } finally {
      setWebBusy(false);
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div
        className="settings-modal"
        style={{ width: "min(980px, 95vw)", height: "min(700px, 90vh)" }}
        onClick={(e) => e.stopPropagation()}
      >
        {/* Left Navigation */}
        <nav className="settings-nav">
          <div
            style={{
              padding: "4px 10px 14px",
              fontWeight: 600,
              fontSize: "var(--fs-md)",
              display: "flex",
              alignItems: "center",
              gap: 8,
            }}
          >
            <Puzzle size={17} />
            <span>技能与插件中心</span>
          </div>

          <div
            className={`nav-item ${tab === "skills" ? "active" : ""}`}
            onClick={() => setTab("skills")}
          >
            <div style={{ display: "flex", alignItems: "center", gap: 9 }}>
              <BookOpen size={15} />
              <span>Skills 技能库</span>
            </div>
            <span className="domain-tag">{skills.length}</span>
          </div>

          <div
            className={`nav-item ${tab === "plugins" ? "active" : ""}`}
            onClick={() => setTab("plugins")}
          >
            <div style={{ display: "flex", alignItems: "center", gap: 9 }}>
              <Puzzle size={15} />
              <span>插件安装与市场</span>
            </div>
            <span className="domain-tag">{installedPlugins.length}</span>
          </div>

          <div
            className={`nav-item ${tab === "webxtract" ? "active" : ""}`}
            onClick={() => setTab("webxtract")}
          >
            <div style={{ display: "flex", alignItems: "center", gap: 9 }}>
              <Globe size={15} />
              <span>联网与 WebXtract</span>
            </div>
          </div>
        </nav>

        {/* Body */}
        <div className="settings-body" style={{ position: "relative" }}>
          <button
            className="icon-btn"
            style={{ position: "absolute", top: 18, right: 20 }}
            onClick={onClose}
          >
            <X size={16} />
          </button>

          {/* TAB 1: SKILLS */}
          {tab === "skills" && (
            <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
              <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", paddingRight: 36 }}>
                <div>
                  <h2 style={{ margin: 0, fontSize: "var(--fs-lg)" }}>领域技能库 (SKILL.md)</h2>
                  <p style={{ margin: "4px 0 0", fontSize: "var(--fs-xs)", color: "var(--text-secondary)" }}>
                    主智能体与子智能体在执行 3D 动画多幕编排、PBR 布光、精密齿轮建模或联网调研前可按需动态装载技能手册。
                  </p>
                </div>
                <button
                  className="primary-btn"
                  style={{ height: 31 }}
                  onClick={() => setShowNewSkillForm((s) => !s)}
                >
                  <Plus size={14} />
                  <span>新建自定义技能</span>
                </button>
              </div>

              {showNewSkillForm && (
                <div className="settings-card" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
                  <div style={{ fontWeight: 600, fontSize: "var(--fs-sm)" }}>编写自定义 SKILL.md 技能</div>
                  <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr 140px", gap: 8 }}>
                    <input
                      className="form-input"
                      placeholder="技能英文标识 (如 camera-dolly-rules)"
                      value={newSkillForm.slug}
                      onChange={(e) => setNewSkillForm({ ...newSkillForm, slug: e.target.value })}
                    />
                    <input
                      className="form-input"
                      placeholder="技能中文标题"
                      value={newSkillForm.title}
                      onChange={(e) => setNewSkillForm({ ...newSkillForm, title: e.target.value })}
                    />
                    <input
                      className="form-input"
                      placeholder="分类"
                      value={newSkillForm.category}
                      onChange={(e) => setNewSkillForm({ ...newSkillForm, category: e.target.value })}
                    />
                  </div>
                  <input
                    className="form-input"
                    placeholder="一句话触发场景说明 (供 Agent 判断何时调用 load_skill)"
                    value={newSkillForm.description}
                    onChange={(e) => setNewSkillForm({ ...newSkillForm, description: e.target.value })}
                  />
                  <textarea
                    className="form-input mono"
                    style={{ height: 150, padding: 10, resize: "vertical", lineHeight: 1.55 }}
                    value={newSkillForm.markdown_body}
                    onChange={(e) => setNewSkillForm({ ...newSkillForm, markdown_body: e.target.value })}
                  />
                  <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
                    <button className="ghost-pill" onClick={() => setShowNewSkillForm(false)}>
                      取消
                    </button>
                    <button className="primary-btn" style={{ height: 30 }} onClick={handleSaveSkill}>
                      保存并启用技能
                    </button>
                  </div>
                </div>
              )}

              {loading ? (
                <div style={{ display: "flex", alignItems: "center", gap: 8, color: "var(--text-muted)" }}>
                  <Loader2 size={15} className="spin-icon" />
                  <span>正在扫描技能目录…</span>
                </div>
              ) : (
                <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
                  {skills.map((sk) => {
                    const isOpen = selectedSkillSlug === sk.slug;
                    return (
                      <div key={sk.slug} className="settings-card" style={{ padding: "13px 16px" }}>
                        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "flex-start", gap: 12 }}>
                          <div style={{ minWidth: 0, flex: 1 }}>
                            <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                              <span style={{ fontWeight: 600, fontSize: "var(--fs-sm)" }}>{sk.title}</span>
                              <span className="mono domain-tag">{sk.slug}</span>
                              <span className="domain-tag">{sk.source_kind}</span>
                            </div>
                            <div
                              style={{
                                fontSize: "var(--fs-xs)",
                                color: "var(--text-secondary)",
                                marginTop: 5,
                                lineHeight: 1.55,
                              }}
                            >
                              {sk.description}
                            </div>
                          </div>

                          <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
                            <button
                              className="ghost-pill"
                              style={{ height: 27 }}
                              onClick={() => void inspectSkill(sk.slug)}
                            >
                              <FileCode2 size={12.5} />
                              <span>{isOpen ? "收起内容" : "查看规范"}</span>
                            </button>
                            <button
                              className={`ghost-pill ${sk.enabled ? "active" : ""}`}
                              style={{
                                height: 27,
                                color: sk.enabled ? "var(--accent-emerald)" : "var(--text-muted)",
                              }}
                              onClick={() => void handleToggleSkill(sk.slug, !sk.enabled)}
                            >
                              {sk.enabled ? <Check size={12.5} /> : null}
                              <span>{sk.enabled ? "已启用" : "已停用"}</span>
                            </button>
                            {sk.source_kind === "user" && (
                              <button
                                className="icon-btn"
                                style={{ height: 27, minWidth: 27, color: "var(--accent-danger)" }}
                                title="删除自定义技能"
                                onClick={() => void handleDeleteSkill(sk.slug)}
                              >
                                <Trash2 size={13} />
                              </button>
                            )}
                          </div>
                        </div>

                        {isOpen && (
                          <div
                            style={{
                              marginTop: 12,
                              padding: "12px 14px",
                              borderRadius: 10,
                              background: "var(--bg-app)",
                              border: "1px solid var(--border-subtle)",
                              maxHeight: 280,
                              overflowY: "auto",
                            }}
                          >
                            <MarkdownRenderer content={selectedSkillMd} />
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          )}

          {/* TAB 2: PLUGINS & GITHUB INSTALLER */}
          {tab === "plugins" && (
            <div style={{ display: "flex", flexDirection: "column", gap: 18 }}>
              <div style={{ paddingRight: 36 }}>
                <h2 style={{ margin: 0, fontSize: "var(--fs-lg)" }}>插件安装与扩展市场</h2>
                <p style={{ margin: "4px 0 0", fontSize: "var(--fs-xs)", color: "var(--text-secondary)" }}>
                  支持从任意 GitHub 仓库（`owner/repo`、`/tree/branch/skills/...`、`SKILL.md` 或 `plugin.json` 直链）直接安装技能与自定义工具插件，也支持一键安装官方精选扩展包。
                </p>
              </div>

              {/* GitHub / URL Direct Install Card */}
              <div className="settings-card" style={{ display: "flex", flexDirection: "column", gap: 9 }}>
                <div style={{ fontWeight: 600, fontSize: "var(--fs-sm)" }}>
                  从 GitHub 仓库或 URL 安装 Skill / Plugin
                </div>
                <div style={{ display: "flex", gap: 8 }}>
                  <input
                    className="form-input mono"
                    style={{ fontSize: "var(--fs-xs)" }}
                    placeholder="输入 https://github.com/owner/repo 或 SKILL.md / plugin.json URL..."
                    value={installSource}
                    onChange={(e) => setInstallSource(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && installSource.trim()) {
                        void handleInstallFromSource(installSource);
                      }
                    }}
                  />
                  <button
                    className="primary-btn"
                    style={{ height: 36, padding: "0 16px", flexShrink: 0 }}
                    disabled={!installSource.trim() || Boolean(installingId)}
                    onClick={() => void handleInstallFromSource(installSource)}
                  >
                    {installingId === installSource.trim() ? (
                      <Loader2 size={14} className="spin-icon" />
                    ) : (
                      <Download size={14} />
                    )}
                    <span>安装扩展</span>
                  </button>
                </div>
              </div>

              {/* Installed Plugins */}
              {installedPlugins.length > 0 && (
                <div style={{ display: "flex", flexDirection: "column", gap: 9 }}>
                  <div style={{ fontWeight: 600, fontSize: "var(--fs-xs)", color: "var(--text-muted)" }}>
                    已安装插件 ({installedPlugins.length})
                  </div>
                  {installedPlugins.map((pl) => (
                    <div key={pl.id} className="settings-card" style={{ padding: "13px 16px" }}>
                      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 12 }}>
                        <div>
                          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                            <span style={{ fontWeight: 600, fontSize: "var(--fs-sm)" }}>{pl.name}</span>
                            <span className="mono domain-tag">v{pl.version}</span>
                          </div>
                          <div style={{ fontSize: "var(--fs-xs)", color: "var(--text-secondary)", marginTop: 4 }}>
                            {pl.description}
                          </div>
                          <div style={{ display: "flex", gap: 6, flexWrap: "wrap", marginTop: 7 }}>
                            {pl.tools.map((t) => (
                              <span key={t.name} className="badge-emerald mono" style={{ fontSize: 10.5 }}>
                                🔧 {t.name}
                              </span>
                            ))}
                            {pl.bundled_skills.map((s) => (
                              <span key={s} className="domain-tag mono">
                                📘 {s}
                              </span>
                            ))}
                          </div>
                        </div>

                        <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
                          <button
                            className={`ghost-pill ${pl.enabled ? "active" : ""}`}
                            style={{
                              height: 28,
                              color: pl.enabled ? "var(--accent-emerald)" : "var(--text-muted)",
                            }}
                            onClick={() => void handleTogglePlugin(pl.id, !pl.enabled)}
                          >
                            {pl.enabled ? "已启用" : "已停用"}
                          </button>
                          <button
                            className="icon-btn"
                            style={{ height: 28, minWidth: 28, color: "var(--accent-danger)" }}
                            title="卸载插件"
                            onClick={() => void handleUninstallPlugin(pl.id)}
                          >
                            <Trash2 size={13.5} />
                          </button>
                        </div>
                      </div>
                    </div>
                  ))}
                </div>
              )}

              {/* Featured 1-Click Extension Packs */}
              <div style={{ display: "flex", flexDirection: "column", gap: 9 }}>
                <div style={{ fontWeight: 600, fontSize: "var(--fs-xs)", color: "var(--text-muted)" }}>
                  官方精选一键扩展包 (含可执行 Node 工具 + 领域技能)
                </div>
                <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fit, minmax(290px, 1fr))", gap: 10 }}>
                  {featuredCatalog.map((fc) => (
                    <div
                      key={fc.id}
                      className="settings-card"
                      style={{
                        padding: "14px 16px",
                        display: "flex",
                        flexDirection: "column",
                        justifyContent: "space-between",
                        gap: 10,
                      }}
                    >
                      <div>
                        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8 }}>
                          <span style={{ fontWeight: 600, fontSize: "var(--fs-sm)" }}>{fc.name}</span>
                          <span className="domain-tag">{fc.category}</span>
                        </div>
                        <div
                          style={{
                            fontSize: "var(--fs-xs)",
                            color: "var(--text-secondary)",
                            marginTop: 5,
                            lineHeight: 1.55,
                          }}
                        >
                          {fc.description}
                        </div>
                      </div>

                      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                        <span className="mono" style={{ fontSize: "var(--fs-2xs)", color: "var(--text-muted)" }}>
                          {fc.tool_names.join(", ")}
                        </span>
                        {fc.installed ? (
                          <span className="badge-emerald">
                            <Check size={11.5} />
                            <span>已安装</span>
                          </span>
                        ) : (
                          <button
                            className="primary-btn"
                            style={{ height: 28, padding: "0 12px" }}
                            disabled={Boolean(installingId)}
                            onClick={() => void handleInstallFromSource(fc.id)}
                          >
                            {installingId === fc.id ? (
                              <Loader2 size={12.5} className="spin-icon" />
                            ) : (
                              <Download size={12.5} />
                            )}
                            <span>一键安装</span>
                          </button>
                        )}
                      </div>
                    </div>
                  ))}
                </div>
              </div>
            </div>
          )}

          {/* TAB 3: LIVE WEB SEARCH, DOCS LOOKUP & BUILT-IN TAEHNKIM/WEBXTRACT */}
          {tab === "webxtract" && (
            <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
              <div style={{ paddingRight: 36 }}>
                <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                  <h2 style={{ margin: 0, fontSize: "var(--fs-lg)" }}>
                    联网搜索、文档查询与内置 WebXtract 小模型
                  </h2>
                  <span className="badge-emerald">
                    <Sparkles size={11.5} />
                    <span>{webxtractReady ? "taehnkim/webxtract@0.0.7 就绪" : "DOM Fallback"}</span>
                  </span>
                </div>
                <p style={{ margin: "5px 0 0", fontSize: "var(--fs-xs)", color: "var(--text-secondary)" }}>
                  主智能体与子智能体均已内置 `web_search`（多源免 Key 联网检索）、`docs_lookup`（Context7 / docs.rs / 官方技术文档查询）与 `web_extract`（内置零依赖 `taehnkim/webxtract` 本地 GBDT 机器学习网页提取模型）。可在下方直接实测：
                </p>
              </div>

              <div className="segmented-tabs" style={{ alignSelf: "flex-start" }}>
                <button
                  className={`segmented-tab ${webMode === "extract" ? "active" : ""}`}
                  onClick={() => {
                    setWebMode("extract");
                    setWebInputA("https://github.com/taehnkim/webxtract");
                    setWebInputB("");
                    setWebResult(null);
                  }}
                >
                  WebXtract 网页提取
                </button>
                <button
                  className={`segmented-tab ${webMode === "search" ? "active" : ""}`}
                  onClick={() => {
                    setWebMode("search");
                    setWebInputA("Three.js AgXToneMapping RoomEnvironment PBR");
                    setWebInputB("");
                    setWebResult(null);
                  }}
                >
                  联网搜索 (web_search)
                </button>
                <button
                  className={`segmented-tab ${webMode === "docs" ? "active" : ""}`}
                  onClick={() => {
                    setWebMode("docs");
                    setWebInputA("three.js");
                    setWebInputB("GLTFLoader AnimationMixer");
                    setWebResult(null);
                  }}
                >
                  文档查询 (docs_lookup)
                </button>
              </div>

              <div className="settings-card" style={{ display: "flex", flexDirection: "column", gap: 9 }}>
                <div style={{ display: "grid", gridTemplateColumns: "1.6fr 1fr auto", gap: 8 }}>
                  <input
                    className="form-input mono"
                    style={{ fontSize: "var(--fs-xs)" }}
                    placeholder={
                      webMode === "extract"
                        ? "目标网页 URL (https://...)"
                        : webMode === "search"
                        ? "联网搜索关键词..."
                        : "库 / 框架名称 (如 three.js, tokio, gltf)"
                    }
                    value={webInputA}
                    onChange={(e) => setWebInputA(e.target.value)}
                  />
                  <input
                    className="form-input"
                    style={{ fontSize: "var(--fs-xs)" }}
                    placeholder={
                      webMode === "extract"
                        ? "可选：聚焦关键词 (focus_query)"
                        : webMode === "search"
                        ? "可选：限定域名 (如 github.com)"
                        : "具体 API / 主题关键词"
                    }
                    value={webInputB}
                    onChange={(e) => setWebInputB(e.target.value)}
                  />
                  <button
                    className="primary-btn"
                    style={{ height: 36, padding: "0 16px" }}
                    disabled={webBusy || !webInputA.trim()}
                    onClick={() => void handleRunWebTest()}
                  >
                    {webBusy ? <Loader2 size={14} className="spin-icon" /> : <Search size={14} />}
                    <span>立即测试</span>
                  </button>
                </div>

                {webResult && (
                  <div
                    style={{
                      marginTop: 6,
                      padding: 12,
                      borderRadius: 10,
                      background: "var(--bg-app)",
                      border: "1px solid var(--border-subtle)",
                      maxHeight: 350,
                      overflowY: "auto",
                      fontSize: "var(--fs-xs)",
                    }}
                  >
                    {webMode === "extract" && webResult.ok ? (
                      <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                        <div style={{ display: "flex", gap: 8, flexWrap: "wrap", alignItems: "center" }}>
                          <span className="badge-emerald mono">{webResult.engine}</span>
                          <span className="domain-tag tabular">{webResult.word_count} words</span>
                          <span className="domain-tag tabular">
                            ML 提取 {Number(webResult.parse_time_ms || 0).toFixed(1)}ms / 总耗时{" "}
                            {webResult.total_elapsed_ms}ms
                          </span>
                          {webResult.code_blocks?.length > 0 && (
                            <span className="domain-tag">{webResult.code_blocks.length} 代码块</span>
                          )}
                        </div>
                        {webResult.title && (
                          <div style={{ fontWeight: 600, fontSize: "var(--fs-sm)" }}>
                            {webResult.title}
                          </div>
                        )}
                        <pre
                          className="mono"
                          style={{ margin: 0, whiteSpace: "pre-wrap", lineHeight: 1.55 }}
                        >
                          {(webResult.markdown || "").slice(0, 4000)}
                        </pre>
                      </div>
                    ) : webMode === "search" && webResult.ok ? (
                      <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                        <div style={{ color: "var(--text-muted)" }}>
                          引擎: {(webResult.engines_used || []).join(", ")} · 共 {webResult.count} 条结果
                        </div>
                        {(webResult.results || []).map((r: any, i: number) => (
                          <div
                            key={i}
                            style={{
                              padding: "8px 10px",
                              borderRadius: 8,
                              border: "1px solid var(--border-subtle)",
                            }}
                          >
                            <a
                              href={r.url}
                              target="_blank"
                              rel="noreferrer"
                              style={{
                                color: "var(--accent-blue)",
                                fontWeight: 600,
                                textDecoration: "none",
                                display: "inline-flex",
                                alignItems: "center",
                                gap: 5,
                              }}
                            >
                              <span>{r.title}</span>
                              <ExternalLink size={11} />
                            </a>
                            <div style={{ color: "var(--text-secondary)", marginTop: 3 }}>
                              {r.snippet}
                            </div>
                          </div>
                        ))}
                      </div>
                    ) : (
                      <pre className="mono" style={{ margin: 0, whiteSpace: "pre-wrap" }}>
                        {JSON.stringify(webResult, null, 2).slice(0, 5000)}
                      </pre>
                    )}
                  </div>
                )}
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
