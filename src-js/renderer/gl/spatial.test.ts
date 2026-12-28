import { describe, expect, it } from "vitest";
import { DoorIndex, RoomIndex, SurfaceIndex, pickStack } from "./spatial.js";
import { buildDoorGlyph } from "./doorGlyph.js";
import type { Pick } from "../seam.js";
import type { Ceiling, Door, Loop, Room, Space, Wall } from "../types.js";

/** Payload coordinates are Y-UP; the index works in flipped (Y-down) space, so
 *  a room authored at y=0..10 is queried at y=-10..0. Getting this backwards is
 *  the single most likely bug in a pick, so the fixtures state it explicitly. */
const rect = (id: string, x0: number, y0: number, x1: number, y1: number): Room => ({
  id,
  loops: [{ points: [{ x: x0, y: y0 }, { x: x1, y: y0 }, { x: x1, y: y1 }, { x: x0, y: y1 }] }],
});

const withHole: Room = {
  id: "courtyard",
  loops: [
    { points: [{ x: 0, y: 0 }, { x: 30, y: 0 }, { x: 30, y: 30 }, { x: 0, y: 30 }] },
    { points: [{ x: 10, y: 10 }, { x: 20, y: 10 }, { x: 20, y: 20 }, { x: 10, y: 20 }] },
  ],
};

describe("RoomIndex", () => {
  it("indexes only rooms with geometry", () => {
    const i = new RoomIndex([rect("a", 0, 0, 10, 10), { id: "no-geom" }, { id: "empty", loops: [] }]);
    expect(i.size).toBe(1);
  });

  it("survives an empty level", () => {
    // Flatbush cannot be constructed with zero items, so this is a real branch
    // rather than a defensive one -- and an empty level is ordinary (House A's
    // LEVEL 02 has no rooms).
    const i = new RoomIndex([]);
    expect(i.size).toBe(0);
    expect(i.roomAt(0, 0)).toBeNull();
    expect(i.search(-100, -100, 100, 100)).toEqual([]);
  });

  describe("roomAt", () => {
    const index = new RoomIndex([rect("a", 0, 0, 10, 10), rect("b", 20, 0, 30, 10)]);

    it("finds the room containing a point, in FLIPPED space", () => {
      expect(index.roomAt(5, -5)?.id).toBe("a");
      expect(index.roomAt(25, -5)?.id).toBe("b");
    });

    it("returns null in the gap between rooms", () => {
      // A bbox hit is not a hit. This is the case a naive index gets wrong.
      expect(index.roomAt(15, -5)).toBeNull();
    });

    it("returns null outside everything", () => {
      expect(index.roomAt(-50, -50)).toBeNull();
      expect(index.roomAt(5, 5)).toBeNull(); // unflipped Y: above the plan
    });

    it("misses the bounding box of an L-shape where the room is not", () => {
      // The notch is inside the bbox and outside the room, which is most of the
      // difference between a bbox test and a real one.
      const l = new RoomIndex([
        {
          id: "L",
          loops: [{ points: [
            { x: 0, y: 0 }, { x: 20, y: 0 }, { x: 20, y: 5 },
            { x: 5, y: 5 }, { x: 5, y: 20 }, { x: 0, y: 20 },
          ] }],
        },
      ]);
      expect(l.roomAt(2, -2)?.id).toBe("L");   // in the arm
      expect(l.roomAt(15, -15)).toBeNull();    // in the notch
    });

    it("treats a void as a miss", () => {
      // A courtyard is not the room around it -- which is what the eye expects,
      // and what the SVG renderer did by painting the hole over the fill.
      const i = new RoomIndex([withHole]);
      expect(i.roomAt(5, -5)?.id).toBe("courtyard");
      expect(i.roomAt(15, -15)).toBeNull();
    });
  });

  describe("roomsAt", () => {
    // Linked models' rooms can overlap: a room inside another model's site room.
    const site = rect("site", 0, 0, 100, 100);
    const office = rect("office", 10, 10, 30, 30);

    it("lists every room containing the point, smallest first", () => {
      // `site` is indexed LAST, so paint order alone would have put it first.
      const i = new RoomIndex([office, site]);
      expect(i.roomsAt(20, -20).map((r) => r.id)).toEqual(["office", "site"]);
      expect(i.roomAt(20, -20)?.id).toBe("office");
    });

    it("orders by area, not by paint order, whichever way round they were indexed", () => {
      const i = new RoomIndex([site, office]);
      expect(i.roomsAt(20, -20).map((r) => r.id)).toEqual(["office", "site"]);
    });

    it("puts the later-painted room first on equal area", () => {
      // Same area, same place: the one drawn on top is the one the eye sees.
      const i = new RoomIndex([rect("under", 0, 0, 10, 10), rect("over", 0, 0, 10, 10)]);
      expect(i.roomsAt(5, -5).map((r) => r.id)).toEqual(["over", "under"]);
    });

    it("leaves out a room whose void the point is in", () => {
      const i = new RoomIndex([withHole, rect("well", 12, 12, 18, 18)]);
      expect(i.roomsAt(15, -15).map((r) => r.id)).toEqual(["well"]);
    });

    it("is empty off the plan and on an empty level", () => {
      expect(new RoomIndex([site]).roomsAt(500, -500)).toEqual([]);
      expect(new RoomIndex([]).roomsAt(0, 0)).toEqual([]);
    });
  });

  describe("search", () => {
    it("returns bbox overlaps, not exact hits", () => {
      const i = new RoomIndex([rect("a", 0, 0, 10, 10), rect("b", 20, 0, 30, 10)]);
      expect(i.search(-1, -11, 11, 1).map((r) => r.id)).toEqual(["a"]);
      expect(i.search(-1, -11, 31, 1).map((r) => r.id).sort()).toEqual(["a", "b"]);
      expect(i.search(100, 100, 200, 200)).toEqual([]);
    });
  });

  describe("DoorIndex", () => {
    /** A door authored at y=+5 in payload space lives at y=-5 once flipped. */
    const door = (id: string, x0: number, y0: number, x1: number, y1: number): Door => ({
      id,
      loops: [{ points: [{ x: x0, y: y0 }, { x: x1, y: y0 }, { x: x1, y: y1 }, { x: x0, y: y1 }] }],
      through_wall_normal: { x: 0, y: 1 },
    });

    /** Index a door exactly the way the renderer does — through the glyph it is
     *  about to draw — so the test cannot pass with a pick target the renderer
     *  would never build. */
    const indexOf = (doors: Door[]) =>
      new DoorIndex(
        doors.flatMap((d) => {
          const g = buildDoorGlyph(d);
          return g ? [{ door: d, ring: g.pickRing, box: g.pick }] : [];
        }),
      );

    /**
     * THE DOUBLE FLIP, which shipped for exactly one manual test run.
     *
     * The glyph's pick ring is baked in flipped space, but `pointInRing` flips
     * as it reads because rooms hand it raw payload points. Read through the
     * default the ring lands mirrored about y=0, so every door tested as a miss
     * — and because doors sit inside rooms, every click on a door quietly
     * selected the room underneath it. Nothing about that reads as a coordinate
     * bug from the outside, which is why it is pinned here by the sign of y.
     */
    it("hits a door at its flipped position, not its mirror", () => {
      const i = indexOf([door("d1", 0, 4, 3, 6)]);
      expect(i.doorAt(1.5, -5)?.id).toBe("d1");
      expect(i.doorAt(1.5, 5)).toBeNull();
    });

    it("misses outside the footprint", () => {
      const i = indexOf([door("d1", 0, 4, 3, 6)]);
      expect(i.doorAt(50, -5)).toBeNull();
    });

    /** A geometry-less door is clickable through the square its arrow drew —
     *  the door that most needs explaining must not be the one that cannot be
     *  inspected. */
    it("hits a door that has no footprint", () => {
      const i = indexOf([
        { id: "d1", loops: [], insertion_point: { x: 10, y: 20 }, through_wall_normal: { x: 0, y: 1 } },
      ]);
      expect(i.doorAt(10, -20)?.id).toBe("d1");
      expect(i.doorAt(10, 20)).toBeNull();
    });

    it("is empty-safe, because a level with no doors is ordinary", () => {
      const i = new DoorIndex([]);
      expect(i.size).toBe(0);
      expect(i.doorAt(0, 0)).toBeNull();
      expect(i.doorsAt(0, 0)).toEqual([]);
    });
  });

  describe("DoorIndex.doorsAt", () => {
    /** A pickable straight from a flipped rectangle, the way an FF&E marker
     *  arrives: this index does not care what the element is. */
    const pickable = (id: string, x0: number, y0: number, x1: number, y1: number) => ({
      door: { id } as Door,
      ring: [{ x: x0, y: y0 }, { x: x1, y: y0 }, { x: x1, y: y1 }, { x: x0, y: y1 }],
      box: { minX: x0, minY: y0, maxX: x1, maxY: y1 },
    });

    /**
     * THE CASE THIS WAS WRITTEN FOR: a large item drawn over a small one. Paint
     * order put the large one first, so it caught every click inside it and the
     * small one could not be reached at all.
     */
    it("lists a small item under a large one first", () => {
      const i = new DoorIndex([pickable("small", 2, 2, 4, 4), pickable("large", 0, 0, 10, 10)]);
      expect(i.doorsAt(3, 3).map((d) => d.id)).toEqual(["small", "large"]);
      expect(i.doorAt(3, 3)?.id).toBe("small");
    });

    it("lists only what the point is inside", () => {
      const i = new DoorIndex([pickable("small", 2, 2, 4, 4), pickable("large", 0, 0, 10, 10)]);
      expect(i.doorsAt(8, 8).map((d) => d.id)).toEqual(["large"]);
    });
  });

  describe("SurfaceIndex", () => {
    /** A raw (Y-up) rectangular ring, the way the payload carries one. */
    const ring = (x0: number, y0: number, x1: number, y1: number): Loop => ({
      points: [{ x: x0, y: y0 }, { x: x1, y: y0 }, { x: x1, y: y1 }, { x: x0, y: y1 }],
    });
    const surface = (id: string, ...pieces: Loop[][]) => ({ element: { id }, pieces });

    /**
     * Real multi-polygon ceilings are genuinely DISJOINT pieces, and taking
     * the first one loses most of a ceiling. Both pieces must answer.
     */
    it("hits every piece of a multi-piece surface, and not the gap between", () => {
      const i = new SurfaceIndex([surface("c", [ring(0, 0, 10, 10)], [ring(20, 0, 30, 10)])]);
      expect(i.at(5, -5).map((s) => s.id)).toEqual(["c"]);
      expect(i.at(25, -5).map((s) => s.id)).toEqual(["c"]);
      expect(i.at(15, -5)).toEqual([]);
    });

    it("misses inside a hole -- a light well is not the ceiling around it", () => {
      const i = new SurfaceIndex([surface("c", [ring(0, 0, 30, 30), ring(10, 10, 20, 20)])]);
      expect(i.at(5, -5).map((s) => s.id)).toEqual(["c"]);
      expect(i.at(15, -15)).toEqual([]);
    });

    it("orders by NET area, so a large ceiling with a large void can come first", () => {
      // "donut" spans 900 but nets 900 - 784 = 116; "plain" is 400.
      const i = new SurfaceIndex([
        surface("plain", [ring(0, 0, 20, 20)]),
        surface("donut", [ring(0, 0, 30, 30), ring(1, 1, 29, 29)]),
      ]);
      expect(i.at(0.5, -0.5).map((s) => s.id)).toEqual(["donut", "plain"]);
    });

    it("leaves out an element with no drawable ring, as the layer draws nothing for it", () => {
      const i = new SurfaceIndex([surface("unmeasured"), surface("empty", [{ points: [] }])]);
      expect(i.size).toBe(0);
      expect(i.at(0, 0)).toEqual([]);
    });
  });

  describe("pickStack", () => {
    const pickable = (id: string, x0: number, y0: number, x1: number, y1: number) => ({
      door: { id } as Door,
      ring: [{ x: x0, y: y0 }, { x: x1, y: y0 }, { x: x1, y: y1 }, { x: x0, y: y1 }],
      box: { minX: x0, minY: y0, maxX: x1, maxY: y1 },
    });
    // Everything overlaps the flipped point (5, -5).
    const layers = {
      doors: new DoorIndex([pickable("door", 4, -6, 6, -4)]),
      windows: new DoorIndex([pickable("window", 4, -6, 6, -4)]),
      ffe: new DoorIndex([pickable("table", 0, -10, 10, 0), pickable("cup", 4.5, -5.5, 5.5, -4.5)]),
      rooms: new RoomIndex([rect("site", 0, 0, 100, 100), rect("kitchen", 0, 0, 20, 20)]),
      spaces: new SurfaceIndex([{ element: { id: "space" } as Space, pieces: [[rect("", 0, 0, 20, 20).loops![0]!]] }]),
      ceilings: new SurfaceIndex([
        { element: { id: "soffit" } as Ceiling, pieces: [[rect("", 0, 0, 200, 200).loops![0]!]] },
        { element: { id: "bulkhead" } as Ceiling, pieces: [[rect("", 0, 0, 12, 12).loops![0]!]] },
      ]),
      floors: new SurfaceIndex([{ element: { id: "slab" } as Ceiling, pieces: [[rect("", 0, 0, 20, 20).loops![0]!]] }]),
      walls: new SurfaceIndex([{ element: { id: "partition" } as Wall, pieces: [[rect("", 0, 0, 20, 20).loops![0]!]] }]),
    };

    it("orders door, window, FF&E, room, space, ceiling, floor, smallest first within each", () => {
      expect(pickStack(layers, 5, -5).map((p) => `${p.kind}:${idOf(p)}`)).toEqual([
        "door:door",
        "window:window",
        "item:cup",
        "item:table",
        "room:kitchen",
        "room:site",
        "space:space",
        "ceiling:bulkhead",
        "ceiling:soffit",
        "floor:slab",
        "wall:partition",
      ]);
    });

    /**
     * Outside every room, an outline layer is the ONLY entry — an external
     * soffit, a landscaping floor. Whether a click there selects it is the
     * viewer's question (its per-zone selection filter), not this function's;
     * what is pinned here is that the stack says what is there.
     */
    it("returns an outline layer with no room under it", () => {
      expect(pickStack(layers, 150, -150).map((p) => `${p.kind}:${idOf(p)}`)).toEqual(["ceiling:soffit"]);
    });

    it("is empty where nothing is", () => {
      expect(pickStack(layers, 500, -500)).toEqual([]);
    });
  });
});

/** The id of whatever a pick found. */
function idOf(p: Pick): string {
  switch (p.kind) {
    case "wall":
      return p.wall.id;
    case "door":
      return p.door.id;
    case "window":
      return p.window.id;
    case "item":
      return p.item.id;
    case "room":
      return p.room.id;
    case "space":
      return p.space.id;
    case "ceiling":
      return p.ceiling.id;
    case "floor":
      return p.floor.id;
  }
}
