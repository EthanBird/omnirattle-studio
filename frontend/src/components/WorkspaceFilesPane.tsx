import React, { useCallback, useEffect, useState } from "react";
import {
  Check,
  FileCode2,
  FileJson,
  FileSpreadsheet,
  FileText,
  FolderTree,
  Loader2,
  Play,
  Plus,
  RefreshCw,
  Save,
  ScanSearch,
  Trash2,
  Box,
} from "lucide-react";
import { apiGet, apiPost } from "../api/client";
import { SpaceView } from "../types";

export interface WorkspaceFileEntry {
  path: string;
  mount: string;
  read_only: boolean;
  kind: string;
  size_bytes: number;
  line_count?: number;
  blake3_short: string;
  modified_unix_ms: number;
}

interface WorkspaceFilesPaneProps {
  space: SpaceView;
  onSpaceUpdated: (nextSpace?: SpaceView) => void;
}

const TS_STARTER_TEMPLATE = `// OmniRattle 内嵌 TypeScript + Rust math3d 科学计算沙箱 (零外部依赖 / 零终端)
interface ArmTarget {
  name: string;
  pos: [number, number, number];
}

const target: ArmTarget = { name: "PCB_Pad_J1", pos: [0.14, 0.04, 0.09] };

// 调用底层原生 Rust 3D CCD 逆运动学求解器
const ik = math3d.solveIkCCD({
  base: [0, 0, 0.03],
  target: target.pos,
  tolerance_m: 0.0002,
  joints: [
    { axis: [0, 0, 1], link_offset: [0, 0, 0.055], min_deg: -170, max_deg: 170 },
    { axis: [0, 1, 0], link_offset: [0.095, 0, 0], min_deg: -95, max_deg: 95 },
    { axis: [0, 1, 0], link_offset: [0.085, 0, 0], min_deg: -135, max_deg: 135 },
  ],
});

console.log("IK 收敛:", ik.converged, "末端误差(mm):", ik.error_mm.toFixed(3));
fs.writeJson("data/ik_solution.json", ik);
return ik;
`;

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

export const WorkspaceFilesPane: React.FC<WorkspaceFilesPaneProps> = ({
  space,
  onSpaceUpdated,
}) => {
  const [files, setFiles] = useState<WorkspaceFileEntry[]>([]);
  const [usedBytes, setUsedBytes] = useState(0);
  const [quotaBytes, setQuotaBytes] = useState(64 * 1024 * 1024);
  const [selectedPath, setSelectedPath] = useState<string>("scene.pipe");
  const [fileContent, setFileContent] = useState<string>("");
  const [origContent, setOrigContent] = useState<string>("");
  const [isBinaryView, setIsBinaryView] = useState(false);
  const [readOnly, setReadOnly] = useState(false);
  const [loadingList, setLoadingList] = useState(false);
  const [loadingFile, setLoadingFile] = useState(false);
  const [saving, setSaving] = useState(false);
  const [running, setRunning] = useState(false);
  const [analyzing, setAnalyzing] = useState(false);

  const [showNewFileBar, setShowNewFileBar] = useState(false);
  const [newFilePath, setNewFilePath] = useState("scripts/calc_kinematics.ts");

  const [outputPanel, setOutputPanel] = useState<{
    mode: "run" | "analyze";
    title: string;
    ok: boolean;
    payload: any;
  } | null>(null);

  const fetchList = useCallback(
    async (preferPath?: string) => {
      setLoadingList(true);
      try {
        const res = await apiGet(`/api/workspace/files?space_id=${space.space_id}`);
        if (res?.ok && Array.isArray(res.files)) {
          setFiles(res.files);
          setUsedBytes(res.workspace_used_bytes || 0);
          setQuotaBytes(res.quota_max_bytes || 64 * 1024 * 1024);
          const target =
            preferPath ||
            (res.files.some((f: WorkspaceFileEntry) => f.path === selectedPath)
              ? selectedPath
              : res.files[0]?.path || "scene.pipe");
          if (target) {
            void openFile(target, res.files);
          }
        }
      } finally {
        setLoadingList(false);
      }
    },
    [space.space_id, selectedPath]
  );

  const openFile = async (path: string, knownList?: WorkspaceFileEntry[]) => {
    setSelectedPath(path);
    const list = knownList || files;
    const meta = list.find((f) => f.path === path);
    const binaryKinds = ["gltf_3d", "stl_mesh", "image", "video"];
    if (meta && binaryKinds.includes(meta.kind)) {
      setIsBinaryView(true);
      setReadOnly(true);
      setFileContent("");
      setOrigContent("");
      await handleAnalyze(path);
      return;
    }

    setLoadingFile(true);
    setIsBinaryView(false);
    try {
      const res = await apiGet(
        `/api/workspace/file?space_id=${space.space_id}&path=${encodeURIComponent(path)}`
      );
      if (res?.ok) {
        setFileContent(res.content || "");
        setOrigContent(res.content || "");
        setReadOnly(Boolean(res.read_only));
      } else {
        setIsBinaryView(true);
        await handleAnalyze(path);
      }
    } finally {
      setLoadingFile(false);
    }
  };

  useEffect(() => {
    void fetchList();
  }, [space.space_id, space.epochs.topo_epoch]);

  const handleSave = async (syncCanvas: boolean) => {
    if (!selectedPath || readOnly) return;
    setSaving(true);
    try {
      const res = await apiPost("/api/workspace/file/write", {
        space_id: space.space_id,
        path: selectedPath,
        content: fileContent,
        sync_canvas: syncCanvas,
      });
      if (res?.ok) {
        setOrigContent(fileContent);
        if (res.space && res.space.space_id) {
          onSpaceUpdated(res.space);
        }
        await fetchList(selectedPath);
      }
    } finally {
      setSaving(false);
    }
  };

  const handleCreateNewFile = async () => {
    const clean = newFilePath.trim();
    if (!clean) return;
    const starter =
      clean.endsWith(".ts") || clean.endsWith(".js")
        ? TS_STARTER_TEMPLATE
        : clean.endsWith(".json")
        ? "{\n  \"notes\": \"OmniRattle module parameters\"\n}\n"
        : "# Modular Bob-Pipe Subsystem\n";
    setSaving(true);
    try {
      const res = await apiPost("/api/workspace/file/write", {
        space_id: space.space_id,
        path: clean,
        content: starter,
        sync_canvas: false,
      });
      if (res?.ok) {
        setShowNewFileBar(false);
        await fetchList(clean);
      }
    } finally {
      setSaving(false);
    }
  };

  const handleDelete = async () => {
    if (!selectedPath || readOnly) return;
    if (["scene.pipe", "board.pcb", "app.blood"].includes(selectedPath)) return;
    await apiPost("/api/workspace/file/delete", {
      space_id: space.space_id,
      path: selectedPath,
    });
    await fetchList("scene.pipe");
  };

  const handleRunTsCode = async () => {
    setRunning(true);
    try {
      if (!readOnly && fileContent !== origContent) {
        await apiPost("/api/workspace/file/write", {
          space_id: space.space_id,
          path: selectedPath,
          content: fileContent,
          sync_canvas: false,
        });
        setOrigContent(fileContent);
      }
      const res = await apiPost("/api/workspace/run-code", {
        space_id: space.space_id,
        code: fileContent,
        entry_file: selectedPath,
      });
      const rep = res?.report || res;
      setOutputPanel({
        mode: "run",
        title: `TS/JS + math3d 执行结果 (${rep?.elapsed_ms ?? 0}ms)`,
        ok: Boolean(rep?.ok),
        payload: rep,
      });
      if (res?.space && res.space.space_id) {
        onSpaceUpdated(res.space);
      }
      if (Array.isArray(rep?.files_written) && rep.files_written.length > 0) {
        const refreshed = await apiGet(`/api/workspace/files?space_id=${space.space_id}`);
        if (refreshed?.ok && Array.isArray(refreshed.files)) {
          setFiles(refreshed.files);
          setUsedBytes(refreshed.workspace_used_bytes || 0);
        }
      }
    } finally {
      setRunning(false);
    }
  };

  const handleAnalyze = async (targetPath?: string) => {
    const p = targetPath || selectedPath;
    if (!p) return;
    setAnalyzing(true);
    try {
      const res = await apiPost("/api/workspace/file/analyze", {
        space_id: space.space_id,
        path: p,
      });
      setOutputPanel({
        mode: "analyze",
        title: `原生结构分析 · ${p}`,
        ok: Boolean(res?.ok),
        payload: res?.analysis || res,
      });
    } finally {
      setAnalyzing(false);
    }
  };

  const iconForKind = (kind: string) => {
    switch (kind) {
      case "typescript":
      case "javascript":
        return <FileCode2 size={12.5} style={{ color: "var(--accent-blue)", flexShrink: 0 }} />;
      case "json":
        return <FileJson size={12.5} style={{ color: "var(--accent-amber)", flexShrink: 0 }} />;
      case "tabular":
        return (
          <FileSpreadsheet size={12.5} style={{ color: "var(--accent-emerald)", flexShrink: 0 }} />
        );
      case "gltf_3d":
      case "stl_mesh":
      case "obj_mesh":
      case "bob_pipe":
        return <Box size={12.5} style={{ opacity: 0.85, flexShrink: 0 }} />;
      default:
        return <FileText size={12.5} style={{ opacity: 0.72, flexShrink: 0 }} />;
    }
  };

  const wsFiles = files.filter((f) => f.mount === "workspace");
  const mountFiles = files.filter((f) => f.mount !== "workspace");
  const isRunnableTsJs =
    selectedPath.endsWith(".ts") ||
    selectedPath.endsWith(".js") ||
    selectedPath.endsWith(".mts") ||
    selectedPath.endsWith(".mjs");
  const isCanvasScript =
    selectedPath.endsWith(".pipe") ||
    selectedPath.endsWith(".pcb") ||
    selectedPath.endsWith(".blood");
  const dirty = !readOnly && !isBinaryView && fileContent !== origContent;

  return (
    <div style={{ flex: 1, display: "flex", flexDirection: "column", minHeight: 0 }}>
      {/* Sandbox Header Bar */}
      <div
        style={{
          padding: "7px 12px",
          borderBottom: "1px solid var(--border-subtle)",
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          gap: 8,
          fontSize: "var(--fs-2xs)",
          color: "var(--text-muted)",
        }}
      >
        <div style={{ display: "flex", alignItems: "center", gap: 7 }}>
          <FolderTree size={13} />
          <span className="tabular">
            space_{space.space_id} · {wsFiles.length} 文件 · {formatBytes(usedBytes)} /{" "}
            {formatBytes(quotaBytes)}
          </span>
        </div>
        <div style={{ display: "flex", alignItems: "center", gap: 5 }}>
          <button
            className="ghost-pill"
            style={{ height: 24, fontSize: "var(--fs-2xs)" }}
            onClick={() => setShowNewFileBar((v) => !v)}
          >
            <Plus size={11.5} />
            <span>新建文件</span>
          </button>
          <button
            className="icon-btn"
            style={{ height: 24, width: 24 }}
            title="刷新工作区文件列表"
            onClick={() => void fetchList(selectedPath)}
          >
            <RefreshCw size={12} className={loadingList ? "spin-icon" : ""} />
          </button>
        </div>
      </div>

      {showNewFileBar && (
        <div
          style={{
            padding: "7px 12px",
            borderBottom: "1px solid var(--border-subtle)",
            background: "var(--bg-elevated)",
            display: "flex",
            alignItems: "center",
            gap: 6,
            flexWrap: "wrap",
          }}
        >
          <input
            className="form-input mono"
            style={{ flex: 1, minWidth: 170, height: 27, fontSize: "var(--fs-xs)" }}
            placeholder="如 scripts/solve_ik.ts 或 parts/arm_base.pipe"
            value={newFilePath}
            onChange={(e) => setNewFilePath(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void handleCreateNewFile();
            }}
          />
          <button
            className="ghost-pill"
            style={{ height: 25, fontSize: "10.5px" }}
            onClick={() => setNewFilePath("scripts/calc_kinematics.ts")}
          >
            TS 计算模板
          </button>
          <button
            className="ghost-pill"
            style={{ height: 25, fontSize: "10.5px" }}
            onClick={() => setNewFilePath("parts/subsystem.pipe")}
          >
            .pipe 模块
          </button>
          <button
            className="primary-btn"
            style={{ height: 26, padding: "0 10px" }}
            disabled={saving}
            onClick={() => void handleCreateNewFile()}
          >
            <Check size={12} />
            <span>创建</span>
          </button>
        </div>
      )}

      {/* Split Explorer + Editor/Analyzer */}
      <div style={{ flex: 1, display: "flex", minHeight: 0 }}>
        {/* Left File Tree */}
        <aside
          style={{
            width: 192,
            borderRight: "1px solid var(--border-subtle)",
            overflowY: "auto",
            padding: "7px 6px",
            flexShrink: 0,
            display: "flex",
            flexDirection: "column",
            gap: 2,
          }}
        >
          <div
            style={{
              fontSize: "10.5px",
              fontWeight: 600,
              color: "var(--text-muted)",
              padding: "3px 6px",
            }}
          >
            项目源码与脚本 ({wsFiles.length})
          </div>
          {wsFiles.map((f) => (
            <button
              key={f.path}
              className={`nav-item ${selectedPath === f.path ? "active" : ""}`}
              style={{
                width: "100%",
                border: "none",
                background: selectedPath === f.path ? "var(--bg-hover)" : "transparent",
                padding: "5px 7px",
                textAlign: "left",
                fontFamily: "inherit",
              }}
              onClick={() => void openFile(f.path)}
              title={`${f.path} (${formatBytes(f.size_bytes)})`}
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
                {iconForKind(f.kind)}
                <span
                  className="mono"
                  style={{
                    fontSize: "11.5px",
                    overflow: "hidden",
                    textOverflow: "ellipsis",
                    whiteSpace: "nowrap",
                  }}
                >
                  {f.path}
                </span>
              </div>
            </button>
          ))}

          {mountFiles.length > 0 && (
            <>
              <div
                style={{
                  fontSize: "10.5px",
                  fontWeight: 600,
                  color: "var(--text-muted)",
                  padding: "8px 6px 3px",
                }}
              >
                构建产物与附件 ({mountFiles.length})
              </div>
              {mountFiles.map((f) => (
                <button
                  key={f.path}
                  className={`nav-item ${selectedPath === f.path ? "active" : ""}`}
                  style={{
                    width: "100%",
                    border: "none",
                    background: selectedPath === f.path ? "var(--bg-hover)" : "transparent",
                    padding: "5px 7px",
                    textAlign: "left",
                    fontFamily: "inherit",
                  }}
                  onClick={() => void openFile(f.path)}
                  title={`${f.path} (${formatBytes(f.size_bytes)}, 只读)`}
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
                    {iconForKind(f.kind)}
                    <span
                      className="mono"
                      style={{
                        fontSize: "11px",
                        color: "var(--text-secondary)",
                        overflow: "hidden",
                        textOverflow: "ellipsis",
                        whiteSpace: "nowrap",
                      }}
                    >
                      {f.path.replace("@artifacts/", "📦 ")}
                    </span>
                  </div>
                </button>
              ))}
            </>
          )}
        </aside>

        {/* Right Code Editor + Execution / Native Analysis Console */}
        <div style={{ flex: 1, display: "flex", flexDirection: "column", minWidth: 0, minHeight: 0 }}>
          {/* File Action Bar */}
          <div
            style={{
              padding: "6px 10px",
              borderBottom: "1px solid var(--border-subtle)",
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              gap: 8,
              flexWrap: "wrap",
            }}
          >
            <div style={{ display: "flex", alignItems: "center", gap: 6, minWidth: 0 }}>
              <span
                className="mono"
                style={{
                  fontSize: "var(--fs-xs)",
                  fontWeight: 600,
                  overflow: "hidden",
                  textOverflow: "ellipsis",
                  whiteSpace: "nowrap",
                }}
              >
                {selectedPath}
              </span>
              {readOnly && (
                <span className="domain-tag" style={{ fontSize: "10px" }}>
                  只读
                </span>
              )}
              {dirty && (
                <span
                  style={{
                    fontSize: "10.5px",
                    color: "var(--accent-amber)",
                  }}
                >
                  ● 未保存
                </span>
              )}
            </div>

            <div style={{ display: "flex", alignItems: "center", gap: 5 }}>
              <button
                className="ghost-pill"
                style={{ height: 25, fontSize: "11px" }}
                disabled={analyzing}
                title="使用底层原生 Rust 解析几何包围盒、水密性、体积或数据列分布"
                onClick={() => void handleAnalyze()}
              >
                {analyzing ? (
                  <Loader2 size={11.5} className="spin-icon" />
                ) : (
                  <ScanSearch size={11.5} />
                )}
                <span>原生分析</span>
              </button>

              {isRunnableTsJs && (
                <button
                  className="primary-btn"
                  style={{ height: 25, padding: "0 9px", fontSize: "11px" }}
                  disabled={running}
                  title="在纯 Rust 进程内沙箱运行 TypeScript / ES2024 + math3d"
                  onClick={() => void handleRunTsCode()}
                >
                  {running ? (
                    <Loader2 size={11.5} className="spin-icon" />
                  ) : (
                    <Play size={11.5} />
                  )}
                  <span>运行 TS/JS</span>
                </button>
              )}

              {!readOnly && !isBinaryView && (
                <>
                  <button
                    className={isCanvasScript ? "primary-btn" : "ghost-pill"}
                    style={{ height: 25, padding: "0 9px", fontSize: "11px" }}
                    disabled={saving}
                    onClick={() => void handleSave(isCanvasScript)}
                  >
                    <Save size={11.5} />
                    <span>{isCanvasScript ? "保存并更新画布" : "保存"}</span>
                  </button>
                  {!["scene.pipe", "board.pcb", "app.blood"].includes(selectedPath) && (
                    <button
                      className="icon-btn"
                      style={{ height: 25, width: 25 }}
                      title="删除此文件"
                      onClick={() => void handleDelete()}
                    >
                      <Trash2 size={12} />
                    </button>
                  )}
                </>
              )}
            </div>
          </div>

          {/* Editor / Binary Summary Area */}
          <div style={{ flex: 1, display: "flex", flexDirection: "column", minHeight: 0 }}>
            {loadingFile ? (
              <div
                style={{
                  flex: 1,
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "center",
                  color: "var(--text-muted)",
                  fontSize: "var(--fs-xs)",
                  gap: 8,
                }}
              >
                <Loader2 size={14} className="spin-icon" />
                <span>加载文件中…</span>
              </div>
            ) : isBinaryView ? (
              <div
                style={{
                  flex: 1,
                  padding: 14,
                  overflowY: "auto",
                  fontSize: "var(--fs-xs)",
                  color: "var(--text-secondary)",
                }}
              >
                <div style={{ marginBottom: 8 }}>
                  二进制三维模型或媒体资产（无需读取原始字节，已在下方生成原生 Rust 几何/结构分析报告）：
                </div>
                {outputPanel && (
                  <pre
                    className="mono"
                    style={{
                      margin: 0,
                      padding: 11,
                      borderRadius: 9,
                      background: "var(--bg-code)",
                      border: "1px solid var(--border-subtle)",
                      fontSize: "11.5px",
                      whiteSpace: "pre-wrap",
                    }}
                  >
                    {JSON.stringify(outputPanel.payload, null, 2)}
                  </pre>
                )}
              </div>
            ) : (
              <textarea
                className="mono"
                spellCheck={false}
                readOnly={readOnly}
                value={fileContent}
                onChange={(e) => setFileContent(e.target.value)}
                style={{
                  flex: 1,
                  width: "100%",
                  border: "none",
                  outline: "none",
                  resize: "none",
                  padding: "10px 12px",
                  background: "var(--bg-code)",
                  color: "var(--text-primary)",
                  fontSize: "12px",
                  lineHeight: 1.6,
                }}
              />
            )}

            {/* Collapsible Execution & Native Analysis Drawer */}
            {outputPanel && !isBinaryView && (
              <div
                style={{
                  height: "36%",
                  minHeight: 120,
                  borderTop: "1px solid var(--border-strong)",
                  background: "var(--bg-elevated)",
                  display: "flex",
                  flexDirection: "column",
                }}
              >
                <div
                  style={{
                    padding: "5px 10px",
                    borderBottom: "1px solid var(--border-subtle)",
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    fontSize: "11px",
                  }}
                >
                  <span
                    style={{
                      fontWeight: 600,
                      color: outputPanel.ok
                        ? "var(--accent-emerald)"
                        : "var(--accent-danger)",
                    }}
                  >
                    {outputPanel.ok ? "✓ " : "✕ "}
                    {outputPanel.title}
                  </span>
                  <button
                    className="ghost-pill"
                    style={{ height: 20, padding: "0 7px", fontSize: "10px" }}
                    onClick={() => setOutputPanel(null)}
                  >
                    收起
                  </button>
                </div>
                <pre
                  className="mono"
                  style={{
                    flex: 1,
                    margin: 0,
                    padding: "8px 11px",
                    overflowY: "auto",
                    fontSize: "11px",
                    lineHeight: 1.5,
                    whiteSpace: "pre-wrap",
                  }}
                >
                  {outputPanel.mode === "run" ? (
                    <>
                      {Array.isArray(outputPanel.payload?.logs) &&
                        outputPanel.payload.logs.length > 0 &&
                        `[console]\n${outputPanel.payload.logs.join("\n")}\n\n`}
                      {outputPanel.payload?.error
                        ? `[error]\n${outputPanel.payload.error}`
                        : `[return_value]\n${JSON.stringify(
                            outputPanel.payload?.return_value ?? null,
                            null,
                            2
                          )}`}
                    </>
                  ) : (
                    JSON.stringify(outputPanel.payload, null, 2)
                  )}
                </pre>
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};
