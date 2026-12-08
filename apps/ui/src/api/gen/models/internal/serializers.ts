import type {
  OutputChunk,
  OutputPage,
  Problem,
  Run,
  RunPage,
  RunSummary,
  StartRun,
} from "../models.js";

export function decodeBase64(value: string): Uint8Array | undefined {
  if (!value) {
    return value as any;
  }
  // Normalize Base64URL to Base64
  const base64 = value
    .replace(/-/g, "+")
    .replace(/_/g, "/")
    .padEnd(value.length + ((4 - (value.length % 4)) % 4), "=");

  return new Uint8Array(Buffer.from(base64, "base64"));
}
export function encodeUint8Array(
  value: Uint8Array | undefined | null,
  encoding: BufferEncoding,
): string | undefined {
  if (!value) {
    return value as any;
  }
  return Buffer.from(value).toString(encoding);
}
export function dateDeserializer(date?: string | null): Date {
  if (!date) {
    return date as any;
  }

  return new Date(date);
}
export function dateRfc7231Deserializer(date?: string | null): Date {
  if (!date) {
    return date as any;
  }

  return new Date(date);
}
export function dateRfc3339Serializer(date?: Date | null): string {
  if (!date) {
    return date as any;
  }

  return date.toISOString();
}
export function dateRfc7231Serializer(date?: Date | null): string {
  if (!date) {
    return date as any;
  }

  return date.toUTCString();
}
export function dateUnixTimestampSerializer(date?: Date | null): number {
  if (!date) {
    return date as any;
  }

  return Math.floor(date.getTime() / 1000);
}
export function dateUnixTimestampDeserializer(date?: number | null): Date {
  if (!date) {
    return date as any;
  }

  return new Date(date * 1000);
}
export function startPayloadToTransport(payload: StartRun) {
  return jsonStartRunToTransportTransform(payload)!;
}
export function jsonStartRunToTransportTransform(input_?: StartRun | null): any {
  if (!input_) {
    return input_ as any;
  }
  return {
    prompt: input_.prompt,
  }!;
}
export function jsonStartRunToApplicationTransform(input_?: any): StartRun {
  if (!input_) {
    return input_ as any;
  }
  return {
    prompt: input_.prompt,
  }!;
}
export function jsonRunToTransportTransform(input_?: Run | null): any {
  if (!input_) {
    return input_ as any;
  }
  return {
    id: input_.id,
    prompt: input_.prompt,
    state: input_.state,
    failureReason: input_.failureReason,
    createdAt: dateRfc3339Serializer(input_.createdAt),
    endedAt: dateRfc3339Serializer(input_.endedAt),
  }!;
}
export function jsonRunToApplicationTransform(input_?: any): Run {
  if (!input_) {
    return input_ as any;
  }
  return {
    id: input_.id,
    prompt: input_.prompt,
    state: input_.state,
    failureReason: input_.failureReason,
    createdAt: dateDeserializer(input_.createdAt)!,
    endedAt: dateDeserializer(input_.endedAt)!,
  }!;
}
export function jsonProblemToTransportTransform(input_?: Problem | null): any {
  if (!input_) {
    return input_ as any;
  }
  return {
    type: input_.type,
    title: input_.title,
    status: input_.status,
    detail: input_.detail,
  }!;
}
export function jsonProblemToApplicationTransform(input_?: any): Problem {
  if (!input_) {
    return input_ as any;
  }
  return {
    type: input_.type,
    title: input_.title,
    status: input_.status,
    detail: input_.detail,
  }!;
}
export function jsonRunPageToTransportTransform(input_?: RunPage | null): any {
  if (!input_) {
    return input_ as any;
  }
  return {
    items: jsonArrayRunSummaryToTransportTransform(input_.items),
    nextCursor: input_.nextCursor,
  }!;
}
export function jsonRunPageToApplicationTransform(input_?: any): RunPage {
  if (!input_) {
    return input_ as any;
  }
  return {
    items: jsonArrayRunSummaryToApplicationTransform(input_.items),
    nextCursor: input_.nextCursor,
  }!;
}
export function jsonArrayRunSummaryToTransportTransform(items_?: Array<RunSummary> | null): any {
  if (!items_) {
    return items_ as any;
  }
  const _transformedArray = [];

  for (const item of items_ ?? []) {
    const transformedItem = jsonRunSummaryToTransportTransform(item as any);
    _transformedArray.push(transformedItem);
  }

  return _transformedArray as any;
}
export function jsonArrayRunSummaryToApplicationTransform(items_?: any): Array<RunSummary> {
  if (!items_) {
    return items_ as any;
  }
  const _transformedArray = [];

  for (const item of items_ ?? []) {
    const transformedItem = jsonRunSummaryToApplicationTransform(item as any);
    _transformedArray.push(transformedItem);
  }

  return _transformedArray as any;
}
export function jsonRunSummaryToTransportTransform(input_?: RunSummary | null): any {
  if (!input_) {
    return input_ as any;
  }
  return {
    id: input_.id,
    state: input_.state,
    createdAt: dateRfc3339Serializer(input_.createdAt),
  }!;
}
export function jsonRunSummaryToApplicationTransform(input_?: any): RunSummary {
  if (!input_) {
    return input_ as any;
  }
  return {
    id: input_.id,
    state: input_.state,
    createdAt: dateDeserializer(input_.createdAt)!,
  }!;
}
export function jsonOutputPageToTransportTransform(input_?: OutputPage | null): any {
  if (!input_) {
    return input_ as any;
  }
  return {
    items: jsonArrayOutputChunkToTransportTransform(input_.items),
  }!;
}
export function jsonOutputPageToApplicationTransform(input_?: any): OutputPage {
  if (!input_) {
    return input_ as any;
  }
  return {
    items: jsonArrayOutputChunkToApplicationTransform(input_.items),
  }!;
}
export function jsonArrayOutputChunkToTransportTransform(items_?: Array<OutputChunk> | null): any {
  if (!items_) {
    return items_ as any;
  }
  const _transformedArray = [];

  for (const item of items_ ?? []) {
    const transformedItem = jsonOutputChunkToTransportTransform(item as any);
    _transformedArray.push(transformedItem);
  }

  return _transformedArray as any;
}
export function jsonArrayOutputChunkToApplicationTransform(items_?: any): Array<OutputChunk> {
  if (!items_) {
    return items_ as any;
  }
  const _transformedArray = [];

  for (const item of items_ ?? []) {
    const transformedItem = jsonOutputChunkToApplicationTransform(item as any);
    _transformedArray.push(transformedItem);
  }

  return _transformedArray as any;
}
export function jsonOutputChunkToTransportTransform(input_?: OutputChunk | null): any {
  if (!input_) {
    return input_ as any;
  }
  return {
    seq: input_.seq,
    text: input_.text,
  }!;
}
export function jsonOutputChunkToApplicationTransform(input_?: any): OutputChunk {
  if (!input_) {
    return input_ as any;
  }
  return {
    seq: input_.seq,
    text: input_.text,
  }!;
}
