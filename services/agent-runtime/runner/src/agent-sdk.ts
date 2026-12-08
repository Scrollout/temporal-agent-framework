// Dev backend (RUNNER_BACKEND=agent_sdk, research R3): one model request through the Claude Agent SDK.
// Needed because a subscription token only works with real Claude Code traffic.
// No tools, no MCP servers, no settings files, no custom system prompt (SDK default only).
import { mkdirSync } from "node:fs";
import { isAbsolute, join } from "node:path";
import { query } from "@anthropic-ai/claude-agent-sdk";
import { emit } from "./emit.ts";
import { MAX_REQUESTS, MAX_TOTAL_MS, RunnerError, type ModelOptions } from "./model.ts";

/** Reasons per assistant error kind. Never includes the request, headers or the key. */
export function describeSdkError(kind: string | undefined, status?: number | null): string {
  switch (kind) {
    case "authentication_failed":
    case "oauth_org_not_allowed":
    case "account_on_hold":
    case "verification_required":
      return "model credential rejected (HTTP 401): renew the credential and start a new run";
    case "rate_limit":
      return "model rate limit or overload (HTTP 429) persisted after retries: try again later";
    case "overloaded":
      return "model rate limit or overload (HTTP 529) persisted after retries: try again later";
    default:
      return status === undefined || status === null
        ? "model request failed"
        : `model request failed (HTTP ${status})`;
  }
}

/** Claude Code state goes under RUNNER_STATE_DIR (a writable volume): config, state and temp files. */
function prepareState(stateDir: string | undefined): { config: string; tmp: string } {
  if (stateDir === undefined || !isAbsolute(stateDir)) {
    throw new RunnerError("RUNNER_STATE_DIR must be an absolute path for the agent_sdk backend");
  }
  const config = join(stateDir, "config");
  const tmp = join(stateDir, "tmp");
  try {
    mkdirSync(config, { recursive: true });
    mkdirSync(tmp, { recursive: true });
  } catch {
    throw new RunnerError("cannot create the state directories in RUNNER_STATE_DIR");
  }
  return { config, tmp };
}

function textOf(content: readonly { type: string }[]): string {
  let out = "";
  for (const b of content)
    if (b.type === "text" && "text" in b && typeof b.text === "string") out += b.text;
  return out;
}

export async function streamAnswerSdk(opts: ModelOptions): Promise<void> {
  const state = prepareState(opts.stateDir);
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), MAX_TOTAL_MS);
  // Explicit minimal env: the spawned Claude Code never inherits the runner env.
  const env: Record<string, string> = {
    PATH: process.env["PATH"] ?? "/usr/local/bin:/usr/bin:/bin",
    CLAUDE_CONFIG_DIR: state.config,
    CLAUDE_CODE_TMPDIR: state.tmp,
    CLAUDE_CODE_SKIP_PROMPT_HISTORY: "1",
    ANTHROPIC_API_KEY: opts.apiKey,
    ANTHROPIC_BASE_URL: opts.baseUrl,
    CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1",
    DISABLE_TELEMETRY: "1",
    DISABLE_AUTOUPDATER: "1",
    DISABLE_ERROR_REPORTING: "1",
    DISABLE_FEEDBACK_COMMAND: "1",
    CLAUDE_CODE_DISABLE_AUTO_MEMORY: "1",
    CLAUDE_CODE_DISABLE_CLAUDE_MDS: "1",
    // Retry cap (contract): the first request plus at most MAX_REQUESTS - 1 retries.
    CLAUDE_CODE_MAX_RETRIES: String(MAX_REQUESTS - 1),
    API_TIMEOUT_MS: "30000",
  };
  let seq = 0;
  let sawDelta = false;
  let failure: string | undefined;
  let lastRetry: string | undefined;
  const abortReason = (): string => {
    if (!abort.signal.aborted) return describeSdkError(undefined);
    return lastRetry === undefined ? "model request timed out" : describeSdkError(lastRetry);
  };
  try {
    const q = query({
      prompt: opts.prompt,
      options: {
        env,
        model: opts.model,
        cwd: state.tmp,
        abortController: abort,
        maxTurns: 1,
        tools: [],
        allowedTools: [],
        mcpServers: {},
        strictMcpConfig: true,
        settingSources: [],
        persistSession: false,
        permissionMode: "dontAsk",
        includePartialMessages: true,
        stderr: () => {
          // Claude Code stderr is dropped: it can carry request details. Reasons come from messages.
        },
      },
    });
    for await (const m of q) {
      if (m.type === "stream_event") {
        const ev = m.event;
        if (ev.type === "content_block_delta" && ev.delta.type === "text_delta") {
          sawDelta = true;
          seq += 1;
          emit({ type: "chunk", seq, text: ev.delta.text });
        }
      } else if (m.type === "system" && m.subtype === "api_retry") {
        // The CLI retries on its own. Contract: no retry on 401, and no more than MAX_REQUESTS requests.
        lastRetry = m.error;
        if (
          m.error === "authentication_failed" ||
          m.error_status === 401 ||
          m.error_status === 403
        ) {
          failure ??= describeSdkError("authentication_failed");
          abort.abort();
        }
      } else if (m.type === "assistant") {
        if (m.error !== undefined) {
          failure ??= describeSdkError(m.error);
        } else if (!sawDelta) {
          const t = textOf(m.message.content);
          if (t !== "") {
            seq += 1;
            emit({ type: "chunk", seq, text: t });
          }
        }
      } else if (m.type === "result" && (m.is_error || m.subtype !== "success")) {
        failure ??= describeSdkError(undefined);
      }
    }
  } catch (e) {
    console.error(`model request failed: ${e instanceof Error ? e.name : "unknown error"}`);
    throw new RunnerError(failure ?? abortReason());
  } finally {
    clearTimeout(timer);
  }
  if (abort.signal.aborted && failure === undefined) throw new RunnerError(abortReason());
  if (failure !== undefined) {
    console.error("model request failed");
    throw new RunnerError(failure);
  }
}
