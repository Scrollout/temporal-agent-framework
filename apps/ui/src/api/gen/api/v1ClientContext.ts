import { type Client, type ClientOptions, getClient } from "@typespec/ts-http-runtime";

export interface V1ClientContext extends Client {}
export interface V1ClientOptions extends ClientOptions {
  endpoint?: string;
}
export function createV1ClientContext(
  endpoint: string,
  options?: V1ClientOptions,
): V1ClientContext {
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
