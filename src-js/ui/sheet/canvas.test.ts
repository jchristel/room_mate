import { describe, expect, it } from "vitest";

import { alignBoxes, canvasBoxes, canvasView, GAP_MM, keyOf, keysIn, moveBoxes, nearestSheet, originsOf, parseKey, sheetAt, type LocalBox, type SheetGeom, boxLabel, shortLabel, heldOnPaper } from "./canvas.js";

const [W, H, INSET] = [841, 594, 15];
const two: SheetGeom[] = [
  { width: W, height: H, inset: { left: INSET, right: INSET, top: INSET, bottom: INSET } },
  { width: W, height: H, inset: { left: INSET, right: INSET, top: INSET, bottom: INSET } },
];
const boxes = (): LocalBox[] => [
  { sheet: 0, id: "a", x: 100, y: 100, w: 100, h: 50 },
  { sheet: 0, id: "b", x: 300, y: 50, w: 40, h: 200 },
  { sheet: 1, id: "c", x: 200, y: 300, w: 60, h: 60 },
];
const at = (moves: ReturnType<typeof moveBoxes>, id: string) => moves!.find((m) => m.id === id)!;

describe("the canvas", () => {
  it("stands the sheets side by side, whatever their sizes", () => {
    expect(originsOf(two)).toEqual([0, W + GAP_MM]);
    expect(originsOf([{ width: 100, height: 50 }, { width: 300, height: 80 }, { width: 10, height: 10 }])).toEqual([0, 100 + GAP_MM, 100 + 300 + 2 * GAP_MM]);
    expect(canvasView(two).w).toBeGreaterThan(2 * W + GAP_MM);
    expect(canvasView([{ width: 100, height: 50 }, { width: 300, height: 80 }]).h).toBeGreaterThan(80);
  });

  it("says which sheet a point is on: the paper itself, not the gap or beyond", () => {
    expect(sheetAt(two, 10, 10)).toBe(0);
    expect(sheetAt(two, W + GAP_MM + 10, 10)).toBe(1);
    expect(sheetAt(two, W + GAP_MM / 2, 10)).toBeNull();
    expect(sheetAt(two, 10, -5)).toBeNull();
    expect(sheetAt(two, 10, H + 5)).toBeNull();
  });

  it("keys a box by its sheet and id", () => {
    expect(parseKey(keyOf(1, "a"))).toEqual({ sheet: 1, id: "a" });
  });

  it("puts each box where its sheet is, and finds the ones a rectangle touches", () => {
    const on = canvasBoxes(two, boxes());
    expect(on.find((b) => b.boxId === "c")!.x).toBe(W + GAP_MM + 200);
    expect(keysIn(on, 90, 90, 150, 120)).toEqual([keyOf(0, "a")]);
    expect(keysIn(on, 0, 0, 5, 5)).toEqual([]);
  });
});

describe("moveBoxes", () => {
  const a = [keyOf(0, "a")];

  it("moves a box within its sheet", () => {
    expect(at(moveBoxes(two, boxes(), a, a[0]!, 50, 20, 0, true), "a")).toEqual({ sheet: 0, id: "a", to: 0, x: 150, y: 120 });
  });

  it("moves a box onto the other sheet when its middle ends up there", () => {
    const m = moveBoxes(two, boxes(), a, a[0]!, W + GAP_MM + 50, 0, 0, true);
    expect(at(m, "a")).toEqual({ sheet: 0, id: "a", to: 1, x: 150, y: 100 });
  });

  it("keeps a box on its sheet when sheets are not crossed", () => {
    // the same drop: without `cross` it is a move on sheet 1, clamped by the border
    const m = moveBoxes(two, boxes(), a, a[0]!, W + GAP_MM + 50, 0, 0, false);
    expect(at(m, "a").to).toBe(0);
    expect(at(m, "a").x).toBe(W - INSET - 100);
  });

  it("puts a box on the sheet its middle is nearest to, even off every sheet", () => {
    const loose: SheetGeom[] = [{ width: W, height: H }, { width: W, height: H }];
    // the middle ends up in the gap, a little nearer the second sheet; and far below the first
    expect(nearestSheet(loose, W + GAP_MM * 0.7, 10)).toBe(1);
    expect(nearestSheet(loose, W + GAP_MM * 0.2, 10)).toBe(0);
    expect(nearestSheet(loose, 100, H + 500)).toBe(0);
    const m = moveBoxes(loose, boxes(), a, a[0]!, W + GAP_MM * 0.7 - 150, 0, 0, "nearest");
    expect(at(m, "a").to).toBe(1);
    expect(at(m, "a").x).toBeLessThan(0);
  });

  it("pulls a box released at the edge in to the border", () => {
    const m = moveBoxes(two, boxes(), a, a[0]!, W + GAP_MM - 20, 0, 0, true);
    expect(at(m, "a").x).toBeGreaterThanOrEqual(INSET);
  });

  it("leaves a box hanging off when its sheet has no border", () => {
    const loose: SheetGeom[] = [{ width: W, height: H }];
    expect(at(moveBoxes(loose, boxes(), a, a[0]!, 800, 0, 0, false), "a").x).toBe(900);
  });

  it("changes nothing when a middle ends up between the sheets or off them", () => {
    expect(moveBoxes(two, boxes(), a, a[0]!, W - 120, 0, 0, true)).toBeNull();
    expect(moveBoxes(two, boxes(), a, a[0]!, 0, -500, 0, true)).toBeNull();
  });

  it("snaps the grabbed box to the grid and keeps the others' distance from it", () => {
    const keys = [keyOf(0, "a"), keyOf(0, "b")];
    const m = moveBoxes(two, boxes(), keys, keys[0]!, 13, 7, 10, true);
    // a was at 100,100: moved to 113,107, snapped to 110,110; b was 200 right of and 50 above a
    expect(at(m, "a")).toMatchObject({ x: 110, y: 110 });
    expect(at(m, "b")).toMatchObject({ x: 310, y: 60 });
  });

  it("moves a group together and keeps it inside the border", () => {
    const keys = [keyOf(0, "a"), keyOf(0, "b")];
    const m = moveBoxes(two, boxes(), keys, keys[0]!, -90, 0, 0, true);
    expect(Math.min(at(m, "a").x, at(m, "b").x)).toBe(INSET);
    expect(at(m, "b").x - at(m, "a").x).toBe(200);
  });
});

describe("alignBoxes", () => {
  it("aligns boxes of one sheet", () => {
    expect(alignBoxes(boxes(), [keyOf(0, "a"), keyOf(0, "b")], "top").map((m) => m.y)).toEqual([50, 50]);
  });

  it("aligns boxes of different sheets on the same distance from their papers' corners", () => {
    const m = alignBoxes(boxes(), [keyOf(0, "a"), keyOf(1, "c")], "left");
    expect(m.find((x) => x.id === "a")).toMatchObject({ sheet: 0, to: 0, x: 100 });
    expect(m.find((x) => x.id === "c")).toMatchObject({ sheet: 1, to: 1, x: 100 });
  });
});

describe("box labels", () => {
  it("are whole where they fit, short and readable where they would not, and left off a box too small", () => {
    expect(shortLabel("RAMPUS 00.01 W 1:50")).toBe("00.01 W");
    expect(shortLabel("Elevation 1:50 · #0")).toBe("Elev #0");
    expect(shortLabel("Elevation 1:50 · #4", "00.02")).toBe("00.02 #4");
    expect(shortLabel("Schedule · 7 items")).toBe("Sched · 7");
    expect(shortLabel("Schedule · 12 items", "00.02")).toBe("00.02 Sched");
    expect(boxLabel("Plan 1:50", 200, 100, 16, 2)).toEqual({ text: "Plan 1:50", size: 16 });
    // 0.4 px to the mm: 9 px is 22.5 mm of paper
    expect(boxLabel("RAMPUS 00.01 W 1:50", 120, 80, 16, 0.4)).toEqual({ text: "00.01 W", size: 22.5 });
    expect(boxLabel("RAMPUS 00.01 W 1:50", 75, 80, 16, 0.4)).toEqual({ text: "00.01", second: "W", size: 22.5 });
    expect(boxLabel("RAMPUS 00.01 W 1:50", 60, 40, 16, 0.4)).toEqual({ text: "W", size: 22.5 });
    expect(boxLabel("Elevation 1:50 · #0", 200, 100, 16, 2, "00.02", true)).toEqual({ text: "00.02 #0", size: 16 });
    expect(boxLabel("Plan", 20, 80, 16, 0.4)).toBeNull();
  });
});

describe("a nudge at the paper's edge", () => {
  it("stops there, and lets a view already past it only come back", () => {
    const sheets = [{ width: 400, height: 300 }];
    const move = (x: number, y: number) => ({ sheet: 0, to: 0, id: "a", x, y });
    const inside = [{ sheet: 0, id: "a", x: 10, y: 200, w: 100, h: 95 }];
    expect(heldOnPaper(move(-5, 215), inside, sheets)).toEqual(move(0, 205));
    const past = [{ sheet: 0, id: "a", x: 350, y: 10, w: 100, h: 50 }];
    expect(heldOnPaper(move(360, 10), past, sheets)).toEqual(move(350, 10));
    expect(heldOnPaper(move(340, 10), past, sheets)).toEqual(move(340, 10));
  });
});
