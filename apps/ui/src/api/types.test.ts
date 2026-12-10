import { expectTypeOf, it } from "vitest";
import {
  type OutputPage,
  type Problem,
  type Run,
  type RunPage,
  type RunsClient,
} from "./client.js";

it("exposes no any", () => {
  expectTypeOf<Awaited<ReturnType<RunsClient["start"]>>>().toEqualTypeOf<Run | Problem>();
  expectTypeOf<Awaited<ReturnType<RunsClient["get"]>>>().toEqualTypeOf<Run | Problem>();
  expectTypeOf<Awaited<ReturnType<RunsClient["list"]>>>().toEqualTypeOf<RunPage | Problem>();
  expectTypeOf<Awaited<ReturnType<RunsClient["stop"]>>>().toEqualTypeOf<Run | Problem>();
  expectTypeOf<Awaited<ReturnType<RunsClient["output"]>>>().toEqualTypeOf<OutputPage | Problem>();
  expectTypeOf<Run["createdAt"]>().toEqualTypeOf<Date>();
  expectTypeOf<Awaited<ReturnType<RunsClient["events"]>>>().toEqualTypeOf<string | Problem>();
});

// Compile-time negative controls; never called.
export function negatives(c: RunsClient, r: Run) {
  // @ts-expect-error start needs a StartRun, not a number
  void c.start(1);
  // @ts-expect-error id is a string, not a number
  const n: number = r.id;
  return n;
}
