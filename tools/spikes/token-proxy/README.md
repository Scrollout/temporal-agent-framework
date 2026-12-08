# Token proxy spike (T010)

Throwaway spike. Proves a reverse proxy can swap a dummy run token for a real Claude credential for one Agent SDK call. See research R4 in `specs/001-tracer-bullet/research.md`.

## Test (no credential needed)

    node --test proxy.test.ts

## Live run (subscription token)

1. Run `claude setup-token` in your own terminal. Copy the token.
2. Save it: `mkdir -p ~/.config/temporal-dev && install -m 600 /dev/null ~/.config/temporal-dev/oauth-token`, then paste the token into that file.
3. `npm install` in this directory.
4. Terminal A: `REAL_CREDENTIAL="$(cat ~/.config/temporal-dev/oauth-token)" CREDENTIAL_TYPE=oauth node proxy.ts`
5. Terminal B: `node client.ts` (expects `reply: pong`).

For an API key: `CREDENTIAL_TYPE=api-key REAL_CREDENTIAL="$ANTHROPIC_API_KEY_DEV" node proxy.ts`.

Env: `PROXY_PORT` (8787), `UPSTREAM_URL` (https://api.anthropic.com), `RUN_TOKEN` (run-token-dummy), `OAUTH_BETA` (oauth-2025-04-20), `MODEL` (claude-haiku-5-5).

The proxy logs method, path, status, and header names only. Never commit tokens.
