import { type ReactNode, useId } from "react";
import { cn } from "./cn";
import { t } from "@/lib/i18n";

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
  /** How wide the column is in a long list's table (CSS length); the one that names the row takes the rest. */
  width?: string;
}

export interface DataListProps<Row> {
  /** What the list holds, for screen readers. */
  label: string;
  columns: Column<Row>[];
  rows: Row[];
  rowKey: (row: Row) => string | number;
  /** Buttons for one row. */
  actions?: (row: Row) => ReactNode;
  /** Rows can be chosen, to act on several at once. */
  selection?: Selection<Row>;
}

export interface Selection<Row> {
  /** Keys of the rows chosen. */
  selected: ReadonlySet<string | number>;
  onChange: (selected: Set<string | number>) => void;
  /** What the box of one row says to a screen reader: "Select Nyaa". */
  label: (row: Row) => string;
}

const box = "size-5 shrink-0 cursor-pointer accent-(--color-accent)";

/**
 * The box that chooses every row shown, or none of them; it shows a dash while some are
 * chosen. Rows chosen elsewhere, on another page of the list, stay chosen.
 */
export function SelectAll<Row>({ id, label, rows, rowKey, selection }: { id?: string | undefined; label: string; rows: Row[]; rowKey: (row: Row) => string | number; selection: Selection<Row> }) {
  const keys = rows.map(rowKey);
  const chosen = keys.filter((key) => selection.selected.has(key)).length;
  return (
    <input
      id={id}
      type="checkbox"
      className={box}
      aria-label={label}
      checked={keys.length > 0 && chosen === keys.length}
      ref={(element) => {
        if (element) element.indeterminate = chosen > 0 && chosen < keys.length;
      }}
      onChange={(event) => {
        const next = new Set(selection.selected);
        for (const key of keys) {
          if (event.target.checked) next.add(key);
          else next.delete(key);
        }
        selection.onChange(next);
      }}
    />
  );
}

export function SelectRow<Row>({ row, rowKey, selection }: { row: Row; rowKey: (row: Row) => string | number; selection: Selection<Row> }) {
  const key = rowKey(row);
  return (
    <input
      type="checkbox"
      className={box}
      aria-label={selection.label(row)}
      checked={selection.selected.has(key)}
      onChange={(event) => {
        const next = new Set(selection.selected);
        if (event.target.checked) next.add(key);
        else next.delete(key);
        selection.onChange(next);
      }}
    />
  );
}

/**
 * Rows of records: a table where there is room for one, a list of cards where there is not.
 * Both are in the page so that neither size is a degraded version of the other; styles show
 * one of them.
 *
 * A name of any length fits: in the table the column that names the row gives way and breaks
 * its text wherever it must, while the other columns keep their words whole.
 */
export function DataList<Row>({ label, columns, rows, rowKey, actions, selection }: DataListProps<Row>) {
  const allId = useId();
  const primary = columns.find((column) => column.primary) ?? columns[0];
  const details = columns.filter((column) => column !== primary && column.wideOnly !== true);

  return (
    <>
      <div className="relative hidden overflow-x-auto rounded-xl border border-line bg-surface md:block">
        <table className="w-full text-start text-sm wrap-break-word" aria-label={label}>
          <thead className="border-b border-line text-ink-muted">
            <tr>
              {selection ? (
                <th scope="col" className="w-11 py-3 pe-0 ps-4">
                  <SelectAll label={t("Select all")} rows={rows} rowKey={rowKey} selection={selection} />
                </th>
              ) : null}
              {columns.map((column) => (
                <th key={column.id} scope="col" className={cn("px-4 py-3 font-medium", column.align === "end" && "text-end")}>
                  {column.header}
                </th>
              ))}
              {actions ? (
                <th scope="col" className="px-4 py-3">
                  <span className="sr-only">{t("Actions")}</span>
                </th>
              ) : null}
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr key={rowKey(row)} className="border-b border-line last:border-b-0">
                {selection ? (
                  <td className="py-2.5 pe-0 ps-4 align-middle">
                    <SelectRow row={row} rowKey={rowKey} selection={selection} />
                  </td>
                ) : null}
                {columns.map((column) => (
                  <td key={column.id} className={cn("px-4 py-2.5 align-middle", column.align === "end" && "text-end", column === primary && "font-medium wrap-anywhere")}>
                    {column.cell(row)}
                  </td>
                ))}
                {actions ? (
                  <td className="py-1 pe-2 ps-4">
                    <div className="flex justify-end gap-1">{actions(row)}</div>
                  </td>
                ) : null}
              </tr>
            ))}
          </tbody>
        </table>
      </div>

      {selection && rows.length > 0 ? (
        <div className="mb-2 flex min-h-11 items-center gap-3 px-4 text-sm md:hidden">
          <SelectAll id={`${allId}-cards`} label={t("Select all")} rows={rows} rowKey={rowKey} selection={selection} />
          <label htmlFor={`${allId}-cards`} aria-hidden="true" className="cursor-pointer">
            {t("Select all")}
          </label>
        </div>
      ) : null}
      <ul className="flex flex-col gap-2 md:hidden" aria-label={label}>
        {rows.map((row) => (
          <li key={rowKey(row)} className="rounded-xl border border-line bg-surface p-4">
            <div className="flex flex-wrap items-start justify-between gap-2">
              {selection ? (
                <span className="-my-2.5 -ms-1 flex size-11 shrink-0 items-center justify-center">
                  <SelectRow row={row} rowKey={rowKey} selection={selection} />
                </span>
              ) : null}
              <div className="min-w-0 flex-1 basis-20 font-medium">{primary ? primary.cell(row) : null}</div>
              {actions ? <div className="-my-2 -me-2 ms-auto flex max-w-full flex-wrap justify-end gap-1">{actions(row)}</div> : null}
            </div>
            {details.length > 0 ? (
              <dl className="mt-2 grid grid-cols-[fit-content(50%)_1fr] gap-x-4 gap-y-1 text-sm">
                {details.map((column) => (
                  <div key={column.id} className="contents">
                    <dt className="text-ink-muted wrap-anywhere">{column.header}</dt>
                    <dd className="min-w-0 text-end">{column.cell(row)}</dd>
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
