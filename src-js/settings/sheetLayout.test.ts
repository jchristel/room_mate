import { describe, expect, it } from "vitest";

import { cleared, copied, copySources, rowProblem, withNone, withSide } from "./sheetLayout.js";

describe("sheet layout rows", () => {
  it("keeps not set, no offset and typed offsets apart", () => {
    const typed = withSide({}, "a1", "right", 180);
    expect(typed.a1).toEqual({ none: false, left: 0, right: 180, top: 0, bottom: 0 });
    expect(withNone(typed, "a1", true).a1).toEqual({ none: true, left: 0, right: 180, top: 0, bottom: 0 });
    // unticked, the numbers are back; with none to come back to it is not set again
    expect(withNone(withNone(typed, "a1", true), "a1", false)).toEqual(typed);
    expect(withNone(withNone({}, "a1", true), "a1", false)).toEqual({});
    expect(cleared(typed, "a1")).toEqual({});
  });

  it("makes a ticked entry an offset again once a number is typed, and leaves the others alone", () => {
    const l = withNone(withSide({}, "elevation", "top", 35), "a0", true);
    const next = withSide(l, "a0", "left", 10);
    expect(next.a0?.none).toBe(false);
    expect(next.elevation?.top).toBe(35);
  });

  it("says why a row cannot be saved, as the server would", () => {
    expect(rowProblem("a1", withSide({}, "a1", "left", -5).a1)?.sides).toEqual(["left"]);
    expect(rowProblem("a3", { none: false, left: 300, right: 120, top: 0, bottom: 0 })?.sides).toEqual(["left", "right"]);
    expect(rowProblem("a3", { none: false, left: 0, right: 0, top: 200, bottom: 97 })?.sides).toEqual(["top", "bottom"]);
    expect(rowProblem("elevation", withSide({}, "elevation", "top", 501).elevation)?.sides).toEqual(["top"]);
    expect(rowProblem("a1", { none: true, left: 900, right: 0, top: 0, bottom: 0 })).toBeNull();
    expect(rowProblem("a1", undefined)).toBeNull();
  });

  it("copies one size's offsets to another", () => {
    const l = withSide({}, "a1", "right", 120);
    expect(copySources(l, "a3")).toEqual(["a1"]);
    expect(copySources(l, "a1")).toEqual([]);
    expect(copySources(l, "elevation")).toEqual([]);
    expect(copied(l, "a1", "a3").a3).toEqual(l.a1);
  });
});
