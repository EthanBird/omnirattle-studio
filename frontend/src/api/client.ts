const STORAGE_KEY = "omnirattle_api_base_url";

function isLoopbackHost(h: string): boolean {
  const clean = h.trim().toLowerCase();
  return clean === "127.0.0.1" || clean === "localhost" || clean === "[::1]";
}

/**
 * Dynamically resolves the headless Agent API base URL so LAN devices (e.g. `http://192.168.1.x:5173`)
 * automatically connect to `http://192.168.1.x:8787` instead of failing on `127.0.0.1:8787`!
 */
export function getApiBaseUrl(): string {
  const browserProto =
    typeof window !== "undefined" && window.location?.protocol === "https:"
      ? "https:"
      : "http:";
  const browserHost =
    typeof window !== "undefined" && window.location?.hostname
      ? window.location.hostname
      : "127.0.0.1";
  const browserPort =
    typeof window !== "undefined" && window.location?.port
      ? window.location.port
      : "";

  // In single-binary mode (`omnirattle-studio.exe` serving both UI and `/api/*` on the same port)
  // or behind a reverse proxy, use `window.location.origin` directly!
  // Only point to `:8787` when running the decoupled Vite dev/preview server (`:5173` / `:4173`).
  const isDecoupledViteServer = browserPort === "5173" || browserPort === "4173";
  const dynamicDefault =
    typeof window !== "undefined" && !isDecoupledViteServer && window.location?.origin
      ? window.location.origin
      : `${browserProto}//${browserHost}:8787`;

  const saved =
    typeof window !== "undefined" ? window.localStorage.getItem(STORAGE_KEY) : null;
  const envUrl = (import.meta as any).env?.VITE_API_BASE_URL as string | undefined;
  const candidate = (saved && saved.trim()) || (envUrl && envUrl.trim()) || dynamicDefault;

  // If the current browser is accessing via a LAN IP / domain (not loopback),
  // rewrite any accidentally persisted loopback API address to the active LAN host!
  if (!isLoopbackHost(browserHost)) {
    try {
      const parsed = new URL(candidate);
      if (isLoopbackHost(parsed.hostname)) {
        parsed.hostname = browserHost;
        return parsed.toString().replace(/\/+$/, "");
      }
    } catch {
      return dynamicDefault;
    }
  }

  return candidate.replace(/\/+$/, "");
}

export function setApiBaseUrl(url: string): void {
  const clean = url.trim().replace(/\/+$/, "");
  if (!clean) {
    window.localStorage.removeItem(STORAGE_KEY);
  } else {
    window.localStorage.setItem(STORAGE_KEY, clean);
  }
}

/**
 * Resolves relative `/artifacts/...` paths returned by the headless Agent API
 * into full cross-origin URLs against the configured backend server.
 */
export function resolveArtifactUrl(pathOrUrl?: string | null): string | null {
  if (!pathOrUrl) return null;
  if (/^https?:\/\//i.test(pathOrUrl)) return pathOrUrl;
  const base = getApiBaseUrl();
  return pathOrUrl.startsWith("/") ? `${base}${pathOrUrl}` : `${base}/${pathOrUrl}`;
}

export async function apiGet<T = any>(path: string): Promise<T> {
  const res = await fetch(`${getApiBaseUrl()}${path}`, {
    method: "GET",
    headers: { Accept: "application/json" },
  });
  if (!res.ok) {
    throw new Error(`GET ${path} failed (${res.status})`);
  }
  return res.json();
}

export async function apiPost<T = any>(path: string, body?: unknown): Promise<T> {
  const res = await fetch(`${getApiBaseUrl()}${path}`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json",
    },
    body: body !== undefined ? JSON.stringify(body) : "{}",
  });
  if (!res.ok) {
    throw new Error(`POST ${path} failed (${res.status})`);
  }
  return res.json();
}

export function openAgentEventStream(): EventSource {
  return new EventSource(`${getApiBaseUrl()}/api/events/subscribe`);
}
