/**
 * A read-only table of rows (R7.4's Files view, mockups 07-09): a header of
 * column labels, one row per item, numeric columns in tabular figures. Rows
 * carry whatever `data-*` attributes the caller gives them; the table draws,
 * it computes nothing.
 */
import type { ReactNode } from "react";
import "./table.css";

export interface DataColumn<R> {
  key: string;
  label: string;
  numeric?: boolean | undefined;
  /** CSS width of the column (`28%`, `120px`). */
  width?: string | undefined;
  render: (row: R) => ReactNode;
}

export interface DataTableProps<R> {
  /** Accessible name of the table. */
  label: string;
  columns: readonly DataColumn<R>[];
  rows: readonly R[];
  rowKey: (row: R) => string;
  /** Attributes of each row (`data-testid`, `data-*`). */
  rowAttrs?: ((row: R) => Record<string, string | number | undefined>) | undefined;
  /** Attributes of the table element. */
  attrs?: Record<string, string | number | undefined> | undefined;
  /** Rows more compact (a list under a preview). */
  dense?: boolean | undefined;
  className?: string | undefined;
}

export function DataTable<R>({ label, columns, rows, rowKey, rowAttrs, attrs, dense = false, className }: DataTableProps<R>) {
  return (
    <div className={className ? `rw-ui-table ${className}` : "rw-ui-table"} data-dense={dense ? "true" : undefined}>
      <table aria-label={label} {...attrs}>
        <colgroup>
          {columns.map((c) => (
            <col key={c.key} style={c.width === undefined ? undefined : { width: c.width }} />
          ))}
        </colgroup>
        <thead>
          <tr>
            {columns.map((c) => (
              <th key={c.key} scope="col" data-numeric={c.numeric ? "true" : undefined} data-col={c.key}>
                {c.label}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr key={rowKey(r)} {...rowAttrs?.(r)}>
              {columns.map((c) => (
                <td key={c.key} data-numeric={c.numeric ? "true" : undefined} data-col={c.key}>
                  <span className="rw-ui-table__cell">{c.render(r)}</span>
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
