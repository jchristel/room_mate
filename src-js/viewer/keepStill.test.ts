import { describe, expect, it } from "vitest";

import { stillView } from "./keepStill.js";

const view = { x: 0, y: 0, w: 100, h: 50 };
const box = { left: 0, top: 0, width: 1000, height: 500 };

describe("stillView", () => {
  it("keeps a point under its pixel when the box shrinks from the top", () => {
    const next = stillView(view, box, { left: 0, top: 40, width: 1000, height: 460 });
    expect(next).toEqual({ x: 0, y: 4, w: 100, h: 46 });
  });

  it("keeps the scale when a panel takes the left edge", () => {
    const next = stillView(view, box, { left: 200, top: 0, width: 800, height: 500 });
    expect(next).toEqual({ x: 20, y: 0, w: 80, h: 50 });
  });
});
