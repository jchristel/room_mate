import { describe, expect, it } from "vitest";

import { drawn, lookOf, type AuditView } from "./roomLooks.js";

const view = (extra: Partial<AuditView>): AuditView => ({
  assignment_id: "a",
  room_name: "WC",
  state: "mixed",
  verdicts: [],
  outline: { coarse: [], fine: [] },
  placements: [],
  room_elements: [],
  ...extra,
});

const element = (id: string) => ({ id, type_name: `t${id}`, properties: [], type_properties: [] });
const place = (item_id: string) => ({ item_id, type_name: `t${item_id}`, centre: { x: 0, y: 0 }, facing: { x: 1, y: 0 }, size_mm: [100, 100] as [number, number], rule: "" });

describe("the room drawing", () => {
  it("colours a match green, a moved item yellow, a mismatch red, and an item with nothing in the room an outline", () => {
    expect(lookOf("in_place")).toBe("match");
    expect(lookOf("moved")).toBe("moved");
    for (const k of ["kit_differs", "mirror_differs", "parameters_differ", "substituted", "extra", "surplus", "foreign", "something_new"]) expect(lookOf(k)).toBe("mismatch");
    for (const k of ["missing", "removed_by_hand", "moved_out", "not_yet_seen"]) expect(lookOf(k)).toBe("missing");
    for (const k of ["no_code", "unsupported_host"]) expect(lookOf(k)).toBe("unjudged");
  });

  it("joins an element to its verdict by element id and a place to its verdict by item id", () => {
    const d = drawn(
      view({
        verdicts: [
          { kind: "in_place", element_id: "1", item_id: "a", type_name: "x" },
          { kind: "moved", element_id: "2", item_id: "b", type_name: "x" },
          { kind: "missing", item_id: "c", type_name: "x" },
          { kind: "extra", element_id: "3", type_name: "x" },
        ],
        room_elements: [element("1"), element("2"), element("3"), element("4")],
        placements: [place("a"), place("b"), place("c")],
      }),
    );
    expect(d.elements.map((e) => [e.element.id, e.look])).toEqual([["1", "match"], ["2", "moved"], ["3", "mismatch"], ["4", "unjudged"]]);
    // Only what the room lacks or has out of place is drawn at the blueprint's place; a match is drawn where it is.
    expect(d.places.map((p) => [p.placement.item_id, p.look])).toEqual([["b", "moved"], ["c", "missing"]]);
  });

  it("does not let a flag about a layout item stand in for an element with the same id", () => {
    const d = drawn(
      view({
        verdicts: [
          { kind: "no_code", element_id: "1", type_name: "x", side: "layout" },
          { kind: "in_place", element_id: "1", type_name: "x" },
        ],
        room_elements: [element("1")],
      }),
    );
    expect(d.elements[0]!.look).toBe("match");
  });
});
