import { t } from "@/lib/i18n";
// Access to the Mediarr HTTP API. Every request the interface makes goes through here.

/** A request the server refused, or that never reached it. */
export class ApiError extends Error {
  constructor(
    /** HTTP status; 0 when no answer came. */
    readonly status: number,
    /** The server's name for the kind of error: `not_found`, `invalid`, `conflict`, `safe_mode`, `refused`, `internal`; `network` when no answer came, `unreadable` when the answer was not the server's. */
    readonly code: string,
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

interface Send {
  method: "GET" | "POST" | "PUT" | "DELETE";
  /** Sent as JSON. */
  json?: unknown;
  /** Sent as it is. */
  raw?: Blob;
  accept: string;
  signal?: AbortSignal | undefined;
}

async function send(path: string, { method, json, raw, accept, signal }: Send): Promise<Response> {
  const headers: Record<string, string> = { Accept: accept };
  let body: BodyInit | undefined;
  if (raw !== undefined) {
    headers["Content-Type"] = raw.type || "application/octet-stream";
    body = raw;
  } else if (json !== undefined) {
    headers["Content-Type"] = "application/json";
    body = JSON.stringify(json);
  }

  let response: Response;
  try {
    response = await fetch(`${urlBase()}/api/v1${path}`, {
      method,
      headers,
      credentials: "same-origin",
      ...(body === undefined ? {} : { body }),
      ...(signal ? { signal } : {}),
    });
  } catch (cause) {
    // A request given up on purpose is not a failure to report.
    if (cause instanceof DOMException && cause.name === "AbortError") throw cause;
    throw new ApiError(0, "network", t("The server could not be reached."));
  }
  if (response.ok) return response;

  let code = "http";
  let message = response.statusText || t("The server answered {status}.", { status: response.status });
  try {
    const answer = (await response.json()) as { code?: unknown; message?: unknown };
    if (typeof answer.code === "string") code = answer.code;
    if (typeof answer.message === "string" && answer.message !== "") message = answer.message;
  } catch {
    // Not a JSON error body, as from a proxy in front of the server: the status says what there is to say.
  }
  throw new ApiError(response.status, code, message);
}

/** The JSON a response carries; nothing for a response without content. */
async function parsed<T>(response: Response): Promise<T> {
  if (response.status === 204) return undefined as T;
  const text = await response.text();
  if (text === "") return undefined as T;
  try {
    return JSON.parse(text) as T;
  } catch {
    // A page of a proxy or a sign-in wall, answered with 200 in the server's place.
    throw new ApiError(response.status, "unreadable", t("The answer was not one the server gives. Something between this page and the server may have answered in its place."));
  }
}

const JSON_TYPE = "application/json";

export async function apiGet<T>(path: string, signal?: AbortSignal): Promise<T> {
  return parsed<T>(await send(path, { method: "GET", accept: JSON_TYPE, signal }));
}

/** `signal` is for a POST that only reads, such as a search made by a query. */
export async function apiPost<T = void>(path: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  return parsed<T>(await send(path, { method: "POST", json: body, accept: JSON_TYPE, signal }));
}

export async function apiPut<T = void>(path: string, body: unknown): Promise<T> {
  return parsed<T>(await send(path, { method: "PUT", json: body, accept: JSON_TYPE }));
}

/** `body` is for a delete of several things at once, which names them in the body. */
export async function apiDelete<T = void>(path: string, body?: unknown): Promise<T> {
  return parsed<T>(await send(path, { method: "DELETE", json: body, accept: JSON_TYPE }));
}

/** A resource the server sends as text, such as a log file. */
export async function apiText(path: string, signal?: AbortSignal): Promise<string> {
  return (await send(path, { method: "GET", accept: "text/plain", signal })).text();
}

/** Sends a file as the body of a request. */
export async function apiUpload<T>(path: string, file: Blob): Promise<T> {
  return parsed<T>(await send(path, { method: "POST", raw: file, accept: JSON_TYPE }));
}
