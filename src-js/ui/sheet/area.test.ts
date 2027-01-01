import { describe, expect, it } from "vitest";

import { elevationInsets, NO_INSETS, usableInsets } from "./area.js";
import { previewOf } from "./preview.js";

const a1 = { none: false, left: 20, right: 180, top: 10, bottom: 10 };

describe("usableInsets", () => {
  it("answers the offsets of the paper's size, either way up, and null when that size has none", () => {
    expect(usableInsets({ a1 }, 841, 594)).toEqual({ left: 20, right: 180, top: 10, bottom: 10 });
    expect(usableInsets({ a1 }, 594, 841)).not.toBeNull();
    expect(usableInsets({ a1 }, 420, 297)).toBeNull();
    expect(usableInsets(undefined, 841, 594)).toBeNull();
  });

  it("reads no numbers of an entry that says no offset", () => {
    expect(usableInsets({ a1: { ...a1, none: true } }, 841, 594)).toEqual(NO_INSETS);
    expect(elevationInsets({})).toBeNull();
    expect(elevationInsets({ elevation: { ...a1, none: true } })).toEqual(NO_INSETS);
  });
});

describe("a preview against the usable area", () => {
  const record = {
    size_mm: { width_mm: 841, height_mm: 594 },
    sheet: { view_ports: [{ vp_type: "floor plan", bounding_box: { min_x: 700, min_y: 20, max_x: 800, max_y: 100 } }] },
  };

  it("marks a viewport on the paper but past the area, and carries the area to draw", () => {
    const p = previewOf(record, { a1 });
    expect(p?.inset?.right).toBe(180);
    expect(p?.boxes[0]?.clipped).toBe(true);
  });

  it("marks nothing and draws no border when none is set", () => {
    const p = previewOf(record);
    expect(p?.inset).toBeUndefined();
    expect(p?.boxes[0]?.clipped).toBeFalsy();
  });
});
