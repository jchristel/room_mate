// The blueprint's items as a table under the plan (`ui/DataTable.tsx`: the rooms grid's look, sort and filters). It shares
// the plan's selection: a row clicked is the item clicked on the plan (shift, Ctrl or Cmd adds or takes away), and an item
// picked on the plan is the row marked here, scrolled into view.

import { useMemo } from "react";

import { DataTable, type DataColumn } from "../ui/DataTable.js";
import { rowOf, type ItemRow } from "./itemRows.js";
import type { BlueprintItem } from "./types.js";

export interface ItemTableProps {
  items: readonly BlueprintItem[];
  selected: ReadonlySet<string>;
  onSelect(id: string | null, additive: boolean): void;
  /** The property that holds the tag type code (the project's `tag_type_code`); the column is empty when the project names none. */
  typeCodeProperty?: string | null;
}

interface Row extends ItemRow {
  excluded: boolean;
}

const columnsFor = (code: string | null): DataColumn<Row>[] => [
  { key: "family", label: "Family", get: (r) => r.family },
  { key: "type", label: "Type", get: (r) => r.type },
  { key: "category", label: "Category", get: (r) => r.category },
  {
    key: "code",
    label: "Tag type code",
    title: code ? `The value of "${code}", the project's tag type code` : "The project names no tag type code property",
    get: (r) => r.code,
  },
  { key: "kind", label: "Kind", get: (r) => r.kind },
  { key: "edge", label: "Edge", get: (r) => String(r.edge) },
  { key: "along", label: "Along", get: (r) => r.along },
  { key: "fromWall", label: "From wall", get: (r) => r.fromWall },
  { key: "size", label: "Size (mm)", get: (r) => r.size },
  { key: "host", label: "Host", get: (r) => r.host },
  { key: "height", label: "Height", get: (r) => r.height },
  { key: "note", label: "Note", get: (r) => r.note },
];

export function ItemTable({ items, selected, onSelect, typeCodeProperty = null }: ItemTableProps) {
  const rows = useMemo<Row[]>(() => items.map((i) => ({ ...rowOf(i, typeCodeProperty), excluded: i.excluded })), [items, typeCodeProperty]);
  const columns = useMemo(() => columnsFor(typeCodeProperty), [typeCodeProperty]);
  return (
    <DataTable
      className="itemTable"
      title="Items"
      note={`${selected.size} selected`}
      noun="items"
      rows={rows}
      columns={columns}
      rowKey={(r) => r.id}
      isSelected={(r) => selected.has(r.id)}
      rowClass={(r) => (r.excluded ? "excluded" : "")}
      onPick={(r, e) => onSelect(r.id, e.shiftKey || e.ctrlKey || e.metaKey)}
      selectionKey={selected}
      actions={
        <button type="button" title="Unselect every item" disabled={selected.size === 0} onClick={() => onSelect(null, false)}>
          Clear selection
        </button>
      }
    />
  );
}
