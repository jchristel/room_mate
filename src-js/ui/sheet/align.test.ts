import { describe, expect, it } from "vitest";

import { alignRects, pixelsPerUnit, pointInViewBox, snapTo, type Rect } from "./align.js";

const a: Rect = { id: "a", x: 20, y: 40, w: 100, h: 50 };
const b: Rect = { id: "b", x: 60, y: 10, w: 40, h: 200 };
const at = (out: ReturnType<typeof alignRects>, id: string) => out.find((o) => o.id === id)!;

describe("alignRects", () => {
  it("lines the left edges up on the leftmost, and leaves the other axis alone", () => {
    const out = alignRects([a, b], "left");
    expect(at(out, "a")).toEqual({ id: "a", x: 20, y: 40 });
    expect(at(out, "b")).toEqual({ id: "b", x: 20, y: 10 });
  });

  it("lines the right edges up on the rightmost", () => {
    const out = alignRects([a, b], "right");
    expect(at(out, "a").x + a.w).toBe(120);
    expect(at(out, "b").x + b.w).toBe(120);
  });

  it("centres every box on the middle of the selection", () => {
    const out = alignRects([a, b], "centre");
    // the selection spans 20 to 120: its middle is 70
    expect(at(out, "a").x + a.w / 2).toBe(70);
    expect(at(out, "b").x + b.w / 2).toBe(70);
  });

  it("lines the top, bottom and middle up the same way", () => {
    expect(alignRects([a, b], "top").map((o) => o.y)).toEqual([10, 10]);
    const bottom = alignRects([a, b], "bottom");
    expect(at(bottom, "a").y + a.h).toBe(210);
    expect(at(bottom, "b").y + b.h).toBe(210);
    const middle = alignRects([a, b], "middle");
    expect(at(middle, "a").y + a.h / 2).toBe(110);
    expect(at(middle, "b").y + b.h / 2).toBe(110);
  });

  it("aligns boxes of different sheets on their own sheets' positions", () => {
    // the ids are the callers'; the positions are on each box's own paper, so the same x is the same distance in
    const out = alignRects([{ id: "s1:a", x: 30, y: 20, w: 10, h: 10 }, { id: "s2:b", x: 90, y: 50, w: 10, h: 10 }], "left");
    expect(out.map((o) => o.x)).toEqual([30, 30]);
  });

  it("leaves a lone box alone", () => {
    expect(alignRects([a], "left")).toEqual([{ id: "a", x: 20, y: 40 }]);
  });
});

describe("snapTo", () => {
  it("rounds to the nearest grid line from the origin", () => {
    expect(snapTo(23, 10)).toBe(20);
    expect(snapTo(27, 10)).toBe(30);
    expect(snapTo(23, 10, 5)).toBe(25);
  });

  it("does nothing without a grid", () => {
    expect(snapTo(23.4, 0)).toBe(23.4);
  });
});

describe("pointInViewBox", () => {
  it("maps a point of a box that fits the view exactly", () => {
    const box = { left: 100, top: 50, width: 400, height: 200 };
    const view = { x: -5, y: -5, w: 200, h: 100 };
    expect(pointInViewBox(box, view, 100, 50)).toEqual({ x: -5, y: -5 });
    expect(pointInViewBox(box, view, 300, 150)).toEqual({ x: 95, y: 45 });
    expect(pixelsPerUnit(box, view)).toBe(2);
  });

  it("allows for a box wider than the view's shape: the picture is centred, not stretched", () => {
    const box = { left: 0, top: 0, width: 400, height: 100 };
    const view = { x: 0, y: 0, w: 100, h: 100 };
    // scale 1, the picture sits from x=150 to 250
    expect(pointInViewBox(box, view, 150, 0)).toEqual({ x: 0, y: 0 });
    expect(pointInViewBox(box, view, 250, 100)).toEqual({ x: 100, y: 100 });
  });

  it("says nothing for an empty box", () => {
    expect(pointInViewBox({ left: 0, top: 0, width: 0, height: 10 }, { x: 0, y: 0, w: 1, h: 1 }, 1, 1)).toBeNull();
  });
});
