// Property tests (fast-check): generated inputs for the config parser and the error mapper.
import { APIConnectionError, APIError } from "@anthropic-ai/sdk";
import * as fc from "fast-check";
import { describe, expect, it } from "vitest";
import { parseConfig } from "../src/config.ts";
import {
  CREDENTIAL_REJECTED_REASON,
  RUN_TOKEN_REJECTED_REASON,
  describeError,
} from "../src/model.ts";

const base = {
  RUN_ID: "r1",
  RUN_PROMPT: "p",
  ANTHROPIC_BASE_URL: "http://b",
  ANTHROPIC_API_KEY: "k",
  RUNNER_MODEL: "m",
  RUNNER_BACKEND: "messages_api",
};

describe("parseConfig limits", () => {
  // Limits with no cross rule (the idle timeout must exceed the retry window).
  const names = ["RUNNER_MAX_REQUESTS", "RUNNER_MAX_ANSWER_TOKENS"] as const;

  it("accepts a whole number above 0 and keeps its value", () => {
    fc.assert(
      fc.property(
        fc.constantFrom(...names),
        fc.integer({ min: 1, max: Number.MAX_SAFE_INTEGER }),
        (name, n) => {
          const r = parseConfig({ ...base, [name]: String(n) });
          expect(r.ok).toBe(true);
          const limits = r.ok ? r.config.limits : undefined;
          expect(
            name === "RUNNER_MAX_REQUESTS" ? limits?.maxRequests : limits?.maxAnswerTokens,
          ).toBe(n);
        },
      ),
    );
  });

  it("refuses any other non-empty value and names the variable", () => {
    const notWhole = fc
      .string({ minLength: 1 })
      .filter((v) => !/^[0-9]+$/.test(v) || !(Number(v) > 0 && Number.isSafeInteger(Number(v))));
    fc.assert(
      fc.property(fc.constantFrom(...names), notWhole, (name, v) => {
        const r = parseConfig({ ...base, [name]: v });
        expect(r.ok).toBe(false);
        expect(!r.ok && r.reason).toContain(name);
      }),
    );
  });
});

describe("describeError", () => {
  const fixed = [CREDENTIAL_REJECTED_REASON, RUN_TOKEN_REJECTED_REASON];
  const patterns = [
    /^model rate limit or overload \(HTTP (429|529)\) persisted after retries: try again later$/,
    /^model request failed \(HTTP \d+\)$/,
  ];
  const known = (s: string) => fixed.includes(s) || patterns.some((r) => r.test(s));

  it("never includes the message, the body or the headers of an API error", () => {
    const secret = fc.stringMatching(/^[A-Za-z0-9]{12,40}$/).map((s) => `sk-ant-${s}`);
    fc.assert(
      fc.property(fc.integer({ min: 100, max: 599 }), secret, (status, key) => {
        const e = new APIError(
          status,
          { error: { message: key } },
          `request with ${key} failed`,
          new Headers({ "x-api-key": key }),
        );
        const reason = describeError(e);
        expect(reason).not.toContain(key);
        expect(known(reason)).toBe(true);
      }),
    );
  });

  it("maps any other thrown value to a fixed reason", () => {
    fc.assert(
      fc.property(fc.anything(), (value) => {
        expect(describeError(value)).toBe("model request failed");
      }),
    );
    expect(describeError(new APIConnectionError({ message: "x" }))).toBe(
      "upstream unreachable: the credential broker did not answer",
    );
  });
});
