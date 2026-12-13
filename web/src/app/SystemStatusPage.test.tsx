import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SystemStatusPage } from "./SystemStatusPage";

function renderPage() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <SystemStatusPage />
    </QueryClientProvider>,
  );
}

const status = { appName: "Mediarr", version: "9.9.9", safeMode: false, startedAt: "2026-12-13T10:00:00Z", os: "linux", arch: "x86_64" };

afterEach(() => vi.unstubAllGlobals());

describe("SystemStatusPage", () => {
  it("shows the version reported by the server", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify(status), { status: 200 })));
    renderPage();
    expect(await screen.findByText("9.9.9")).toBeInTheDocument();
    expect(screen.queryByTestId("safe-mode-banner")).not.toBeInTheDocument();
  });

  it("shows the safe mode banner when safe mode is on", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ ...status, safeMode: true }), { status: 200 })));
    renderPage();
    expect(await screen.findByTestId("safe-mode-banner")).toHaveTextContent("Safe mode is on");
  });

  it("reports a failed request and offers a retry", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ message: "database unavailable" }), { status: 503 })));
    renderPage();
    expect(await screen.findByRole("alert")).toHaveTextContent("database unavailable");
    expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
  });
});
