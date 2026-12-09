import { describe, expect, it } from "vitest";

import { COPY, KIND_ORDER, groups, mm, note, stateLine, turn, updateLine, type AssignmentAudit, type Verdict } from "./auditRows.js";

const v = (kind: Verdict["kind"], type_name: string, rest: Partial<Verdict> = {}): Verdict => ({ kind, type_name, ...rest });
const audit = (verdicts: Verdict[], over: Partial<AssignmentAudit> = {}): AssignmentAudit => {
  const counts: AssignmentAudit["counts"] = {};
  for (const x of verdicts) counts[x.kind] = (counts[x.kind] ?? 0) + 1;
  return {
    assignment_id: "a",
    blueprint_id: "b",
    blueprint_name: "BED 01",
    revision: 1,
    room_name: "BED 02",
    fit: "plain",
    type_code_parameter: "ItemCode",
    state: "untracked",
    place_tolerance_mm: 5,
    near_tolerance_mm: 600,
    turn_tolerance_deg: 5,
    layout_items: 3,
    elements: 3,
    placement_assumed: 0,
    kit_unknown: 0,
    counts,
    verdicts,
    ...over,
  };
};

describe("the audit panel's rows", () => {
  it("has wording for every kind and orders each exactly once", () => {
    expect(new Set(KIND_ORDER).size).toBe(KIND_ORDER.length);
    for (const kind of KIND_ORDER) expect(COPY[kind].title).not.toBe("");
    expect(Object.keys(COPY).sort()).toEqual([...KIND_ORDER].sort());
  });

  it("groups in reading order, leaves out a kind with nothing, and sorts rows by type then element", () => {
    const got = groups(
      audit([
        v("in_place", "A"),
        v("missing", "B", { item_id: "9" }),
        v("moved", "C", { element_id: "10" }),
        v("moved", "C", { element_id: "2" }),
        v("moved", "A", { element_id: "5" }),
      ]),
    );
    expect(got.map((g) => g.kind)).toEqual(["moved", "missing", "in_place"]);
    expect(got[0]?.rows.map((r) => `${r.type_name}${r.element_id}`)).toEqual(["A5", "C2", "C10"]);
  });

  it("says what the update does: only a missing item is added and only a moved one moved", () => {
    const acted = KIND_ORDER.filter((k) => COPY[k].action !== "reported only");
    expect(acted).toEqual(["moved", "missing", "retired"]);
    expect(COPY.moved.action).toBe("moves it");
    expect(COPY.missing.action).toBe("adds it");
    expect(COPY.retired.action).toBe("removes it (items update)");
  });

  it("words the update for the room", () => {
    expect(updateLine(audit([v("missing", "A"), v("missing", "A"), v("moved", "B")]))).toBe("An update would add 2 and move 1, and only report the rest.");
    expect(updateLine(audit([v("retired", "A")]))).toBe("An update would remove 1, and only report the rest.");
    expect(updateLine(audit([v("extra", "A")]))).toContain("already looks like the blueprint");
    expect(updateLine(audit([v("missing", "A")], { state: "cannot_judge" }))).toContain("does not fit");
  });

  it("never calls an inference a proof", () => {
    expect(stateLine(audit([]))).toContain("not a proof");
    expect(stateLine(audit([], { state: "empty" }))).toContain("every blueprint item is missing");
  });

  it("rounds distances and hides a turn that is arithmetic noise", () => {
    expect(mm(67.08)).toBe("67 mm");
    expect(mm(undefined)).toBe("");
    expect(turn(1.9e-13)).toBe("");
    expect(turn(undefined)).toBe("");
    expect(turn(12.34)).toBe("12.3°");
    expect(turn(-90)).toBe("-90°");
  });

  it("notes why an item is not judged and what a differing kit lacks", () => {
    expect(note(v("unsupported_host", "Blind", { unsupported: "face_hosted", side: "room" }))).toBe("hosted on a face; in the room");
    expect(note(v("no_code", "Drawer", { side: "layout" }))).toBe("blueprint item");
    expect(
      note(v("kit_differs", "Wardrobe", { kit_diff: { missing: [{ type_name: "Rail" }], extra: [{ family_name: "Shelf" }] } })),
    ).toBe("lacks Rail; also has Shelf");
    expect(note(v("moved", "A"))).toBe("");
    expect(note(v("parameters_differ", "Finish", { parameters_differ: ["WIDTH_BVN", "Mark"] }))).toBe("WIDTH_BVN, Mark differ");
    expect(note(v("moved", "Finish", { parameters_differ: ["WIDTH_BVN"] }))).toBe("WIDTH_BVN differs, which a move does not change");
    expect(note(v("moved", "Desk", { paired_by: "count" }))).toContain("paired by type only");
    expect(note(v("in_place", "A", { kit: "unknown" }))).toBe("parts not compared");
  });
});
