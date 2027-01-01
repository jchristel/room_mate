import { describe, expect, it } from "vitest";

import { cleared, withNone, withSide } from "./sheetLayout.js";

describe("sheet layout rows", () => {
  it("keeps not set, no offset and typed offsets apart", () => {
    const typed = withSide({}, "a1", "right", 180);
    expect(typed.a1).toEqual({ none: false, left: 0, right: 180, top: 0, bottom: 0 });
    expect(withNone(typed, "a1", true).a1).toEqual({ none: true, left: 0, right: 0, top: 0, bottom: 0 });
    expect(withNone(withNone(typed, "a1", true), "a1", false)).toEqual({});
    expect(cleared(typed, "a1")).toEqual({});
  });

  it("makes a ticked entry an offset again once a number is typed, and leaves the others alone", () => {
    const l = withNone(withSide({}, "elevation", "top", 35), "a0", true);
    const next = withSide(l, "a0", "left", 10);
    expect(next.a0?.none).toBe(false);
    expect(next.elevation?.top).toBe(35);
  });
});
