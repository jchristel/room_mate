import { describe, expect, it } from "vitest";

import { describeView, newView, pickEye, problem, seenRooms, viewRequest, type ViewBody } from "./view.js";

const scope = { projectId: "House A", building: null, milestone: null } as never;

describe("the view tool's rules", () => {
  it("a click puts the eye there and a second click moves it", () => {
    const one = pickEye(newView(), "a", { x: 1, y: 2 });
    expect(one.eye).toEqual({ roomId: "a", at: { x: 1, y: 2 } });
    expect(pickEye(one, "b", null).eye?.roomId).toBe("b");
  });

  it("a click on the eye's own room without a point leaves it where it is", () => {
    const one = pickEye(newView(), "a", { x: 1, y: 2 });
    expect(pickEye(one, "a", null)).toBe(one);
  });

  it("says why it cannot ask yet, and asks in millimetres", () => {
    expect(problem(newView())).toMatch(/click a room/i);
    const v = pickEye(newView(), "a", { x: 1, y: 2 });
    expect(problem(v)).toBeNull();
    expect(problem({ ...v, height: "tall" })).toMatch(/eye height/i);
    expect(problem({ ...v, range: "0" })).toMatch(/range/i);
    const req = viewRequest(scope, v)!;
    expect(req.url).toBe("/projects/House%20A/field-of-view");
    expect(JSON.parse(req.body)).toEqual({ room_id: "a", x: 1, y: 2, eye_height_mm: 1700, range_mm: 30000, doors_open: true });
    expect(JSON.parse(viewRequest(scope, { ...v, doorsOpen: false })!.body).doors_open).toBe(false);
    expect(viewRequest(scope, newView())).toBeNull();
  });

  it("reads the answer as a line", () => {
    const body = {
      eye: { room_id: "a" },
      visible_area_m2: 21.68,
      farthest_mm: 3524,
      rooms: [{ room_id: "a", name: "A", visible_fraction: 1 }, { room_id: "b", name: "B", visible_fraction: 0.456 }, { room_id: "c", name: "C", visible_fraction: 0.9 }],
    } as unknown as ViewBody;
    expect(seenRooms(body)).toEqual([{ id: "c", name: "C", percent: 90 }, { id: "b", name: "B", percent: 46 }]);
    expect(describeView({ state: "done", body })).toBe("21.7 m² seen, out to 3.5 m, 2 other rooms in view");
  });
});
