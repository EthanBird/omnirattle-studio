import React, { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  Box,
  CheckCircle2,
  Cpu,
  Download,
  Eye,
  Flame,
  Layers,
  Lightbulb,
  Loader2,
  Pause,
  Play,
  Plus,
  Printer,
  Radar,
  RefreshCw,
  Scissors,
  Send,
  Sliders,
  Trash2,
  Wrench,
} from "lucide-react";
import { apiGet, apiPost, resolveArtifactUrl } from "../api/client";
import {
  AssemblyManifest,
  AssemblyPartEntry,
  BambuPrinterLiveTelemetry,
  ManufacturingPartRole,
  PrintLayoutAndDfmReport,
  PrinterConnectionSummary,
  SlicingProcessConfig,
  SpaceView,
} from "../types";

interface Print3dStudioPaneProps {
  space: SpaceView;
  onRefreshSpace: (nextSpace?: SpaceView) => void;
  onPreviewTargetOnCanvas: (targetPath: string) => void;
  onOpenBedViewOnCanvas: (layout: PrintLayoutAndDfmReport, plateIndex?: number) => void;
}

const DEFAULT_SLICE_CONFIG: SlicingProcessConfig = {
  printer_model: "P2S",
  bed_x_mm: 256,
  bed_y_mm: 256,
  bed_z_mm: 256,
  nozzle_mm: 0.4,
  layer_height_mm: 0.2,
  wall_loops: 3,
  infill_density_pct: 25,
  infill_pattern: "gyroid",
  enable_support: true,
  support_type: "tree",
  support_style: "organic",
  support_threshold_deg: 30,
  support_on_build_plate_only: false,
  brim_type: "auto_brim",
  part_spacing_mm: 6.0,
  group_plates_by_filament: true,
  auto_orient: true,
  selected_parts: [],
};

export const Print3dStudioPane: React.FC<Print3dStudioPaneProps> = ({
  space,
  onRefreshSpace,
  onPreviewTargetOnCanvas,
  onOpenBedViewOnCanvas,
}) => {
  const [subTab, setSubTab] = useState<"bom" | "slice" | "printer">("slice");
  const [manifest, setManifest] = useState<AssemblyManifest | null>(
    space.assembly_manifest || null
  );
  const [layoutReport, setLayoutReport] = useState<PrintLayoutAndDfmReport | null>(
    space.last_print_layout || null
  );
  const [cfg, setCfg] = useState<SlicingProcessConfig>(
    space.last_print_layout?.process || DEFAULT_SLICE_CONFIG
  );

  const [decomposing, setDecomposing] = useState(false);
  const [layingOut, setLayingOut] = useState(false);
  const [slicing, setSlicing] = useState(false);
  const [sliceOutcome, setSliceOutcome] = useState<any | null>(null);
  const [customSlicerPath, setCustomSlicerPath] = useState("");
  const [detectedSlicers, setDetectedSlicers] = useState<any[]>([]);

  // Bambu Lab P2S Printer Connection State
  const [printers, setPrinters] = useState<PrinterConnectionSummary[]>([]);
  const [selectedPrinterId, setSelectedPrinterId] = useState<string>("");
  const [discoveredLan, setDiscoveredLan] = useState<any[]>([]);
  const [scanningLan, setScanningLan] = useState(false);
  const [showAddPrinter, setShowAddPrinter] = useState(false);
  const [printerForm, setPrinterForm] = useState({
    name: "我的拓竹 Bambu Lab P2S",
    model_code: "P2S",
    host_ip: "",
    serial_number: "",
    access_code: "",
    nozzle_mm: 0.4,
    has_ams: true,
    slicer_cli_path: "",
  });
  const [savingPrinter, setSavingPrinter] = useState(false);
  const [telemetry, setTelemetry] = useState<BambuPrinterLiveTelemetry | null>(null);
  const [loadingTelemetry, setLoadingTelemetry] = useState(false);
  const [printerMsg, setPrinterMsg] = useState<{ kind: "ok" | "err"; text: string } | null>(
    null
  );

  // Print Dispatch Form
  const [dispatchPlateIdx, setDispatchPlateIdx] = useState(1);
  const [dispatchBedLeveling, setDispatchBedLeveling] = useState(true);
  const [dispatchUseAms, setDispatchUseAms] = useState(true);
  const [dispatchStartImmediately, setDispatchStartImmediately] = useState(false);
  const [dispatchingPrint, setDispatchingPrint] = useState(false);

  useEffect(() => {
    if (space.assembly_manifest) setManifest(space.assembly_manifest);
    if (space.last_print_layout) setLayoutReport(space.last_print_layout);
  }, [space.space_id, space.epochs.topo_epoch, space.assembly_manifest, space.last_print_layout]);

  const loadPrintersAndSlicers = useCallback(async () => {
    const res = await apiGet("/api/print3d/printers");
    if (res?.ok) {
      const list: PrinterConnectionSummary[] = res.printers || [];
      setPrinters(list);
      setDetectedSlicers(res.slicers || []);
      if (list.length > 0 && !selectedPrinterId) {
        setSelectedPrinterId(list[0].id);
      }
      if (list.length === 0) {
        setShowAddPrinter(true);
      }
    }
  }, [selectedPrinterId]);

  useEffect(() => {
    void loadPrintersAndSlicers();
  }, [loadPrintersAndSlicers]);

  const handleDecompose = async (onlyPrintable: boolean) => {
    setDecomposing(true);
    setPrinterMsg(null);
    try {
      const res = await apiPost("/api/print3d/decompose", {
        space_id: space.space_id,
        only_printable: onlyPrintable,
      });
      if (res?.ok) {
        if (res.manifest) setManifest(res.manifest);
        if (res.space) onRefreshSpace(res.space);
        setPrinterMsg({
          kind: "ok",
          text: `已成功独立拆解导出 ${res.extracted_count} 个零件至工作区 parts/*.pipe 与落床毫米级 parts/*.stl`,
        });
      } else {
        setPrinterMsg({ kind: "err", text: res?.error || "拆件失败" });
      }
    } finally {
      setDecomposing(false);
    }
  };

  const handleChangePartRole = async (partName: string, nextRole: ManufacturingPartRole) => {
    if (!manifest) return;
    const updated: AssemblyManifest = {
      ...manifest,
      parts: manifest.parts.map((p) =>
        p.name === partName ? { ...p, role: nextRole } : p
      ),
    };
    setManifest(updated);
    const res = await apiPost("/api/print3d/manifest", {
      space_id: space.space_id,
      manifest: updated,
    });
    if (res?.ok && res.space) {
      onRefreshSpace(res.space);
    }
  };

  const handleRunLayoutAndDfm = async () => {
    setLayingOut(true);
    setPrinterMsg(null);
    try {
      const res = await apiPost("/api/print3d/layout", {
        space_id: space.space_id,
        config: cfg,
      });
      if (res?.ok && res.report) {
        setLayoutReport(res.report);
        if (res.space) onRefreshSpace(res.space);
        setPrinterMsg({
          kind: "ok",
          text: `已完成 ${res.report.total_printable_parts} 个可打印零件自动朝向与拓竹 ${cfg.printer_model} 共 ${res.report.total_plates} 盘 .3mf 排样！`,
        });
      } else {
        setPrinterMsg({ kind: "err", text: res?.error || "自动摆盘失败" });
      }
    } finally {
      setLayingOut(false);
    }
  };

  const handleRunExternalSlicer = async () => {
    setSlicing(true);
    setPrinterMsg(null);
    try {
      const res = await apiPost("/api/print3d/slice", {
        space_id: space.space_id,
        config: cfg,
        custom_cli_path: customSlicerPath.trim() || undefined,
      });
      setSliceOutcome(res);
      if (res?.ok) {
        setPrinterMsg({
          kind: "ok",
          text: `已调用 ${res.slicer_used?.display_name || "外部专业切片器"} 生成支撑与刀路 (.gcode.3mf)！`,
        });
      } else if (res?.message) {
        setPrinterMsg({ kind: "err", text: res.message });
      } else if (res?.error) {
        setPrinterMsg({ kind: "err", text: res.error });
      }
    } finally {
      setSlicing(false);
    }
  };

  const handleScanLanPrinters = async () => {
    setScanningLan(true);
    setPrinterMsg(null);
    try {
      const res = await apiPost("/api/print3d/printers/discover", {});
      if (res?.ok) {
        const list = res.discovered || [];
        setDiscoveredLan(list);
        if (list.length > 0) {
          const first = list[0];
          setPrinterForm((prev) => ({
            ...prev,
            name: first.name || prev.name,
            model_code: first.model_code || "P2S",
            host_ip: first.host_ip || prev.host_ip,
            serial_number: first.serial_number || prev.serial_number,
          }));
          setShowAddPrinter(true);
          setPrinterMsg({
            kind: "ok",
            text: `发现 ${list.length} 台局域网拓竹打印机，请填入机器屏幕上的 8 位访问码完成绑定。`,
          });
        } else {
          setPrinterMsg({
            kind: "err",
            text: "未收到局域网 SSDP 广播（跨网段或路由器隔离时很常见），请直接在下方填入打印机屏幕显示的 IP、序列号与 8 位访问码。",
          });
          setShowAddPrinter(true);
        }
      }
    } finally {
      setScanningLan(false);
    }
  };

  const handleSavePrinter = async () => {
    setSavingPrinter(true);
    setPrinterMsg(null);
    try {
      const res = await apiPost("/api/print3d/printers", {
        name: printerForm.name,
        model_code: printerForm.model_code,
        host_ip: printerForm.host_ip,
        serial_number: printerForm.serial_number,
        access_code: printerForm.access_code || undefined,
        nozzle_mm: Number(printerForm.nozzle_mm) || 0.4,
        has_ams: printerForm.has_ams,
        slicer_cli_path: printerForm.slicer_cli_path || undefined,
        is_default: true,
      });
      if (res?.ok && res.printer) {
        setPrinters(res.printers || []);
        setSelectedPrinterId(res.printer.id);
        setShowAddPrinter(false);
        setPrinterMsg({
          kind: "ok",
          text: `已加密保存 ${res.printer.name} (${res.printer.host_ip})，现在可查询实时状态或上传打印。`,
        });
        void handleQueryTelemetry(res.printer.id);
      } else {
        setPrinterMsg({ kind: "err", text: res?.error || "保存打印机失败" });
      }
    } finally {
      setSavingPrinter(false);
    }
  };

  const handleDeletePrinter = async (id: string) => {
    const res = await apiPost("/api/print3d/printers/delete", { printer_id: id });
    if (res?.ok) {
      setPrinters(res.printers || []);
      if (selectedPrinterId === id) {
        setSelectedPrinterId(res.printers?.[0]?.id || "");
        setTelemetry(null);
      }
    }
  };

  const handleQueryTelemetry = async (overrideId?: string) => {
    const pid = overrideId || selectedPrinterId;
    if (!pid && printers.length === 0) return;
    setLoadingTelemetry(true);
    setPrinterMsg(null);
    try {
      const res = await apiGet(
        `/api/print3d/printers/status${pid ? `?printer_id=${encodeURIComponent(pid)}` : ""}`
      );
      if (res?.ok && res.telemetry) {
        setTelemetry(res.telemetry);
      } else {
        setPrinterMsg({ kind: "err", text: res?.error || "读取打印机遥测失败" });
      }
    } finally {
      setLoadingTelemetry(false);
    }
  };

  const handlePrinterControl = async (action: string) => {
    setPrinterMsg(null);
    const res = await apiPost("/api/print3d/printers/control", {
      printer_id: selectedPrinterId || undefined,
      action,
    });
    if (res?.ok) {
      setPrinterMsg({ kind: "ok", text: `已发送指令: ${action}` });
      setTimeout(() => void handleQueryTelemetry(), 600);
    } else {
      setPrinterMsg({ kind: "err", text: res?.error || "发送控制指令失败" });
    }
  };

  const handleDispatchToPrinter = async () => {
    const targetFile = sliceOutcome?.sliced_workspace_path
      ? sliceOutcome.sliced_workspace_path
      : layoutReport?.workspace_3mf_path || "plates/bambu_p2s_plates.3mf";

    if (
      dispatchStartImmediately &&
      !window.confirm(
        `安全确认：即将向拓竹打印机上传 ${targetFile} 并立即加热喷嘴启动第 ${dispatchPlateIdx} 盘打印！请确认热床平板上无残留模型且 PEI 钢板已放妥。是否继续？`
      )
    ) {
      return;
    }

    setDispatchingPrint(true);
    setPrinterMsg(null);
    try {
      const res = await apiPost("/api/print3d/printers/dispatch", {
        space_id: space.space_id,
        printer_id: selectedPrinterId || undefined,
        workspace_file_path: targetFile,
        plate_index: dispatchPlateIdx,
        start_print: dispatchStartImmediately,
        bed_leveling: dispatchBedLeveling,
        vibration_cali: true,
        flow_cali: false,
        timelapse: false,
        use_ams: dispatchUseAms,
        ams_mapping: [0],
      });
      if (res?.ok) {
        setPrinterMsg({ kind: "ok", text: res.message || "已成功发送至拓竹打印机！" });
        void handleQueryTelemetry();
      } else {
        setPrinterMsg({ kind: "err", text: res?.error || "上传或启动打印失败" });
      }
    } finally {
      setDispatchingPrint(false);
    }
  };

  const partsList: AssemblyPartEntry[] = manifest?.parts || [];
  const printableCount = partsList.filter((p) => p.role === "printable").length;
  const cotsCount = partsList.filter((p) => p.role === "cots_hardware").length;
  const envCount = partsList.filter((p) => p.role === "environment").length;

  return (
    <div
      style={{
        flex: 1,
        minHeight: 0,
        display: "flex",
        flexDirection: "column",
        overflow: "hidden",
      }}
    >
      {/* Sub-Navigation Bar */}
      <div
        style={{
          padding: "10px 14px",
          borderBottom: "1px solid var(--border-subtle)",
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          gap: 8,
          flexWrap: "wrap",
        }}
      >
        <div className="segmented-tabs">
          <button
            className={`segmented-tab ${subTab === "bom" ? "active" : ""}`}
            onClick={() => setSubTab("bom")}
          >
            <Scissors size={12.5} />
            <span>拆件与 BOM ({printableCount}/{partsList.length})</span>
          </button>
          <button
            className={`segmented-tab ${subTab === "slice" ? "active" : ""}`}
            onClick={() => setSubTab("slice")}
          >
            <Sliders size={12.5} />
            <span>P2S 摆盘·填充·支撑</span>
          </button>
          <button
            className={`segmented-tab ${subTab === "printer" ? "active" : ""}`}
            onClick={() => setSubTab("printer")}
          >
            <Printer size={12.5} />
            <span>拓竹 P2S 直连 ({printers.length})</span>
          </button>
        </div>

        {layoutReport && layoutReport.plates.length > 0 && (
          <button
            className="ghost-pill"
            style={{ height: 27, fontSize: "var(--fs-2xs)" }}
            onClick={() => onOpenBedViewOnCanvas(layoutReport, 1)}
            title="在左侧 3D 画布中查看拓竹 P2S 256×256×256mm 纹理 PEI 热床三维实景摆盘"
          >
            <Eye size={12} />
            <span>画布预览 P2S 热床摆盘</span>
          </button>
        )}
      </div>

      {printerMsg && (
        <div
          style={{
            margin: "10px 14px 0",
            padding: "8px 12px",
            borderRadius: 9,
            fontSize: "var(--fs-xs)",
            background:
              printerMsg.kind === "ok"
                ? "rgba(16, 185, 129, 0.10)"
                : "var(--accent-amber-bg)",
            border: "1px solid var(--border-subtle)",
            color:
              printerMsg.kind === "ok" ? "var(--accent-emerald)" : "var(--accent-amber)",
            lineHeight: 1.5,
          }}
        >
          {printerMsg.text}
        </div>
      )}

      <div
        style={{
          flex: 1,
          overflowY: "auto",
          padding: 14,
          display: "flex",
          flexDirection: "column",
          gap: 14,
        }}
      >
        {/* ==================== SUB-TAB 1: BOM & PART DECOMPOSITION ==================== */}
        {subTab === "bom" && (
          <>
            <div
              style={{
                padding: 13,
                borderRadius: 12,
                background: "var(--bg-elevated)",
                border: "1px solid var(--border-subtle)",
                display: "flex",
                flexDirection: "column",
                gap: 10,
              }}
            >
              <div
                style={{
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "space-between",
                  gap: 10,
                  flexWrap: "wrap",
                }}
              >
                <div>
                  <div style={{ fontWeight: 600, fontSize: "var(--fs-sm)" }}>
                    多零件工程拆解与独立画布目标解耦
                  </div>
                  <div style={{ fontSize: "var(--fs-2xs)", color: "var(--text-muted)", marginTop: 2 }}>
                    自动区分 <strong>3D 打印结构件 ({printableCount})</strong>、
                    <strong>外购标准件 COTS ({cotsCount})</strong> 与{" "}
                    <strong>工作台环境 ({envCount})</strong>，每个零件可独立导出{" "}
                    <code>parts/*.pipe</code> 与自动落床毫米级 <code>parts/*.stl</code>。
                  </div>
                </div>

                <div style={{ display: "flex", gap: 6 }}>
                  <button
                    className="primary-btn"
                    style={{ height: 30 }}
                    disabled={decomposing}
                    onClick={() => handleDecompose(true)}
                  >
                    {decomposing ? (
                      <Loader2 size={13} className="spin-icon" />
                    ) : (
                      <Scissors size={13} />
                    )}
                    <span>一键拆解可打印件 (.pipe + .stl)</span>
                  </button>
                  <button
                    className="ghost-pill"
                    style={{ height: 30 }}
                    disabled={decomposing}
                    onClick={() => handleDecompose(false)}
                  >
                    拆解全部零件
                  </button>
                </div>
              </div>
            </div>

            <div
              style={{
                border: "1px solid var(--border-subtle)",
                borderRadius: 11,
                overflow: "hidden",
                background: "var(--bg-elevated)",
              }}
            >
              <table
                className="tabular"
                style={{ width: "100%", borderCollapse: "collapse", fontSize: "var(--fs-xs)" }}
              >
                <thead>
                  <tr
                    style={{
                      borderBottom: "1px solid var(--border-subtle)",
                      color: "var(--text-muted)",
                      textAlign: "left",
                    }}
                  >
                    <th style={{ padding: "8px 10px" }}>零件名称 / 子总成</th>
                    <th>尺寸 (mm)</th>
                    <th>推荐耗材</th>
                    <th>制造分类</th>
                    <th style={{ textAlign: "right", paddingRight: 10 }}>单件检视</th>
                  </tr>
                </thead>
                <tbody>
                  {partsList.map((p) => (
                    <tr
                      key={p.name}
                      style={{ borderBottom: "1px solid var(--border-subtle)" }}
                    >
                      <td style={{ padding: "7px 10px" }}>
                        <div style={{ display: "flex", alignItems: "center", gap: 7 }}>
                          <span
                            style={{
                              width: 10,
                              height: 10,
                              borderRadius: 3,
                              background: p.color_hex,
                              border: "1px solid var(--border-strong)",
                              flexShrink: 0,
                            }}
                          />
                          <span className="mono" style={{ fontWeight: 500 }}>
                            {p.name}
                          </span>
                        </div>
                        <div
                          style={{
                            fontSize: 10.5,
                            color: "var(--text-muted)",
                            marginLeft: 17,
                          }}
                        >
                          {p.subsystem} · 爆炸第 {p.explode_stage} 级
                        </div>
                      </td>
                      <td className="mono" style={{ fontSize: 11 }}>
                        {p.dimensions_mm[0].toFixed(1)}×{p.dimensions_mm[1].toFixed(1)}×
                        {p.dimensions_mm[2].toFixed(1)}
                      </td>
                      <td>
                        <span className="mono" style={{ fontSize: 11 }}>
                          {p.recommended_filament}
                        </span>
                      </td>
                      <td>
                        <select
                          className="form-select"
                          style={{ height: 24, fontSize: 11, padding: "0 5px", width: 104 }}
                          value={p.role}
                          onChange={(e) =>
                            handleChangePartRole(
                              p.name,
                              e.target.value as ManufacturingPartRole
                            )
                          }
                        >
                          <option value="printable">3D 打印件</option>
                          <option value="cots_hardware">标准外购件</option>
                          <option value="environment">环境/台面</option>
                        </select>
                      </td>
                      <td style={{ textAlign: "right", paddingRight: 10 }}>
                        {p.standalone_pipe_path ? (
                          <button
                            className="ghost-pill"
                            style={{ height: 23, fontSize: 10.5, padding: "0 8px" }}
                            onClick={() =>
                              onPreviewTargetOnCanvas(p.standalone_pipe_path!)
                            }
                          >
                            <Box size={11} />
                            <span>画布独显</span>
                          </button>
                        ) : (
                          <span style={{ fontSize: 10.5, color: "var(--text-muted)" }}>
                            待拆解
                          </span>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </>
        )}

        {/* ==================== SUB-TAB 2: P2S BUILD PLATE, INFILL & EXTERNAL SUPPORT SLICING ==================== */}
        {subTab === "slice" && (
          <>
            <div
              style={{
                padding: 14,
                borderRadius: 12,
                background: "var(--bg-elevated)",
                border: "1px solid var(--border-subtle)",
                display: "flex",
                flexDirection: "column",
                gap: 12,
              }}
            >
              <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                <div>
                  <div style={{ fontWeight: 600, fontSize: "var(--fs-sm)" }}>
                    拓竹 Bambu Lab P2S 摆盘、填充与外部支撑切片参数
                  </div>
                  <div style={{ fontSize: "var(--fs-2xs)", color: "var(--text-muted)" }}>
                    成形空间 256×256×256 mm · 快拆硬化钢喷嘴 · 支撑算法委托 Bambu Studio / OrcaSlicer 专业引擎生成
                  </div>
                </div>
              </div>

              <div
                style={{
                  display: "grid",
                  gridTemplateColumns: "repeat(auto-fit, minmax(155px, 1fr))",
                  gap: 10,
                }}
              >
                <div>
                  <label style={{ fontSize: 11, color: "var(--text-muted)" }}>目标机型预设</label>
                  <select
                    className="form-select"
                    style={{ height: 30, marginTop: 3 }}
                    value={cfg.printer_model}
                    onChange={(e) => {
                      const m = e.target.value;
                      const dim =
                        m === "A1_MINI"
                          ? [180, 180, 180]
                          : m === "H2D"
                          ? [350, 320, 325]
                          : [256, 256, 256];
                      setCfg({
                        ...cfg,
                        printer_model: m,
                        bed_x_mm: dim[0],
                        bed_y_mm: dim[1],
                        bed_z_mm: dim[2],
                      });
                    }}
                  >
                    <option value="P2S">拓竹 P2S (256³ mm)</option>
                    <option value="P1S">拓竹 P1S (256³ mm)</option>
                    <option value="X1C">拓竹 X1 Carbon (256³ mm)</option>
                    <option value="A1">拓竹 A1 (256³ mm)</option>
                    <option value="A1_MINI">拓竹 A1 mini (180³ mm)</option>
                    <option value="H2D">拓竹 H2D (350×320×325)</option>
                  </select>
                </div>

                <div>
                  <label style={{ fontSize: 11, color: "var(--text-muted)" }}>
                    喷嘴 / 层高 (mm)
                  </label>
                  <div style={{ display: "flex", gap: 4, marginTop: 3 }}>
                    <select
                      className="form-select"
                      style={{ height: 30 }}
                      value={cfg.nozzle_mm}
                      onChange={(e) => setCfg({ ...cfg, nozzle_mm: Number(e.target.value) })}
                    >
                      <option value={0.2}>0.2mm</option>
                      <option value={0.4}>0.4mm</option>
                      <option value={0.6}>0.6mm</option>
                      <option value={0.8}>0.8mm</option>
                    </select>
                    <select
                      className="form-select"
                      style={{ height: 30 }}
                      value={cfg.layer_height_mm}
                      onChange={(e) =>
                        setCfg({ ...cfg, layer_height_mm: Number(e.target.value) })
                      }
                    >
                      <option value={0.08}>0.08精细</option>
                      <option value={0.12}>0.12高质</option>
                      <option value={0.16}>0.16均衡</option>
                      <option value={0.2}>0.20标准</option>
                      <option value={0.24}>0.24力量</option>
                    </select>
                  </div>
                </div>

                <div>
                  <label style={{ fontSize: 11, color: "var(--text-muted)" }}>
                    壁厚圈数 (结构强度核心)
                  </label>
                  <select
                    className="form-select"
                    style={{ height: 30, marginTop: 3 }}
                    value={cfg.wall_loops}
                    onChange={(e) => setCfg({ ...cfg, wall_loops: Number(e.target.value) })}
                  >
                    <option value={2}>2 圈 (外观轻载)</option>
                    <option value={3}>3 圈 (标准机械件 1.2mm)</option>
                    <option value={4}>4 圈 (重载齿轮/连杆 1.6mm)</option>
                    <option value={5}>5 圈 (高强热熔螺母座 2.0mm)</option>
                  </select>
                </div>

                <div>
                  <label style={{ fontSize: 11, color: "var(--text-muted)" }}>
                    稀疏填充率 ({cfg.infill_density_pct}%) 与几何图案
                  </label>
                  <div style={{ display: "flex", gap: 4, marginTop: 3 }}>
                    <input
                      type="number"
                      className="form-input mono"
                      style={{ height: 30, width: 62 }}
                      min={0}
                      max={100}
                      step={5}
                      value={cfg.infill_density_pct}
                      onChange={(e) =>
                        setCfg({ ...cfg, infill_density_pct: Number(e.target.value) })
                      }
                    />
                    <select
                      className="form-select"
                      style={{ height: 30, flex: 1 }}
                      value={cfg.infill_pattern}
                      onChange={(e) => setCfg({ ...cfg, infill_pattern: e.target.value })}
                    >
                      <option value="gyroid">螺旋二十四面体 (Gyroid)</option>
                      <option value="cubic">三维立方体 (Cubic)</option>
                      <option value="adaptivecubic">自适应立方体</option>
                      <option value="honeycomb">蜂窝 (Honeycomb)</option>
                      <option value="grid">网格 (Grid)</option>
                    </select>
                  </div>
                </div>

                <div>
                  <label style={{ fontSize: 11, color: "var(--text-muted)" }}>
                    外部切片器支撑类型
                  </label>
                  <select
                    className="form-select"
                    style={{ height: 30, marginTop: 3 }}
                    value={
                      !cfg.enable_support
                        ? "off"
                        : `${cfg.support_type}:${cfg.support_style}`
                    }
                    onChange={(e) => {
                      const val = e.target.value;
                      if (val === "off") {
                        setCfg({ ...cfg, enable_support: false });
                      } else {
                        const [st, ss] = val.split(":");
                        setCfg({
                          ...cfg,
                          enable_support: true,
                          support_type: st,
                          support_style: ss,
                        });
                      }
                    }}
                  >
                    <option value="tree:organic">有机树状支撑 (Tree Organic · 易拆)</option>
                    <option value="tree:default">标准树状支撑 (Tree Default)</option>
                    <option value="normal:snug">紧贴普通支撑 (Normal Snug · 平底面)</option>
                    <option value="normal:default">网格普通支撑 (Normal Grid)</option>
                    <option value="off">无支撑 (纯自支撑 45° 结构)</option>
                  </select>
                </div>

                <div>
                  <label style={{ fontSize: 11, color: "var(--text-muted)" }}>
                    热床附着裙边 (Brim)
                  </label>
                  <select
                    className="form-select"
                    style={{ height: 30, marginTop: 3 }}
                    value={cfg.brim_type}
                    onChange={(e) => setCfg({ ...cfg, brim_type: e.target.value })}
                  >
                    <option value="auto_brim">自动智能判断 (Auto Brim)</option>
                    <option value="outer_only">强制外侧 5mm 裙边</option>
                    <option value="no_brim">关闭裙边</option>
                  </select>
                </div>
              </div>

              <div
                style={{
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "space-between",
                  flexWrap: "wrap",
                  gap: 10,
                  paddingTop: 4,
                }}
              >
                <div style={{ display: "flex", gap: 14, flexWrap: "wrap", fontSize: 12 }}>
                  <label style={{ display: "flex", alignItems: "center", gap: 5, cursor: "pointer" }}>
                    <input
                      type="checkbox"
                      checked={cfg.group_plates_by_filament}
                      onChange={(e) =>
                        setCfg({ ...cfg, group_plates_by_filament: e.target.checked })
                      }
                    />
                    <span>按耗材颜色自动分盘（零换色冲刷废料）</span>
                  </label>
                  <label style={{ display: "flex", alignItems: "center", gap: 5, cursor: "pointer" }}>
                    <input
                      type="checkbox"
                      checked={cfg.auto_orient}
                      onChange={(e) => setCfg({ ...cfg, auto_orient: e.target.checked })}
                    />
                    <span>自动平铺落床最优朝向 (Z=0)</span>
                  </label>
                </div>

                <div style={{ display: "flex", gap: 7, flexWrap: "wrap" }}>
                  <button
                    className="primary-btn"
                    style={{ height: 31 }}
                    disabled={layingOut}
                    onClick={handleRunLayoutAndDfm}
                  >
                    {layingOut ? (
                      <Loader2 size={13} className="spin-icon" />
                    ) : (
                      <Layers size={13} />
                    )}
                    <span>1. 自动摆盘与 DFM 审查 (.3mf)</span>
                  </button>

                  <button
                    className="ghost-pill"
                    style={{ height: 31 }}
                    disabled={slicing || !layoutReport}
                    onClick={handleRunExternalSlicer}
                    title="调用本机 Bambu Studio 或 OrcaSlicer CLI 生成专业树状支撑与切片刀路 (.gcode.3mf)"
                  >
                    {slicing ? (
                      <Loader2 size={13} className="spin-icon" />
                    ) : (
                      <Cpu size={13} />
                    )}
                    <span>2. 调用切片引擎生成支撑刀路</span>
                  </button>
                </div>
              </div>

              {/* Optional Custom Slicer CLI Path when Bambu Studio / OrcaSlicer is in a custom directory */}
              <div
                style={{
                  display: "flex",
                  alignItems: "center",
                  gap: 8,
                  fontSize: 11,
                  color: "var(--text-muted)",
                }}
              >
                <span>
                  外部切片引擎:{" "}
                  {detectedSlicers.length > 0 ? (
                    <strong style={{ color: "var(--accent-emerald)" }}>
                      ✓ 已就绪 ({detectedSlicers[0].display_name})
                    </strong>
                  ) : (
                    <span>未在默认路径检出 Bambu Studio / OrcaSlicer</span>
                  )}
                </span>
                <input
                  className="form-input mono"
                  style={{ height: 25, flex: 1, fontSize: 11 }}
                  placeholder="可选：填入自定义 bambu-studio.exe 或 orca-slicer.exe 路径…"
                  value={customSlicerPath}
                  onChange={(e) => setCustomSlicerPath(e.target.value)}
                />
              </div>
            </div>

            {/* Multi-Plate Layout & DFM Engineering Audit Results */}
            {layoutReport && (
              <div
                style={{
                  padding: 14,
                  borderRadius: 12,
                  background: "var(--bg-elevated)",
                  border: "1px solid var(--border-subtle)",
                  display: "flex",
                  flexDirection: "column",
                  gap: 12,
                }}
              >
                <div
                  style={{
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    flexWrap: "wrap",
                    gap: 8,
                  }}
                >
                  <div>
                    <div style={{ fontWeight: 600, fontSize: "var(--fs-sm)" }}>
                      多盘摆盘方案 · 共 {layoutReport.total_plates} 盘 ({layoutReport.total_printable_parts}{" "}
                      个打印零件)
                    </div>
                    <div className="tabular" style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
                      预估总耗材 <strong>{layoutReport.total_estimated_grams} g</strong> · 预估总耗时{" "}
                      <strong>
                        {Math.floor(layoutReport.total_estimated_minutes / 60)}h{" "}
                        {layoutReport.total_estimated_minutes % 60}m
                      </strong>{" "}
                      · 已自动剔除 {layoutReport.excluded_cots_or_env_parts.length} 个标准外购件/台面
                    </div>
                  </div>

                  <div style={{ display: "flex", gap: 6 }}>
                    <button
                      className="primary-btn"
                      style={{ height: 28, fontSize: 11.5 }}
                      onClick={() => onOpenBedViewOnCanvas(layoutReport, 1)}
                    >
                      <Eye size={12.5} />
                      <span>在 3D 画布查看摆盘</span>
                    </button>
                    {layoutReport.download_3mf_url && (
                      <a
                        className="ghost-pill"
                        style={{
                          height: 28,
                          fontSize: 11.5,
                          textDecoration: "none",
                          display: "inline-flex",
                          alignItems: "center",
                          gap: 5,
                        }}
                        href={resolveArtifactUrl(layoutReport.download_3mf_url) || "#"}
                        download={`bambu_${layoutReport.printer_model.toLowerCase()}_plates.3mf`}
                      >
                        <Download size={12} />
                        <span>下载 .3mf 工程包</span>
                      </a>
                    )}
                  </div>
                </div>

                {layoutReport.dfm_warnings.length > 0 && (
                  <div
                    style={{
                      padding: "8px 11px",
                      borderRadius: 9,
                      background: "var(--accent-amber-bg)",
                      color: "var(--accent-amber)",
                      fontSize: 11.5,
                      display: "flex",
                      flexDirection: "column",
                      gap: 4,
                    }}
                  >
                    {layoutReport.dfm_warnings.slice(0, 6).map((w, idx) => (
                      <div key={idx} style={{ display: "flex", alignItems: "center", gap: 6 }}>
                        <AlertTriangle size={12.5} style={{ flexShrink: 0 }} />
                        <span>{w}</span>
                      </div>
                    ))}
                  </div>
                )}

                <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                  {layoutReport.plates.map((pl) => (
                    <div
                      key={pl.plate_index}
                      style={{
                        padding: "10px 12px",
                        borderRadius: 10,
                        background: "var(--bg-app)",
                        border: "1px solid var(--border-subtle)",
                      }}
                    >
                      <div
                        style={{
                          display: "flex",
                          justifyContent: "space-between",
                          alignItems: "center",
                          marginBottom: 6,
                        }}
                      >
                        <div style={{ display: "flex", alignItems: "center", gap: 7, fontWeight: 600 }}>
                          <span
                            style={{
                              width: 11,
                              height: 11,
                              borderRadius: 3,
                              background: pl.color_hex,
                              border: "1px solid var(--border-strong)",
                            }}
                          />
                          <span style={{ fontSize: "var(--fs-xs)" }}>{pl.title}</span>
                        </div>
                        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                          <span className="mono tabular" style={{ fontSize: 11, color: "var(--text-secondary)" }}>
                            {pl.part_count} 件 · 高 {pl.max_height_mm}mm ({pl.estimated_layers} 层) ·{" "}
                            {pl.estimated_filament_grams}g · ~{pl.estimated_print_minutes}min
                            {pl.requires_support ? " · 需树状支撑" : " · 免支撑"}
                          </span>
                          <button
                            className="ghost-pill"
                            style={{ height: 22, fontSize: 10.5, padding: "0 7px" }}
                            onClick={() => onOpenBedViewOnCanvas(layoutReport, pl.plate_index)}
                          >
                            查看第 {pl.plate_index} 盘
                          </button>
                        </div>
                      </div>

                      <div style={{ display: "flex", flexWrap: "wrap", gap: 5 }}>
                        {pl.placements.map((item) => (
                          <span
                            key={item.part_name}
                            className="mono"
                            title={
                              item.dfm_notes.length > 0
                                ? item.dfm_notes.join("\n")
                                : `${item.orientation} · 中心 (${item.center_xy_mm[0]}, ${item.center_xy_mm[1]}) mm`
                            }
                            style={{
                              fontSize: 10.5,
                              padding: "2px 7px",
                              borderRadius: 6,
                              background: "var(--bg-elevated)",
                              border: "1px solid var(--border-subtle)",
                            }}
                          >
                            {item.part_name} ({item.size_mm[0].toFixed(0)}×
                            {item.size_mm[1].toFixed(0)}×{item.size_mm[2].toFixed(0)}mm
                            {item.needs_support ? " · 🌲" : ""})
                          </span>
                        ))}
                      </div>
                    </div>
                  ))}
                </div>
              </div>
            )}

            {sliceOutcome && (
              <div
                style={{
                  padding: 12,
                  borderRadius: 11,
                  background: "var(--bg-elevated)",
                  border: "1px solid var(--border-subtle)",
                  fontSize: "var(--fs-xs)",
                }}
              >
                {sliceOutcome.ok ? (
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                    <span style={{ color: "var(--accent-emerald)", fontWeight: 600 }}>
                      ✓ 已生成带支撑刀路的 `{sliceOutcome.sliced_workspace_path}` (共{" "}
                      {sliceOutcome.gcode_plates?.length || 1} 盘 G-code)
                    </span>
                    {sliceOutcome.download_gcode_3mf_url && (
                      <a
                        className="primary-btn"
                        style={{ height: 27, textDecoration: "none", fontSize: 11 }}
                        href={resolveArtifactUrl(sliceOutcome.download_gcode_3mf_url) || "#"}
                        download="bambu_p2s_sliced.gcode.3mf"
                      >
                        <Download size={12} />
                        <span>下载 .gcode.3mf</span>
                      </a>
                    )}
                  </div>
                ) : (
                  sliceOutcome.cli_command_recipe && (
                    <div>
                      <div style={{ color: "var(--text-secondary)", marginBottom: 5 }}>
                        标准 Bambu Studio / OrcaSlicer 无头切片命令（已写入最佳壁厚、填充与树状支撑参数）：
                      </div>
                      <pre
                        className="mono"
                        style={{
                          margin: 0,
                          padding: 8,
                          borderRadius: 7,
                          background: "var(--bg-code)",
                          fontSize: 10.5,
                          whiteSpace: "pre-wrap",
                        }}
                      >
                        {sliceOutcome.cli_command_recipe}
                      </pre>
                    </div>
                  )
                )}
              </div>
            )}
          </>
        )}

        {/* ==================== SUB-TAB 3: BAMBU LAB P2S DIRECT LAN CONNECTION ==================== */}
        {subTab === "printer" && (
          <>
            <div
              style={{
                padding: 14,
                borderRadius: 12,
                background: "var(--bg-elevated)",
                border: "1px solid var(--border-subtle)",
                display: "flex",
                flexDirection: "column",
                gap: 11,
              }}
            >
              <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", flexWrap: "wrap", gap: 8 }}>
                <div>
                  <div style={{ fontWeight: 600, fontSize: "var(--fs-sm)" }}>
                    拓竹 Bambu Lab P2S 局域网加密直连 (MQTT :8883 + FTPS :990)
                  </div>
                  <div style={{ fontSize: "var(--fs-2xs)", color: "var(--text-muted)" }}>
                    在 P2S 触控屏打开「设置 → 局域网模式 (LAN Only) + 开发者模式」，填入 IP、序列号与 8 位访问码即可直连
                  </div>
                </div>

                <div style={{ display: "flex", gap: 6 }}>
                  <button
                    className="ghost-pill"
                    style={{ height: 28 }}
                    disabled={scanningLan}
                    onClick={handleScanLanPrinters}
                  >
                    {scanningLan ? (
                      <Loader2 size={12.5} className="spin-icon" />
                    ) : (
                      <Radar size={12.5} />
                    )}
                    <span>扫描局域网打印机</span>
                  </button>
                  <button
                    className="ghost-pill"
                    style={{ height: 28 }}
                    onClick={() => setShowAddPrinter(!showAddPrinter)}
                  >
                    <Plus size={12.5} />
                    <span>{showAddPrinter ? "收起配置" : "添加打印机"}</span>
                  </button>
                </div>
              </div>

              {discoveredLan.length > 0 && (
                <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                  {discoveredLan.map((d) => (
                    <button
                      key={d.serial_number}
                      className="ghost-pill"
                      style={{ fontSize: 11 }}
                      onClick={() => {
                        setPrinterForm((prev) => ({
                          ...prev,
                          name: d.name,
                          model_code: d.model_code || "P2S",
                          host_ip: d.host_ip,
                          serial_number: d.serial_number,
                        }));
                        setShowAddPrinter(true);
                      }}
                    >
                      发现 {d.name} ({d.host_ip} · {d.serial_number}) — 点击填入
                    </button>
                  ))}
                </div>
              )}

              {printers.length > 0 && (
                <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                  <select
                    className="form-select"
                    style={{ height: 30, flex: 1, minWidth: 200 }}
                    value={selectedPrinterId}
                    onChange={(e) => {
                      setSelectedPrinterId(e.target.value);
                      void handleQueryTelemetry(e.target.value);
                    }}
                  >
                    {printers.map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.name} · {p.model_code} ({p.host_ip} · SN:{p.serial_number})
                      </option>
                    ))}
                  </select>
                  <button
                    className="primary-btn"
                    style={{ height: 30 }}
                    disabled={loadingTelemetry}
                    onClick={() => handleQueryTelemetry()}
                  >
                    {loadingTelemetry ? (
                      <Loader2 size={12.5} className="spin-icon" />
                    ) : (
                      <RefreshCw size={12.5} />
                    )}
                    <span>连接并刷新状态</span>
                  </button>
                  {selectedPrinterId && (
                    <button
                      className="icon-btn"
                      style={{ height: 30, color: "var(--accent-danger)" }}
                      title="移除此打印机配置"
                      onClick={() => handleDeletePrinter(selectedPrinterId)}
                    >
                      <Trash2 size={13.5} />
                    </button>
                  )}
                </div>
              )}

              {showAddPrinter && (
                <div
                  style={{
                    padding: 12,
                    borderRadius: 10,
                    background: "var(--bg-app)",
                    border: "1px solid var(--border-subtle)",
                    display: "grid",
                    gridTemplateColumns: "repeat(auto-fit, minmax(170px, 1fr))",
                    gap: 9,
                  }}
                >
                  <div>
                    <label style={{ fontSize: 11, color: "var(--text-muted)" }}>名称</label>
                    <input
                      className="form-input"
                      style={{ height: 29, marginTop: 2 }}
                      value={printerForm.name}
                      onChange={(e) => setPrinterForm({ ...printerForm, name: e.target.value })}
                    />
                  </div>
                  <div>
                    <label style={{ fontSize: 11, color: "var(--text-muted)" }}>机型</label>
                    <select
                      className="form-select"
                      style={{ height: 29, marginTop: 2 }}
                      value={printerForm.model_code}
                      onChange={(e) =>
                        setPrinterForm({ ...printerForm, model_code: e.target.value })
                      }
                    >
                      <option value="P2S">Bambu Lab P2S</option>
                      <option value="P1S">Bambu Lab P1S</option>
                      <option value="X1C">Bambu Lab X1C</option>
                      <option value="A1">Bambu Lab A1</option>
                      <option value="A1_MINI">Bambu Lab A1 mini</option>
                      <option value="H2D">Bambu Lab H2D</option>
                    </select>
                  </div>
                  <div>
                    <label style={{ fontSize: 11, color: "var(--text-muted)" }}>
                      局域网 IP (如 192.168.1.88)
                    </label>
                    <input
                      className="form-input mono"
                      style={{ height: 29, marginTop: 2 }}
                      placeholder="192.168.1.xxx"
                      value={printerForm.host_ip}
                      onChange={(e) =>
                        setPrinterForm({ ...printerForm, host_ip: e.target.value })
                      }
                    />
                  </div>
                  <div>
                    <label style={{ fontSize: 11, color: "var(--text-muted)" }}>
                      设备序列号 (SN: 01P... / 03W...)
                    </label>
                    <input
                      className="form-input mono"
                      style={{ height: 29, marginTop: 2 }}
                      placeholder="屏幕设备信息查看"
                      value={printerForm.serial_number}
                      onChange={(e) =>
                        setPrinterForm({ ...printerForm, serial_number: e.target.value })
                      }
                    />
                  </div>
                  <div>
                    <label style={{ fontSize: 11, color: "var(--text-muted)" }}>
                      8 位局域网访问码 (AES-GCM 加密存储)
                    </label>
                    <input
                      type="password"
                      className="form-input mono"
                      style={{ height: 29, marginTop: 2 }}
                      placeholder="8位数字/字母访问码"
                      value={printerForm.access_code}
                      onChange={(e) =>
                        setPrinterForm({ ...printerForm, access_code: e.target.value })
                      }
                    />
                  </div>
                  <div style={{ display: "flex", alignItems: "flex-end" }}>
                    <button
                      className="primary-btn"
                      style={{ height: 29, width: "100%" }}
                      disabled={savingPrinter}
                      onClick={handleSavePrinter}
                    >
                      {savingPrinter ? (
                        <Loader2 size={13} className="spin-icon" />
                      ) : (
                        <CheckCircle2 size={13} />
                      )}
                      <span>加密保存打印机</span>
                    </button>
                  </div>
                </div>
              )}
            </div>

            {/* Live P2S Telemetry & AMS 2 Pro Filament Slots */}
            {telemetry && (
              <div
                style={{
                  padding: 14,
                  borderRadius: 12,
                  background: "var(--bg-elevated)",
                  border: "1px solid var(--border-subtle)",
                  display: "flex",
                  flexDirection: "column",
                  gap: 11,
                }}
              >
                <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", flexWrap: "wrap", gap: 8 }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                    <span
                      style={{
                        width: 8,
                        height: 8,
                        borderRadius: "50%",
                        background:
                          telemetry.gcode_state === "RUNNING"
                            ? "var(--accent-blue)"
                            : "var(--accent-emerald)",
                      }}
                    />
                    <strong>
                      {telemetry.printer_name} · 状态: {telemetry.gcode_state}
                    </strong>
                    {telemetry.subtask_name && (
                      <span className="mono" style={{ fontSize: 11, color: "var(--text-secondary)" }}>
                        ({telemetry.subtask_name} · {telemetry.progress_pct}% · 层{" "}
                        {telemetry.current_layer}/{telemetry.total_layers})
                      </span>
                    )}
                  </div>

                  <div style={{ display: "flex", gap: 5 }}>
                    <button
                      className="ghost-pill"
                      style={{ height: 25, fontSize: 11 }}
                      onClick={() =>
                        handlePrinterControl(
                          telemetry.chamber_light_on ? "light_off" : "light_on"
                        )
                      }
                    >
                      <Lightbulb size={11.5} />
                      <span>{telemetry.chamber_light_on ? "关仓灯" : "开仓灯"}</span>
                    </button>
                    <button
                      className="ghost-pill"
                      style={{ height: 25, fontSize: 11 }}
                      onClick={() => handlePrinterControl("pause")}
                    >
                      <Pause size={11.5} />
                      <span>暂停</span>
                    </button>
                    <button
                      className="ghost-pill"
                      style={{ height: 25, fontSize: 11 }}
                      onClick={() => handlePrinterControl("resume")}
                    >
                      <Play size={11.5} />
                      <span>继续</span>
                    </button>
                  </div>
                </div>

                <div style={{ display: "flex", gap: 14, flexWrap: "wrap", fontSize: 12 }} className="mono tabular">
                  <span>
                    <Flame size={12} style={{ verticalAlign: "middle", marginRight: 4 }} />
                    喷嘴: <strong>{telemetry.nozzle_temp_c}°C</strong> / {telemetry.nozzle_target_c}°C
                  </span>
                  <span>
                    热床: <strong>{telemetry.bed_temp_c}°C</strong> / {telemetry.bed_target_c}°C
                  </span>
                  {telemetry.chamber_temp_c !== undefined && telemetry.chamber_temp_c !== null && (
                    <span>腔温: <strong>{telemetry.chamber_temp_c}°C</strong></span>
                  )}
                  <span>剩余时间: {telemetry.remaining_minutes} min</span>
                </div>

                {telemetry.ams_trays.length > 0 && (
                  <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                    {telemetry.ams_trays.map((tr) => (
                      <div
                        key={`${tr.ams_id}_${tr.slot_index}`}
                        style={{
                          padding: "5px 10px",
                          borderRadius: 8,
                          background: "var(--bg-app)",
                          border: "1px solid var(--border-subtle)",
                          display: "flex",
                          alignItems: "center",
                          gap: 7,
                          fontSize: 11.5,
                        }}
                      >
                        <span
                          style={{
                            width: 12,
                            height: 12,
                            borderRadius: "50%",
                            background: tr.color_hex,
                            border: "1px solid var(--border-strong)",
                          }}
                        />
                        <span className="mono">
                          AMS 槽 #{tr.slot_index}: <strong>{tr.filament_type}</strong>
                        </span>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}

            {/* FTPS Upload & Print Dispatch Card */}
            {printers.length > 0 && (
              <div
                style={{
                  padding: 14,
                  borderRadius: 12,
                  background: "var(--bg-elevated)",
                  border: "1px solid var(--border-subtle)",
                  display: "flex",
                  flexDirection: "column",
                  gap: 10,
                }}
              >
                <div style={{ fontWeight: 600, fontSize: "var(--fs-sm)" }}>
                  发送打印工程至拓竹 P2S
                </div>
                <div style={{ display: "flex", gap: 12, flexWrap: "wrap", alignItems: "center", fontSize: 12 }}>
                  <label style={{ display: "flex", alignItems: "center", gap: 6 }}>
                    <span>打印盘号:</span>
                    <select
                      className="form-select"
                      style={{ height: 27, width: 96 }}
                      value={dispatchPlateIdx}
                      onChange={(e) => setDispatchPlateIdx(Number(e.target.value))}
                    >
                      {Array.from(
                        { length: Math.max(1, layoutReport?.total_plates || 1) },
                        (_, i) => i + 1
                      ).map((n) => (
                        <option key={n} value={n}>
                          第 {n} 盘
                        </option>
                      ))}
                    </select>
                  </label>
                  <label style={{ display: "flex", alignItems: "center", gap: 5, cursor: "pointer" }}>
                    <input
                      type="checkbox"
                      checked={dispatchBedLeveling}
                      onChange={(e) => setDispatchBedLeveling(e.target.checked)}
                    />
                    <span>电涡流自动热床调平</span>
                  </label>
                  <label style={{ display: "flex", alignItems: "center", gap: 5, cursor: "pointer" }}>
                    <input
                      type="checkbox"
                      checked={dispatchUseAms}
                      onChange={(e) => setDispatchUseAms(e.target.checked)}
                    />
                    <span>使用 AMS 供料</span>
                  </label>
                  <label style={{ display: "flex", alignItems: "center", gap: 5, cursor: "pointer" }}>
                    <input
                      type="checkbox"
                      checked={dispatchStartImmediately}
                      onChange={(e) => setDispatchStartImmediately(e.target.checked)}
                    />
                    <span>上传后立即加热并启动打印（需已切片 .gcode.3mf）</span>
                  </label>
                </div>

                <div>
                  <button
                    className="primary-btn"
                    style={{ height: 32 }}
                    disabled={dispatchingPrint}
                    onClick={handleDispatchToPrinter}
                  >
                    {dispatchingPrint ? (
                      <Loader2 size={13} className="spin-icon" />
                    ) : (
                      <Send size={13} />
                    )}
                    <span>
                      {dispatchStartImmediately
                        ? `经 FTPS 上传并启动第 ${dispatchPlateIdx} 盘打印`
                        : "经 Implicit FTPS (:990) 安全上传至 P2S 存储卡"}
                    </span>
                  </button>
                </div>
              </div>
            )}
          </>
        )}
      </div>
    </div>
  );
};
