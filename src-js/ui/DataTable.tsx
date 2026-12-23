// A table that sorts on a heading click, filters on a row of boxes under the headings, marks a selected row and scrolls it into
// view: the viewer's rooms grid look (`data-table.css`) and rule (`sortFilter.ts`). The blueprints page's item table and its
// compare room table are this; the rooms grid keeps its own because it is windowed.

import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import { filterAndSort, type Column, type SortState } from "./sortFilter.js";

export interface DataColumn<T> extends Column<T> {
  label: string;
  /** Hover text for the heading. */
  title?: string;
  /** What the cell shows when it is not the plain text. */
  render?(row: T): ReactNode;
}

export interface DataTableProps<T> {
  rows: readonly T[];
  columns: readonly DataColumn<T>[];
  rowKey(row: T): string;
  isSelected(row: T): boolean;
  onPick(row: T, e: { shiftKey: boolean; ctrlKey: boolean; metaKey: boolean }): void;
  /** More classes on a row (`excluded`). */
  rowClass?(row: T): string;
  /** What the bar says before the count, and the buttons after it. */
  title: string;
  note?: string;
  actions?: ReactNode;
  noun: string;
  className?: string;
  /** Changes when the selection does, so a row picked elsewhere scrolls into view. */
  selectionKey: unknown;
}

export function DataTable<T>({ rows, columns, rowKey, isSelected, onPick, rowClass, title, note, actions, noun, className, selectionKey }: DataTableProps<T>) {
  const [filters, setFilters] = useState<ReadonlyMap<string, string>>(new Map());
  const [sort, setSort] = useState<SortState>({ key: null, asc: true });
  const body = useRef<HTMLTableSectionElement>(null);
  const shown = useMemo(() => filterAndSort(rows, columns, filters, sort), [rows, columns, filters, sort]);
  // nearest: a row picked here does not move
  useEffect(() => {
    body.current?.querySelector("tr.selected")?.scrollIntoView({ block: "nearest" });
  }, [selectionKey]);
  return (
    <section className={className} aria-label={title}>
      <div className="dataBar">
        <strong>{title}</strong>
        {note ? <span>{note}</span> : null}
        <button type="button" title="Clear all column filters" disabled={filters.size === 0} onClick={() => setFilters(new Map())}>
          Clear filters
        </button>
        {actions}
        <span className="count">{shown.length === rows.length ? `${rows.length} ${noun}` : `${shown.length} of ${rows.length} ${noun}`}</span>
      </div>
      <div className="dataScroll">
        <table className="dataTable">
          <thead>
            <tr className="names">
              {columns.map((c) => (
                <th
                  key={c.key}
                  className={sort.key === c.key ? `sorted${sort.asc ? " asc" : ""}` : ""}
                  {...(c.title && { title: c.title })}
                  onClick={() => setSort(sort.key === c.key ? { key: c.key, asc: !sort.asc } : { key: c.key, asc: true })}
                >
                  {c.label}
                </th>
              ))}
            </tr>
            <tr className="filters">
              {columns.map((c) => (
                <th key={c.key}>
                  <input
                    value={filters.get(c.key) ?? ""}
                    placeholder="filter"
                    onChange={(e) => {
                      const next = new Map(filters);
                      const v = e.target.value.trim().toLowerCase();
                      if (v) next.set(c.key, v);
                      else next.delete(c.key);
                      setFilters(next);
                    }}
                  />
                </th>
              ))}
            </tr>
          </thead>
          <tbody ref={body}>
            {shown.map((r) => (
              <tr key={rowKey(r)} data-row={rowKey(r)} className={`${isSelected(r) ? "selected" : ""} ${rowClass?.(r) ?? ""}`.trim()} onClick={(e) => onPick(r, e)}>
                {columns.map((c) => {
                  const text = c.get(r);
                  return (
                    <td key={c.key} title={text}>
                      {c.render ? c.render(r) : text}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  );
}
