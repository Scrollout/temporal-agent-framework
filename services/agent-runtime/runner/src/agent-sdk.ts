// Dev backend (RUNNER_BACKEND=agent_sdk, research R3): one model request through the Claude Agent SDK.
// Needed because a subscription token only works with real Claude Code traffic.
// No tools, no MCP servers, no settings files, no custom system prompt (SDK default only).
// Limits (contract section 4): the CLI retries on 429/529; the runner stops the retries after
// retryWindowMs. The answer has no time limit: it ends if no message arrives for idleMs. Its
// length is capped at maxAnswerTokens (CLAUDE_CODE_MAX_OUTPUT_TOKENS); a cut answer ends in an error.
import { mkdirSync } from "node:fs";
import { isAbsolute, join } from "node:path";
import { query } from "@anthropic-ai/claude-agent-sdk";
import { emit } from "./emit.ts";
import {
  CREDENTIAL_REJECTED_REASON,
  RUN_TOKEN_REJECTED_MESSAGE,
  RUN_TOKEN_REJECTED_REASON,
  RunnerError,
  idleReason,
  idleWatch,
  limitsOf,
  maxTokensReason,
  type ModelOptions,
} from "./model.ts";

/** Reasons per assistant error kind. Never includes the request, headers or the key. */
export function describeSdkError(kind: string | undefined, status?: number | null): string {
  switch (kind) {
    case "authentication_failed":
    case "oauth_org_not_allowed":
    case "account_on_hold":
    case "verification_required":
      return CREDENTIAL_REJECTED_REASON;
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

/**
 * Reason for an assistant error message. Claude Code reports the broker's run-token rejection
 * (403, contract section 3) as `authentication_failed` with the text "API Error: 403 <message>".
 */
export function describeSdkAssistantError(kind: string, text: string): string {
  return text.includes(RUN_TOKEN_REJECTED_MESSAGE)
    ? RUN_TOKEN_REJECTED_REASON
    : describeSdkError(kind);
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
  const limits = limitsOf(opts);
  const state = prepareState(opts.stateDir);
  const abort = new AbortController();
  let failure: string | undefined;
  const stop = (reason: string): void => {
    failure ??= reason;
    abort.abort();
  };
  const onStop = (): void => abort.abort();
  opts.signal?.addEventListener("abort", onStop, { once: true });
  const started = Date.now();
  let sawDelta = false;
  let lastRetry: string | undefined;
  const idle = idleWatch(limits.idleMs, () => stop(idleReason(limits.idleMs)));
  // Retry limit: applies only while the CLI retries and no text has arrived.
  const retryTimer = setTimeout(() => {
    if (!sawDelta && lastRetry !== undefined) stop(describeSdkError(lastRetry));
  }, limits.retryWindowMs);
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
    // Retry cap (contract): the first request plus at most maxRequests - 1 retries.
    CLAUDE_CODE_MAX_RETRIES: String(limits.maxRequests - 1),
    API_TIMEOUT_MS: String(limits.requestTimeoutMs),
    // Answer-token cap (contract): Claude Code sends it as `max_tokens`.
    CLAUDE_CODE_MAX_OUTPUT_TOKENS: String(limits.maxAnswerTokens),
  };
  const cut = maxTokensReason(limits.maxAnswerTokens);
  let seq = 0;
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
      // After a stop, Claude Code can still send messages until it ends: write no more output.
      if (abort.signal.aborted) continue;
      idle.touch();
      if (m.type === "stream_event") {
        const ev = m.event;
        if (ev.type === "content_block_delta" && ev.delta.type === "text_delta") {
          sawDelta = true;
          seq += 1;
          emit({ type: "chunk", seq, text: ev.delta.text });
        } else if (ev.type === "message_delta" && ev.delta.stop_reason === "max_tokens") {
          // Stop at once: Claude Code would otherwise ask the model to go on in new requests.
          stop(cut);
        }
      } else if (m.type === "system" && m.subtype === "api_retry") {
        // The CLI retries on its own. Contract: no retry on 401, at most maxRequests requests
        // (CLAUDE_CODE_MAX_RETRIES), and no retry that starts after retryWindowMs. The CLI does not
        // retry a 403, so the broker run-token rejection arrives as an assistant error (below).
        lastRetry = m.error;
        if (
          m.error === "authentication_failed" ||
          m.error_status === 401 ||
          m.error_status === 403
        ) {
          stop(describeSdkError("authentication_failed"));
        } else if (Date.now() - started + m.retry_delay_ms >= limits.retryWindowMs) {
          stop(describeSdkError(m.error));
        }
      } else if (m.type === "assistant") {
        if (m.error === "max_output_tokens") {
          stop(cut);
        } else if (m.error !== undefined) {
          failure ??= describeSdkAssistantError(m.error, textOf(m.message.content));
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
    throw new RunnerError(failure ?? describeSdkError(undefined));
  } finally {
    idle.stop();
    clearTimeout(retryTimer);
    opts.signal?.removeEventListener("abort", onStop);
  }
  if (failure !== undefined) {
    console.error("model request failed");
    throw new RunnerError(failure);
  }
}
