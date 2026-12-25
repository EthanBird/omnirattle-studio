import React, { useRef, useState } from "react";
import {
  Box,
  Check,
  Code2,
  Copy,
  Download,
  FileDown,
  History,
  LayoutGrid,
  Maximize2,
  Minimize2,
  Play,
  ScanEye,
  ShieldCheck,
  X,
} from "lucide-react";
import { BunnyTaskRecord, SpaceView } from "../types";
import { ThreeViewport } from "./ThreeViewport";
import { PcbAndBloodCanvas } from "./PcbAndBloodCanvas";
import { resolveArtifactUrl } from "../api/client";

interface ArtifactStudioDrawerProps {
  theme: "dark" | "light";
  drawerWidth: number;
  space: SpaceView;
  scriptDraft: string;
  frame: number;
  totalFrames: number;
  playbackSpeed: number;
  isPlaying: boolean;
  selectedPartName: string | null;
  bunnyTasks: BunnyTaskRecord[];
  busyMedia: boolean;
  maximized: boolean;
  onToggleMaximize: () => void;
  onClose: () => void;
  onChangeScript: (code: string) => void;
  onDirectEval: (withPreview: boolean) => void;
  onRestoreRevision: (revisionId: number) => void;
  onTogglePlay: () => void;
  onScrubFrame: (frame: number) => void;
  onChangePlaybackSpeed: (speed: number) => void;
  onLockHumanAnchor: () => void;
  onSelectPart: (part: string | null) => void;
  onRequestContactSheet: () => void;
  onRequestFilmstrip: () => void;
  onRequestLocalVideo: () => void;
  onRunManualVerifier: () => void;
  onExportCad: (format: "glb" | "stl" | "obj" | "3mf") => void;
  onRefreshSpace: () => void;
}

export const ArtifactStudioDrawer: React.FC<ArtifactStudioDrawerProps> = ({
  theme,
  drawerWidth,
  space,
  scriptDraft,
  frame,
  totalFrames,
  playbackSpeed,
  isPlaying,
  selectedPartName,
  bunnyTasks,
  busyMedia,
  maximized,
  onToggleMaximize,
  onClose,
  onChangeScript,
  onDirectEval,
  onRestoreRevision,
  onTogglePlay,
  onScrubFrame,
  onChangePlaybackSpeed,
  onLockHumanAnchor,
  onSelectPart,
  onRequestContactSheet,
  onRequestFilmstrip,
  onRequestLocalVideo,
  onRunManualVerifier,
  onExportCad,
  onRefreshSpace,
}) => {
  const [tab, setTab] = useState<"canvas" | "code" | "inspect">("canvas");
  const [showExportMenu, setShowExportMenu] = useState(false);
  const [copiedCode, setCopiedCode] = useState(false);
  const gutterRef = useRef<HTMLDivElement | null>(null);

  const contactUrl = resolveArtifactUrl(space.contact_sheet_url);
  const isDirty = scriptDraft.trim() !== (space.primary_script || "").trim();
  const lineCount = Math.max(1, scriptDraft.split("\n").length);

  const downloadSourceFile = () => {
    const ext =
      space.cartridge_id === "pcb-eda"
        ? "pcb"
        : space.cartridge_id === "vibe-blood"
        ? "blood"
        : "pipe";
    const blob = new Blob([scriptDraft], { type: "text/plain;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `${space.slug || "scene"}.${ext}`;
    a.click();
    URL.revokeObjectURL(url);
  };

  return (
    <section
      className={`artifact-drawer ${maximized ? "maximized" : ""}`}
      style={{ width: maximized ? "100%" : drawerWidth }}
    >
      {/* Clean Artifact Header Bar */}
      <header
        style={{
          height: 52,
          padding: "0 12px",
          borderBottom: "1px solid var(--border-subtle)",
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          gap: 8,
          flexShrink: 0,
        }}
      >
        <div className="segmented-tabs">
          <button
            className={`segmented-tab ${tab === "canvas" ? "active" : ""}`}
            onClick={() => setTab("canvas")}
          >
            <Box size={13} />
            <span>画布</span>
          </button>
          <button
            className={`segmented-tab ${tab === "code" ? "active" : ""}`}
            onClick={() => setTab("code")}
          >
            <Code2 size={13} />
            <span>源码</span>
            {isDirty && (
              <span
                style={{
                  width: 6,
                  height: 6,
                  borderRadius: "50%",
                  background: "var(--accent-amber)",
                }}
                title="有未运行编译的源码修改"
              />
            )}
          </button>
          <button
            className={`segmented-tab ${tab === "inspect" ? "active" : ""}`}
            onClick={() => setTab("inspect")}
          >
            <ScanEye size={13} />
            <span>几何与四视图</span>
          </button>
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: 4, position: "relative" }}>
          {space.cartridge_id === "3d-studio" && (
            <>
              <button
                className="icon-btn"
                disabled={busyMedia}
                title="生成 2x2 四视角光追接触表"
                onClick={() => {
                  onRequestContactSheet();
                  setTab("inspect");
                }}
              >
                <LayoutGrid size={14} />
              </button>

              <button
                className="icon-btn"
                onClick={() => setShowExportMenu(!showExportMenu)}
                title="导出 3D CAD 模型"
              >
                <Download size={14} />
                <span>导出</span>
              </button>

              {showExportMenu && (
                <div
                  style={{
                    position: "absolute",
                    top: 36,
                    right: 54,
                    width: 170,
                    background: "var(--bg-elevated)",
                    border: "1px solid var(--border-strong)",
                    borderRadius: 10,
                    boxShadow: "var(--shadow-popover)",
                    padding: 5,
                    zIndex: 40,
                  }}
                >
                  {(["glb", "stl", "obj", "3mf"] as const).map((fmt) => (
                    <div
                      key={fmt}
                      className="nav-item"
                      style={{ fontSize: "var(--fs-xs)", padding: "6px 9px" }}
                      onClick={() => {
                        setShowExportMenu(false);
                        onExportCad(fmt);
                      }}
                    >
                      <span>导出 .{fmt.toUpperCase()}</span>
                    </div>
                  ))}
                </div>
              )}
            </>
          )}

          <button
            className="icon-btn"
            title={maximized ? "恢复分栏" : "最大化画布"}
            onClick={onToggleMaximize}
          >
            {maximized ? <Minimize2 size={14} /> : <Maximize2 size={14} />}
          </button>
          <button className="icon-btn" title="关闭画布 (Ctrl+\)" onClick={onClose}>
            <X size={15} />
          </button>
        </div>
      </header>

      {/* TAB 1: Interactive 3D / PCB / Blood Visual Canvas */}
      {tab === "canvas" && (
        <div style={{ flex: 1, minHeight: 0 }}>
          {space.cartridge_id === "pcb-eda" || space.cartridge_id === "vibe-blood" ? (
            <PcbAndBloodCanvas space={space} onRefreshSpace={onRefreshSpace} />
          ) : (
            <ThreeViewport
              theme={theme}
              glbUrl={space.glb_url}
              previewImageUrl={space.preview_url}
              contactSheetUrl={space.contact_sheet_url}
              filmstripUrl={space.filmstrip_url}
              choreography={space.choreography}
              scriptDraft={scriptDraft}
              animMp4Url={space.anim_mp4_url}
              animGifUrl={space.anim_gif_url}
              parts={space.parts || []}
              isWatertightOk={space.watertight_ok}
              warningCount={space.warnings?.length || 0}
              frame={frame}
              totalFrames={totalFrames}
              playbackSpeed={playbackSpeed}
              isPlaying={isPlaying}
              selectedPartName={selectedPartName}
              onTogglePlay={onTogglePlay}
              onScrubFrame={onScrubFrame}
              onChangePlaybackSpeed={onChangePlaybackSpeed}
              onLockHumanAnchor={onLockHumanAnchor}
              onSelectPart={onSelectPart}
              onRequestFilmstrip={onRequestFilmstrip}
              onRequestLocalVideo={onRequestLocalVideo}
              busyMedia={busyMedia}
            />
          )}
        </div>
      )}

      {/* TAB 2: Monospace Bob `.pipe` / Rattle / Domain Code Co-Editor with Synchronized Line Numbers */}
      {tab === "code" && (
        <div style={{ flex: 1, display: "flex", flexDirection: "column", minHeight: 0 }}>
          <div
            style={{
              padding: "8px 14px",
              borderBottom: "1px solid var(--border-subtle)",
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              gap: 10,
              flexWrap: "wrap",
            }}
          >
            <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
              <History size={13.5} style={{ color: "var(--text-muted)" }} />
              <select
                className="form-select"
                style={{ height: 28, fontSize: "var(--fs-xs)", width: 215 }}
                defaultValue=""
                onChange={(e) => {
                  const id = Number(e.target.value);
                  if (id) {
                    onRestoreRevision(id);
                    e.target.value = "";
                  }
                }}
              >
                <option value="" disabled>
                  Epoch T{space.epochs.topo_epoch} · 选择历史版本回滚…
                </option>
                {(space.revisions || []).map((rev) => (
                  <option key={rev.id} value={rev.id}>
                    T{rev.topo_epoch} · {rev.actor} ({rev.watertight_ok ? "WT=ok" : "WT=NO"})
                  </option>
                ))}
              </select>
            </div>

            <div style={{ display: "flex", alignItems: "center", gap: 5 }}>
              <button
                className="icon-btn"
                title="复制当前源码"
                onClick={() => {
                  navigator.clipboard?.writeText(scriptDraft);
                  setCopiedCode(true);
                  setTimeout(() => setCopiedCode(false), 1500);
                }}
              >
                {copiedCode ? <Check size={13} /> : <Copy size={13} />}
              </button>
              <button
                className="icon-btn"
                title="下载源码文件"
                onClick={downloadSourceFile}
              >
                <FileDown size={13.5} />
              </button>
              <button
                className="ghost-pill"
                disabled={busyMedia}
                onClick={() => onDirectEval(false)}
              >
                校验拓扑
              </button>
              <button
                className="primary-btn"
                style={{ height: 28 }}
                disabled={busyMedia}
                onClick={() => onDirectEval(true)}
              >
                <Play size={12} />
                <span>运行并渲染 (Ctrl+S)</span>
              </button>
            </div>
          </div>

          <div style={{ flex: 1, display: "flex", minHeight: 0, background: "var(--bg-code)" }}>
            <div
              ref={gutterRef}
              className="mono tabular"
              style={{
                width: 44,
                padding: "16px 8px 16px 0",
                textAlign: "right",
                color: "var(--text-muted)",
                fontSize: "var(--fs-xs)",
                lineHeight: 1.65,
                userSelect: "none",
                overflow: "hidden",
                borderRight: "1px solid var(--border-subtle)",
                opacity: 0.65,
              }}
            >
              {Array.from({ length: lineCount }, (_, i) => (
                <div key={i + 1}>{i + 1}</div>
              ))}
            </div>

            <textarea
              className="mono"
              spellCheck={false}
              value={scriptDraft}
              onChange={(e) => onChangeScript(e.target.value)}
              onScroll={(e) => {
                if (gutterRef.current) {
                  gutterRef.current.scrollTop = e.currentTarget.scrollTop;
                }
              }}
              onKeyDown={(e) => {
                if ((e.ctrlKey || e.metaKey) && (e.key.toLowerCase() === "s" || e.key === "Enter")) {
                  e.preventDefault();
                  onDirectEval(true);
                }
              }}
              style={{
                flex: 1,
                width: "100%",
                background: "transparent",
                color: "var(--text-primary)",
                border: "none",
                outline: "none",
                resize: "none",
                padding: "16px 16px",
                fontSize: "var(--fs-xs)",
                lineHeight: 1.65,
              }}
            />
          </div>

          <div
            className="mono tabular"
            style={{
              height: 28,
              padding: "0 14px",
              borderTop: "1px solid var(--border-subtle)",
              background: "var(--bg-sidebar)",
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              fontSize: "var(--fs-2xs)",
              color: "var(--text-muted)",
            }}
          >
            <span>
              {lineCount} 行 · {scriptDraft.length} 字符
              {isDirty ? " · ● 未保存编译" : " · 已同步"}
            </span>
            <span>Ctrl+S / Ctrl+Enter 编译渲染</span>
          </div>

          {space.warnings?.length > 0 && (
            <div
              className="mono"
              style={{
                padding: "10px 14px",
                borderTop: "1px solid var(--border-subtle)",
                background: "var(--accent-amber-bg)",
                color: "var(--accent-amber)",
                fontSize: "var(--fs-2xs)",
                maxHeight: 110,
                overflowY: "auto",
              }}
            >
              {space.warnings.map((w, i) => (
                <div key={i}>• {w}</div>
              ))}
            </div>
          )}
        </div>
      )}

      {/* TAB 3: Clean Manifold Diagnostics, 4-View Contact Sheet & Swarm Inspector */}
      {tab === "inspect" && (
        <div
          style={{
            flex: 1,
            overflowY: "auto",
            padding: 18,
            display: "flex",
            flexDirection: "column",
            gap: 18,
          }}
        >
          <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
            <div>
              <div style={{ fontWeight: 600, fontSize: "var(--fs-md)" }}>
                形式化流形与多视角审计
              </div>
              <div
                className="tabular"
                style={{ fontSize: "var(--fs-xs)", color: "var(--text-muted)" }}
              >
                势函数 Φ = {space.potential_score.toFixed(2)} ·{" "}
                {space.watertight_ok ? "水密闭合验证通过 (WT=ok)" : "存在非闭合边或违例"}
              </div>
            </div>
            <div style={{ display: "flex", gap: 6 }}>
              {space.cartridge_id === "3d-studio" && (
                <button
                  className="ghost-pill"
                  disabled={busyMedia}
                  onClick={onRequestContactSheet}
                >
                  渲染四视图
                </button>
              )}
              <button
                className="primary-btn"
                style={{ height: 29 }}
                disabled={busyMedia}
                onClick={onRunManualVerifier}
              >
                <ShieldCheck size={13} />
                <span>运行零信任终审</span>
              </button>
            </div>
          </div>

          {contactUrl && (
            <div
              style={{
                borderRadius: 12,
                overflow: "hidden",
                border: "1px solid var(--border-subtle)",
                background: "var(--bg-elevated)",
              }}
            >
              <img
                src={contactUrl}
                alt="2x2 4-View Contact Sheet"
                style={{
                  width: "100%",
                  display: "block",
                  maxHeight: 340,
                  objectFit: "contain",
                }}
              />
            </div>
          )}

          {space.parts && space.parts.length > 0 && (
            <div
              style={{
                border: "1px solid var(--border-subtle)",
                borderRadius: 10,
                overflow: "hidden",
                background: "var(--bg-elevated)",
              }}
            >
              <table
                className="tabular"
                style={{
                  width: "100%",
                  borderCollapse: "collapse",
                  fontSize: "var(--fs-xs)",
                }}
              >
                <thead>
                  <tr
                    style={{
                      borderBottom: "1px solid var(--border-subtle)",
                      color: "var(--text-muted)",
                      textAlign: "left",
                    }}
                  >
                    <th style={{ padding: "8px 10px" }}>部件</th>
                    <th>水密</th>
                    <th>面数</th>
                    <th>体积 (m³)</th>
                    <th>材质</th>
                    <th>可见像素</th>
                  </tr>
                </thead>
                <tbody>
                  {space.parts.map((p) => (
                    <tr
                      key={p.name}
                      style={{
                        borderBottom: "1px solid var(--border-subtle)",
                        cursor: "pointer",
                      }}
                      onClick={() => {
                        onSelectPart(p.name);
                        setTab("canvas");
                      }}
                    >
                      <td className="mono" style={{ padding: "7px 10px", fontWeight: 500 }}>
                        {p.name}
                      </td>
                      <td
                        style={{
                          color: p.watertight
                            ? "var(--accent-emerald)"
                            : "var(--accent-danger)",
                        }}
                      >
                        {p.watertight ? "WT=ok" : "WT=NO"}
                      </td>
                      <td>{p.faces}</td>
                      <td className="mono">{p.volume.toFixed(5)}</td>
                      <td>{p.material}</td>
                      <td>{p.visible_pixels ?? "-"}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}

          <div>
            <div
              style={{
                fontSize: "var(--fs-xs)",
                color: "var(--text-muted)",
                marginBottom: 6,
              }}
            >
              Compact Domain Observation (0.10x Footprint)
            </div>
            <pre
              className="mono"
              style={{
                margin: 0,
                padding: 12,
                borderRadius: 10,
                background: "var(--bg-code)",
                border: "1px solid var(--border-subtle)",
                fontSize: "var(--fs-2xs)",
                whiteSpace: "pre-wrap",
              }}
            >
              {space.compact_observation || "暂无数据"}
            </pre>
          </div>

          {bunnyTasks.length > 0 && (
            <div>
              <div
                style={{
                  fontSize: "var(--fs-xs)",
                  color: "var(--text-muted)",
                  marginBottom: 6,
                }}
              >
                近期子智能体任务队列
              </div>
              <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                {bunnyTasks.slice(0, 6).map((t) => (
                  <div
                    key={t.id}
                    style={{
                      padding: "8px 10px",
                      borderRadius: 8,
                      background: "var(--bg-elevated)",
                      border: "1px solid var(--border-subtle)",
                      fontSize: "var(--fs-xs)",
                    }}
                  >
                    <div style={{ display: "flex", justifyContent: "space-between" }}>
                      <strong>{t.role}</strong>
                      <span style={{ color: "var(--text-muted)" }}>
                        {t.model_bound} · {t.status}
                      </span>
                    </div>
                    <div style={{ color: "var(--text-secondary)", marginTop: 2 }}>
                      {t.raw_goal}
                    </div>
                  </div>
                ))}
              </div>
            </div>
          )}
        </div>
      )}
    </section>
  );
};
