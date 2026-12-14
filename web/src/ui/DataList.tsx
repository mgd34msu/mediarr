import type { ReactNode } from "react";
import { cn } from "./cn";

export interface Column<Row> {
  /** Stable name of the column. */
  id: string;
  header: string;
  cell: (row: Row) => ReactNode;
  /** The column that names the row; it leads the card on a phone. */
  primary?: boolean;
  align?: "start" | "end";
  /** Left out on a phone, where every line counts. */
  wideOnly?: boolean;
}

export interface DataListProps<Row> {
  /** What the list holds, for screen readers. */
  label: string;
  columns: Column<Row>[];
  rows: Row[];
  rowKey: (row: Row) => string | number;
  /** Buttons for one row. */
  actions?: (row: Row) => ReactNode;
}

/**
 * Rows of records: a table where there is room for one, a list of cards where there is not.
 * Both are in the page so that neither size is a degraded version of the other; styles show
 * one of them.
 *
 * A name of any length fits: in the table the column that names the row gives way and breaks
 * its text wherever it must, while the other columns keep their words whole.
 */
export function DataList<Row>({ label, columns, rows, rowKey, actions }: DataListProps<Row>) {
  const primary = columns.find((column) => column.primary) ?? columns[0];
  const details = columns.filter((column) => column !== primary && column.wideOnly !== true);

  return (
    <>
      <div className="hidden overflow-x-auto rounded-xl border border-line bg-surface md:block">
        <table className="w-full text-left text-sm wrap-break-word" aria-label={label}>
          <thead className="border-b border-line text-ink-muted">
            <tr>
              {columns.map((column) => (
                <th key={column.id} scope="col" className={cn("px-4 py-3 font-medium", column.align === "end" && "text-right")}>
                  {column.header}
                </th>
              ))}
              {actions ? (
                <th scope="col" className="px-4 py-3">
                  <span className="sr-only">Actions</span>
                </th>
              ) : null}
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr key={rowKey(row)} className="border-b border-line last:border-b-0">
                {columns.map((column) => (
                  <td key={column.id} className={cn("px-4 py-2.5 align-middle", column.align === "end" && "text-right", column === primary && "font-medium wrap-anywhere")}>
                    {column.cell(row)}
                  </td>
                ))}
                {actions ? (
                  <td className="py-1 pr-2 pl-4">
                    <div className="flex justify-end gap-1">{actions(row)}</div>
                  </td>
                ) : null}
              </tr>
            ))}
          </tbody>
        </table>
      </div>

      <ul className="flex flex-col gap-2 md:hidden" aria-label={label}>
        {rows.map((row) => (
          <li key={rowKey(row)} className="rounded-xl border border-line bg-surface p-4">
            <div className="flex items-start justify-between gap-2">
              <div className="min-w-0 flex-1 font-medium">{primary ? primary.cell(row) : null}</div>
              {actions ? <div className="-my-2 -mr-2 flex shrink-0 gap-1">{actions(row)}</div> : null}
            </div>
            {details.length > 0 ? (
              <dl className="mt-2 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
                {details.map((column) => (
                  <div key={column.id} className="contents">
                    <dt className="text-ink-muted">{column.header}</dt>
                    <dd className="min-w-0 text-right">{column.cell(row)}</dd>
                  </div>
                ))}
              </dl>
            ) : null}
          </li>
        ))}
      </ul>
    </>
  );
}
