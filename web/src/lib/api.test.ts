import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, apiDelete, apiGet, apiPost, apiPut, apiText, apiUpload, urlBase } from "./api";

type Call = [string, RequestInit];

function mockFetch(status: number, body: unknown, statusText = "") {
  const text = body === undefined ? null : typeof body === "string" ? body : JSON.stringify(body);
  const fn = vi.fn<(url: string, init: RequestInit) => Promise<Response>>(async () => new Response(text, { status, statusText }));
  vi.stubGlobal("fetch", fn);
  return fn;
}

const call = (fn: ReturnType<typeof mockFetch>): Call => fn.mock.calls[0] as Call;

afterEach(() => {
  vi.unstubAllGlobals();
  document.head.innerHTML = "";
});

describe("api client", () => {
  it("requests under /api/v1, with the session's cookies, and returns parsed JSON", async () => {
    const fetchFn = mockFetch(200, { pong: true });
    expect(await apiGet<{ pong: boolean }>("/ping")).toEqual({ pong: true });
    const [url, init] = call(fetchFn);
    expect(url).toBe("/api/v1/ping");
    expect(init).toMatchObject({ method: "GET", credentials: "same-origin", headers: { Accept: "application/json" } });
    expect(init.body).toBeUndefined();
  });

  it("prefixes the URL base announced by the server", async () => {
    document.head.innerHTML = '<meta name="mediarr-url-base" content="/mediarr/">';
    expect(urlBase()).toBe("/mediarr");
    const fetchFn = mockFetch(200, {});
    await apiGet("/ping");
    expect(call(fetchFn)[0]).toBe("/mediarr/api/v1/ping");
  });

  it("sends what it is given as JSON", async () => {
    const posted = mockFetch(201, { id: 4, label: "kids" });
    expect(await apiPost("/tag", { label: "kids" })).toEqual({ id: 4, label: "kids" });
    expect(call(posted)[1]).toMatchObject({ method: "POST", body: '{"label":"kids"}', headers: { "Content-Type": "application/json" } });

    const put = mockFetch(200, { id: 4, label: "children" });
    await apiPut("/tag/4", { label: "children" });
    expect(call(put)[1]).toMatchObject({ method: "PUT", body: '{"label":"children"}' });
  });

  it("sends no body, and claims none, when there is nothing to send", async () => {
    const fetchFn = mockFetch(201, { id: 9 });
    await apiPost("/task/Backup/run");
    const [, init] = call(fetchFn);
    expect(init.body).toBeUndefined();
    expect(init.headers).not.toHaveProperty("Content-Type");
  });

  it("returns nothing for an answer without content", async () => {
    const fetchFn = mockFetch(204, undefined);
    expect(await apiDelete("/tag/4")).toBeUndefined();
    expect(call(fetchFn)[1]).toMatchObject({ method: "DELETE" });
    mockFetch(200, "");
    expect(await apiPost("/x")).toBeUndefined();
  });

  it("reads text as text", async () => {
    const fetchFn = mockFetch(200, "line one\nline two\n");
    expect(await apiText("/log/file/mediarr.log")).toBe("line one\nline two\n");
    expect(call(fetchFn)[1]).toMatchObject({ headers: { Accept: "text/plain" } });
  });

  it("uploads a file as the body, under the file's own type", async () => {
    const fetchFn = mockFetch(201, { id: 1, name: "b.zip" });
    const file = new Blob(["PK"], { type: "application/zip" });
    expect(await apiUpload("/backup?name=b.zip", file)).toEqual({ id: 1, name: "b.zip" });
    const [, init] = call(fetchFn);
    expect(init.body).toBe(file);
    expect(init.headers).toMatchObject({ "Content-Type": "application/zip" });
    mockFetch(201, {});
    await apiUpload("/backup?name=b", new Blob(["PK"]));
    expect(call(vi.mocked(fetch) as unknown as ReturnType<typeof mockFetch>)[1].headers).toMatchObject({ "Content-Type": "application/octet-stream" });
  });

  it("throws what the server said, with its status and its name for the error", async () => {
    mockFetch(409, { code: "conflict", message: "there is already a tag kids" });
    const error = await apiPost("/tag", { label: "kids" }).catch((e: unknown) => e);
    expect(error).toBeInstanceOf(ApiError);
    expect(error).toMatchObject({ status: 409, code: "conflict", message: "there is already a tag kids" });
  });

  it("falls back to the status when the error body is not the server's own", async () => {
    mockFetch(502, "<html>bad gateway</html>", "Bad Gateway");
    expect(await apiGet("/x").catch((e: unknown) => e)).toMatchObject({ status: 502, code: "http", message: "Bad Gateway" });
    mockFetch(503, "", "");
    expect(await apiGet("/x").catch((e: unknown) => e)).toMatchObject({ status: 503, message: "The server answered 503." });
  });

  it("says so when an answer that claims success is not the server's", async () => {
    // What a proxy or a sign-in wall in front of the server sends in its place.
    mockFetch(200, "<!doctype html><title>Sign in</title>");
    const error = await apiGet("/tag").catch((caught: unknown) => caught);
    expect(error).toBeInstanceOf(ApiError);
    expect(error).toMatchObject({ status: 200, code: "unreadable", message: "The answer was not one the server gives. Something between this page and the server may have answered in its place." });
  });

  it("says so when the server cannot be reached", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => {
        throw new TypeError("Failed to fetch");
      }),
    );
    expect(await apiGet("/x").catch((e: unknown) => e)).toMatchObject({ status: 0, code: "network", message: "The server could not be reached." });
  });

  it("lets a request that was given up on purpose end as one", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => {
        throw new DOMException("The operation was aborted.", "AbortError");
      }),
    );
    const error = await apiGet("/x", new AbortController().signal).catch((e: unknown) => e);
    expect(error).toBeInstanceOf(DOMException);
    expect(error).not.toBeInstanceOf(ApiError);
  });
});
