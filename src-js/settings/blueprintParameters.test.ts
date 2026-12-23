import { describe, expect, it } from "vitest";

import { toggled } from "./sections/blueprintParameters.js";

describe("toggled", () => {
  it("ticks a name for a family, once", () => {
    const a = toggled([], "WLWA", "WIDTH_BVN", true);
    expect(a).toEqual([{ family: "WLWA", parameters: ["WIDTH_BVN"] }]);
    expect(toggled(a, "WLWA", "WIDTH_BVN", true)).toEqual(a);
  });

  it("keeps one family's names apart from another's", () => {
    const a = toggled(toggled([], "B", "x", true), "A", "x", true);
    expect(a.map((f) => f.family)).toEqual(["A", "B"]);
    expect(toggled(a, "A", "x", false)).toEqual([{ family: "B", parameters: ["x"] }]);
  });

  it("drops a family left with nothing ticked, and ignores unticking what was never ticked", () => {
    const a = toggled([{ family: "A", parameters: ["x", "y"] }], "A", "x", false);
    expect(a).toEqual([{ family: "A", parameters: ["y"] }]);
    expect(toggled(a, "A", "y", false)).toEqual([]);
    expect(toggled([], "A", "y", false)).toEqual([]);
  });
});
