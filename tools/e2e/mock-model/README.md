# mock-model

Test-only mock of the Anthropic Messages API. Stands in for the real model behind the credential-broker in e2e, Playwright, and runner tests.

**It records request headers, including credentials. Never deploy it to prod.** It refuses to start unless `MOCK_MODEL_ALLOW=1`.

## Config (environment)

| Variable                    | Required | Default        | Meaning                       |
| --------------------------- | -------- | -------------- | ----------------------------- |
| `MOCK_MODEL_ALLOW`          | yes      | none           | Must be `1`                   |
| `MOCK_MODEL_LISTEN_HOST`    | yes      | none           | e.g. `127.0.0.1`              |
| `MOCK_MODEL_LISTEN_PORT`    | yes      | none           | e.g. `8089`                   |
| `MOCK_MODEL_TEXT`           | no       | fixed sentence | Answer text                   |
| `MOCK_MODEL_CHUNKS`         | no       | `5`            | Number of `text_delta` events |
| `MOCK_MODEL_CHUNK_DELAY_MS` | no       | `20`           | Delay before each part        |

## Endpoints

- `POST /v1/messages`: SSE if `"stream": true`, else a JSON message. Other paths → 404.
- `GET /healthz` → `{"status":"ok"}`.
- `GET /_mock/requests`: recorded requests (`time`, `method`, `path`, `headers`, `bodyBytes`, `bodySha256`). Control calls are not recorded.
- `DELETE /_mock/requests`: clear the log.
- `POST /_mock/rate-limit` `{count, retryAfterSeconds?}`: next `count` messages requests → 429 with `retry-after`.
- `POST /_mock/fail` `{count, status, retryAfterSeconds?}`: same for `status` 401, 429, or 529.
- `POST /_mock/reply` `{text?, chunks?, chunkDelayMs?}`: change the answer (e.g. long answer to stop mid-run).
- `DELETE /_mock/behavior`: clear queued failures and reset the answer.

## Run and test

```bash
MOCK_MODEL_ALLOW=1 MOCK_MODEL_LISTEN_HOST=127.0.0.1 MOCK_MODEL_LISTEN_PORT=8089 npm start
npm run lint && npm test
```
