import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, apiGet, getSystemStatus, urlBase } from "./api";

function mockFetch(status: number, body: unknown, statusText = "") {
  const fn = vi.fn(async () => new Response(typeof body === "string" ? body : JSON.stringify(body), { status, statusText }));
  vi.stubGlobal("fetch", fn);
  return fn;
}

afterEach(() => {
  vi.unstubAllGlobals();
  document.head.innerHTML = "";
});

describe("api client", () => {
  it("requests under /api/v1 and returns parsed JSON", async () => {
    const fetchFn = mockFetch(200, { appName: "Mediarr", version: "0.1.0", safeMode: true, startedAt: "x", os: "linux", arch: "x86_64" });
    const status = await getSystemStatus();
    expect(status.safeMode).toBe(true);
    expect(fetchFn).toHaveBeenCalledWith("/api/v1/system/status", expect.objectContaining({ credentials: "same-origin" }));
  });

  it("prefixes the URL base announced by the server", async () => {
    document.head.innerHTML = '<meta name="mediarr-url-base" content="/mediarr/">';
    expect(urlBase()).toBe("/mediarr");
    const fetchFn = mockFetch(200, {});
    await apiGet("/ping");
    expect(fetchFn).toHaveBeenCalledWith("/mediarr/api/v1/ping", expect.anything());
  });

  it("throws ApiError with the server message", async () => {
    mockFetch(404, { message: "no such resource" });
    await expect(apiGet("/nope")).rejects.toMatchObject({ status: 404, message: "no such resource" });
  });

  it("falls back to the status text when the error body is not JSON", async () => {
    mockFetch(502, "<html>bad gateway</html>", "Bad Gateway");
    const err = await apiGet("/x").catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect((err as ApiError).message).toBe("Bad Gateway");
  });
});
