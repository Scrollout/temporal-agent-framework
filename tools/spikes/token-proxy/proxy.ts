// Throwaway spike (T010): reverse proxy that swaps a dummy run token for a real credential.
// Logs method, path, status, and header NAMES only. Never logs values.
import { createServer, request as httpRequest, type IncomingHttpHeaders, type Server } from "node:http";
import { request as httpsRequest } from "node:https";

export type CredentialType = "api-key" | "oauth";

export interface ProxyConfig {
  upstream: string; // e.g. https://api.anthropic.com
  runToken: string; // dummy token the sandbox sends
  credential: string; // real credential (never logged)
  type: CredentialType;
  oauthBeta?: string; // value for anthropic-beta when type = oauth
  log?: (line: string) => void;
}

const HOP = new Set(["connection", "keep-alive", "proxy-authorization", "te", "trailer", "transfer-encoding", "upgrade", "host", "content-length"]);

export function extractRunToken(h: IncomingHttpHeaders): string | undefined {
  const k = h["x-api-key"];
  if (typeof k === "string") return k;
  const a = h["authorization"];
  if (typeof a === "string" && a.toLowerCase().startsWith("bearer ")) return a.slice(7);
  return undefined;
}

export function buildUpstreamHeaders(inH: IncomingHttpHeaders, cfg: ProxyConfig): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [k, v] of Object.entries(inH)) {
    const key = k.toLowerCase();
    if (v === undefined || HOP.has(key) || key === "x-api-key" || key === "authorization") continue;
    out[key] = Array.isArray(v) ? v.join(", ") : v;
  }
  if (cfg.type === "api-key") {
    out["x-api-key"] = cfg.credential;
  } else {
    out["authorization"] = `Bearer ${cfg.credential}`;
    if (cfg.oauthBeta) {
      const have = (out["anthropic-beta"] ?? "").split(",").map((s) => s.trim()).filter(Boolean);
      if (!have.includes(cfg.oauthBeta)) have.push(cfg.oauthBeta);
      out["anthropic-beta"] = have.join(",");
    }
  }
  return out;
}

export function createProxy(cfg: ProxyConfig): Server {
  const log = cfg.log ?? ((l: string) => console.log(l));
  const up = new URL(cfg.upstream);
  const doRequest = up.protocol === "https:" ? httpsRequest : httpRequest;
  return createServer((req, res) => {
    const names = Object.keys(req.headers).join(",");
    if (extractRunToken(req.headers) !== cfg.runToken) {
      log(`${req.method} ${req.url} -> 401 (bad run token) req-headers=[${names}]`);
      res.writeHead(401, { "content-type": "application/json" });
      res.end(JSON.stringify({ type: "error", error: { type: "authentication_error", message: "invalid run token" } }));
      return;
    }
    const headers = buildUpstreamHeaders(req.headers, cfg);
    headers["host"] = up.host;
    const u = doRequest(
      { protocol: up.protocol, hostname: up.hostname, port: up.port || undefined, method: req.method, path: req.url, headers },
      (ur) => {
        log(`${req.method} ${req.url} -> ${ur.statusCode} req-headers=[${names}] upstream-headers=[${Object.keys(headers).join(",")}]`);
        const rh = { ...ur.headers };
        delete rh["transfer-encoding"];
        res.writeHead(ur.statusCode ?? 502, rh);
        ur.pipe(res); // stream unchanged (SSE)
      },
    );
    u.on("error", () => {
      log(`${req.method} ${req.url} -> 502 upstream error`);
      if (!res.headersSent) res.writeHead(502);
      res.end();
    });
    req.pipe(u);
  });
}

if (import.meta.main) {
  const type = (process.env.CREDENTIAL_TYPE ?? "oauth") as CredentialType;
  const credential = process.env.REAL_CREDENTIAL ?? "";
  if (!credential) throw new Error("REAL_CREDENTIAL env var required");
  const srv = createProxy({
    upstream: process.env.UPSTREAM_URL ?? "https://api.anthropic.com",
    runToken: process.env.RUN_TOKEN ?? "run-token-dummy",
    credential,
    type,
    oauthBeta: process.env.OAUTH_BETA ?? "oauth-2025-04-20",
  });
  srv.listen(Number(process.env.PROXY_PORT ?? 8787), "127.0.0.1", () => console.log("proxy listening"));
}
