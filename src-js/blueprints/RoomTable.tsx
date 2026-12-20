// The compare room's FF&E as a table under its plan: every element of the room with how it compares with the blueprint, and
// every blueprint item the room lacks or has moved. One row is selected at a time and it is the item picked on the plan
// (`Selected`), either way round. The look is `ui/DataTable.tsx`'s, the rooms grid's.

import { useMemo } from "react";

import { DataTable, type DataColumn } from "../ui/DataTable.js";
import { verdictText, type Selected } from "./RoomView.js";
import { drawn, LOOK_COLOUR, LOOK_LABEL, type AuditView, type Look } from "./roomLooks.js";

interface Row {
  key: string;
  select: NonNullable<Selected>;
  source: "Room" | "Blueprint";
  family: string;
  type: string;
  code: string;
  look: Look;
  verdict: string;
  detail: string;
  distance: string;
  id: string;
}

/** The rows of a room, in the order the plan paints them: what the blueprint expects and the room lacks or has moved, then the room's own. */
export function rowsOf(view: AuditView): Row[] {
  const d = drawn(view);
  const places: Row[] = d.places.map(({ placement, look, verdict }) => ({
    key: `i${placement.item_id}`,
    select: { kind: "item", id: placement.item_id },
    source: "Blueprint",
    family: "",
    type: placement.type_name,
    code: verdict?.code ?? "",
    look,
    verdict: LOOK_LABEL[look],
    detail: verdictText(verdict),
    distance: verdict?.distance_mm !== undefined ? String(Math.round(verdict.distance_mm)) : "",
    id: placement.item_id,
  }));
  const elements: Row[] = d.elements.map(({ element, look, verdict }) => ({
    key: `e${element.id}`,
    select: { kind: "element", id: element.id },
    source: "Room",
    family: element.family_name ?? "",
    type: element.type_name,
    code: element.code ?? verdict?.code ?? "",
    look,
    verdict: LOOK_LABEL[look],
    detail: verdictText(verdict),
    distance: verdict?.distance_mm !== undefined ? String(Math.round(verdict.distance_mm)) : "",
    id: element.id,
  }));
  return [...places, ...elements];
}

const COLUMNS: DataColumn<Row>[] = [
  { key: "source", label: "From", get: (r) => r.source },
  { key: "family", label: "Family", get: (r) => r.family },
  { key: "type", label: "Type", get: (r) => r.type },
  { key: "code", label: "Tag type code", get: (r) => r.code },
  {
    key: "verdict",
    label: "Compared",
    get: (r) => r.verdict,
    render: (r) => (
      <>
        <i className={`swatch ${r.look === "missing" ? "outline-only" : ""}`} style={r.look === "missing" ? { borderColor: LOOK_COLOUR[r.look] } : { background: LOOK_COLOUR[r.look] }} />
        {r.verdict}
      </>
    ),
  },
  { key: "detail", label: "Detail", get: (r) => r.detail },
  { key: "distance", label: "Off by (mm)", get: (r) => r.distance },
  { key: "id", label: "Id", get: (r) => r.id },
];

export function RoomTable({ view, selected, onSelect }: { view: AuditView; selected: Selected; onSelect(s: Selected): void }) {
  const rows = useMemo(() => rowsOf(view), [view]);
  return (
    <DataTable
      className="roomTable"
      title="FF&E"
      noun="rows"
      rows={rows}
      columns={COLUMNS}
      rowKey={(r) => r.key}
      isSelected={(r) => selected?.kind === r.select.kind && selected.id === r.select.id}
      onPick={(r) => onSelect(selected?.kind === r.select.kind && selected.id === r.select.id ? null : r.select)}
      selectionKey={selected}
    />
  );
}
