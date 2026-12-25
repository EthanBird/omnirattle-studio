import React, { useEffect, useState } from "react";
import {
  Box,
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  Cpu,
  Folder,
  FolderOpen,
  FolderPlus,
  Loader2,
  MessageSquare,
  Moon,
  PanelLeftClose,
  Pencil,
  Plus,
  Puzzle,
  Search,
  Settings2,
  Sun,
  Trash2,
  X,
} from "lucide-react";
import { ConversationRecord, LiveRunSnapshot, SpaceSummary, SpaceView } from "../types";

interface SidebarRailProps {
  theme: "dark" | "light";
  apiConnected: boolean;
  apiBaseUrl: string;
  spaces: SpaceSummary[];
  activeSpace: SpaceView | null;
  conversationsBySpace: Record<number, ConversationRecord[]>;
  activeConversationId: string;
  activeRunsByConv: Record<string, LiveRunSnapshot>;
  onToggleTheme: () => void;
  onCollapse: () => void;
  onOpenSettings: (tab?: string) => void;
  onOpenExtensions: (tab?: "skills" | "plugins" | "webxtract") => void;
  onSelectSpaceAndConversation: (spaceId: number, convId?: string) => void;
  onPrefetchConversation?: (spaceId: number, convId: string) => void;
  onCreateSpace: (title: string, cartridgeId: string) => void;
  onDuplicateSpace: (spaceId: number) => void;
  onRenameSpace: (spaceId: number, title: string) => void;
  onDeleteSpace: (spaceId: number) => void;
  onCreateConversationInSpace: (spaceId: number) => void;
  onRenameConversation: (convId: string, title: string) => void;
  onDeleteConversation: (spaceId: number, convId: string) => void;
}

export const SidebarRail: React.FC<SidebarRailProps> = ({
  theme,
  apiConnected,
  apiBaseUrl,
  spaces,
  activeSpace,
  conversationsBySpace,
  activeConversationId,
  activeRunsByConv,
  onToggleTheme,
  onCollapse,
  onOpenSettings,
  onOpenExtensions,
  onSelectSpaceAndConversation,
  onPrefetchConversation,
  onCreateSpace,
  onDuplicateSpace,
  onRenameSpace,
  onDeleteSpace,
  onCreateConversationInSpace,
  onRenameConversation,
  onDeleteConversation,
}) => {
  const [searchQuery, setSearchQuery] = useState("");
  const [expandedSpaces, setExpandedSpaces] = useState<Record<number, boolean>>({});
  const [showNewSpaceForm, setShowNewSpaceForm] = useState(false);
  const [newSpaceTitle, setNewSpaceTitle] = useState("");
  const [newSpaceCartridge, setNewSpaceCartridge] = useState("3d-studio");

  const [hoveredSpace, setHoveredSpace] = useState<number | null>(null);
  const [hoveredConv, setHoveredConv] = useState<string | null>(null);

  const [editingSpaceId, setEditingSpaceId] = useState<number | null>(null);
  const [editingSpaceTitle, setEditingSpaceTitle] = useState("");
  const [confirmDeleteSpaceId, setConfirmDeleteSpaceId] = useState<number | null>(null);

  const [editingConvId, setEditingConvId] = useState<string | null>(null);
  const [editingConvTitle, setEditingConvTitle] = useState("");

  // Always auto-expand the currently active project
  useEffect(() => {
    if (activeSpace?.space_id) {
      setExpandedSpaces((prev) => ({ ...prev, [activeSpace.space_id]: true }));
    }
  }, [activeSpace?.space_id]);

  const shortDomainLabel = (cid: string) => {
    if (cid === "pcb-eda") return "PCB";
    if (cid === "vibe-blood") return "Blood";
    return "3D";
  };

  const shortHost = apiBaseUrl.replace(/^https?:\/\//, "");
  const q = searchQuery.trim().toLowerCase();

  return (
    <aside className="sidebar-rail">
      {/* Header */}
      <div className="sidebar-header">
        <div className="brand-title">
          <Box size={17} strokeWidth={1.8} />
          <span>OmniRattle</span>
        </div>
        <div style={{ display: "flex", gap: 2 }}>
          <button
            className="icon-btn"
            title="新建项目工作区"
            onClick={() => setShowNewSpaceForm((s) => !s)}
          >
            <FolderPlus size={15.5} strokeWidth={1.7} />
          </button>
          <button
            className="icon-btn"
            title="收起侧栏"
            onClick={onCollapse}
          >
            <PanelLeftClose size={15.5} strokeWidth={1.7} />
          </button>
        </div>
      </div>

      {/* Quick Search Filter */}
      <div style={{ padding: "2px 12px 8px" }}>
        <div
          style={{
            display: "flex",
            alignItems: "center",
            gap: 7,
            height: 31,
            padding: "0 10px",
            borderRadius: 8,
            background: "var(--bg-app)",
            border: "1px solid var(--border-subtle)",
          }}
        >
          <Search size={13} style={{ color: "var(--text-muted)", flexShrink: 0 }} />
          <input
            value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)}
            placeholder="搜索项目或对话…"
            style={{
              width: "100%",
              background: "transparent",
              border: "none",
              outline: "none",
              color: "var(--text-primary)",
              fontFamily: "inherit",
              fontSize: "var(--fs-xs)",
            }}
          />
          {searchQuery && (
            <button
              className="icon-btn"
              style={{ height: 18, minWidth: 18, padding: 0 }}
              onClick={() => setSearchQuery("")}
            >
              <X size={11} />
            </button>
          )}
        </div>
      </div>

      {/* New Project Form */}
      {showNewSpaceForm && (
        <div
          style={{
            margin: "0 12px 10px",
            padding: 11,
            borderRadius: 11,
            background: "var(--bg-elevated)",
            border: "1px solid var(--border-strong)",
            display: "flex",
            flexDirection: "column",
            gap: 8,
          }}
        >
          <div style={{ fontSize: "var(--fs-xs)", fontWeight: 600 }}>新建项目</div>
          <input
            className="form-input"
            style={{ height: 31, fontSize: "var(--fs-xs)" }}
            placeholder="输入项目名称 (如：机械臂关节设计)..."
            value={newSpaceTitle}
            onChange={(e) => setNewSpaceTitle(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && newSpaceTitle.trim()) {
                onCreateSpace(newSpaceTitle.trim(), newSpaceCartridge);
                setNewSpaceTitle("");
                setShowNewSpaceForm(false);
              }
            }}
            autoFocus
          />
          <div style={{ display: "flex", gap: 4 }}>
            {[
              { id: "3d-studio", label: "3D 建模" },
              { id: "pcb-eda", label: "PCB 电路" },
              { id: "vibe-blood", label: "Blood" },
            ].map((opt) => (
              <button
                key={opt.id}
                onClick={() => setNewSpaceCartridge(opt.id)}
                className={`ghost-pill ${newSpaceCartridge === opt.id ? "active" : ""}`}
                style={{ flex: 1, justifyContent: "center", height: 26, padding: 0 }}
              >
                {opt.label}
              </button>
            ))}
          </div>
          <div style={{ display: "flex", gap: 6, justifyContent: "flex-end" }}>
            <button
              className="icon-btn"
              style={{ height: 26 }}
              onClick={() => setShowNewSpaceForm(false)}
            >
              取消
            </button>
            <button
              className="primary-btn"
              style={{ height: 26, padding: "0 11px" }}
              onClick={() => {
                if (!newSpaceTitle.trim()) return;
                onCreateSpace(newSpaceTitle.trim(), newSpaceCartridge);
                setNewSpaceTitle("");
                setShowNewSpaceForm(false);
              }}
            >
              创建项目
            </button>
          </div>
        </div>
      )}

      {/* Hierarchical Project -> Multiple Conversations Tree */}
      <div className="sidebar-scroll">
        <div className="sidebar-section-label" style={{ paddingTop: 6 }}>
          <span>项目与对话 ({spaces.length})</span>
          <button
            className="icon-btn"
            style={{ height: 21, minWidth: 21, padding: 0 }}
            title="新建项目"
            onClick={() => setShowNewSpaceForm((s) => !s)}
          >
            <Plus size={13} />
          </button>
        </div>

        {spaces.map((sp) => {
          const isProjectActive = sp.id === activeSpace?.space_id;
          const allThreads = conversationsBySpace[sp.id] || [];
          const filteredThreads = q
            ? allThreads.filter((c) => c.title.toLowerCase().includes(q))
            : allThreads;
          const projectMatches = !q || sp.title.toLowerCase().includes(q);
          if (q && !projectMatches && filteredThreads.length === 0) {
            return null;
          }

          const isExpanded = q ? true : !!expandedSpaces[sp.id];
          const projectHasRunning = allThreads.some((t) => Boolean(activeRunsByConv[t.id]));

          return (
            <div
              key={sp.id}
              className={`project-card ${isProjectActive ? "active-project" : ""}`}
            >
              {/* Project Row */}
              <div
                className={`project-row ${isProjectActive ? "active" : ""}`}
                onMouseEnter={() => setHoveredSpace(sp.id)}
                onMouseLeave={() => {
                  setHoveredSpace(null);
                  if (confirmDeleteSpaceId === sp.id) setConfirmDeleteSpaceId(null);
                }}
                onClick={() => {
                  setExpandedSpaces((p) => ({ ...p, [sp.id]: true }));
                  if (!isProjectActive) {
                    onSelectSpaceAndConversation(sp.id, allThreads[0]?.id);
                  }
                }}
              >
                <div
                  style={{
                    display: "flex",
                    alignItems: "center",
                    gap: 6,
                    minWidth: 0,
                    flex: 1,
                  }}
                >
                  <button
                    className="icon-btn"
                    style={{ height: 18, minWidth: 18, padding: 0 }}
                    onClick={(e) => {
                      e.stopPropagation();
                      setExpandedSpaces((p) => ({ ...p, [sp.id]: !isExpanded }));
                    }}
                  >
                    {isExpanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
                  </button>
                  {isExpanded ? (
                    <FolderOpen size={14} style={{ flexShrink: 0, opacity: 0.82 }} />
                  ) : (
                    <Folder size={14} style={{ flexShrink: 0, opacity: 0.72 }} />
                  )}

                  {editingSpaceId === sp.id ? (
                    <input
                      className="form-input"
                      style={{ height: 24, padding: "0 6px", fontSize: "var(--fs-xs)" }}
                      value={editingSpaceTitle}
                      onClick={(e) => e.stopPropagation()}
                      onChange={(e) => setEditingSpaceTitle(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") {
                          if (editingSpaceTitle.trim()) {
                            onRenameSpace(sp.id, editingSpaceTitle.trim());
                          }
                          setEditingSpaceId(null);
                        } else if (e.key === "Escape") {
                          setEditingSpaceId(null);
                        }
                      }}
                      onBlur={() => {
                        if (editingSpaceTitle.trim()) {
                          onRenameSpace(sp.id, editingSpaceTitle.trim());
                        }
                        setEditingSpaceId(null);
                      }}
                      autoFocus
                    />
                  ) : (
                    <span
                      style={{
                        overflow: "hidden",
                        textOverflow: "ellipsis",
                        whiteSpace: "nowrap",
                      }}
                      onDoubleClick={(e) => {
                        e.stopPropagation();
                        setEditingSpaceId(sp.id);
                        setEditingSpaceTitle(sp.title);
                      }}
                      title={`${sp.title} (双击重命名)`}
                    >
                      {sp.title}
                    </span>
                  )}
                </div>

                {/* Project Quick Actions (`+ 新建对话` / `重命名` / `克隆` / `删除`) */}
                <div
                  style={{ display: "flex", alignItems: "center", gap: 2, flexShrink: 0 }}
                  onClick={(e) => e.stopPropagation()}
                >
                  {hoveredSpace === sp.id ? (
                    <>
                      <button
                        className="icon-btn"
                        style={{ height: 21, minWidth: 21, padding: 0 }}
                        title="在此项目下新建对话"
                        onClick={() => {
                          setExpandedSpaces((p) => ({ ...p, [sp.id]: true }));
                          onCreateConversationInSpace(sp.id);
                        }}
                      >
                        <Plus size={13} />
                      </button>
                      <button
                        className="icon-btn"
                        style={{ height: 21, minWidth: 21, padding: 0 }}
                        title="重命名项目"
                        onClick={() => {
                          setEditingSpaceId(sp.id);
                          setEditingSpaceTitle(sp.title);
                        }}
                      >
                        <Pencil size={11.5} />
                      </button>
                      <button
                        className="icon-btn"
                        style={{ height: 21, minWidth: 21, padding: 0 }}
                        title="克隆项目副本"
                        onClick={() => onDuplicateSpace(sp.id)}
                      >
                        <Copy size={11.5} />
                      </button>
                      {spaces.length > 1 &&
                        (confirmDeleteSpaceId === sp.id ? (
                          <button
                            className="icon-btn"
                            style={{
                              height: 21,
                              padding: "0 5px",
                              color: "var(--accent-danger)",
                              fontWeight: 600,
                            }}
                            title="确认删除该项目"
                            onClick={() => {
                              setConfirmDeleteSpaceId(null);
                              onDeleteSpace(sp.id);
                            }}
                          >
                            <Check size={12} />
                          </button>
                        ) : (
                          <button
                            className="icon-btn"
                            style={{ height: 21, minWidth: 21, padding: 0 }}
                            title="删除项目"
                            onClick={() => setConfirmDeleteSpaceId(sp.id)}
                          >
                            <Trash2 size={11.5} />
                          </button>
                        ))}
                    </>
                  ) : (
                    <span className="domain-tag" style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
                      {projectHasRunning && !isExpanded && (
                        <Loader2
                          size={11}
                          className="spin-icon"
                          style={{ color: "var(--accent-blue)" }}
                        />
                      )}
                      <span>
                        {shortDomainLabel(sp.cartridge_id)} · {allThreads.length}
                      </span>
                    </span>
                  )}
                </div>
              </div>

              {/* Nested Conversations Under This Project */}
              {isExpanded && (
                <div className="project-threads">
                  {(q && !projectMatches ? filteredThreads : allThreads).map((c) => {
                    const isThreadActive =
                      isProjectActive && c.id === activeConversationId;
                    const runSnap = activeRunsByConv[c.id];
                    return (
                      <div
                        key={c.id}
                        className={`thread-row ${isThreadActive ? "active" : ""}`}
                        onMouseEnter={() => {
                          setHoveredConv(c.id);
                          onPrefetchConversation?.(sp.id, c.id);
                        }}
                        onMouseLeave={() => setHoveredConv(null)}
                        onClick={() => onSelectSpaceAndConversation(sp.id, c.id)}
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
                          {runSnap ? (
                            <Loader2
                              size={13}
                              className="spin-icon"
                              style={{ color: "var(--accent-blue)", flexShrink: 0 }}
                              aria-label="会话正在运行中"
                            />
                          ) : (
                            <MessageSquare
                              size={12.5}
                              strokeWidth={1.6}
                              style={{ flexShrink: 0, opacity: 0.7 }}
                            />
                          )}
                          {editingConvId === c.id ? (
                            <input
                              className="form-input"
                              style={{
                                height: 22,
                                padding: "0 5px",
                                fontSize: "var(--fs-2xs)",
                              }}
                              value={editingConvTitle}
                              onClick={(e) => e.stopPropagation()}
                              onChange={(e) => setEditingConvTitle(e.target.value)}
                              onKeyDown={(e) => {
                                if (e.key === "Enter") {
                                  if (editingConvTitle.trim()) {
                                    onRenameConversation(c.id, editingConvTitle.trim());
                                  }
                                  setEditingConvId(null);
                                } else if (e.key === "Escape") {
                                  setEditingConvId(null);
                                }
                              }}
                              onBlur={() => {
                                if (editingConvTitle.trim()) {
                                  onRenameConversation(c.id, editingConvTitle.trim());
                                }
                                setEditingConvId(null);
                              }}
                              autoFocus
                            />
                          ) : (
                            <span
                              style={{
                                overflow: "hidden",
                                textOverflow: "ellipsis",
                                whiteSpace: "nowrap",
                              }}
                              onDoubleClick={(e) => {
                                e.stopPropagation();
                                setEditingConvId(c.id);
                                setEditingConvTitle(c.title);
                              }}
                              title={`${c.title} (双击重命名)`}
                            >
                              {c.title}
                            </span>
                          )}
                        </div>

                        <div
                          style={{ display: "flex", alignItems: "center", gap: 2 }}
                          onClick={(e) => e.stopPropagation()}
                        >
                          {c.has_paused_approval && (
                            <span
                              style={{
                                width: 6,
                                height: 6,
                                borderRadius: "50%",
                                background: "var(--accent-amber)",
                              }}
                              title="等待审批确认"
                            />
                          )}
                          {hoveredConv === c.id && (
                            <>
                              <button
                                className="icon-btn"
                                style={{ height: 19, minWidth: 19, padding: 0 }}
                                title="重命名对话"
                                onClick={() => {
                                  setEditingConvId(c.id);
                                  setEditingConvTitle(c.title);
                                }}
                              >
                                <Pencil size={11} />
                              </button>
                              <button
                                className="icon-btn"
                                style={{ height: 19, minWidth: 19, padding: 0 }}
                                title="删除对话"
                                onClick={() => onDeleteConversation(sp.id, c.id)}
                              >
                                <Trash2 size={11} />
                              </button>
                            </>
                          )}
                        </div>
                      </div>
                    );
                  })}

                  {/* Quick `+ 新建对话` Row Inside Expanded Project */}
                  <button
                    className="thread-row"
                    style={{
                      background: "transparent",
                      border: "none",
                      width: "100%",
                      justifyContent: "flex-start",
                      color: "var(--text-muted)",
                      fontFamily: "inherit",
                    }}
                    onClick={() => onCreateConversationInSpace(sp.id)}
                  >
                    <Plus size={12} />
                    <span>新建对话</span>
                  </button>
                </div>
              )}
            </div>
          );
        })}
      </div>

      {/* Footer: Decoupled API Status, Theme, and Unified Settings */}
      <div className="sidebar-footer">
        <button
          className="icon-btn"
          style={{ fontSize: "var(--fs-2xs)", padding: "0 8px", maxWidth: 145 }}
          title={`独立后端 API: ${apiBaseUrl}`}
          onClick={() => onOpenSettings("server")}
        >
          <span
            style={{
              width: 6,
              height: 6,
              borderRadius: "50%",
              background: apiConnected ? "var(--accent-emerald)" : "var(--accent-danger)",
              flexShrink: 0,
            }}
          />
          <span
            className="mono"
            style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}
          >
            {shortHost}
          </span>
        </button>

        <div style={{ display: "flex", alignItems: "center", gap: 2 }}>
          <button
            className="icon-btn"
            title="Skills 技能库、插件安装与 WebXtract"
            onClick={() => onOpenExtensions("skills")}
          >
            <Puzzle size={15} strokeWidth={1.7} />
          </button>
          <button
            className="icon-btn"
            title="FastColab 与算力节点"
            onClick={() => onOpenSettings("compute")}
          >
            <Cpu size={15} strokeWidth={1.7} />
          </button>
          <button
            className="icon-btn"
            title={theme === "dark" ? "切换浅色外观" : "切换深色外观"}
            onClick={onToggleTheme}
          >
            {theme === "dark" ? (
              <Sun size={15} strokeWidth={1.7} />
            ) : (
              <Moon size={15} strokeWidth={1.7} />
            )}
          </button>
          <button
            className="icon-btn"
            title="模型渠道与偏好设置"
            onClick={() => onOpenSettings("models")}
          >
            <Settings2 size={15} strokeWidth={1.7} />
          </button>
        </div>
      </div>
    </aside>
  );
};
