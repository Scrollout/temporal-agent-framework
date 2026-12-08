import { type Client, type ClientOptions, getClient } from "@typespec/ts-http-runtime";

export interface RunsClientContext extends Client {}
export interface RunsClientOptions extends ClientOptions {
  endpoint?: string;
}
export function createRunsClientContext(
  endpoint: string,
  options?: RunsClientOptions,
): RunsClientContext {
  const params: Record<string, any> = {
    endpoint: endpoint,
  };
  const resolvedEndpoint = "{endpoint}".replace(/{([^}]+)}/g, (_, key) =>
    key in params
      ? String(params[key])
      : (() => {
          throw new Error(`Missing parameter: ${key}`);
        })(),
  );
  return getClient(resolvedEndpoint, {
    ...options,
  });
}
