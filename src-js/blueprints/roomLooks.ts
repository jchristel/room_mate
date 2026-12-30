// What the compare page's room drawing is made of: the server's answer (`GET .../assignments/{id}/audit-view`) and the rule
// for how each part is coloured.
//
// **Nothing is judged here.** A verdict is the audit's, a place is the resolver's, an element's footprint and properties are the
// model's. This only joins them (an element to its verdict by element id, an item's place to its verdict by item id) and picks
// a colour: green for a match, yellow for a moved item, red for a mismatch, a red OUTLINE for an item with nothing in the room,
// grey for what the audit does not judge.

import { STATUS_COLOUR } from "../ui/status.js";

export interface ViewVerdict {
  kind: string;
  item_id?: string;
  element_id?: string;
  type_name: string;
  code?: string;
  distance_mm?: number;
  turn_deg?: number;
  paired_by?: "count" | "ledger" | "source_id";
  side?: "layout" | "room";
  /** For an unsupported host: why, and for a face hosted one what the face belongs to (`Walls`). */
  unsupported?: string;
  host_kind?: string;
}

export interface ViewProperty {
  name: string;
  value: string;
}

export interface ViewElement {
  id: string;
  unique_id?: string;
  code?: string;
  type_name: string;
  family_name?: string;
  footprint?: [number, number][];
  centre?: [number, number];
  facing?: [number, number];
  ends?: [[number, number], [number, number]];
  placed_item?: string;
  properties: ViewProperty[];
  type_properties: ViewProperty[];
}

export interface ViewPlacement {
  item_id: string;
  type_name: string;
  centre: { x: number; y: number };
  facing: { x: number; y: number };
  size_mm: [number, number];
  rule: string;
}

export interface AuditView {
  assignment_id: string;
  room_name: string;
  state: string;
  verdicts: ViewVerdict[];
  outline: { coarse: { x: number; y: number }[]; fine: { x: number; y: number }[] };
  placements: ViewPlacement[];
  room_elements: ViewElement[];
  /** What this room does differently from the blueprint: its item overrides. */
  changes?: { item_id: string; type_name: string; kind: "left_out" | "moved" }[];
}

/** How a part is drawn. `gone` and `missing` are items with no element in the room, drawn as an outline at their place. */
export type Look = "match" | "moved" | "mismatch" | "unjudged" | "missing";

export const LOOK_COLOUR: Readonly<Record<Look, string>> = {
  match: STATUS_COLOUR.good,
  moved: STATUS_COLOUR.middling,
  mismatch: STATUS_COLOUR.bad,
  unjudged: "#b8b2a2",
  missing: STATUS_COLOUR.bad,
};

export const LOOK_LABEL: Readonly<Record<Look, string>> = {
  match: "Matches",
  moved: "Moved",
  mismatch: "Does not match",
  unjudged: "Not judged",
  missing: "Missing",
};

/** The look of a verdict. A kind this does not know reads as a mismatch: something differs, and a person should look. */
export function lookOf(kind: string): Look {
  switch (kind) {
    case "in_place":
      return "match";
    case "moved":
      return "moved";
    case "missing":
    case "removed_by_hand":
    case "moved_out":
    case "not_yet_seen":
      return "missing";
    case "no_code":
    case "unsupported_host":
      return "unjudged";
    default:
      return "mismatch";
  }
}

export interface Drawn {
  /** Each element with its look and its verdict. An element no verdict names is not judged. */
  elements: { element: ViewElement; look: Look; verdict: ViewVerdict | undefined }[];
  /** Each blueprint item that is missing or moved, drawn at the place the blueprint gives it, and each the audit does not judge (a wall face item, no code): nothing in the room stands for it, so it would otherwise be nowhere. */
  places: { placement: ViewPlacement; look: "missing" | "moved" | "unjudged"; verdict: ViewVerdict }[];
}

export function drawn(view: AuditView): Drawn {
  const byElement = new Map<string, ViewVerdict>();
  const byItem = new Map<string, ViewVerdict>();
  for (const v of view.verdicts) {
    // A flag about the layout side names the item, not an element: it must not stand in for an element of the same id.
    if (v.element_id && v.side !== "layout") byElement.set(v.element_id, v);
    if (v.item_id && v.side !== "room" && !byItem.has(v.item_id)) byItem.set(v.item_id, v);
  }
  const places: Drawn["places"] = [];
  for (const p of view.placements) {
    const v = byItem.get(p.item_id);
    const look = v ? lookOf(v.kind) : undefined;
    if (v && (look === "missing" || look === "moved" || look === "unjudged")) places.push({ placement: p, look, verdict: v });
  }
  return {
    elements: view.room_elements.map((element) => {
      const verdict = byElement.get(element.id);
      return { element, look: verdict ? lookOf(verdict.kind) : "unjudged", verdict };
    }),
    places,
  };
}
