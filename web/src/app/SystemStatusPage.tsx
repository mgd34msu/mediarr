import { useQuery } from "@tanstack/react-query";
import { getSystemStatus } from "@/lib/api";

function Row({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="flex items-baseline justify-between gap-6 border-b border-line py-3 last:border-b-0">
      <dt className="text-sm text-ink-muted">{label}</dt>
      <dd className="text-right text-sm font-medium break-all">{children}</dd>
    </div>
  );
}

export function SystemStatusPage() {
  const { data, error, isPending, refetch } = useQuery({ queryKey: ["system", "status"], queryFn: ({ signal }) => getSystemStatus(signal) });

  return (
    <main className="mx-auto w-full max-w-2xl px-4 py-8 sm:px-6 sm:py-12">
      <h1 className="text-2xl font-semibold tracking-tight sm:text-3xl">System status</h1>

      {isPending && (
        <p role="status" className="mt-6 text-ink-muted">
          Loading status
        </p>
      )}

      {error && (
        <div role="alert" className="mt-6 rounded-xl border border-danger/40 bg-danger/10 p-4">
          <p className="font-medium">The server could not be reached.</p>
          <p className="mt-1 text-sm text-ink-muted">{error.message}</p>
          <button
            type="button"
            onClick={() => void refetch()}
            className="mt-3 rounded-lg bg-surface-raised px-4 py-2 text-sm font-medium outline-offset-2 hover:bg-line focus-visible:outline-2 focus-visible:outline-accent"
          >
            Try again
          </button>
        </div>
      )}

      {data && (
        <>
          {data.safeMode && (
            <div role="note" className="mt-6 rounded-xl border border-warn/40 bg-warn/10 p-4" data-testid="safe-mode-banner">
              <p className="font-medium text-warn">Safe mode is on</p>
              <p className="mt-1 text-sm text-ink-muted">
                Files, download clients and media servers are read-only. Nothing outside the application data directory is changed.
              </p>
            </div>
          )}
          <dl className="mt-6 rounded-xl border border-line bg-surface px-4 sm:px-5">
            <Row label="Application">{data.appName}</Row>
            <Row label="Version">{data.version}</Row>
            <Row label="Safe mode">{data.safeMode ? "On" : "Off"}</Row>
            {data.readOnlyServices.length > 0 && (
              <Row label="Read-only services">
                <span data-testid="read-only-services">{data.readOnlyServices.join(", ")}</span>
              </Row>
            )}
            <Row label="Started">{new Date(data.startedAt).toLocaleString()}</Row>
            <Row label="Platform">
              {data.os} / {data.arch}
            </Row>
          </dl>
        </>
      )}
    </main>
  );
}
