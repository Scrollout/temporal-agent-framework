import { describe, expect, it } from "vitest";
import { ensureRandomUUID } from "../src/api/client.js";

const UUID_V4 = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
type CryptoLike = Pick<Crypto, "getRandomValues"> & Partial<Pick<Crypto, "randomUUID">>;
const getRandomValues: Crypto["getRandomValues"] = (array) =>
  globalThis.crypto.getRandomValues(array);
const native: Crypto["randomUUID"] = () => "00000000-0000-4000-8000-000000000000";

describe("ensureRandomUUID", () => {
  it("adds randomUUID where the page is not a secure context (plain http, not localhost)", () => {
    // Browsers expose crypto.randomUUID only in secure contexts; getRandomValues always.
    const insecure: CryptoLike = { getRandomValues };
    ensureRandomUUID(insecure);
    expect(typeof insecure.randomUUID).toBe("function");
    const a = insecure.randomUUID?.();
    const b = insecure.randomUUID?.();
    expect(a).toMatch(UUID_V4);
    expect(b).toMatch(UUID_V4);
    expect(a).not.toBe(b);
  });

  it("keeps the native randomUUID", () => {
    const secure: CryptoLike = { getRandomValues, randomUUID: native };
    ensureRandomUUID(secure);
    expect(secure.randomUUID).toBe(native);
  });
});
