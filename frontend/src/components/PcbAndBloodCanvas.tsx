import React, { useState } from "react";
import { RefreshCw, ZoomIn, ZoomOut } from "lucide-react";
import { SpaceView } from "../types";
import { resolveArtifactUrl } from "../api/client";

interface PcbAndBloodCanvasProps {
  space: SpaceView;
  onRefreshSpace: () => void;
}

export const PcbAndBloodCanvas: React.FC<PcbAndBloodCanvasProps> = ({
  space,
  onRefreshSpace,
}) => {
  const [zoom, setZoom] = useState(1.0);
  const pcbUrl = resolveArtifactUrl(space.pcb_svg_url);
  const bloodUrl = resolveArtifactUrl(space.blood_html_url);

  if (space.cartridge_id === "pcb-eda") {
    return (
      <div
        style={{
          position: "relative",
          width: "100%",
          height: "100%",
          display: "flex",
          flexDirection: "column",
          overflow: "hidden",
        }}
      >
        <div
          style={{
            position: "absolute",
            top: 12,
            right: 12,
            display: "flex",
            gap: 4,
            padding: 3,
            borderRadius: 9,
            background: "var(--bg-elevated)",
            border: "1px solid var(--border-subtle)",
            zIndex: 2,
          }}
        >
          <button
            className="icon-btn"
            style={{ height: 24, minWidth: 24, padding: 0 }}
            onClick={() => setZoom((z) => Math.max(0.6, +(z - 0.2).toFixed(2)))}
          >
            <ZoomOut size={13} />
          </button>
          <button
            className="icon-btn mono"
            style={{ height: 24, fontSize: 11, padding: "0 6px" }}
            onClick={() => setZoom(1.0)}
          >
            {Math.round(zoom * 100)}%
          </button>
          <button
            className="icon-btn"
            style={{ height: 24, minWidth: 24, padding: 0 }}
            onClick={() => setZoom((z) => Math.min(2.4, +(z + 0.2).toFixed(2)))}
          >
            <ZoomIn size={13} />
          </button>
        </div>

        <div
          style={{
            flex: 1,
            display: "flex",
            alignItems: "center",
            justifyContent: "center",
            overflow: "auto",
            padding: 24,
          }}
        >
          {pcbUrl ? (
            <img
              src={pcbUrl}
              alt="Multi-Layer PCB Layout"
              style={{
                width: `${Math.round(80 * zoom)}%`,
                maxHeight: "90%",
                objectFit: "contain",
                borderRadius: 10,
              }}
            />
          ) : (
            <div style={{ color: "var(--text-muted)", fontSize: 13 }}>
              暂无 PCB 视图，可在对话中生成或在 Code 页运行。
            </div>
          )}
        </div>
      </div>
    );
  }

  return (
    <div style={{ position: "relative", width: "100%", height: "100%" }}>
      <button
        className="icon-btn"
        style={{
          position: "absolute",
          top: 12,
          right: 12,
          zIndex: 2,
          background: "var(--bg-elevated)",
          border: "1px solid var(--border-subtle)",
        }}
        onClick={onRefreshSpace}
        title="刷新沙箱"
      >
        <RefreshCw size={13} />
      </button>
      {bloodUrl ? (
        <iframe
          key={bloodUrl}
          src={bloodUrl}
          title="Blood Verifiable App Preview"
          sandbox="allow-scripts"
          style={{ width: "100%", height: "100%", border: "none" }}
        />
      ) : (
        <div style={{ padding: 24, color: "var(--text-muted)", fontSize: 13 }}>
          暂无应用沙箱预览。
        </div>
      )}
    </div>
  );
};
