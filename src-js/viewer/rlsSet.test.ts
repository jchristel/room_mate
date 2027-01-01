import { describe, expect, it } from "vitest";

import {
  addSheet,
  autoLayout,
  carryLayout,
  insideBorder,
  layoutFindings,
  leaveOut,
  PAPER_MM,
  place,
  placeAgain,
  portsOf,
  putBack,
  removeSheet,
  saveBlocked,
  setTaskBody,
  sheetOf,
  sizeOfPaper,
  unplace,
  unplaced,
  type Port,
  type SetPreview, freeSpot, groupedFindings, keepViews } from "./rlsSet.js";

const elev = (room: string, i: number) => ({ room_id: room, marker_index: i, scale: 25, paper_mm: [120, 108] as [number, number], height_mm: 2700 });
const preview: SetPreview = {
  valid: true,
  rooms: [
    { room_id: "wc", model_id: "m", name: "WC", number: "00.03", area_m2: 4, height_mm: 2400, height_from: "ceiling" },
    { room_id: "office", model_id: "m", name: "OFFICE", number: "00.02", area_m2: 12, height_mm: 2400, height_from: "ceiling" },
  ],
  lead_room: "office",
  suggestions: [],
  views: {
    plan: { scale: 50, paper_mm: [99, 144] },
    elevations: [0, 2, 4, 6].flatMap((i) => [elev("wc", i), elev("office", i)]),
    schedules: [
      { room_id: "wc", paper_mm: [133, 65], estimate: true },
      { room_id: "office", paper_mm: [133, 65], estimate: true },
    ],
    three_d: { paper_mm: [150, 150], estimate: true },
  },
  findings: [],
};

const box = (id: string, w: number, h: number): Port => ({ id, kind: "elevation", label: id, w, h, estimate: false });

/** A 15 mm offset on every edge of every size, which these layouts are worked out in. */
const MARGIN_MM = 15;
const EDGE = { none: false, left: MARGIN_MM, right: MARGIN_MM, top: MARGIN_MM, bottom: MARGIN_MM };
const AREAS = { a0: EDGE, a1: EDGE, a2: EDGE, a3: EDGE };

describe("the set composer", () => {
  it("lists the plan, the 3D view, then each room's views with the lead room first", () => {
    const ids = portsOf(preview).map((p) => p.id);
    expect(ids.slice(0, 3)).toEqual(["plan", "three_d", "elevation:office:0"]);
    expect(ids.indexOf("schedule:office")).toBeLessThan(ids.indexOf("elevation:wc:0"));
    expect(ids).toHaveLength(1 + 1 + 8 + 2);
    expect(portsOf(preview).find((p) => p.id === "elevation:wc:2")?.label).toBe("WC 00.03 N 1:25");
    const named = { ...preview, rooms: preview.rooms.map((r) => ({ ...r, name: `${r.name} ${r.number}` })) };
    expect(portsOf(named).find((p) => p.id === "schedule:office")?.label).toBe("OFFICE 00.02 schedule");
  });

  it("has nothing to place for a set the server refused", () => {
    const { views: _views, ...refused } = preview;
    expect(portsOf({ ...refused, valid: false })).toEqual([]);
  });

  it("lays views out in rows inside the margin, and starts a sheet when one is full", () => {
    const ports = [box("a", 200, 100), box("b", 200, 100), box("c", 200, 100)];
    const a3 = autoLayout(ports, "a3", [], AREAS);
    // A3 is 420 wide: two 200 mm views do not fit in one row with the margins and a gap, so each row holds one.
    expect(a3.sheets[0]?.[0]).toEqual({ port: "a", x: MARGIN_MM, y: MARGIN_MM });
    expect(a3.sheets[0]?.[1]).toEqual({ port: "b", x: MARGIN_MM, y: MARGIN_MM + 100 + 10 });
    expect(a3.sheets).toHaveLength(2);
    expect(layoutFindings(a3, ports, "a3", AREAS)).toEqual([]);
    expect(autoLayout(ports, "a1", [], AREAS).sheets).toHaveLength(1);
  });

  it("gives a view too big for the paper a sheet of its own, and says it does not fit", () => {
    const ports = [box("small", 50, 50), box("huge", 900, 100)];
    const l = autoLayout(ports, "a3", [], AREAS);
    expect(l.sheets.map((s) => s.map((p) => p.port))).toEqual([["small"], ["huge"]]);
    expect(layoutFindings(l, ports, "a3", AREAS).map((f) => f.code)).toEqual(["too_big"]);
  });

  it("says a view is too big for the paper, how big, and the smallest paper it fits, wherever it is", () => {
    const plan: Port = { id: "plan", kind: "plan", label: "Plan 1:50", w: 700, h: 480, estimate: false };
    const placed = autoLayout([plan], "a1", [], AREAS);
    const [f] = layoutFindings(placed, [plan], "a2", AREAS);
    expect(f?.code).toBe("too_big");
    expect(f?.serious).toBe(true);
    expect(f?.message).toBe(
      "Plan 1:50 is too big for the sheet: it is 700 x 480 mm, but an A2 sheet holds 564 x 390 mm in its usable area. It fits on A1: choose that paper size, or a library sheet with a smaller scale.",
    );
    // Not again as running past the edge, and said while it waits in the list too.
    expect(layoutFindings(placed, [plan], "a2", AREAS).map((x) => x.code)).toEqual(["too_big"]);
    expect(layoutFindings(unplace(placed, "plan"), [plan], "a2", AREAS).map((x) => x.code)).toEqual(["too_big", "not_placed", "empty_sheet"]);
    const huge = { ...plan, w: 1500 };
    expect(layoutFindings(autoLayout([huge], "a0", [], AREAS), [huge], "a0", AREAS)[0]?.message).toContain("No paper size up to A0 holds it");
    // Left out, it is not made, so it is not too big for anything.
    expect(layoutFindings(leaveOut(placed, "plan"), [plan], "a2", AREAS).map((x) => x.code)).toEqual(["empty_sheet"]);
  });

  it("keeps a view on one sheet only, and moving it puts back a view that was left out", () => {
    const ports = [box("a", 50, 50), box("b", 50, 50)];
    let l = addSheet(autoLayout(ports, "a3", [], AREAS));
    l = place(l, "a", 1, 20.4, 30.6);
    expect(sheetOf(l, "a")).toBe(1);
    expect(l.sheets[0]?.some((p) => p.port === "a")).toBe(false);
    expect(l.sheets[1]).toEqual([{ port: "a", x: 20, y: 31 }]);
    l = leaveOut(l, "b");
    expect(sheetOf(l, "b")).toBe(-1);
    expect(unplaced(l, ports)).toEqual([]);
    expect(unplaced(putBack(l, "b"), ports).map((p) => p.id)).toEqual(["b"]);
    expect(place(l, "b", 0, 20, 20).leftOut).toEqual([]);
  });

  it("removes only an empty sheet, and never the last", () => {
    const ports = [box("a", 50, 50)];
    const l = addSheet(autoLayout(ports, "a3", [], AREAS));
    expect(removeSheet(l, 0)).toBe(l);
    expect(removeSheet(l, 1).sheets).toHaveLength(1);
    expect(removeSheet(autoLayout([], "a3", [], AREAS), 0).sheets).toHaveLength(1);
  });

  it("reports views waiting, overlaps and empty sheets, and a smaller paper size without moving anything", () => {
    const ports = [box("a", 100, 100), box("b", 100, 100), box("c", 10, 10)];
    let l = autoLayout(ports, "a1", [], AREAS);
    l = place(l, "b", 0, MARGIN_MM + 50, MARGIN_MM + 50);
    l = addSheet(place(l, "c", 0, 300, 300));
    l = { ...l, sheets: l.sheets.map((s) => s.filter((p) => p.port !== "c")) };
    expect(layoutFindings(l, ports, "a1", AREAS).map((f) => f.code)).toEqual(["not_placed", "overlap", "empty_sheet"]);
    const big = place(autoLayout([box("a", 100, 100)], "a1", [], AREAS), "a", 0, 400, 300);
    expect(layoutFindings(big, [box("a", 100, 100)], "a3", AREAS).map((f) => f.code)).toEqual(["off_sheet"]);
  });

  it("keeps a person's layout over a new preview of the same views, and lays out again when the views change", () => {
    const ports = portsOf(preview);
    const moved = place(autoLayout(ports, "a1", [], AREAS), "plan", 0, 300, 200);
    expect(carryLayout(moved, ports, "a1", AREAS)).toBe(moved);
    expect(carryLayout(moved, ports.slice(1), "a1", AREAS)).not.toBe(moved);
  });

  it("knows a template's paper by its measured size, either way up", () => {
    expect(sizeOfPaper({ width_mm: 841.2, height_mm: 594 })).toBe("a1");
    expect(sizeOfPaper({ width_mm: 297, height_mm: 420 })).toBe("a3");
    expect(sizeOfPaper({ width_mm: 500, height_mm: 400 })).toBeNull();
    expect(sizeOfPaper(undefined)).toBeNull();
  });

  it("sends where each view is and what is left out, and is held back only by what the server would refuse", () => {
    const ports = [box("a", 50, 50), box("b", 50, 50), box("c", 10, 10)];
    let l = leaveOut(autoLayout(ports, "a3", [], AREAS), "c");
    const body = setTaskBody(["r1", "r2"], "sheet", "a3", true, l);
    expect(body).toEqual({
      kind: "create_rls_set",
      room_ids: ["r1", "r2"],
      sheet_id: "sheet",
      sheet_size: "a3",
      overwrite_rls: true,
      sheets: [{ views: [{ view: "a", x_mm: MARGIN_MM, y_mm: MARGIN_MM }, { view: "b", x_mm: MARGIN_MM + 60, y_mm: MARGIN_MM }] }],
      left_out: ["c"],
    });
    expect(saveBlocked(layoutFindings(l, ports, "a3", AREAS))).toBeNull();
    // an overlap and a view past the edge are advice; a view on no sheet and an empty sheet are not
    expect(saveBlocked(layoutFindings(place(l, "b", 0, 30, 30), ports, "a3", AREAS))).toBeNull();
    expect(saveBlocked(layoutFindings(putBack(l, "c"), ports, "a3", AREAS))).toContain("not on a sheet");
    l = addSheet(l);
    expect(saveBlocked(layoutFindings(l, ports, "a3", AREAS))).toContain("Sheet 2 is empty");
  });

  it("places a schedule whole on several sheets, once on each, and moves or removes one copy at a time", () => {
    const sched: Port = { id: "schedule:r", kind: "schedule", label: "s", w: 50, h: 30, estimate: true };
    const ports = [box("a", 50, 50), sched];
    let l = addSheet(autoLayout(ports, "a3", [], AREAS));
    expect(placeAgain(l, ports).map((p) => p.id)).toEqual(["schedule:r"]);
    l = place(l, "schedule:r", 1, 40, 40); // from the list: a second copy
    expect(l.sheets.map((s) => s.filter((p) => p.port === "schedule:r").length)).toEqual([1, 1]);
    l = place(l, "schedule:r", 1, 60, 60); // again on the same sheet: that copy moves, no third
    expect(l.sheets[1]).toEqual([{ port: "schedule:r", x: 60, y: 60 }]);
    l = place(l, "schedule:r", 0, 200, 200, 1); // dragged from sheet 2 onto sheet 1: it leaves sheet 2 only
    expect(l.sheets.map((s) => s.filter((p) => p.port === "schedule:r").length)).toEqual([1, 0]);
    l = place(l, "schedule:r", 1, 40, 40);
    expect(unplace(l, "schedule:r", 0).sheets.map((s) => s.length)).toEqual([1, 1]);
    // any other view is still one view, one sheet
    expect(place(l, "a", 1, 100, 100).sheets[0]?.some((p) => p.port === "a")).toBe(false);
    expect(setTaskBody(["r"], "s", "a3", false, l).sheets.map((s) => s.views.map((v) => v.view))).toEqual([["a", "schedule:r"], ["schedule:r"]]);
  });
});

describe("a size with no usable area set", () => {
  it("takes views up to the paper's edge", () => {
    expect(autoLayout([box("a", 100, 100)], "a3").sheets[0]?.[0]).toEqual({ port: "a", x: 0, y: 0 });
    expect(insideBorder("a3", -40, 500, 100, 100)).toEqual({ x: 0, y: 197 });
    expect(layoutFindings(autoLayout([box("w", 420, 297)], "a3"), [box("w", 420, 297)], "a3")).toEqual([]);
  });

  it("lays out inside uneven offsets, a title block down the right", () => {
    const areas = { a3: { none: false, left: 5, right: 120, top: 10, bottom: 0 } };
    const ports = [box("a", 200, 50), box("b", 100, 50)];
    // 295 mm wide: the second view does not fit beside the first
    expect(autoLayout(ports, "a3", [], areas).sheets[0]).toEqual([
      { port: "a", x: 5, y: 10 },
      { port: "b", x: 5, y: 70 },
    ]);
  });
});

describe("insideBorder", () => {
  const [W, H] = PAPER_MM.a1;

  it("pulls a view released just inside the sheet's edge in to the border", () => {
    // released at the sheet's left edge with the grab offset taken off: the raw corner is left of the paper
    expect(insideBorder("a1", -40, 100, 200, 100, AREAS)).toEqual({ x: MARGIN_MM, y: 100 });
    expect(insideBorder("a1", W - 50, H, 200, 100, AREAS)).toEqual({ x: W - MARGIN_MM - 200, y: H - MARGIN_MM - 100 });
  });

  it("leaves a view that is inside the border where it was dropped", () => {
    expect(insideBorder("a1", 120, 130, 200, 100, AREAS)).toEqual({ x: 120, y: 130 });
  });

  it("leaves a view too big for the border alone: too_big says that, not a clamp", () => {
    expect(insideBorder("a1", -40, 100, W, 100, AREAS).x).toBe(-40);
  });
});

describe("the composer's lines and keys", () => {
  it("says the same fault on a sheet once, naming the views", () => {
    const off = (port: string) => ({ code: "off_sheet" as const, sheet: 0, ports: [port], message: `${port} runs past the usable area of sheet 1` });
    const [one, ...rest] = groupedFindings([off("a"), off("b"), off("c")]);
    expect(rest).toEqual([]);
    expect([one!.message, one!.ports, one!.names?.length, one!.relay]).toEqual(["3 views run past the usable area of sheet 1", ["a", "b", "c"], 3, true]);
    expect(groupedFindings([off("a")])).toEqual([{ ...off("a"), relay: true }]);
  });

  it("places a waiting view where it covers nothing", () => {
    const ports = [box("a", 100, 100), box("b", 100, 100)];
    const l = { sheets: [[{ port: "a", x: 15, y: 15 }]], leftOut: [] };
    expect(freeSpot(l, ports, "b", "a1", AREAS)).toEqual({ sheet: 0, x: 115, y: 15 });
    expect(freeSpot({ sheets: [[]], leftOut: [] }, ports, "b", "a1", AREAS)).toEqual({ sheet: 0, x: 15, y: 15 });
  });

  it("keeps what is still there where it was put when the rooms change", () => {
    const l = { sheets: [[{ port: "a", x: 1, y: 2 }, { port: "gone", x: 3, y: 4 }]], leftOut: ["out", "gone2"] };
    const kept = keepViews(l, [box("a", 1, 1), box("out", 1, 1), box("new", 1, 1)]);
    expect(kept).toEqual({ sheets: [[{ port: "a", x: 1, y: 2 }]], leftOut: ["out"] });
  });
});
