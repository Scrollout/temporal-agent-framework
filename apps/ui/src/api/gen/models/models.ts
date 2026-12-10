/**
 * A sequence of textual characters.
 */
export type String = string;
export interface StartRun {
  prompt: string;
}
export interface Run {
  id: string;
  prompt: string;
  state: RunState;
  failureReason?: string;
  createdAt: Date;
  endedAt?: Date;
}
export enum RunState {
  Running = "running",
  Completed = "completed",
  Stopped = "stopped",
  Failed = "failed",
}
/**
 * An instant in coordinated universal time (UTC)"
 */
export type UtcDateTime = Date;
export interface Problem {
  type: string;
  title: string;
  status: number;
  detail?: string;
}
/**
 * A 32-bit integer. (`-2,147,483,648` to `2,147,483,647`)
 */
export type Int32 = number;
/**
 * A 64-bit integer. (`-9,223,372,036,854,775,808` to `9,223,372,036,854,775,807`)
 */
export type Int64 = bigint;
/**
 * A whole number. This represent any `integer` value possible.
 * It is commonly represented as `BigInteger` in some languages.
 */
export type Integer = number;
/**
 * A numeric type
 */
export type Numeric = number;
export interface RunPage {
  items: Array<RunSummary>;
  nextCursor?: string;
}
export interface RunSummary {
  id: string;
  state: RunState;
  createdAt: Date;
}
export interface OutputPage {
  items: Array<OutputChunk>;
}
export interface OutputChunk {
  seq: bigint;
  text: string;
}
