// Typed access to the Mediarr HTTP API.

export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

/** Base path the app is served under (URL base), without a trailing slash. */
export function urlBase(): string {
  const base = document.querySelector('meta[name="mediarr-url-base"]')?.getAttribute("content") ?? "";
  return base.replace(/\/$/, "");
}

export async function apiGet<T>(path: string, signal?: AbortSignal): Promise<T> {
  const response = await fetch(`${urlBase()}/api/v1${path}`, {
    headers: { Accept: "application/json" },
    credentials: "same-origin",
    ...(signal ? { signal } : {}),
  });
  if (!response.ok) {
    let message = response.statusText;
    try {
      const body = (await response.json()) as { message?: string };
      if (body.message) message = body.message;
    } catch {
      // Non-JSON error body: keep the status text.
    }
    throw new ApiError(response.status, message);
  }
  return (await response.json()) as T;
}

export interface SystemStatus {
  appName: string;
  version: string;
  safeMode: boolean;
  /** Services this server may only read from, whatever its settings say. */
  readOnlyServices: string[];
  startedAt: string;
  os: string;
  arch: string;
}

export const getSystemStatus = (signal?: AbortSignal) => apiGet<SystemStatus>("/system/status", signal);
