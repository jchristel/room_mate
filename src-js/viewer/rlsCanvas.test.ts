import { describe, expect, it } from "vitest";

import { keyOf } from "../ui/sheet/canvas.js";
import { applyMoves, canvasSheets, takeOff } from "./rlsCanvas.js";
import { PAPER_MM, type Layout, type Port } from "./rlsSet.js";

const port = (id: string, w: number, h: number, kind: Port["kind"] = "elevation", estimate = false): Port => ({ id, kind, label: id, w, h, estimate });
const byId = new Map([port("a", 100, 50), port("b", 40, 200), port("c", 60, 60, "plan", true)].map((p) => [p.id, p]));

const layout = (): Layout => ({
  sheets: [
    [
      { port: "a", x: 100, y: 100 },
      { port: "b", x: 300, y: 50 },
    ],
    [{ port: "c", x: 200, y: 300 }],
  ],
  leftOut: [],
});

describe("canvasSheets", () => {
  it("draws each sheet on its paper with the border, and each place as a box", () => {
    const edge = { none: false, left: 15, right: 180, top: 10, bottom: 12 };
    const s = canvasSheets(layout(), byId, "a1", new Set(["b"]), { a1: edge });
    expect(s).toHaveLength(2);
    expect([s[0]!.width, s[0]!.height, s[0]!.inset]).toEqual([...PAPER_MM.a1, { left: 15, right: 180, top: 10, bottom: 12 }]);
    expect(canvasSheets(layout(), byId, "a1", new Set())[0]!.inset).toBeUndefined();
    expect(s[0]!.boxes.map((b) => [b.id, b.x, b.y, b.w, b.h])).toEqual([
      ["a", 100, 100, 100, 50],
      ["b", 300, 50, 40, 200],
    ]);
  });

  it("marks estimates and views too big for the border", () => {
    const s = canvasSheets(layout(), byId, "a1", new Set(["b"]));
    expect(s[0]!.boxes[1]!.className).toBe("tooBig");
    expect(s[1]!.boxes[0]!.className).toBe("estimate");
    expect(s[0]!.boxes[0]!.className).toBeUndefined();
  });

  it("leaves out a place whose view is gone", () => {
    const l: Layout = { sheets: [[{ port: "zz", x: 1, y: 1 }]], leftOut: [] };
    expect(canvasSheets(l, byId, "a1", new Set())[0]!.boxes).toEqual([]);
  });
});

describe("applyMoves", () => {
  it("puts a view where it ended up, on the sheet it ended on", () => {
    const out = applyMoves(layout(), [{ sheet: 0, id: "a", to: 1, x: 150, y: 120 }]);
    expect(out.sheets[0]!.some((p) => p.port === "a")).toBe(false);
    expect(out.sheets[1]!.find((p) => p.port === "a")).toEqual({ port: "a", x: 150, y: 120 });
  });

  it("moves a view within its sheet", () => {
    const out = applyMoves(layout(), [{ sheet: 0, id: "a", to: 0, x: 10, y: 20 }]);
    expect(out.sheets[0]!.find((p) => p.port === "a")).toEqual({ port: "a", x: 10, y: 20 });
  });
});

describe("takeOff", () => {
  it("takes the selected copies off their sheets", () => {
    const out = takeOff(layout(), [keyOf(0, "a"), keyOf(1, "c")]);
    expect(out.sheets[0]!.map((p) => p.port)).toEqual(["b"]);
    expect(out.sheets[1]).toEqual([]);
  });
});
