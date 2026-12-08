// Throwaway spike (T010): one Agent SDK call through the proxy with a dummy run token.
import { query } from "@anthropic-ai/claude-agent-sdk";

const port = process.env.PROXY_PORT ?? "8787";
const env = {
  PATH: process.env.PATH,
  HOME: process.env.HOME,
  ANTHROPIC_BASE_URL: `http://127.0.0.1:${port}`,
  ANTHROPIC_API_KEY: process.env.RUN_TOKEN ?? "run-token-dummy",
};
let text = "";
for await (const m of query({
  prompt: "Reply with the word pong.",
  options: { env, model: process.env.MODEL ?? "claude-haiku-5-5", maxTurns: 1, allowedTools: [], tools: [], settingSources: [] },
})) {
  if (m.type === "assistant") for (const b of m.message.content) if (b.type === "text") text += b.text;
  if (m.type === "result") console.log("result subtype:", m.subtype, "is_error:", m.is_error);
}
console.log("reply:", text.trim());
