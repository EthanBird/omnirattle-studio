import { extract, modelVersion } from "./dist/index.js";

async function readStdinUtf8() {
  const chunks = [];
  for await (const chunk of process.stdin) {
    chunks.push(typeof chunk === "string" ? Buffer.from(chunk) : chunk);
  }
  return Buffer.concat(chunks).toString("utf8");
}

async function main() {
  const raw = await readStdinUtf8();
  if (!raw.trim()) {
    process.stdout.write(JSON.stringify({ ok: false, error: "Empty stdin payload" }));
    return;
  }

  let req;
  try {
    req = JSON.parse(raw);
  } catch (err) {
    process.stdout.write(
      JSON.stringify({ ok: false, error: `Invalid stdin JSON: ${err?.message || err}` })
    );
    return;
  }

  const html = typeof req.html === "string" ? req.html : "";
  const url = typeof req.url === "string" && req.url.trim() ? req.url.trim() : null;
  const frontmatter = Boolean(req.frontmatter);

  try {
    const res = await extract(html, {
      url,
      formats: ["text", "markdown"],
      frontmatter,
    });

    process.stdout.write(
      JSON.stringify({
        ok: true,
        engine: "taehnkim/webxtract@0.0.7",
        model_version: res.modelVersion || modelVersion || "0.0.7",
        is_article: Boolean(res.isArticle),
        is_article_confidence: res.isArticleConfidence ?? null,
        extractor_type: res.extractorType || "document",
        title: res.title || null,
        authors: Array.isArray(res.authors) ? res.authors : [],
        published_at: res.publishedAt || res.published || null,
        site: res.site || null,
        domain: res.domain || null,
        description: res.description || null,
        language: res.language || null,
        word_count: res.wordCount ?? 0,
        parse_time_ms: res.parseTime ?? 0,
        markdown: res.markdown || "",
        body_text: res.bodyText || "",
        code_blocks: Array.isArray(res.codeBlocks) ? res.codeBlocks.slice(0, 24) : [],
        equations: Array.isArray(res.equations) ? res.equations.slice(0, 24) : [],
        images: Array.isArray(res.images) ? res.images.slice(0, 16) : [],
      })
    );
  } catch (err) {
    process.stdout.write(
      JSON.stringify({
        ok: false,
        engine: "taehnkim/webxtract@0.0.7",
        error: err?.message || String(err),
        code: err?.code || "EXTRACT_ERROR",
      })
    );
  }
}

main();
