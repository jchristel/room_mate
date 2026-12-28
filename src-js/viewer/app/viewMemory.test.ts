// What is kept of a view, and that reading it back never trusts what it finds.

import { newFilter } from "../filters.js";
import { describe, expect, it } from "vitest";

import { newZone } from "./store.js";
import { restoreView, snapshotView } from "./viewMemory.js";

const contents = { doors: true, windows: true, ffe: true, ceilings: false, floors: false, walls: false };

describe("a remembered view", () => {
  it("comes back as it was left: level, colour, layers and what a click reaches", () => {
    const z = { ...newZone("zone-0"), levelId: "L1", colourPlan: "By type", showLabels: false };
    z.layers = { ...z.layers, ceilings: true };
    z.pickable = { ...z.pickable, room: false };
    z.ffeModelsOff = ["Arch"];
    const back = restoreView(JSON.parse(JSON.stringify(snapshotView({ zones: [z], roomContents: { ...contents, ceilings: true }, filters: [] }))));
    expect(back?.zones[0]).toMatchObject({ levelId: "L1", colourPlan: "By type", showLabels: false, ffeModelsOff: ["Arch"] });
    expect(back?.zones[0]?.layers.ceilings).toBe(true);
    expect(back?.zones[0]?.pickable.room).toBe(false);
    expect(back?.roomContents.ceilings).toBe(true);
  });

  it("keeps the plan filters and drops anything in them that is not a filter", () => {
    const f = { ...newFilter(), name: "Chairs", colour: "#112233" };
    const saved = JSON.parse(JSON.stringify(snapshotView({ zones: [newZone("zone-0")], roomContents: contents, filters: [f] })));
    saved.filters.push({ entity: 7 }, "junk");
    const back = restoreView(saved);
    expect(back?.filters[0]).toMatchObject({ name: "Chairs", colour: "#112233", entity: "ffe" });
    expect(back?.filters).toHaveLength(2);
  });

  it("does not keep a tool, which is an unfinished question about particular rooms", () => {
    const z = { ...newZone("zone-0"), route: { anything: 1 } as never };
    expect(restoreView(snapshotView({ zones: [z], roomContents: contents, filters: [] }))?.zones[0]?.route).toBeNull();
  });

  it("keeps several zones, and no more than the page allows", () => {
    const many = Array.from({ length: 20 }, (_, i) => newZone(`zone-${i}`));
    expect(restoreView(snapshotView({ zones: many, roomContents: contents, filters: [] }))?.zones).toHaveLength(8);
  });

  it("starts from the defaults for anything it cannot read, rather than failing", () => {
    for (const bad of [null, 3, "x", {}, { v: 2, zones: [{}] }, { v: 1, zones: [] }, { v: 1, zones: "no" }]) expect(restoreView(bad)).toBeNull();
    const odd = restoreView({ v: 1, zones: [{ levelId: 7, layers: { doors: "yes", nonsense: true }, areasTier: -4, pickable: null, ffeModelsOff: [1, "A"] }, 5] });
    expect(odd?.zones).toHaveLength(2);
    const first = odd!.zones[0]!;
    expect(first.levelId).toBeNull();
    expect(first.layers).toEqual(newZone("x").layers);
    expect(first.areasTier).toBe(0);
    expect(first.ffeModelsOff).toEqual(["A"]);
    expect(first.pickable).toEqual(newZone("x").pickable);
  });
});
