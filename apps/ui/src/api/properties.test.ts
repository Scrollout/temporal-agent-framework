// Property tests (fast-check): the randomUUID fallback and the Problem type guard.
import * as fc from "fast-check";
import { describe, expect, it } from "vitest";
import { ensureRandomUUID, isProblem } from "./client.js";

const UUID_V4 = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

describe("ensureRandomUUID fallback", () => {
  it("gives a version 4 UUID for any 16 random bytes", () => {
    fc.assert(
      fc.property(fc.uint8Array({ minLength: 16, maxLength: 16 }), (bytes) => {
        const cryptoObj: Parameters<typeof ensureRandomUUID>[0] = {
          getRandomValues: <T extends ArrayBufferView | null>(array: T): T => {
            if (array instanceof Uint8Array) array.set(bytes);
            return array;
          },
        };
        ensureRandomUUID(cryptoObj);
        expect(cryptoObj.randomUUID?.()).toMatch(UUID_V4);
      }),
    );
  });
});

describe("isProblem", () => {
  const problem = fc.record(
    { type: fc.string(), title: fc.string(), status: fc.integer(), detail: fc.string() },
    { requiredKeys: ["type", "title", "status"] },
  );

  it("accepts any Problem, also with extra fields", () => {
    fc.assert(
      fc.property(problem, fc.dictionary(fc.string(), fc.jsonValue()), (p, extra) => {
        expect(isProblem({ ...extra, ...p })).toBe(true);
      }),
    );
  });

  it("refuses a Problem with a missing or mistyped required field", () => {
    const field = fc.constantFrom("type", "title", "status");
    const wrong = fc.oneof(
      fc.constant(undefined),
      fc.boolean(),
      fc.constant(null),
      fc.array(fc.integer()),
    );
    fc.assert(
      fc.property(problem, field, wrong, (p, name, value) => {
        expect(isProblem({ ...p, [name]: value })).toBe(false);
      }),
    );
  });

  it("refuses anything that is not an object", () => {
    fc.assert(
      fc.property(
        fc.oneof(
          fc.string(),
          fc.integer(),
          fc.boolean(),
          fc.constant(null),
          fc.constant(undefined),
        ),
        (v) => {
          expect(isProblem(v)).toBe(false);
        },
      ),
    );
  });
});
