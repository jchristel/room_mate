import { describe, expect, it } from "vitest";

import { rowOf } from "./itemRows.js";
import type { BlueprintItem } from "./types.js";

const item = (over: Partial<BlueprintItem> = {}): BlueprintItem => ({
  id: "1",
  family_name: "MIXER",
  type_name: "HYTP_120",
  category: "Plumbing Fixtures",
  class: "wall_device",
  excluded: false,
  placement: { edge: 3, along_mm: 684, along_mode: "percent", off_mm: -6.8, off_mode: "fixed", edge_len_mm: 2062.5, depth_mm: 3217, facing_deg: 90 },
  size_mm: [54.4, 0],
  properties: [],
  type_properties: [],
  ...over,
});

describe("rowOf", () => {
  it("says where an item is in the words of its recipe", () => {
    const r = rowOf(item({ hosting: { placement_type: "WorkPlaneBased", host_kind: "Walls", face_hosted: true }, height_mm: 1100 }));
    expect(r).toMatchObject({ kind: "wall", edge: 3, along: "684 mm, 33% (percent)", fromWall: "-7 mm", size: "54 x 0", host: "Walls face", height: "1100 mm" });
  });

  it("reads the tag type code from the named property, the instance's before the type's, and says nothing when blank or unnamed", () => {
    const withProps = item({ properties: [{ name: "ItemCode", value: "None" }], type_properties: [{ name: "ItemCode", value: "FIRT-106" }] });
    expect(rowOf(withProps, "ItemCode").code).toBe("FIRT-106");
    expect(rowOf(item({ properties: [{ name: "ItemCode", value: "X-1" }] }), "ItemCode").code).toBe("X-1");
    expect(rowOf(withProps).code).toBe("");
    expect(rowOf(item(), "ItemCode").code).toBe("");
  });

  it("gives a percentage offset as a share of the room's depth, and notes what sets an item apart", () => {
    const base = item().placement;
    const r = rowOf(item({ class: "free", excluded: true, placement: { ...base, off_mode: "percent", off_mm: 804 }, follows: { item: "2", gap_mm: 0, inside: false } }));
    expect(r.fromWall).toBe("25% of the room's depth");
    expect(r.kind).toBe("free");
    expect(r.note).toBe("left out, follows another");
    expect([r.host, r.height]).toEqual(["", ""]);
  });
});
