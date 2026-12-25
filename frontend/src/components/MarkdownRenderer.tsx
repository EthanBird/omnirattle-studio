import React, { useState } from "react";
import { Check, Copy } from "lucide-react";

interface MarkdownRendererProps {
  content: string;
}

export const MarkdownRenderer: React.FC<MarkdownRendererProps> = ({ content }) => {
  const [copiedIdx, setCopiedIdx] = useState<number | null>(null);

  if (!content) return null;

  // Split fenced code blocks ```lang ... ``` cleanly from prose
  const parts = content.split(/(```[\s\S]*?```)/g);

  const renderInline = (line: string, keyPrefix: string) => {
    const tokens = line.split(/(`[^`]+`|\*\*[^*]+\*\*)/g);
    return tokens.map((tok, i) => {
      if (tok.startsWith("`") && tok.endsWith("`") && tok.length >= 2) {
        return (
          <code key={`${keyPrefix}_${i}`} className="inline-code">
            {tok.slice(1, -1)}
          </code>
        );
      }
      if (tok.startsWith("**") && tok.endsWith("**") && tok.length >= 4) {
        return <strong key={`${keyPrefix}_${i}`}>{tok.slice(2, -2)}</strong>;
      }
      return <React.Fragment key={`${keyPrefix}_${i}`}>{tok}</React.Fragment>;
    });
  };

  return (
    <div className="md-prose">
      {parts.map((block, idx) => {
        if (block.startsWith("```") && block.endsWith("```")) {
          const inner = block.slice(3, -3);
          const firstNl = inner.indexOf("\n");
          const lang = firstNl >= 0 ? inner.slice(0, firstNl).trim() : "code";
          const code = firstNl >= 0 ? inner.slice(firstNl + 1) : inner;
          return (
            <div key={idx} className="md-code-block">
              <div className="md-code-header">
                <span>{lang || "text"}</span>
                <button
                  className="icon-btn"
                  style={{ height: 22, fontSize: 11 }}
                  onClick={() => {
                    navigator.clipboard?.writeText(code);
                    setCopiedIdx(idx);
                    setTimeout(() => setCopiedIdx(null), 1500);
                  }}
                >
                  {copiedIdx === idx ? <Check size={12} /> : <Copy size={12} />}
                  {copiedIdx === idx ? "已复制" : "复制"}
                </button>
              </div>
              <pre>
                <code>{code}</code>
              </pre>
            </div>
          );
        }

        const paragraphs = block
          .split(/\n{2,}/)
          .map((p) => p.trim())
          .filter(Boolean);

        return paragraphs.map((para, pIdx) => {
          const lines = para.split("\n");
          const isList = lines.every(
            (l) => /^[-*•]\s+/.test(l.trim()) || /^\d+\.\s+/.test(l.trim())
          );
          if (isList) {
            return (
              <ul key={`${idx}_${pIdx}`}>
                {lines.map((l, lIdx) => (
                  <li key={lIdx}>
                    {renderInline(
                      l.trim().replace(/^([-*•]|\d+\.)\s+/, ""),
                      `${idx}_${pIdx}_${lIdx}`
                    )}
                  </li>
                ))}
              </ul>
            );
          }

          if (para.startsWith("### ")) {
            return (
              <h4 key={`${idx}_${pIdx}`} style={{ margin: "12px 0 6px", fontSize: 14.5 }}>
                {renderInline(para.slice(4), `${idx}_${pIdx}`)}
              </h4>
            );
          }

          return (
            <p key={`${idx}_${pIdx}`}>
              {lines.map((l, lIdx) => (
                <React.Fragment key={lIdx}>
                  {renderInline(l, `${idx}_${pIdx}_${lIdx}`)}
                  {lIdx < lines.length - 1 && <br />}
                </React.Fragment>
              ))}
            </p>
          );
        });
      })}
    </div>
  );
};
