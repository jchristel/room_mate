import { describe, expect, it } from "vitest";

import { filterAndSort, type Column } from "./sortFilter.js";

type Row = { n: string; name: string };
const cols: Column<Row>[] = [
  { key: "n", get: (r) => r.n },
  { key: "name", get: (r) => r.name },
];
const rows: Row[] = [
  { n: "10", name: "Bath" },
  { n: "9", name: "bed" },
  { n: "2", name: "Hall" },
];

describe("filterAndSort", () => {
  it("keeps what a filter's text is in, whatever the case, and every filter must hold", () => {
    expect(filterAndSort(rows, cols, new Map([["name", "b"]]), { key: null, asc: true }).map((r) => r.n)).toEqual(["10", "9"]);
    expect(filterAndSort(rows, cols, new Map([["name", "b"], ["n", "9"]]), { key: null, asc: true }).map((r) => r.n)).toEqual(["9"]);
  });

  it("sorts numbers as numbers and the rest as text, either way round, and leaves the input alone", () => {
    expect(filterAndSort(rows, cols, new Map(), { key: "n", asc: true }).map((r) => r.n)).toEqual(["2", "9", "10"]);
    expect(filterAndSort(rows, cols, new Map(), { key: "name", asc: false }).map((r) => r.name)).toEqual(["Hall", "bed", "Bath"]);
    expect(rows.map((r) => r.n)).toEqual(["10", "9", "2"]);
  });
});
