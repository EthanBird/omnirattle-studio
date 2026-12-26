import React, { useRef, useState } from "react";
import {
  Box,
  Check,
  Code2,
  Copy,
  Download,
  FileDown,
  FolderTree,
  History,
  LayoutGrid,
  Maximize2,
  Minimize2,
  Play,
  Printer,
  RotateCcw,
  ScanEye,
  Scissors,
  ShieldCheck,
  Sparkles,
  X,
} from "lucide-react";
import {
  BunnyTaskRecord,
  PrintLayoutAndDfmReport,
  SavedSpatialProbeItem,
  SpaceView,
} from "../types";
import { ThreeViewport } from "./ThreeViewport";
import { PcbAndBloodCanvas } from "./PcbAndBloodCanvas";
import { WorkspaceFilesPane } from "./WorkspaceFilesPane";
import { Print3dStudioPane } from "./Print3dStudioPane";
import { apiPost, resolveArtifactUrl } from "../api/client";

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
  onRefreshSpace: (nextSpace?: SpaceView) => void;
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
  const [tab, setTab] = useState<"canvas" | "code" | "files" | "print3d" | "inspect">("canvas");
  const [showExportMenu, setShowExportMenu] = useState(false);
  const [copiedCode, setCopiedCode] = useState(false);
  const [activeTargetPath, setActiveTargetPath] = useState<string>("scene.pipe");
  const [decoupledTargetOverride, setDecoupledTargetOverride] = useState<{
    target_path: string;
    glb_url: string | null;
    preview_url: string | null;
    parts: any[];
    watertight_ok: boolean;
    script: string;
  } | null>(null);
  const [livePrintLayout, setLivePrintLayout] = useState<PrintLayoutAndDfmReport | null>(
    space.last_print_layout || null
  );
  const [forcedBedPlate, setForcedBedPlate] = useState<number | null>(null);
  const [probeTier, setProbeTier] = useState<"hd" | "2k" | "4k">("hd");
  const [probeTargetPart, setProbeTargetPart] = useState<string>("");
  const [probeBusy, setProbeBusy] = useState<string | null>(null);
  const [probeError, setProbeError] = useState<string | null>(null);
  const [probeGallery, setProbeGallery] = useState<SavedSpatialProbeItem[]>(
    space.spatial_probes || []
  );
  const [spatialDiagnosis, setSpatialDiagnosis] = useState<any | null>(null);
  const gutterRef = useRef<HTMLDivElement | null>(null);

  React.useEffect(() => {
    setActiveTargetPath("scene.pipe");
    setDecoupledTargetOverride(null);
    setLivePrintLayout(space.last_print_layout || null);
    setProbeGallery(space.spatial_probes || []);
    setSpatialDiagnosis(null);
    setProbeError(null);
  }, [space.space_id, space.epochs.topo_epoch, space.last_print_layout, space.spatial_probes]);

  const handleRunSpatialDiagnose = async () => {
    setProbeBusy("diagnose");
    setProbeError(null);
    try {
      const res = await apiPost("/api/studio/spatial-diagnose", {
        space_id: space.space_id,
      });
      if (res?.ok) {
        setSpatialDiagnosis(res);
      } else {
        setProbeError(res?.error || "空间遮挡诊断失败");
      }
    } finally {
      setProbeBusy(null);
    }
  };

  const handleRunSpatialProbe = async (
    mode: string,
    extra: Record<string, any> = {}
  ) => {
    setProbeBusy(mode);
    setProbeError(null);
    try {
      const res = await apiPost("/api/studio/spatial-probe", {
        space_id: space.space_id,
        mode,
        quality_tier: probeTier,
        target_parts:
          extra.target_parts ||
          (probeTargetPart ? [probeTargetPart] : []),
        ...extra,
      });
      if (res?.ok) {
        if (Array.isArray(res.gallery)) {
          setProbeGallery(res.gallery);
        }
      } else {
        setProbeError(res?.error || "空间探针渲染失败");
      }
    } finally {
      setProbeBusy(null);
    }
  };

  const handleSelectTargetPath = async (targetPath: string) => {
    setActiveTargetPath(targetPath);
    if (!targetPath || targetPath === "scene.pipe") {
      setDecoupledTargetOverride(null);
      setTab("canvas");
      return;
    }
    const res = await apiPost("/api/workspace/eval-target", {
      space_id: space.space_id,
      target_path: targetPath,
      render_preview: true,
    });
    if (res?.ok) {
      setDecoupledTargetOverride({
        target_path: targetPath,
        glb_url: res.glb_url || null,
        preview_url: res.preview_url || null,
        parts: res.parts || [],
        watertight_ok: Boolean(res.watertight_ok),
        script: res.script || "",
      });
      setTab("canvas");
    }
  };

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
            className={`segmented-tab ${tab === "files" ? "active" : ""}`}
            onClick={() => setTab("files")}
            title="浏览项目工作区文件、运行内嵌 TypeScript/math3d 脚本与原生 3D/数据分析"
          >
            <FolderTree size={13} />
            <span>项目文件</span>
          </button>
          {space.cartridge_id === "3d-studio" && (
            <button
              className={`segmented-tab ${tab === "print3d" ? "active" : ""}`}
              onClick={() => setTab("print3d")}
              title="多零件拆解、拓竹 P2S 256³mm 自动摆盘、填充/树状支撑切片与局域网直连打印"
            >
              <Printer size={13} />
              <span>3D打印·P2S</span>
            </button>
          )}
          <button
            className={`segmented-tab ${tab === "inspect" ? "active" : ""}`}
            onClick={() => setTab("inspect")}
            title="高清 Bob-GPU 多维空间探针：360° 六视图、车厢/腔体内窥镜、三维剥壳剖切、微距特写与遮挡诊断"
          >
            <ScanEye size={13} />
            <span>空间探针·多维视察</span>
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
        <div style={{ flex: 1, minHeight: 0, display: "flex", flexDirection: "column" }}>
          {decoupledTargetOverride && (
            <div
              style={{
                padding: "5px 12px",
                background: "var(--bg-sidebar)",
                borderBottom: "1px solid var(--border-subtle)",
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                fontSize: 11.5,
              }}
            >
              <span>
                当前解耦渲染单件目标: <code className="mono">{decoupledTargetOverride.target_path}</code>
              </span>
              <button
                className="ghost-pill"
                style={{ height: 22, fontSize: 11, padding: "0 8px" }}
                onClick={() => handleSelectTargetPath("scene.pipe")}
              >
                <RotateCcw size={11} />
                <span>返回总装主场景</span>
              </button>
            </div>
          )}
          <div style={{ flex: 1, minHeight: 0 }}>
            {space.cartridge_id === "pcb-eda" || space.cartridge_id === "vibe-blood" ? (
              <PcbAndBloodCanvas space={space} onRefreshSpace={onRefreshSpace} />
            ) : (
              <ThreeViewport
                theme={theme}
                glbUrl={decoupledTargetOverride ? decoupledTargetOverride.glb_url : space.glb_url}
                previewImageUrl={
                  decoupledTargetOverride ? decoupledTargetOverride.preview_url : space.preview_url
                }
                contactSheetUrl={decoupledTargetOverride ? null : space.contact_sheet_url}
                filmstripUrl={decoupledTargetOverride ? null : space.filmstrip_url}
                choreography={space.choreography}
                scriptDraft={decoupledTargetOverride ? decoupledTargetOverride.script : scriptDraft}
                animMp4Url={decoupledTargetOverride ? null : space.anim_mp4_url}
                animGifUrl={decoupledTargetOverride ? null : space.anim_gif_url}
                parts={decoupledTargetOverride ? decoupledTargetOverride.parts : space.parts || []}
                assemblyManifest={space.assembly_manifest}
                printLayout={livePrintLayout || space.last_print_layout}
                activeTargetPath={activeTargetPath}
                onSelectTargetPath={handleSelectTargetPath}
                forcedBedPlateIndex={forcedBedPlate}
                onConsumeForcedBedPlate={() => setForcedBedPlate(null)}
                isWatertightOk={
                  decoupledTargetOverride
                    ? decoupledTargetOverride.watertight_ok
                    : space.watertight_ok
                }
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
          <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", flexWrap: "wrap", gap: 8 }}>
            <div>
              <div style={{ fontWeight: 600, fontSize: "var(--fs-md)" }}>
                三维多维空间探针 · 内窥镜 · 立体剖切与流形审计
              </div>
              <div
                className="tabular"
                style={{ fontSize: "var(--fs-xs)", color: "var(--text-muted)" }}
              >
                势函数 Φ = {space.potential_score.toFixed(2)} ·{" "}
                {space.watertight_ok ? "水密闭合验证通过 (WT=ok)" : "存在非闭合边或违例"}
              </div>
            </div>
            <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
              {space.cartridge_id === "3d-studio" && (
                <button
                  className="ghost-pill"
                  disabled={busyMedia || Boolean(probeBusy)}
                  onClick={onRequestContactSheet}
                >
                  渲染高清四视图
                </button>
              )}
              <button
                className="primary-btn"
                style={{ height: 29 }}
                disabled={busyMedia || Boolean(probeBusy)}
                onClick={onRunManualVerifier}
              >
                <ShieldCheck size={13} />
                <span>运行零信任终审</span>
              </button>
            </div>
          </div>

          {space.cartridge_id === "3d-studio" && (
            <div
              style={{
                padding: 13,
                borderRadius: 12,
                background: "var(--bg-elevated)",
                border: "1px solid var(--border-subtle)",
                display: "flex",
                flexDirection: "column",
                gap: 10,
                flexShrink: 0,
              }}
            >
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, flexWrap: "wrap" }}>
                <div style={{ display: "flex", alignItems: "center", gap: 6, fontSize: 12.5, fontWeight: 600 }}>
                  <Sparkles size={14} style={{ color: "var(--accent-emerald)" }} />
                  <span>Bob-GPU 非破坏性虚拟镜头与内外剖切探针 (不修改 scene.pipe)</span>
                </div>
                <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  <select
                    className="form-select"
                    style={{ height: 26, fontSize: 11.5, padding: "0 8px", width: 155 }}
                    value={probeTier}
                    onChange={(e) => setProbeTier(e.target.value as "hd" | "2k" | "4k")}
                  >
                    <option value="hd">HD 高清 (1280p · 32spp)</option>
                    <option value="2k">2K 超清 (1080p · 56spp)</option>
                    <option value="4k">4K 母版 (1440p · 88spp)</option>
                  </select>
                  <select
                    className="form-select"
                    style={{ height: 26, fontSize: 11.5, padding: "0 8px", maxWidth: 175 }}
                    value={probeTargetPart}
                    onChange={(e) => setProbeTargetPart(e.target.value)}
                  >
                    <option value="">自动锁定核心主体/腔体</option>
                    {(space.parts || []).map((p) => (
                      <option key={p.name} value={p.name}>
                        聚焦: {p.name}
                      </option>
                    ))}
                  </select>
                </div>
              </div>

              <div style={{ display: "flex", flexWrap: "wrap", gap: 6 }}>
                <button
                  className="ghost-pill"
                  disabled={Boolean(probeBusy)}
                  onClick={() => void handleRunSpatialDiagnose()}
                >
                  <ScanEye size={12.5} />
                  <span>{probeBusy === "diagnose" ? "扫描遮挡中…" : "扫描内部隐藏构件"}</span>
                </button>
                <button
                  className="ghost-pill"
                  disabled={Boolean(probeBusy)}
                  onClick={() => void handleRunSpatialProbe("orbit_6view")}
                >
                  <LayoutGrid size={12.5} />
                  <span>{probeBusy === "orbit_6view" ? "渲染六视图中…" : "360° 六视图 (含底盘)"}</span>
                </button>
                <button
                  className="ghost-pill"
                  disabled={Boolean(probeBusy)}
                  onClick={() =>
                    void handleRunSpatialProbe("interior_endoscope", { panorama_4way: true })
                  }
                >
                  <Box size={12.5} />
                  <span>
                    {probeBusy === "interior_endoscope" ? "内窥渲染中…" : "车厢/腔体四向内窥镜"}
                  </span>
                </button>
                <button
                  className="ghost-pill"
                  disabled={Boolean(probeBusy)}
                  onClick={() =>
                    void handleRunSpatialProbe("section_cutaway", {
                      cut_axis: "diagonal",
                      cut_shells_only: true,
                    })
                  }
                >
                  <Scissors size={12.5} />
                  <span>
                    {probeBusy === "section_cutaway" ? "剖切渲染中…" : "三维剥壳斜剖图 (保留内部件)"}
                  </span>
                </button>
                <button
                  className="ghost-pill"
                  disabled={Boolean(probeBusy)}
                  onClick={() =>
                    void handleRunSpatialProbe("section_cutaway", {
                      cut_axis: "x",
                      cut_shells_only: false,
                      label: "工程全实体横断面剖视",
                    })
                  }
                >
                  <Scissors size={12.5} />
                  <span>工程全实体横断面</span>
                </button>
                <button
                  className="ghost-pill"
                  disabled={Boolean(probeBusy)}
                  onClick={() => void handleRunSpatialProbe("zoom_macro")}
                >
                  <span>{probeBusy === "zoom_macro" ? "微距渲染中…" : "局部微距放大特写"}</span>
                </button>
                <button
                  className="ghost-pill"
                  disabled={Boolean(probeBusy)}
                  onClick={() => void handleRunSpatialProbe("hd_hero")}
                >
                  <span>{probeBusy === "hd_hero" ? "高清渲染中…" : "主视角高清精渲"}</span>
                </button>
              </div>

              {probeError && (
                <div style={{ fontSize: 11.5, color: "var(--accent-danger)" }}>{probeError}</div>
              )}

              {spatialDiagnosis && (
                <div
                  style={{
                    padding: "9px 11px",
                    borderRadius: 9,
                    background: "var(--bg-code)",
                    border: "1px solid var(--border-subtle)",
                    fontSize: 11.5,
                    display: "flex",
                    flexDirection: "column",
                    gap: 5,
                  }}
                >
                  <div>
                    <strong>全向遮挡诊断：</strong>共 {spatialDiagnosis.total_parts} 个零件 ·{" "}
                    <span style={{ color: "var(--accent-amber)", fontWeight: 600 }}>
                      外部完全不可见的内部隐藏构件 {spatialDiagnosis.interior_occluded_count} 个
                    </span>
                    {spatialDiagnosis.excluded_backdrop_parts?.length > 0 && (
                      <span style={{ color: "var(--text-muted)" }}>
                        {" "}· 已自动排除远景背景 ({spatialDiagnosis.excluded_backdrop_parts.join(", ")})
                      </span>
                    )}
                  </div>
                  {spatialDiagnosis.interior_occluded_parts?.length > 0 && (
                    <div style={{ color: "var(--text-secondary)", lineHeight: 1.5 }}>
                      内部构件示例:{" "}
                      {spatialDiagnosis.interior_occluded_parts.slice(0, 14).map((pn: string) => (
                        <button
                          key={pn}
                          className="ghost-pill mono"
                          style={{
                            height: 20,
                            fontSize: 10.5,
                            padding: "0 6px",
                            marginRight: 4,
                            marginBottom: 3,
                          }}
                          title="点击对此内部构件执行微距/内窥探针"
                          onClick={() => {
                            setProbeTargetPart(pn);
                            void handleRunSpatialProbe("zoom_macro", {
                              target_parts: [pn],
                              hide_parts: spatialDiagnosis.detected_enclosing_shells || [],
                              label: `剥壳内部微距特写 (${pn})`,
                            });
                          }}
                        >
                          {pn}
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              )}

              {probeGallery.length > 0 && (
                <div style={{ display: "flex", flexDirection: "column", gap: 10, marginTop: 4 }}>
                  <div style={{ fontSize: 11.5, color: "var(--text-muted)", fontWeight: 600 }}>
                    空间探针高清图集 ({probeGallery.length}) · 点击图片可在新标签页查看原尺寸无损大图
                  </div>
                  <div
                    style={{
                      display: "grid",
                      gridTemplateColumns: probeGallery.length === 1 ? "1fr" : "repeat(auto-fit, minmax(240px, 1fr))",
                      gap: 10,
                    }}
                  >
                    {probeGallery.slice(0, 8).map((pg) => {
                      const imgUrl = resolveArtifactUrl(pg.image_url);
                      return (
                        <div
                          key={pg.probe_id}
                          style={{
                            borderRadius: 10,
                            overflow: "hidden",
                            border: "1px solid var(--border-subtle)",
                            background: "var(--bg-code)",
                          }}
                        >
                          {imgUrl && (
                            <a href={imgUrl} target="_blank" rel="noreferrer">
                              <img
                                src={imgUrl}
                                alt={pg.label}
                                style={{
                                  width: "100%",
                                  display: "block",
                                  maxHeight: 280,
                                  objectFit: "contain",
                                  background: "#0a0b0e",
                                }}
                              />
                            </a>
                          )}
                          <div
                            style={{
                              padding: "6px 9px",
                              fontSize: 11,
                              display: "flex",
                              justifyContent: "space-between",
                              alignItems: "center",
                              gap: 6,
                            }}
                          >
                            <span style={{ fontWeight: 600, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                              {pg.label}
                            </span>
                            <span className="mono tabular" style={{ color: "var(--text-muted)", flexShrink: 0 }}>
                              {pg.width}×{pg.height} · {pg.spp}spp · {(pg.elapsed_ms / 1000).toFixed(1)}s
                            </span>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>
              )}
            </div>
          )}

          {contactUrl && (
            <div
              style={{
                borderRadius: 12,
                overflow: "hidden",
                border: "1px solid var(--border-subtle)",
                background: "var(--bg-elevated)",
                flexShrink: 0,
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
                flexShrink: 0,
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

      {/* TAB 3: Zero-Shell Project Workspace File Explorer, Native Analyzer & Embedded TS/math3d Runner */}
      {tab === "files" && (
        <WorkspaceFilesPane
          space={space}
          onSpaceUpdated={(nextSpace) => onRefreshSpace(nextSpace)}
        />
      )}

      {/* TAB 4: Bambu Lab P2S 3D Printing Workbench (Part Decomposition, 256³mm Multi-Plate .3mf, Slicer CLI & Direct LAN Control) */}
      {tab === "print3d" && (
        <Print3dStudioPane
          space={space}
          onRefreshSpace={(nextSpace) => onRefreshSpace(nextSpace)}
          onPreviewTargetOnCanvas={(targetPath) => {
            void handleSelectTargetPath(targetPath);
          }}
          onOpenBedViewOnCanvas={(layout, plateIdx) => {
            setLivePrintLayout(layout);
            setDecoupledTargetOverride(null);
            setActiveTargetPath("scene.pipe");
            setForcedBedPlate(plateIdx || 1);
            setTab("canvas");
          }}
        />
      )}
    </section>
  );
};
