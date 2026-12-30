// The one rule the rooms grid and the blueprints item table share: a column filter keeps a row whose cell CONTAINS the text
// typed (any case), and a sort is numeric when both cells parse, so "10" does not come before "9", and a string compare
// otherwise, which keeps room numbers like "01.02" in a sensible order.

export interface SortState {
  key: string | null;
  asc: boolean;
}

export interface Column<T> {
  key: string;
  get(row: T): string;
  /** What the cell reads where that differs: a rounded number, a name for an id. */
  show?(row: T): string;
}

/** `x` against `y` the way a column sorts, ascending. */
export function compareCells(x: string, y: string): number {
  const [nx, ny] = [Number.parseFloat(x), Number.parseFloat(y)];
  if (Number.isFinite(nx) && Number.isFinite(ny) && nx !== ny) return nx - ny;
  return String(x).localeCompare(String(y));
}

/** `rows` after every active filter (lower-case text the cell's value or its shown text must contain), then the sort. A new array: nothing is changed. */
export function filterAndSort<T>(rows: readonly T[], columns: readonly Column<T>[], filters: ReadonlyMap<string, string>, sort: SortState): T[] {
  const active = columns.filter((c) => filters.get(c.key));
  const holds = (text: string, wanted: string) => String(text).toLowerCase().includes(wanted);
  let out = active.length
    ? rows.filter((r) => active.every((c) => holds(c.get(r), filters.get(c.key)!) || (c.show !== undefined && holds(c.show(r), filters.get(c.key)!))))
    : rows.slice();
  const by = columns.find((c) => c.key === sort.key);
  if (by) {
    const dir = sort.asc ? 1 : -1;
    out = out.slice().sort((a, b) => compareCells(by.get(a), by.get(b)) * dir);
  }
  return out;
}
